//! Visible-surface picking over the already prepared mesh BVH.
//! Alpha follows glTF base-color factor, vertex color and base-color texture semantics.
//! Texture queries use base-level magnification filtering; raster edge coverage is not reproduced.
use super::{Alpha, Asset, Image, Pixels, Texture};
use gltf::texture::{MagFilter, WrappingMode};
use rapier3d::parry::{
    math::Vector,
    query::{Ray, details::local_ray_intersection_with_triangle},
};
pub struct VisibleHit {
    /// Source triangle for face alignment on an imported mesh.
    pub primitive_index: usize,
    pub triangle_index: u32,
    pub distance: f64,
    pub normal: Vector,
    pub albedo: [f64; 3],
    pub emissive: [f64; 3],
    pub unlit: bool,
}

#[derive(Clone, Copy, PartialEq)]
pub enum SurfaceSample {
    Geometry,
    /// Optional authored replacement in linear RGB. Coverage and emission still come from the mesh.
    Appearance {
        albedo: Option<[f64; 3]>,
    },
}

impl Asset {
    /// Direction length is retained so scaled queries preserve the world ray parameter.
    pub fn ray_hit(&self, origin: [f64; 3], direction: [f64; 3]) -> Option<f64> {
        self.trace(
            &Ray::new(Vector::from_array(origin), Vector::from_array(direction)),
            f64::INFINITY,
            SurfaceSample::Geometry,
        )
        .map(|hit| hit.distance)
    }

    pub fn trace(&self, ray: &Ray, limit: f64, sample: SurfaceSample) -> Option<VisibleHit> {
        let capture_color = matches!(sample, SurfaceSample::Appearance { .. });
        let albedo = match sample {
            SurfaceSample::Appearance { albedo } => albedo,
            SurfaceSample::Geometry => None,
        };
        let mut closest = None;
        let mut limit = limit;
        for (primitive_index, primitive) in self.primitives.iter().enumerate() {
            let material = &self.materials[primitive.material];
            let hit = primitive.surface.bvh().find_best(
                limit,
                |node, best| node.cast_ray(ray, best),
                |id, best| {
                    let triangle = primitive.surface.triangle(id);
                    let normal = triangle.scaled_normal();
                    let back = normal.dot(ray.dir) >= 0.;
                    if !material.double_sided && back {
                        return None;
                    }
                    let (hit, bary) = local_ray_intersection_with_triangle(
                        triangle.a, triangle.b, triangle.c, ray,
                    )?;
                    let distance = hit.time_of_impact;
                    if distance > best {
                        return None;
                    }
                    let mut result = VisibleHit {
                        primitive_index,
                        triangle_index: id,
                        distance,
                        normal: if back { -normal } else { normal }.normalize(),
                        albedo: albedo.unwrap_or_else(|| {
                            core::array::from_fn(|channel| f64::from(material.base_color[channel]))
                        }),
                        emissive: material.emissive.map(f64::from),
                        unlit: material.unlit,
                    };
                    if !capture_color && material.alpha == Alpha::Opaque {
                        return Some((distance, result));
                    }
                    let vertices =
                        primitive.triangles[id as usize].map(|i| &primitive.vertices[i as usize]);
                    let bary = bary.to_array();
                    let interpolate = |values: [f64; 3]| {
                        values
                            .into_iter()
                            .zip(bary)
                            .map(|(value, weight)| value * weight)
                            .sum::<f64>()
                    };
                    let vertex = |channel| {
                        interpolate(vertices.map(|vertex| f64::from(vertex.color[channel])))
                    };
                    let texture_at = |slot: super::TextureSlot, channel| {
                        let uv = core::array::from_fn(|axis| {
                            interpolate(vertices.map(|vertex| {
                                f64::from(vertex.tex_coords[slot.tex_coord as usize][axis])
                            }))
                        });
                        let texture = &self.textures[slot.texture];
                        sample_channel(&self.images[texture.image], texture, uv, channel)
                    };
                    let base_channel = |channel| {
                        material
                            .base_color_texture
                            .map_or(1., |slot| texture_at(slot, channel))
                    };
                    let visible = match material.alpha {
                        Alpha::Opaque => true,
                        Alpha::Mask(cutoff) => {
                            f64::from(material.base_color[3]) * vertex(3) * base_channel(3)
                                >= f64::from(cutoff)
                        }
                        Alpha::Blend => {
                            f64::from(material.base_color[3]) * vertex(3) * base_channel(3) > 0.
                        }
                    };
                    if !visible {
                        return None;
                    }
                    if capture_color {
                        for channel in 0..3 {
                            if albedo.is_none() {
                                result.albedo[channel] *= vertex(channel) * base_channel(channel);
                            }
                            if let Some(slot) = material.emissive_texture {
                                result.emissive[channel] *= texture_at(slot, channel);
                            }
                        }
                    }
                    Some((distance, result))
                },
            );
            if let Some((_, (distance, hit))) = hit {
                limit = distance;
                closest = Some(hit);
            }
        }
        closest
    }
}
pub fn srgb_to_linear(value: f64) -> f64 {
    if value <= 0.04045 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}
fn sample_channel(image: &Image, texture: &Texture, uv: [f64; 2], channel: usize) -> f64 {
    let wrap = [texture.sampler.wrap_s, texture.sampler.wrap_t];
    let size = [image.width as i64, image.height as i64];
    let coordinate: [f64; 2] = core::array::from_fn(|i| {
        let v = match wrap[i] {
            WrappingMode::ClampToEdge => uv[i].clamp(0., 1.),
            WrappingMode::Repeat => uv[i].rem_euclid(1.),
            WrappingMode::MirroredRepeat => {
                let v = uv[i].rem_euclid(2.);
                if v > 1. { 2. - v } else { v }
            }
        };
        v * size[i] as f64
    });
    let address = |v: i64, axis: usize| match wrap[axis] {
        WrappingMode::ClampToEdge => v.clamp(0, size[axis] - 1),
        WrappingMode::Repeat => v.rem_euclid(size[axis]),
        WrappingMode::MirroredRepeat => {
            let v = v.rem_euclid(2 * size[axis]);
            if v >= size[axis] {
                2 * size[axis] - v - 1
            } else {
                v
            }
        }
    };
    let pixel = |x: i64, y: i64| {
        let offset = (address(y, 1) * size[0] + address(x, 0)) as usize * 4 + channel;
        let value = match &image.pixels {
            Pixels::Rgba8(v) => f64::from(v[offset]) / 255.,
            // Rendering uses filterable RGBA8 for both decoded image precisions.
            Pixels::Rgba16(v) => f64::from((u32::from(v[offset]) + 128) / 257) / 255.,
        };
        if channel == 3 {
            value
        } else {
            srgb_to_linear(value)
        }
    };
    if texture.sampler.mag == Some(MagFilter::Nearest) {
        return pixel(coordinate[0].floor() as i64, coordinate[1].floor() as i64);
    }
    let [x, y] = coordinate.map(|v| v - 0.5);
    let [ix, iy] = [x.floor() as i64, y.floor() as i64];
    let [fx, fy] = [x - x.floor(), y - y.floor()];
    (pixel(ix, iy) * (1. - fx) + pixel(ix + 1, iy) * fx) * (1. - fy)
        + (pixel(ix, iy + 1) * (1. - fx) + pixel(ix + 1, iy + 1) * fx) * fy
}

#[cfg(test)]
mod qualification {
    use super::*;
    use std::sync::Arc;

    fn sample_alpha(image: &Image, texture: &Texture, uv: [f64; 2]) -> f64 {
        sample_channel(image, texture, uv, 3)
    }
    #[test]
    fn color_texture_interpolates_in_linear_light() {
        let image = Image {
            name: None,
            width: 2,
            height: 1,
            pixels: Pixels::Rgba8(Arc::from([0, 128, 0, 255, 255, 128, 0, 0])),
        };
        let texture = Texture {
            image: 0,
            sampler: super::super::material::Sampler {
                wrap_s: WrappingMode::ClampToEdge,
                wrap_t: WrappingMode::ClampToEdge,
                mag: Some(MagFilter::Linear),
                min: None,
            },
        };
        assert_eq!(sample_channel(&image, &texture, [0.5, 0.5], 0), 0.5);
        assert!((sample_channel(&image, &texture, [0.5, 0.5], 1) - 0.2158605).abs() < 1e-7);
        assert_eq!(sample_channel(&image, &texture, [0.5, 0.5], 3), 0.5);
    }
    #[test]
    fn alpha_sampling_preserves_wrap_filter_and_rendered_sixteen_bit_conversion() {
        let mut image = Image {
            name: None,
            width: 2,
            height: 1,
            pixels: Pixels::Rgba8(Arc::from([0, 0, 0, 0, 0, 0, 0, 255])),
        };
        let mut texture = Texture {
            image: 0,
            sampler: super::super::material::Sampler {
                wrap_s: WrappingMode::Repeat,
                wrap_t: WrappingMode::Repeat,
                mag: Some(MagFilter::Nearest),
                min: None,
            },
        };
        assert_eq!(sample_alpha(&image, &texture, [-0.25, 0.5]), 1.);
        assert_eq!(sample_alpha(&image, &texture, [1.25, 0.5]), 0.);
        texture.sampler.wrap_s = WrappingMode::MirroredRepeat;
        assert_eq!(sample_alpha(&image, &texture, [-0.25, 0.5]), 0.);
        assert_eq!(sample_alpha(&image, &texture, [1.25, 0.5]), 1.);
        texture.sampler.wrap_s = WrappingMode::ClampToEdge;
        assert_eq!(sample_alpha(&image, &texture, [-10., 0.5]), 0.);
        assert_eq!(sample_alpha(&image, &texture, [10., 0.5]), 1.);
        texture.sampler.mag = Some(MagFilter::Linear);
        assert_eq!(sample_alpha(&image, &texture, [0.5, 0.5]), 0.5);
        image.pixels = Pixels::Rgba16(Arc::from([0, 0, 0, 0, 0, 0, 0, 65535]));
        assert_eq!(sample_alpha(&image, &texture, [0.5, 0.5]), 0.5);
    }
}
