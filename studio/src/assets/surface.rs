//! Surface measurement uses what the user sees. Clearance uses collision shapes.
use crate::{
    imported::{Asset, SurfaceSample},
    mechanics,
    source::{Geometry, Pose},
};
use bevy::math::{DMat3, DQuat, DVec3};
use rapier3d::prelude::{Ray, Vector};
use std::sync::atomic::{AtomicBool, Ordering};

struct Hit {
    position: [f64; 3],
    normal: [f64; 3],
    triangle: Option<[[f64; 3]; 3]>,
}

fn hit(
    geometry: &Geometry,
    asset: Option<&Asset>,
    pose: Pose,
    origin: [f64; 3],
    direction: [f64; 3],
    range: f64,
    cancel: &AtomicBool,
) -> Result<Hit, String> {
    if cancel.load(Ordering::Acquire) {
        return Err("Surface measurement cancelled.".into());
    }
    let dir = Vector::from_array(direction)
        .try_normalize()
        .ok_or("Choose a nonzero direction.")?;
    let origin = Vector::from_array(origin);
    if !origin.is_finite() || !range.is_finite() || range <= 0. {
        return Err("Use a finite measurement ray and positive range.".into());
    }
    let rigid = mechanics::rigid(pose);
    let miss = "Choose a visible surface to measure.";
    let (distance, normal, triangle) = if geometry.requires_preparation() {
        let asset = asset.ok_or("Wait for the mesh to load.")?;
        let local = rigid.inverse();
        let ray = Ray::new(local * origin, local.rotation * dir);
        let sample = asset
            .trace(&ray, range, SurfaceSample::Geometry)
            .ok_or(miss)?;
        let primitive = &asset.primitives[sample.primitive_index];
        let face = primitive.triangles[sample.triangle_index as usize]
            .map(|i| mechanics::point(pose, primitive.vertices[i as usize].position));
        (sample.distance, rigid.rotation * sample.normal, Some(face))
    } else {
        let (shape, offset) = mechanics::primitive(geometry)?;
        let hit = shape
            .cast_ray_and_get_normal(&(rigid * offset), &Ray::new(origin, dir), range, false)
            .ok_or(miss)?;
        (hit.time_of_impact, hit.normal, None)
    };
    let position = origin + dir * distance;
    if !position.is_finite() || !normal.is_finite() || !(0.0..=range).contains(&distance) {
        return Err(miss.into());
    }
    Ok(Hit {
        position: position.to_array(),
        normal: normal.to_array(),
        triangle,
    })
}

pub(crate) fn pick_surface_point(
    geometry: &Geometry,
    asset: Option<&Asset>,
    pose: Pose,
    origin: [f64; 3],
    direction: [f64; 3],
    range: f64,
    cancel: &AtomicBool,
) -> Result<[f64; 3], String> {
    Ok(hit(geometry, asset, pose, origin, direction, range, cancel)?.position)
}

pub(crate) fn pick_planar_face(
    geometry: &Geometry,
    asset: Option<&Asset>,
    pose: Pose,
    origin: [f64; 3],
    direction: [f64; 3],
    range: f64,
    cancel: &AtomicBool,
) -> Result<Pose, String> {
    Ok(planar_face(geometry, asset, pose, origin, direction, range, cancel)?.plane)
}

#[derive(Clone)]
pub(crate) struct PlanarFace {
    pub(crate) plane: Pose,
    pub(crate) boundary: Vec<Vec<[f64; 3]>>,
}

pub(crate) fn planar_face(
    geometry: &Geometry,
    asset: Option<&Asset>,
    pose: Pose,
    origin: [f64; 3],
    direction: [f64; 3],
    range: f64,
    cancel: &AtomicBool,
) -> Result<PlanarFace, String> {
    let hit = hit(geometry, asset, pose, origin, direction, range, cancel)?;
    let normal = DVec3::from_array(hit.normal)
        .try_normalize()
        .ok_or("Choose a visible face.")?;
    let local = DQuat::from_array(pose.rotation).inverse() * normal;
    let boundary = match geometry {
        Geometry::Box(size) => {
            let axis = local.abs().max_position();
            let u = (axis + 1) % 3;
            let v = (axis + 2) % 3;
            [[-1., -1.], [1., -1.], [1., 1.], [-1., 1.], [-1., -1.]]
                .map(|[a, b]| {
                    let mut p = [0.; 3];
                    p[axis] = local[axis].signum() * size[axis] * 0.5;
                    p[u] = a * size[u] * 0.5;
                    p[v] = b * size[v] * 0.5;
                    mechanics::point(pose, p)
                })
                .to_vec()
        }
        Geometry::Cylinder { radius, length } if local.z.abs() > 1. - 1e-8 => (0..=64)
            .map(|i| {
                let (s, c) = (std::f64::consts::TAU * f64::from(i) / 64.).sin_cos();
                mechanics::point(
                    pose,
                    [c * radius, s * radius, local.z.signum() * length * 0.5],
                )
            })
            .collect(),
        Geometry::Imported { .. } => {
            // A mesh has no authored face boundaries. Highlight just the selected triangle.
            let [a, b, c] = hit.triangle.ok_or("Choose a mesh face.")?;
            vec![a, b, c, a]
        }
        _ => return Err("Choose a flat face or a mesh triangle.".into()),
    };
    let preferred = if normal.x.abs() < 0.95 {
        DVec3::X
    } else {
        DVec3::Y
    };
    let x = (preferred - normal * normal.dot(preferred)).normalize();
    let rotation = DQuat::from_mat3(&DMat3::from_cols(x, normal.cross(x), normal))
        .normalize()
        .to_array();
    Ok(PlanarFace {
        plane: Pose {
            position: hit.position,
            rotation,
        },
        boundary: vec![boundary],
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_rotated_mesh_exposes_the_same_top_as_a_box_and_curved_faces_are_refused() {
        let cancel = AtomicBool::new(false);
        let geom = Geometry::Box([0.3, 0.2, 0.1]);
        let mesh = phoxal_geometry::prototype::Mesh::primitive(&geom)
            .unwrap()
            .asset(&cancel)
            .unwrap();
        let glb = crate::assets::imported_geometry(&mesh);
        let pose = Pose {
            position: [0.3, 0., 0.],
            rotation: DQuat::from_rotation_x(std::f64::consts::FRAC_PI_2).to_array(),
        };
        let pick =
            |g: &Geometry, a| planar_face(g, a, pose, [0.31, -0.5, 0.], [0., 1., 0.], 1., &cancel);
        for face in [pick(&geom, None).unwrap(), pick(&glb, Some(&mesh)).unwrap()] {
            let n = DQuat::from_array(face.plane.rotation) * DVec3::Z;
            assert!(n.distance(-DVec3::Y) < 1e-7);
            assert!((face.plane.position[1] + 0.05).abs() < 1e-7);
            assert!(face.boundary[0].len() >= 4);
        }
        assert!(pick(&Geometry::Sphere(0.1), None).is_err());
    }
}
