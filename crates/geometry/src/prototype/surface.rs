//! A closed surface supplies its own mass and contact geometry. A convex
//! envelope would fill recesses and cover open containers.
use super::Mesh;
use crate::mechanics;
use glam::DVec3;
use rapier3d::{
    parry::shape::TriMeshFlags,
    prelude::{MassProperties, SharedShape, Vector},
};

#[derive(Clone, Debug)]
pub struct Surface {
    pub shape: SharedShape,
    unit_mass: MassProperties,
}

impl Surface {
    pub fn from_mesh(mesh: &Mesh) -> Result<Self, String> {
        mesh.check_intersections()?;
        let vertices = mesh
            .vertices
            .iter()
            .map(|p| Vector::from_array(p.to_array()))
            .collect::<Vec<_>>();
        let unit_mass = MassProperties::from_trimesh(1., &vertices, &mesh.faces);
        let shape = SharedShape::trimesh_with_flags(
            vertices,
            mesh.faces.clone(),
            TriMeshFlags::FIX_INTERNAL_EDGES_TWO_SIDED,
        )
        .map_err(|error| format!("Could not prepare the contact surface. {error}"))?;
        Ok(Self { shape, unit_mass })
    }

    pub fn volume(&self) -> f64 {
        self.unit_mass.mass()
    }

    pub fn at_density(&self, density: f64) -> Result<MassProperties, String> {
        let mut properties = self.unit_mass;
        properties.set_mass(self.volume() * density, true);
        if !mechanics::manual_mass(properties).is_valid() {
            return Err("The calculated mass or inertia is outside the supported range. Check size and density.".into());
        }
        Ok(properties)
    }
}

impl Mesh {
    // Limit expensive triangle tests and reject overlapping, non-neighbouring
    // faces before using a third-party mesh for a Boolean or for dynamics.
    pub(super) fn check_intersections(&self) -> Result<(), String> {
        let corners = |face: &[u32; 3]| face.map(|id| self.vertices[id as usize]);
        let mut boxes = self
            .faces
            .iter()
            .map(|face| {
                let [a, b, c] = corners(face);
                (a.min(b).min(c), a.max(b).max(c), face)
            })
            .collect::<Vec<_>>();
        boxes.sort_by(|a, b| a.0.x.total_cmp(&b.0.x));
        let mut budget = 8_000_000;
        for (i, &(lo, hi, face)) in boxes.iter().enumerate() {
            for &(min, max, other) in &boxes[i + 1..] {
                if min.x > hi.x {
                    break;
                }
                budget -= 1;
                if budget < 0 {
                    return Err("Use a simpler mesh with fewer overlapping faces.".into());
                }
                if min.y > hi.y
                    || max.y < lo.y
                    || min.z > hi.z
                    || max.z < lo.z
                    || face.iter().any(|id| other.contains(id))
                {
                    continue;
                }
                if overlap(corners(face), corners(other)) {
                    return Err(
                        "The mesh crosses itself. Repair the intersecting faces first.".into(),
                    );
                }
            }
        }
        Ok(())
    }
}

fn overlap(a: [DVec3; 3], b: [DVec3; 3]) -> bool {
    let edge = |[a, b, c]: [DVec3; 3]| [b - a, c - b, a - c];
    let (ea, eb) = (edge(a), edge(b));
    let separated = |axis: DVec3| {
        let interval = |points: [DVec3; 3]| {
            let [x, y, z] = points.map(|p| (p - a[0]).dot(axis));
            (x.min(y).min(z), x.max(y).max(z))
        };
        let (alo, ahi) = interval(a);
        let (blo, bhi) = interval(b);
        ahi < blo || bhi < alo
    };
    for edges in [ea, eb] {
        let normal = edges[0].cross(edges[1]);
        if separated(normal) || edges.iter().any(|e| separated(normal.cross(*e))) {
            return false;
        }
    }
    !ea.into_iter()
        .any(|e| eb.into_iter().any(|f| separated(e.cross(f))))
}
