//! Shared GPU assets for static imported visuals. Source decoding stays on the import worker.
use super::*;
use crate::imported::{self, Pixels, TextureSlot};
use bevy::{
    asset::RenderAssetUsages,
    image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor},
    mesh::{Indices, PrimitiveTopology, UvChannel},
    render::render_resource::{Extent3d, TextureDimension, TextureFormat},
};

#[derive(Default)]
pub(super) struct Cache(BTreeMap<[u8; 32], GpuAsset>);
pub(super) struct GpuAsset {
    pub meshes: Vec<Handle<Mesh>>,
    pub materials: Vec<Handle<StandardMaterial>>,
    pub(super) inspection: Option<Inspection>,
    images: Vec<Handle<Image>>,
}

pub(super) struct Inspection {
    pub meshes: Vec<Handle<Mesh>>,
    pub materials: Vec<StandardMaterial>,
}

impl GpuAsset {
    pub(super) fn prepare_inspection(
        &mut self,
        asset: &imported::Asset,
        meshes: &mut Assets<Mesh>,
        images: &mut Assets<Image>,
    ) {
        self.inspection.get_or_insert_with(|| {
            let meshes = asset
                .primitives
                .iter()
                .zip(&self.meshes)
                .map(|(primitive, handle)| {
                    if primitive
                        .vertices
                        .iter()
                        .all(|vertex| vertex.color[..3] == [1.; 3])
                    {
                        return handle.clone();
                    }
                    let mut neutral = mesh(primitive);
                    neutral.insert_attribute(
                        Mesh::ATTRIBUTE_COLOR,
                        primitive
                            .vertices
                            .iter()
                            .map(|vertex| [1., 1., 1., vertex.color[3]])
                            .collect::<Vec<_>>(),
                    );
                    meshes.add(neutral)
                })
                .collect();
            let mut textures = Textures {
                asset,
                images,
                handles: BTreeMap::new(),
            };
            let materials = asset
                .materials
                .iter()
                .map(|source| {
                    let mut preview =
                        super::solid_material([1., 1., 1., f64::from(source.base_color[3])]);
                    preview.double_sided = source.double_sided;
                    if source.double_sided {
                        preview.cull_mode = None;
                    }
                    preview.alpha_mode = alpha_mode(source);
                    if source.alpha != imported::Alpha::Opaque {
                        // Keep the original cutouts and transparent silhouettes for visible-surface picking.
                        preview.base_color_texture =
                            textures.get(source.base_color_texture, Usage::Alpha);
                        preview.base_color_channel = channel(source.base_color_texture);
                    }
                    preview
                })
                .collect();
            self.images.extend(textures.handles.into_values());
            Inspection { meshes, materials }
        });
    }
}
impl Cache {
    pub fn get(
        &mut self,
        asset: &imported::Asset,
        meshes: &mut Assets<Mesh>,
        materials: &mut Assets<StandardMaterial>,
        images: &mut Assets<Image>,
    ) -> &mut GpuAsset {
        self.0.entry(asset.cache_key).or_insert_with(|| {
            let mut textures = Textures {
                asset,
                images,
                handles: BTreeMap::new(),
            };
            let materials = asset
                .materials
                .iter()
                .map(|m| materials.add(material(m, &mut textures)))
                .collect();
            GpuAsset {
                meshes: asset
                    .primitives
                    .iter()
                    .map(|p| meshes.add(mesh(p)))
                    .collect(),
                materials,
                inspection: None,
                images: textures.handles.into_values().collect(),
            }
        })
    }
    pub fn retain(
        &mut self,
        live: &BTreeSet<[u8; 32]>,
        meshes: &mut Assets<Mesh>,
        materials: &mut Assets<StandardMaterial>,
        images: &mut Assets<Image>,
    ) {
        self.0.retain(|key, asset| {
            if live.contains(key) {
                return true;
            }
            for handle in &asset.meshes {
                meshes.remove(handle.id());
            }
            if let Some(inspection) = &asset.inspection {
                for (normal, handle) in asset.meshes.iter().zip(&inspection.meshes) {
                    if normal != handle {
                        meshes.remove(handle.id());
                    }
                }
            }
            for handle in &asset.materials {
                materials.remove(handle.id());
            }
            for handle in &asset.images {
                images.remove(handle.id());
            }
            false
        });
    }
}
fn mesh(p: &imported::Primitive) -> Mesh {
    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    )
    .with_inserted_attribute(
        Mesh::ATTRIBUTE_POSITION,
        p.vertices
            .iter()
            .map(|v| camera::point(v.position).to_array())
            .collect::<Vec<_>>(),
    )
    .with_inserted_attribute(
        Mesh::ATTRIBUTE_NORMAL,
        p.vertices
            .iter()
            .map(|v| (camera::basis() * Vec3::from_array(v.normal)).to_array())
            .collect::<Vec<_>>(),
    )
    .with_inserted_attribute(
        Mesh::ATTRIBUTE_UV_0,
        p.vertices
            .iter()
            .map(|v| v.tex_coords[0])
            .collect::<Vec<_>>(),
    )
    .with_inserted_attribute(
        Mesh::ATTRIBUTE_UV_1,
        p.vertices
            .iter()
            .map(|v| v.tex_coords[1])
            .collect::<Vec<_>>(),
    )
    .with_inserted_attribute(
        Mesh::ATTRIBUTE_COLOR,
        p.vertices.iter().map(|v| v.color).collect::<Vec<_>>(),
    )
    .with_inserted_indices(Indices::U32(
        p.triangles.iter().flatten().copied().collect(),
    ));
    if p.vertices.iter().all(|v| v.tangent.is_some()) {
        mesh.insert_attribute(
            Mesh::ATTRIBUTE_TANGENT,
            p.vertices
                .iter()
                .map(|v| {
                    let tangent = v.tangent.unwrap();
                    let xyz = camera::basis() * Vec3::new(tangent[0], tangent[1], tangent[2]);
                    [xyz.x, xyz.y, xyz.z, tangent[3]]
                })
                .collect::<Vec<_>>(),
        );
    }
    mesh
}
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Usage {
    Color,
    Alpha,
    Linear,
    Normal(u32),
    Occlusion(u32),
}
struct Textures<'a> {
    asset: &'a imported::Asset,
    images: &'a mut Assets<Image>,
    handles: BTreeMap<(usize, Usage), Handle<Image>>,
}
impl Textures<'_> {
    fn get(&mut self, slot: Option<TextureSlot>, usage: Usage) -> Option<Handle<Image>> {
        let slot = slot?;
        Some(
            self.handles
                .entry((slot.texture, usage))
                .or_insert_with(|| {
                    let texture = &self.asset.textures[slot.texture];
                    let source = &self.asset.images[texture.image];
                    // Use filterable RGBA8 on every supported adapter, including 16-bit PNG inputs.
                    let mut pixels = match &source.pixels {
                        Pixels::Rgba8(pixels) => pixels.to_vec(),
                        Pixels::Rgba16(pixels) => pixels
                            .iter()
                            .map(|v| ((*v as u32 + 128) / 257) as u8)
                            .collect(),
                    };
                    for pixel in pixels.as_chunks_mut::<4>().0 {
                        match usage {
                            Usage::Alpha => pixel[..3].fill(255),
                            Usage::Normal(scale) if f32::from_bits(scale) != 1. => {
                                let scale = f32::from_bits(scale);
                                let normal = Vec3::new(
                                    (pixel[0] as f32 / 127.5 - 1.) * scale,
                                    (pixel[1] as f32 / 127.5 - 1.) * scale,
                                    pixel[2] as f32 / 127.5 - 1.,
                                )
                                .normalize_or_zero();
                                for i in 0..3 {
                                    pixel[i] = ((normal[i] * 0.5 + 0.5) * 255.).round() as u8;
                                }
                            }
                            Usage::Occlusion(strength) => {
                                pixel[0] = (255.
                                    + f32::from_bits(strength) * (pixel[0] as f32 - 255.))
                                    .round() as u8;
                            }
                            _ => {}
                        }
                    }
                    let mut image = Image::new(
                        Extent3d {
                            width: source.width,
                            height: source.height,
                            depth_or_array_layers: 1,
                        },
                        TextureDimension::D2,
                        pixels,
                        if usage == Usage::Color {
                            TextureFormat::Rgba8UnormSrgb
                        } else {
                            TextureFormat::Rgba8Unorm
                        },
                        RenderAssetUsages::default(),
                    );
                    let wrap = |mode| match mode {
                        gltf::texture::WrappingMode::ClampToEdge => ImageAddressMode::ClampToEdge,
                        gltf::texture::WrappingMode::MirroredRepeat => {
                            ImageAddressMode::MirrorRepeat
                        }
                        gltf::texture::WrappingMode::Repeat => ImageAddressMode::Repeat,
                    };
                    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
                        address_mode_u: wrap(texture.sampler.wrap_s),
                        address_mode_v: wrap(texture.sampler.wrap_t),
                        mag_filter: if texture.sampler.mag
                            == Some(gltf::texture::MagFilter::Nearest)
                        {
                            ImageFilterMode::Nearest
                        } else {
                            ImageFilterMode::Linear
                        },
                        min_filter: if matches!(
                            texture.sampler.min,
                            Some(
                                gltf::texture::MinFilter::Nearest
                                    | gltf::texture::MinFilter::NearestMipmapNearest
                                    | gltf::texture::MinFilter::NearestMipmapLinear
                            )
                        ) {
                            ImageFilterMode::Nearest
                        } else {
                            ImageFilterMode::Linear
                        },
                        ..default()
                    });
                    self.images.add(image)
                })
                .clone(),
        )
    }
}
fn channel(slot: Option<TextureSlot>) -> UvChannel {
    if slot.is_some_and(|s| s.tex_coord == 1) {
        UvChannel::Uv1
    } else {
        UvChannel::Uv0
    }
}
fn alpha_mode(material: &imported::Material) -> AlphaMode {
    match material.alpha {
        imported::Alpha::Opaque => AlphaMode::Opaque,
        imported::Alpha::Mask(cutoff) => AlphaMode::Mask(cutoff),
        imported::Alpha::Blend => AlphaMode::Blend,
    }
}

fn material(m: &imported::Material, textures: &mut Textures<'_>) -> StandardMaterial {
    StandardMaterial {
        base_color: Color::linear_rgba(
            m.base_color[0],
            m.base_color[1],
            m.base_color[2],
            m.base_color[3],
        ),
        base_color_texture: textures.get(m.base_color_texture, Usage::Color),
        base_color_channel: channel(m.base_color_texture),
        metallic: m.metallic,
        perceptual_roughness: m.roughness,
        metallic_roughness_texture: textures.get(m.metallic_roughness_texture, Usage::Linear),
        metallic_roughness_channel: channel(m.metallic_roughness_texture),
        normal_map_texture: textures.get(m.normal_texture, Usage::Normal(m.normal_scale.to_bits())),
        normal_map_channel: channel(m.normal_texture),
        occlusion_texture: textures.get(
            m.occlusion_texture,
            Usage::Occlusion(m.occlusion_strength.to_bits()),
        ),
        occlusion_channel: channel(m.occlusion_texture),
        emissive: LinearRgba::rgb(m.emissive[0], m.emissive[1], m.emissive[2]),
        emissive_texture: textures.get(m.emissive_texture, Usage::Color),
        emissive_channel: channel(m.emissive_texture),
        alpha_mode: alpha_mode(m),
        double_sided: m.double_sided,
        cull_mode: if m.double_sided {
            None
        } else {
            Some(bevy::render::render_resource::Face::Back)
        },
        unlit: m.unlit,
        ..default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::mesh::VertexAttributeValues;

    #[test]
    fn inspection_mesh_changes_only_vertex_rgb_and_keeps_material_coverage() {
        let mut asset = imported::decode(
            std::sync::Arc::from(
                &include_bytes!("../../../tests/fixtures/workbench/imported/assets/cube.glb")[..],
            ),
            crate::model::GltfSettings::default(),
            &std::sync::atomic::AtomicBool::new(false),
        )
        .unwrap();
        let primitive = &mut asset.primitives[0];
        primitive.vertices[0].color = [0.2, 0.4, 0.8, 0.35];
        let material_index = primitive.material;
        let material = &mut asset.materials[material_index];
        material.base_color[3] = 0.8;
        material.alpha = imported::Alpha::Mask(0.4);
        material.double_sided = true;

        let mut cache = Cache::default();
        let mut meshes = Assets::default();
        let mut materials = Assets::default();
        let mut images = Assets::default();
        let gpu = cache.get(&asset, &mut meshes, &mut materials, &mut images);
        gpu.prepare_inspection(&asset, &mut meshes, &mut images);
        let inspection = gpu.inspection.as_ref().unwrap();
        let vertex = |handle: &Handle<Mesh>| {
            let mesh = meshes.get(handle).unwrap();
            let Some(VertexAttributeValues::Float32x4(colors)) =
                mesh.attribute(Mesh::ATTRIBUTE_COLOR)
            else {
                panic!("expected RGBA vertex colors");
            };
            colors[0]
        };
        assert_eq!(vertex(&gpu.meshes[0]), [0.2, 0.4, 0.8, 0.35]);
        assert_eq!(vertex(&inspection.meshes[0]), [1., 1., 1., 0.35]);
        let shown = &inspection.materials[material_index];
        assert_eq!(shown.alpha_mode, AlphaMode::Mask(0.4));
        assert_eq!(shown.base_color.alpha(), 0.8);
        assert!(shown.double_sided);
    }
}
