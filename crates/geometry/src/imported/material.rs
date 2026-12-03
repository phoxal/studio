use super::{Budget, MAX_DECODED_BYTES, MAX_IMAGE_EDGE, Result};
use std::{io::Cursor, sync::Arc};

#[derive(Clone, Debug)]
pub enum Pixels {
    Rgba8(Arc<[u8]>),
    Rgba16(Arc<[u16]>),
}
#[derive(Clone, Debug)]
pub struct Image {
    pub name: Option<String>,
    pub width: u32,
    pub height: u32,
    /// Normalized source pixels, with no embedded profile conversion. Color space belongs to use.
    pub pixels: Pixels,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sampler {
    pub wrap_s: gltf::texture::WrappingMode,
    pub wrap_t: gltf::texture::WrappingMode,
    pub mag: Option<gltf::texture::MagFilter>,
    pub min: Option<gltf::texture::MinFilter>,
}
#[derive(Clone, Debug)]
pub struct Texture {
    pub image: usize,
    pub sampler: Sampler,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextureSlot {
    pub texture: usize,
    pub tex_coord: u32,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Alpha {
    Opaque,
    Mask(f32),
    Blend,
}
#[derive(Clone, Debug)]
pub struct Material {
    pub name: Option<String>,
    /// glTF factors are linear, unlike the editor's authored sRGB surface color.
    pub base_color: [f32; 4],
    pub base_color_texture: Option<TextureSlot>,
    pub metallic: f32,
    pub roughness: f32,
    pub metallic_roughness_texture: Option<TextureSlot>,
    pub normal_texture: Option<TextureSlot>,
    pub normal_scale: f32,
    pub occlusion_texture: Option<TextureSlot>,
    pub occlusion_strength: f32,
    pub emissive: [f32; 3],
    pub emissive_texture: Option<TextureSlot>,
    pub alpha: Alpha,
    pub double_sided: bool,
    pub unlit: bool,
}
impl Material {
    pub fn texture_slots(&self) -> impl Iterator<Item = TextureSlot> + '_ {
        [
            self.base_color_texture,
            self.metallic_roughness_texture,
            self.normal_texture,
            self.occlusion_texture,
            self.emissive_texture,
        ]
        .into_iter()
        .enumerate()
        .filter(|(i, _)| !self.unlit || *i == 0)
        .filter_map(|(_, slot)| slot)
    }
}
fn slot(texture: gltf::Texture<'_>, tex_coord: u32) -> Result<TextureSlot> {
    if tex_coord > 1 {
        return Err("GLB materials support TEXCOORD_0 and TEXCOORD_1; export those UV sets".into());
    }
    Ok(TextureSlot {
        texture: texture.index(),
        tex_coord,
    })
}
fn info(info: gltf::texture::Info<'_>) -> Result<TextureSlot> {
    slot(info.texture(), info.tex_coord())
}
fn decode_material(m: gltf::Material<'_>) -> Result<Material> {
    let pbr = m.pbr_metallic_roughness();
    let base_color = pbr.base_color_factor();
    let emissive = m.emissive_factor();
    let roughness = pbr.roughness_factor();
    let metallic = pbr.metallic_factor();
    let normal_scale = m.normal_texture().map_or(1., |n| n.scale());
    let occlusion_strength = m.occlusion_texture().map_or(1., |n| n.strength());
    let cutoff = m.alpha_cutoff().unwrap_or(0.5);
    if base_color
        .into_iter()
        .chain(emissive)
        .chain([roughness, metallic, occlusion_strength])
        .any(|v| !v.is_finite() || !(0. ..=1.).contains(&v))
        || !normal_scale.is_finite()
        || !cutoff.is_finite()
        || cutoff < 0.
    {
        return Err("GLB material has an invalid factor".into());
    }
    Ok(Material {
        name: m.name().map(str::to_owned),
        base_color,
        base_color_texture: pbr.base_color_texture().map(info).transpose()?,
        roughness,
        metallic,
        metallic_roughness_texture: pbr.metallic_roughness_texture().map(info).transpose()?,
        normal_texture: m
            .normal_texture()
            .map(|n| slot(n.texture(), n.tex_coord()))
            .transpose()?,
        normal_scale,
        occlusion_texture: m
            .occlusion_texture()
            .map(|n| slot(n.texture(), n.tex_coord()))
            .transpose()?,
        occlusion_strength,
        emissive,
        emissive_texture: m.emissive_texture().map(info).transpose()?,
        alpha: match m.alpha_mode() {
            gltf::material::AlphaMode::Opaque => Alpha::Opaque,
            gltf::material::AlphaMode::Mask => Alpha::Mask(cutoff),
            gltf::material::AlphaMode::Blend => Alpha::Blend,
        },
        double_sided: m.double_sided(),
        unlit: m.unlit(),
    })
}
pub(super) fn decode(
    doc: &gltf::Document,
    bin: &[u8],
    budget: &mut Budget<'_>,
) -> Result<(Vec<Material>, Vec<Texture>, Vec<Image>)> {
    if doc.materials().len() > 4096 || doc.textures().len() > 4096 || doc.images().len() > 2048 {
        return Err("GLB exceeds its material, texture or image count budget".into());
    }
    let mut images = Vec::new();
    for source in doc.images() {
        budget.check()?;
        let gltf::image::Source::View { view, mime_type } = source.source() else {
            return Err("GLB images must be embedded PNG or JPEG buffer views; external files and data URIs are unsupported".into());
        };
        if view.stride().is_some() {
            return Err("GLB image data cannot use a vertex stride".into());
        }
        let format = match mime_type {
            "image/png" => image::ImageFormat::Png,
            "image/jpeg" => image::ImageFormat::Jpeg,
            _ => {
                return Err(format!(
                    "Unsupported embedded GLB image type '{mime_type}'; use PNG or JPEG"
                ));
            }
        };
        let bytes = &bin[view.offset()..view.offset() + view.length()];
        if image::guess_format(bytes).ok() != Some(format) {
            return Err("GLB embedded image does not match its declared MIME type".into());
        }
        let reader = || image::ImageReader::with_format(Cursor::new(bytes), format);
        let (width, height) = reader()
            .into_dimensions()
            .map_err(|e| format!("GLB image header: {e}"))?;
        if width == 0 || height == 0 || width > MAX_IMAGE_EDGE || height > MAX_IMAGE_EDGE {
            return Err("GLB images require dimensions from 1 to 4096 pixels".into());
        }
        // Include the decoder's original pixels and the converted RGBA buffer in the peak budget.
        // PNG IHDR stores bit depth at byte 24; validated PNG headers have at least 33 bytes.
        let sixteen = format == image::ImageFormat::Png && bytes.get(24) == Some(&16);
        budget.reserve(width as usize * height as usize * if sixteen { 16 } else { 8 })?;
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(MAX_IMAGE_EDGE);
        limits.max_image_height = Some(MAX_IMAGE_EDGE);
        limits.max_alloc = Some(MAX_DECODED_BYTES as u64);
        let mut reader = reader();
        reader.limits(limits);
        let decoded = reader
            .decode()
            .map_err(|e| format!("GLB embedded image: {e}"))?;
        budget.check()?;
        let pixels = if sixteen {
            Pixels::Rgba16(decoded.into_rgba16().into_raw().into())
        } else {
            Pixels::Rgba8(decoded.into_rgba8().into_raw().into())
        };
        images.push(Image {
            name: source.name().map(str::to_owned),
            width,
            height,
            pixels,
        });
    }
    let textures = doc
        .textures()
        .map(|t| {
            let s = t.sampler();
            Texture {
                image: t.source().index(),
                sampler: Sampler {
                    wrap_s: s.wrap_s(),
                    wrap_t: s.wrap_t(),
                    mag: s.mag_filter(),
                    min: s.min_filter(),
                },
            }
        })
        .collect();
    let mut materials = doc
        .materials()
        .map(decode_material)
        .collect::<Result<Vec<_>>>()?;
    // An omitted primitive material is a real glTF default, retained separately from named materials.
    materials.push(Material {
        name: None,
        base_color: [1.; 4],
        base_color_texture: None,
        metallic: 1.,
        roughness: 1.,
        metallic_roughness_texture: None,
        normal_texture: None,
        normal_scale: 1.,
        occlusion_texture: None,
        occlusion_strength: 1.,
        emissive: [0.; 3],
        emissive_texture: None,
        alpha: Alpha::Opaque,
        double_sided: false,
        unlit: false,
    });
    Ok((materials, textures, images))
}
