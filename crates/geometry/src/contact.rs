//! Contact evidence for a deliberate mechanical placement.
use crate::{assembly::Body, imported::Asset, mechanics};
use glam::{DQuat, DVec3};
use phoxal_tooling::{
    model::GeometryFormat,
    source::{Collider, Geometry},
};
use rapier3d::{
    parry::{
        bounding_volume::{Aabb, BoundingVolume},
        query,
    },
    prelude::{Pose, SharedShape},
};

/// Evidence for a round shaft already engaged in a compatible, physically open bore.
/// The bore must survive collision lowering. Only qualified closed convex parts are used.
pub fn shaft_fits_bore(shaft: &Body, bore: &Body, asset: &Asset) -> bool {
    use rapier3d::parry::query::Ray;

    let Some((radius, length)) = shaft.solid.geometry.solid_cylinder() else {
        return false;
    };
    let exact =
        shaft.solid.collider == Collider::Exact || matches!(shaft.solid.geometry, Geometry::Cad(_));
    if !exact
        || bore.solid.collider != Collider::Compound
        || !matches!(bore.solid.geometry, Geometry::Imported { .. })
        || asset.source_format() != GeometryFormat::Glb
    {
        return false;
    }
    let Ok(bore) = CollisionShape::new(bore, Some(asset)) else {
        return false;
    };
    let shaft_pose = mechanics::rigid(shaft.pose);
    let bore_in_shaft = shaft_pose.inverse() * bore.pose;
    let bounds = bore.shape.compute_aabb(&bore_in_shaft);
    let lower = bounds.mins.z.max(-length * 0.5);
    let upper = bounds.maxs.z.min(length * 0.5);
    let engagement = upper - lower;
    let required = radius
        .min((bounds.maxs.z - bounds.mins.z) * 0.5)
        .min(length * 0.5);
    if engagement < required || engagement <= 0. {
        return false;
    }

    let to_bore = bore_in_shaft.inverse();
    let tolerance = (radius * 1e-4).clamp(1e-9, 1e-6);
    let maximum = radius * 1.08;
    let mut nearest = f64::INFINITY;
    let mut farthest = 0_f64;
    for axial in [0.125, 0.375, 0.625, 0.875] {
        let origin = to_bore * DVec3::new(0., 0., lower + engagement * axial);
        if bore.shape.contains_local_point(origin) {
            return false;
        }
        for sample in 0..32 {
            let angle = (f64::from(sample) + 0.37) * std::f64::consts::TAU / 32.;
            let outward = DVec3::new(angle.cos(), angle.sin(), 0.);
            let ray = Ray::new(origin, to_bore.rotation * outward);
            let Some(hit) = bore
                .shape
                .cast_local_ray_and_get_normal(&ray, maximum, true)
            else {
                return false;
            };
            let wall = bore_in_shaft.rotation * hit.normal;
            if hit.time_of_impact < radius - tolerance
                || wall.dot(outward) > -0.965
                || wall.z.abs() > 0.02
            {
                return false;
            }
            nearest = nearest.min(hit.time_of_impact);
            farthest = farthest.max(hit.time_of_impact);
        }
    }
    if farthest - nearest > radius * 0.03 {
        return false;
    }
    // Test the whole cylinder, including axial features between the sampled rings.
    let Ok(shaft) = CollisionShape::new(shaft, None) else {
        return false;
    };
    shaft
        .within(&bore, 0.)
        .is_ok_and(|hit| hit.is_none_or(|hit| hit.metres >= -tolerance))
}

/// Prepared collision geometry at the resolved pose of one Solid.
pub struct CollisionShape {
    shape: SharedShape,
    pose: Pose,
    bounds: Aabb,
}

/// Signed separation and its surface witnesses in resolved assembly coordinates.
pub struct Separation {
    pub metres: f64,
    pub points: [[f64; 3]; 2],
}

impl CollisionShape {
    pub fn new(body: &Body, asset: Option<&Asset>) -> Result<Self, String> {
        let (shape, intrinsic, _) = mechanics::collision(&body.solid, asset)?;
        let pose = mechanics::rigid(body.pose) * intrinsic;
        let bounds = shape.compute_aabb(&pose);
        Ok(Self {
            shape,
            pose,
            bounds,
        })
    }

    pub fn bounds_overlap(&self, other: &Self) -> bool {
        self.bounds.intersects(&other.bounds)
    }

    pub fn smallest_extent(&self) -> f64 {
        self.shape.compute_local_aabb().half_extents().min_element()
    }

    /// Read the signed distance if the pair is within the given prediction range.
    pub fn within(&self, other: &Self, prediction: f64) -> Result<Option<Separation>, String> {
        let contact = query::contact(
            &self.pose,
            self.shape.as_ref(),
            &other.pose,
            other.shape.as_ref(),
            prediction,
        )
        .map_err(|_| "Collision-shape distance query unavailable".to_owned())?;
        let Some(contact) = contact else {
            return Ok(None);
        };
        if !contact.dist.is_finite() || !contact.point1.is_finite() || !contact.point2.is_finite() {
            return Err("Collision-shape distance query returned a non-finite result".into());
        }
        Ok(Some(Separation {
            metres: contact.dist,
            points: [contact.point1.to_array(), contact.point2.to_array()],
        }))
    }

    /// Read the separation between attached bodies, including across an intentional gap.
    pub fn separation(&self, other: &Self) -> Result<Separation, String> {
        // The two bounding spheres enclose both surfaces and bound their nearest distance.
        let prediction = (self.bounds.center() - other.bounds.center()).length()
            + self.bounds.half_extents().length()
            + other.bounds.half_extents().length();
        self.within(other, prediction)?
            .ok_or("No collision-shape witnesses found".into())
    }
}

#[derive(Clone, Copy)]
enum Footprint {
    Rectangle { axes: [DVec3; 2], half: [f64; 2] },
    Disk(f64),
}

struct Face {
    center: DVec3,
    normal: DVec3,
    footprint: Footprint,
}

fn faces(body: &Body) -> Vec<Face> {
    let center = DVec3::from_array(body.pose.position);
    let rotation = DQuat::from_array(body.pose.rotation);
    let axes = [
        rotation * DVec3::X,
        rotation * DVec3::Y,
        rotation * DVec3::Z,
    ];
    let pair = |axis: usize, distance: f64, footprint| {
        [-axes[axis], axes[axis]].map(|normal| Face {
            center: center + normal * distance,
            normal,
            footprint,
        })
    };
    match body.solid.geometry {
        Geometry::Box(size) => (0..3)
            .flat_map(|i| {
                let j = (i + 1) % 3;
                let k = (i + 2) % 3;
                pair(
                    i,
                    size[i] * 0.5,
                    Footprint::Rectangle {
                        axes: [axes[j], axes[k]],
                        half: [size[j] * 0.5, size[k] * 0.5],
                    },
                )
            })
            .collect(),
        _ => body
            .solid
            .geometry
            .solid_cylinder()
            .map_or_else(Vec::new, |(radius, length)| {
                pair(2, length * 0.5, Footprint::Disk(radius)).into()
            }),
    }
}

fn width(shape: Footprint) -> f64 {
    match shape {
        Footprint::Rectangle { half, .. } => half[0].min(half[1]),
        Footprint::Disk(radius) => radius,
    }
}

fn overlaps(a: Footprint, b: Footprint, offset: DVec3, tolerance: f64) -> bool {
    match (a, b) {
        (Footprint::Disk(a), Footprint::Disk(b)) => offset.length() < a + b - tolerance,
        (Footprint::Rectangle { axes, half }, Footprint::Disk(radius))
        | (Footprint::Disk(radius), Footprint::Rectangle { axes, half }) => {
            let x = (offset.dot(axes[0]).abs() - half[0]).max(0.);
            let y = (offset.dot(axes[1]).abs() - half[1]).max(0.);
            x.hypot(y) < radius - tolerance
        }
        (
            Footprint::Rectangle { axes: a, half: ah },
            Footprint::Rectangle { axes: b, half: bh },
        ) => a.into_iter().chain(b).all(|axis| {
            let extent = |axes: [DVec3; 2], half: [f64; 2]| {
                axis.dot(axes[0]).abs() * half[0] + axis.dot(axes[1]).abs() * half[1]
            };
            offset.dot(axis).abs() < extent(a, ah) + extent(b, bh) - tolerance
        }),
    }
}

fn face_separation(a: &Face, b: &Face) -> Option<(f64, f64, f64)> {
    let patch = width(a.footprint).min(width(b.footprint));
    // Scale the tolerance with the contact patch and cap it at one micrometre.
    let tolerance = (patch * 1e-4).min(1e-6);
    let offset = b.center - a.center;
    let separation = offset.dot(a.normal);
    ((a.normal + b.normal).length_squared() <= 1e-12
        && (offset.dot(b.normal) + separation).abs() <= tolerance
        && overlaps(
            a.footprint,
            b.footprint,
            offset - separation * a.normal,
            tolerance,
        ))
    .then_some((separation, tolerance, patch))
}

/// True for aligned box faces or cylinder end caps with a shared interior patch.
/// Edge, corner and curved contact do not establish a parent.
pub fn planar_contact(a: &Body, b: &Body) -> bool {
    let fixed = faces(a);
    let moving = faces(b);
    fixed.iter().any(|a| {
        moving.iter().any(|b| {
            face_separation(a, b).is_some_and(|(gap, tolerance, _)| {
                gap.abs() <= tolerance && (b.center - a.center).dot(b.normal).abs() <= tolerance
            })
        })
    })
}

/// Candidate world-space offsets to seat aligned faces whose interiors overlap.
/// Callers must resolve ambiguity across all body pairs before applying an offset.
pub fn planar_seating_offsets(a: &Body, b: &Body, limit: f64) -> Vec<DVec3> {
    let fixed = faces(a);
    let moving = faces(b);
    fixed
        .iter()
        .flat_map(|a| {
            moving.iter().filter_map(move |b| {
                let (gap, _, patch) = face_separation(a, b)?;
                (gap.abs() <= limit.min(patch * 0.1)).then_some(-gap * a.normal)
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{assembly::Address, glb_fixture::wheel_glb, imported};
    use phoxal_tooling::{
        model::{Axis, GltfSettings},
        source::{Definition, SourceDocument},
    };
    use std::sync::atomic::AtomicBool;

    fn body(geometry: &str) -> Body {
        let doc = SourceDocument::parse(&format!(r#"<component schema="1" uid="uid://fivcukrkfivcukrkfivcukrkfi"><solid id="body" {geometry}/><primary body="body"/></component>"#)).unwrap();
        let Definition::Assembly(assembly) = doc.definition() else {
            panic!("Expected assembly")
        };
        let solid = assembly.solids[0].clone();
        Body {
            address: Address {
                scope: Vec::new(),
                object: solid.id.clone(),
            },
            source: Default::default(),
            pose: solid.pose,
            solid,
            materials: Default::default(),
        }
    }

    fn wheel(radius: f32) -> Asset {
        let model = imported::decode(
            wheel_glb(radius).into(),
            GltfSettings {
                unit_scale: 1.,
                source_up: Axis::PositiveZ,
                source_forward: Axis::PositiveX,
            },
            &AtomicBool::new(false),
        )
        .unwrap();
        assert!(model.volumes.is_ok(), "{:?}", model.volumes.as_ref().err());
        model
    }

    #[test]
    fn shaft_fit_uses_engaged_open_bore_and_rejects_near_misses() {
        let shaft = body(r#"geometry="cylinder" radius="0.006" length="0.017""#);
        let bore = body(
            r#"geometry="glb" asset="wheel.glb" scale="1" up="+Z" forward="+X" collider="compound""#,
        );
        let asset = wheel(0.00612);
        assert!(shaft_fits_bore(&shaft, &bore, &asset));
        for (offset, rotation) in [
            ([0., 0., 0.03], DQuat::IDENTITY),            // Outside the shaft.
            ([0., 0., 0.013], DQuat::IDENTITY),           // Insufficient axial engagement.
            ([0.0005, 0., 0.], DQuat::IDENTITY),          // Off-axis interference.
            ([0., 0., 0.], DQuat::from_rotation_y(0.12)), // Incompatible angle.
        ] {
            let mut candidate = bore.clone();
            candidate.pose.position = offset;
            candidate.pose.rotation = rotation.to_array();
            assert!(
                !shaft_fits_bore(&shaft, &candidate, &asset),
                "{offset:?} {rotation:?}"
            );
        }
        assert!(
            !shaft_fits_bore(&shaft, &bore, &wheel(0.0058)),
            "undersized bore"
        );
        assert!(!shaft_fits_bore(&shaft, &bore, &wheel(0.008)), "loose fit");
        let mut filled = bore.clone();
        filled.solid.collider = Collider::Convex;
        assert!(
            !shaft_fits_bore(&shaft, &filled, &asset),
            "the convex hull fills the bore"
        );

        let mut turned_shaft = shaft.clone();
        let mut turned_bore = bore.clone();
        let rotation = DQuat::from_rotation_y(1.17);
        turned_shaft.pose.position = [0.32, -0.04, 0.11];
        turned_shaft.pose.rotation = rotation.to_array();
        turned_bore.pose = turned_shaft.pose;
        assert!(shaft_fits_bore(&turned_shaft, &turned_bore, &asset));
    }
}
