//! Bounded source-volume qualification for the explicit compound material mode.
//! This is derived geometry on the existing import worker, not a physics execution owner.
use super::Primitive;
use rapier3d::prelude::{MassProperties, Pose, SharedShape, Vector};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::atomic::{AtomicBool, Ordering},
};

#[derive(Clone, Debug)]
pub struct Volume {
    pub material: usize,
    pub shape: SharedShape,
    pub pose: Pose,
    /// Density-one mass integrated from the validated source triangles, in Solid coordinates.
    pub unit_mass: MassProperties,
    pub retained_bytes: usize,
}
fn check_cancel(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Acquire) {
        Err("Volume qualification cancelled".into())
    } else {
        Ok(())
    }
}
pub fn qualify(primitives: &[Primitive], cancel: &AtomicBool) -> Result<Vec<Volume>, String> {
    if primitives.len() > 64 {
        return Err("Compound mode supports at most 64 closed convex source parts".into());
    }
    let mut volumes = Vec::new();
    let mut vertices = 0;
    let mut triangles = 0;
    let mut comparisons = 0usize;
    for (index, primitive) in primitives.iter().enumerate() {
        check_cancel(cancel)?;
        let volume = part(primitive, &mut vertices, &mut triangles, &mut comparisons, cancel)
            .map_err(|error| format!("Source part {}: {error}. Export closed convex material parts or choose Convex hull with manual mass.", index + 1))?;
        volumes.push(volume);
    }
    let mut projections = 0usize;
    for (i, a) in volumes.iter().enumerate() {
        for b in &volumes[i + 1..] {
            check_cancel(cancel)?;
            if interiors_overlap(a, b, &mut projections, cancel)? {
                return Err("Compound source parts have overlapping interiors; separate the material volumes in the external editor".into());
            }
        }
    }
    Ok(volumes)
}
/// Full convex separating-axis test, including edge/edge axes. Contact EPA may report
/// zero depth for coincident hulls, which cannot be accepted as non-overlapping storage volumes.
fn interiors_overlap(
    a: &Volume,
    b: &Volume,
    projections: &mut usize,
    cancel: &AtomicBool,
) -> Result<bool, String> {
    let a_shape = a
        .shape
        .as_convex_polyhedron()
        .ok_or("Unqualified convex part")?;
    let b_shape = b
        .shape
        .as_convex_polyhedron()
        .ok_or("Unqualified convex part")?;
    let tolerance = a
        .shape
        .compute_local_aabb()
        .extents()
        .max_element()
        .min(b.shape.compute_local_aabb().extents().max_element())
        * 1e-8;
    let offset = b.pose.translation - a.pose.translation;
    let mut separated = |axis: Vector| -> Result<bool, String> {
        if axis.length_squared() < 1e-24 {
            return Ok(false);
        }
        check_cancel(cancel)?;
        *projections += a_shape.points().len() + b_shape.points().len();
        if *projections > 8_000_000 {
            return Err("Compound overlap qualification exceeds eight million bounded vertex projections; simplify or split the source asset".into());
        }
        let axis = axis.normalize();
        let bounds = |points: &[Vector], shift: Vector| {
            points
                .iter()
                .map(|p| axis.dot(*p + shift))
                .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| {
                    (lo.min(v), hi.max(v))
                })
        };
        let (a_lo, a_hi) = bounds(a_shape.points(), Vector::ZERO);
        let (b_lo, b_hi) = bounds(b_shape.points(), offset);
        Ok(a_hi.min(b_hi) - a_lo.max(b_lo) <= tolerance)
    };
    for face in a_shape.faces().iter().chain(b_shape.faces()) {
        if separated(face.normal)? {
            return Ok(false);
        }
    }
    for a_edge in a_shape.edges().iter() {
        for b_edge in b_shape.edges().iter() {
            if separated(a_edge.dir.cross(b_edge.dir))? {
                return Ok(false);
            }
        }
    }
    Ok(true)
}
fn part(
    p: &Primitive,
    total_vertices: &mut usize,
    total_triangles: &mut usize,
    comparisons: &mut usize,
    cancel: &AtomicBool,
) -> Result<Volume, String> {
    // Bound raw expansion before welding duplicated normal/UV vertices.
    if p.triangles.len() > 2048 || p.vertices.len() > 6144 {
        return Err("part exceeds 2048 triangles / 6144 raw vertices".into());
    }
    let mut points = Vec::<Vector>::new();
    let mut welded = BTreeMap::new();
    let mut indices = Vec::with_capacity(p.triangles.len());
    for triangle in &p.triangles {
        let mut out = [0; 3];
        for (target, index) in out.iter_mut().zip(triangle) {
            let position = p.vertices[*index as usize].position;
            let key = position.map(|value| if value == 0. { 0 } else { value.to_bits() });
            let next = points.len() as u32;
            *target = *welded.entry(key).or_insert_with(|| {
                points.push(Vector::from_array(position));
                next
            });
        }
        if out[0] == out[1] || out[1] == out[2] || out[0] == out[2] {
            return Err("degenerate welded triangle".into());
        }
        indices.push(out);
    }
    *total_vertices += points.len();
    *total_triangles += indices.len();
    if points.len() > 1024 || *total_vertices > 8192 || *total_triangles > 16384 {
        return Err(
            "compound exceeds 1024 vertices per part / 8192 total vertices / 16384 total triangles"
                .into(),
        );
    }
    *comparisons += points.len() * indices.len();
    if *comparisons > 4_000_000 {
        return Err("compound exceeds four million convexity comparisons".into());
    }
    let mut edges = BTreeMap::<(u32, u32), Vec<(usize, bool)>>::new();
    let mut faces = BTreeSet::new();
    for (face, triangle) in indices.iter().enumerate() {
        let mut unordered = *triangle;
        unordered.sort();
        if !faces.insert(unordered) {
            return Err("duplicate source face".into());
        }
        for (a, b) in [
            (triangle[0], triangle[1]),
            (triangle[1], triangle[2]),
            (triangle[2], triangle[0]),
        ] {
            edges
                .entry((a.min(b), a.max(b)))
                .or_default()
                .push((face, a < b));
        }
    }
    if edges
        .values()
        .any(|uses| uses.len() != 2 || uses[0].1 == uses[1].1)
    {
        return Err("source part is open, non-manifold or inconsistently wound".into());
    }
    if points.len() + indices.len() != edges.len() + 2 {
        return Err("source part has unsupported topology".into());
    }
    let mut adjacency = vec![Vec::new(); indices.len()];
    for uses in edges.values() {
        adjacency[uses[0].0].push(uses[1].0);
        adjacency[uses[1].0].push(uses[0].0);
    }
    let mut pending = vec![0];
    let mut seen = BTreeSet::new();
    while let Some(face) = pending.pop() {
        if seen.insert(face) {
            pending.extend(&adjacency[face]);
        }
    }
    if seen.len() != indices.len() {
        return Err(
            "one primitive contains disconnected surfaces; export separate closed convex parts"
                .into(),
        );
    }
    let center = points.iter().copied().sum::<Vector>() / points.len() as f64;
    let lo = points
        .iter()
        .copied()
        .reduce(Vector::min)
        .ok_or("empty source volume")?;
    let hi = points.iter().copied().reduce(Vector::max).unwrap();
    let span = (hi - lo).max_element();
    if !(1e-6..=1e3).contains(&span) || center.abs().max_element() > 1e6 {
        return Err("source volume exceeds qualified size/offset range".into());
    }
    let tolerance = span * 1e-9;
    for point in &mut points {
        *point -= center;
    }
    let volume = indices
        .iter()
        .map(|t| points[t[0] as usize].dot(points[t[1] as usize].cross(points[t[2] as usize])) / 6.)
        .sum::<f64>();
    if !volume.is_finite() || volume.abs() < span.powi(3) * 1e-12 {
        return Err("source part has no stable positive volume".into());
    }
    if volume < 0. {
        for triangle in &mut indices {
            triangle.swap(1, 2);
        }
    }
    for triangle in &indices {
        check_cancel(cancel)?;
        let [a, b, c] = triangle.map(|i| points[i as usize]);
        let normal = (b - a).cross(c - a).normalize_or_zero();
        if normal == Vector::ZERO
            || points
                .iter()
                .any(|point| normal.dot(*point - a) > tolerance)
        {
            return Err("source part is nonconvex or has an invalid face".into());
        }
    }
    let pose = Pose::translation(center.x, center.y, center.z);
    let unit_mass = MassProperties::from_trimesh(1., &points, &indices).transform_by(&pose);
    if !unit_mass.mass().is_finite()
        || unit_mass.mass() <= 0.
        || !unit_mass.principal_inertia().is_finite()
        || unit_mass.principal_inertia().min_element() <= 0.
    {
        return Err("source volume has unrepresentable mass/inertia".into());
    }
    // Conservative bound for Parry's points, face/edge adjacency and Arc-owned shape storage.
    let retained_bytes = (points.len() + indices.len()) * 512;
    let shape = SharedShape::convex_mesh(points, &indices)
        .ok_or("source convex surface cannot be represented by the qualified solver")?;
    Ok(Volume {
        material: p.material,
        shape,
        pose,
        unit_mass,
        retained_bytes,
    })
}

#[cfg(test)]
mod qualification {
    use super::*;
    use crate::glb_fixture::two_part_glb;
    use crate::{imported, mechanics};
    use phoxal_tooling::source::Collider as SourceCollider;
    use phoxal_tooling::{
        model::{Axis, GltfSettings},
        source::{MassProperties as SourceMass, Solid},
    };
    fn decode(bytes: Vec<u8>, scale: f64) -> imported::Asset {
        imported::decode(
            bytes.into(),
            GltfSettings {
                unit_scale: scale,
                source_up: Axis::PositiveZ,
                source_forward: Axis::PositiveX,
            },
            &AtomicBool::new(false),
        )
        .unwrap()
    }
    fn fixture() -> (Solid, mechanics::SolidMaterials) {
        let document = phoxal_tooling::source::SourceDocument::parse(r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae" name="Material fixture">
            <physical_material id="slick" name="Slick" density="1000" friction="0.1"/>
            <physical_material id="grip" name="Grip" density="2000" friction="4" restitution="0.3"/>
            <solid id="body" geometry="glb" asset="shape.glb" scale="1" up="+Z" forward="+X" collider="compound">
                <material_region material="low_friction" physical_material="slick"/>
                <material_region material="high_friction" physical_material="grip"/>
            </solid>
        </component>"#).unwrap();
        let phoxal_tooling::source::Definition::Assembly(component) = document.definition() else {
            panic!()
        };
        let solid = component.solids[0].clone();
        let materials = mechanics::SolidMaterials::capture(&solid, document.materials()).unwrap();
        (solid, materials)
    }
    #[test]
    fn regional_source_volumes_have_analytic_mass_and_separate_contact_shapes_on_one_solid() {
        let asset = decode(two_part_glb(|_| {}), 1.);
        let volumes = asset.volumes.as_ref().unwrap();
        assert_eq!(volumes.len(), 2);
        let (mut solid, materials) = fixture();
        let (mass, label) = mechanics::mass(&solid, &materials, Some(&asset)).unwrap();
        assert!(label.contains("source material volumes"));
        assert!((mass.mass() - 3.).abs() < 2e-6);
        assert!((mass.local_com.x - 1. / 30.).abs() < 1e-9);
        let inertia = mass.reconstruct_inertia_matrix();
        assert!((inertia.x_axis.x - 0.005).abs() < 1e-8);
        assert!((inertia.y_axis.y - 0.0316666666667).abs() < 1e-8);
        let (parts, _) = mechanics::collision_parts(&solid, Some(&asset)).unwrap();
        assert_eq!(parts.len(), 2);
        assert_eq!(
            materials
                .for_region(parts[0].region.as_deref())
                .properties
                .friction,
            0.1
        );
        assert_eq!(
            materials
                .for_region(parts[1].region.as_deref())
                .properties
                .friction,
            4.
        );
        let (compound, _, _) = mechanics::collision(&solid, Some(&asset)).unwrap();
        assert!(
            !compound.contains_local_point(Vector::ZERO),
            "source gap must not become a whole-object hull"
        );
        let settings = GltfSettings {
            unit_scale: 1.,
            source_up: Axis::PositiveY,
            source_forward: Axis::PositiveZ,
        };
        let rotated = imported::decode(
            two_part_glb(|_| {}).into(),
            settings,
            &AtomicBool::new(false),
        )
        .unwrap();
        let (rotated_mass, _) = mechanics::mass(&solid, &materials, Some(&rotated)).unwrap();
        let rows = settings.basis().unwrap();
        let com = mass.local_com.to_array();
        let expected = rows.map(|row| row.into_iter().zip(com).map(|(a, b)| a * b).sum::<f64>());
        assert!((rotated_mass.local_com - Vector::from_array(expected)).length() < 1e-9);
        assert!((rotated_mass.mass() - mass.mass()).abs() < 1e-10);
        let doubled = decode(two_part_glb(|_| {}), 2.);
        let (scaled, _) = mechanics::mass(&solid, &materials, Some(&doubled)).unwrap();
        assert!((scaled.mass() / mass.mass() - 8.).abs() < 1e-10);
        assert!(
            (scaled.reconstruct_inertia_matrix().x_axis.x / inertia.x_axis.x - 32.).abs() < 1e-8
        );
        solid.mass = SourceMass::Manual {
            mass: 7.,
            center: [0.; 3],
            inertia: [1., 1., 1., 0., 0., 0.],
        };
        assert_eq!(
            mechanics::mass(&solid, &materials, Some(&asset))
                .unwrap()
                .0
                .mass(),
            7.
        );
        assert_eq!(
            materials
                .for_region(parts[1].region.as_deref())
                .properties
                .friction,
            4.
        );
    }
    #[test]
    fn regional_mode_refuses_open_nonconvex_overlapping_ambiguous_and_excessive_parts() {
        let open = decode(
            two_part_glb(|j| j["accessors"][1]["count"] = serde_json::json!(33)),
            1.,
        );
        assert!(open.volumes.as_ref().unwrap_err().contains("open"));
        let touching = decode(
            two_part_glb(|j| j["nodes"][1]["translation"] = serde_json::json!([0., 0., 0.])),
            1.,
        );
        assert!(
            touching.volumes.is_ok(),
            "shared boundaries are allowed without double-counted interior volume"
        );
        let partial = decode(
            two_part_glb(|j| j["nodes"][1]["translation"] = serde_json::json!([-0.04, 0., 0.])),
            1.,
        );
        assert!(
            partial
                .volumes
                .err()
                .unwrap()
                .contains("overlapping interiors")
        );
        let overlap = decode(
            two_part_glb(|j| j["nodes"][1]["translation"] = serde_json::json!([-0.1, 0., 0.])),
            1.,
        );
        assert!(
            overlap
                .volumes
                .as_ref()
                .unwrap_err()
                .contains("overlapping interiors")
        );
        let duplicate = decode(
            two_part_glb(|j| j["materials"][1]["name"] = serde_json::json!("low_friction")),
            1.,
        );
        assert!(
            mechanics::collision(&fixture().0, Some(&duplicate))
                .err()
                .unwrap()
                .contains("unique used GLB material")
        );
        let tiny = decode(two_part_glb(|_| {}), 1e-6);
        assert!(tiny.volumes.err().unwrap().contains("size/offset range"));
        let mut missing = fixture().0;
        missing.regions[0].material = "removed_material".into();
        let good = decode(two_part_glb(|_| {}), 1.);
        assert!(
            mechanics::mass(&missing, &fixture().1, Some(&good))
                .err()
                .unwrap()
                .contains("removed_material")
        );
        let excessive = decode(
            two_part_glb(|j| {
                j["nodes"] = serde_json::json!(
                    (0..65)
                        .map(|_| serde_json::json!({"mesh":0}))
                        .collect::<Vec<_>>()
                );
                j["scenes"][0]["nodes"] = serde_json::json!((0..65).collect::<Vec<_>>());
            }),
            1.,
        );
        assert!(
            excessive
                .volumes
                .as_ref()
                .unwrap_err()
                .contains("at most 64")
        );
        let mut concave = two_part_glb(|_| {});
        let length = u32::from_le_bytes(concave[12..16].try_into().unwrap()) as usize;
        let start = 20 + length + 8 + 12;
        for axis in 0..3 {
            concave[start + axis * 4..start + axis * 4 + 4].copy_from_slice(&0f32.to_le_bytes());
        }
        let concave = decode(concave, 1.);
        assert!(concave.volumes.as_ref().unwrap_err().contains("nonconvex"));
        // Unsupported regional geometry still imports visually; ordinary Convex remains an
        // explicitly chosen approximation and cannot invent derived imported mass.
        let mut ordinary = fixture().0;
        ordinary.regions.clear();
        ordinary.collider = SourceCollider::Convex;
        assert!(mechanics::collision(&ordinary, Some(&open)).is_ok());
        assert!(
            mechanics::mass(
                &ordinary,
                &mechanics::SolidMaterials::default(),
                Some(&open)
            )
            .is_err()
        );
        assert!(
            imported::decode(
                two_part_glb(|_| {}).into(),
                GltfSettings {
                    unit_scale: 1.,
                    source_up: Axis::PositiveZ,
                    source_forward: Axis::PositiveX
                },
                &AtomicBool::new(true)
            )
            .is_err()
        );
    }
}
