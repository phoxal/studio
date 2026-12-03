//! Triangle clipping for the Design viewport. A cut never becomes a source or picking mesh.
use bevy::{
    asset::RenderAssetUsages,
    math::{DVec2, DVec3},
    mesh::{PrimitiveTopology, VertexAttributeValues},
    prelude::{Mesh, Transform, Vec3},
};
use spade::{ConstrainedDelaunayTriangulation, Point2, Triangulation};
use std::collections::{BTreeMap, VecDeque};

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Plane {
    pub(super) origin: DVec3,
    pub(super) normal: DVec3,
}

pub(crate) struct Cut {
    origin: DVec3,
    normal: DVec3,
    tolerance: f64,
    kept: bool,
    removed: bool,
    segments: Vec<[DVec3; 2]>,
}

pub(crate) enum Surface {
    Whole,
    Clipped(Box<Mesh>),
    Hidden,
}

#[derive(Clone, Copy)]
enum Vertex {
    Source(usize),
    Intersection(usize, usize, f64),
}

impl Vertex {
    fn sample<const N: usize>(self, values: &[[f32; N]]) -> [f32; N] {
        match self {
            Self::Source(index) => values[index],
            Self::Intersection(a, b, t) => {
                std::array::from_fn(|i| values[a][i] + (values[b][i] - values[a][i]) * t as f32)
            }
        }
    }
}

impl Cut {
    pub(super) fn new(plane: Plane, transform: Transform, span: f64) -> Self {
        let inverse = transform.rotation.as_dquat().inverse();
        Self {
            origin: inverse * (plane.origin - transform.translation.as_dvec3()),
            normal: (inverse * plane.normal).normalize(),
            // The renderer's vertices are single precision, including independently tessellated seams.
            tolerance: (span * f64::from(f32::EPSILON) * 4.).max(1e-10),
            kept: false,
            removed: false,
            segments: Vec::new(),
        }
    }

    fn distance(&self, point: DVec3) -> f64 {
        (point - self.origin).dot(self.normal)
    }

    pub(crate) fn clip(&mut self, mesh: &Mesh) -> Surface {
        use VertexAttributeValues::*;
        let Some(Float32x3(positions)) = mesh.attribute(Mesh::ATTRIBUTE_POSITION) else {
            return Surface::Whole;
        };
        let distances: Vec<_> = positions
            .iter()
            .map(|&point| {
                let d = self.distance(Vec3::from_array(point).as_dvec3());
                if d.abs() <= self.tolerance { 0. } else { d }
            })
            .collect();
        let kept = distances.iter().any(|&d| d < 0.);
        let removed = distances.iter().any(|&d| d > 0.);
        self.kept |= kept;
        self.removed |= removed;
        if !kept && removed {
            return Surface::Hidden;
        }
        let whole = !removed;
        if whole && !distances.contains(&0.) {
            return Surface::Whole;
        }
        let indices: Vec<_> = match mesh.indices() {
            Some(indices) => indices.iter().collect(),
            None => (0..positions.len()).collect(),
        };
        let mut output = Vec::new();
        for triangle in indices.as_chunks::<3>().0 {
            let mut polygon = [(Vertex::Source(0), false); 4];
            let mut len = 0;
            for side in 0..3 {
                let a = triangle[side];
                let b = triangle[(side + 1) % 3];
                let da = distances[a];
                let db = distances[b];
                if da <= 0. {
                    polygon[len] = (Vertex::Source(a), da == 0.);
                    len += 1;
                }
                if (da < 0. && db > 0.) || (da > 0. && db < 0.) {
                    polygon[len] = (Vertex::Intersection(a, b, da / (da - db)), true);
                    len += 1;
                }
            }
            if len < 3 {
                continue;
            }
            let polygon = &polygon[..len];
            for index in 0..len {
                let (start, a_on_plane) = polygon[index];
                let (end, b_on_plane) = polygon[(index + 1) % len];
                if a_on_plane && b_on_plane {
                    self.segments.push([start, end].map(|vertex| {
                        let p = Vec3::from_array(vertex.sample(positions)).as_dvec3();
                        p - self.normal * self.distance(p)
                    }));
                }
            }
            if !whole {
                for edge in polygon[1..].windows(2) {
                    output.extend([polygon[0].0, edge[0].0, edge[1].0]);
                }
            }
        }
        if whole {
            return Surface::Whole;
        }
        if output.is_empty() {
            return Surface::Hidden;
        }
        let mut clipped = triangle_mesh();
        for (&attribute, values) in mesh.attributes() {
            let values = match values {
                Float32x2(data) => Float32x2(output.iter().map(|&v| v.sample(data)).collect()),
                Float32x3(data) => Float32x3(output.iter().map(|&v| v.sample(data)).collect()),
                Float32x4(data) => Float32x4(output.iter().map(|&v| v.sample(data)).collect()),
                _ => continue,
            };
            clipped.insert_attribute(attribute, values);
        }
        Surface::Clipped(Box::new(clipped))
    }

    pub(crate) fn finish(self) -> Option<Mesh> {
        if !self.kept || !self.removed || self.segments.is_empty() {
            return None;
        }
        let (u, v) = self.normal.any_orthonormal_pair();
        let anchor = self.segments[0][0];
        let mut contour = Contour::default();
        for segment in self.segments {
            contour.add(
                segment.map(|point| {
                    let relative = point - anchor;
                    DVec2::new(relative.dot(u), relative.dot(v))
                }),
                self.tolerance,
            );
        }
        let positions: Vec<_> = contour
            .fill()?
            .into_iter()
            .flatten()
            .map(|p| (anchor + u * p.x + v * p.y).as_vec3().to_array())
            .collect();
        if positions.is_empty() {
            return None;
        }
        let normals = vec![self.normal.as_vec3().to_array(); positions.len()];
        Some(
            triangle_mesh()
                .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
                .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals),
        )
    }

    pub(crate) fn line(&self, [a, b]: [Vec3; 2]) -> Option<[Vec3; 2]> {
        let da = self.distance(a.as_dvec3());
        let db = self.distance(b.as_dvec3());
        match (da <= self.tolerance, db <= self.tolerance) {
            (true, true) => Some([a, b]),
            (false, false) => None,
            (true, false) => Some([a, a.lerp(b, (da / (da - db)).clamp(0., 1.) as f32)]),
            (false, true) => Some([a.lerp(b, (da / (da - db)).clamp(0., 1.) as f32), b]),
        }
    }
}

fn triangle_mesh() -> Mesh {
    Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    )
}

#[derive(Default)]
struct Contour {
    points: Vec<Point2<f64>>,
    bins: BTreeMap<[i64; 2], Vec<usize>>,
    edges: BTreeMap<[usize; 2], bool>,
}

impl Contour {
    fn add(&mut self, segment: [DVec2; 2], tolerance: f64) {
        let mut edge = segment.map(|p| self.weld(p, tolerance));
        edge.sort_unstable();
        if edge[0] != edge[1] {
            let present = self.edges.entry(edge).or_default();
            *present = !*present;
        }
    }

    fn weld(&mut self, point: DVec2, tolerance: f64) -> usize {
        let [x, y] = (point / tolerance).floor().to_array().map(|v| v as i64);
        for dx in -1..=1 {
            for dy in -1..=1 {
                if let Some(vertices) = self.bins.get(&[x + dx, y + dy]) {
                    for &index in vertices {
                        let p = self.points[index];
                        if point.distance_squared(DVec2::new(p.x, p.y)) <= tolerance * tolerance {
                            return index;
                        }
                    }
                }
            }
        }
        let index = self.points.len();
        self.points.push(Point2::new(point.x, point.y));
        self.bins.entry([x, y]).or_default().push(index);
        index
    }

    fn fill(self) -> Option<Vec<[Point2<f64>; 3]>> {
        let edges: Vec<_> = self
            .edges
            .into_iter()
            .filter_map(|(e, active)| active.then_some(e))
            .collect();
        let mut degree = vec![0; self.points.len()];
        for &[a, b] in &edges {
            degree[a] += 1;
            degree[b] += 1;
        }
        // Open and non-manifold sheets do not establish an interior.
        if edges.is_empty() || degree.into_iter().any(|d| d % 2 != 0) {
            return None;
        }
        let mut crossing = false;
        let mesh =
            ConstrainedDelaunayTriangulation::<_>::try_bulk_load_cdt(self.points, edges, |_| {
                crossing = true;
            })
            .ok()?;
        if crossing {
            return None;
        }
        // Start outside and invert containment across each constrained boundary. This
        // handles disconnected islands and nested cutouts without testing every triangle against each edge.
        let mut queue = VecDeque::new();
        let mut visited = vec![None; mesh.num_all_faces()];
        let outer = mesh.outer_face();
        visited[outer.index()] = Some(false);
        for face in mesh.inner_faces() {
            for edge in face.adjacent_edges() {
                if edge.rev().face().is_outer() {
                    queue.push_back((face, edge.is_constraint_edge()));
                }
            }
        }
        let mut triangles = Vec::new();
        while let Some((face, inside)) = queue.pop_front() {
            if let Some(previous) = visited[face.index()] {
                if inside != previous {
                    return None;
                }
                continue;
            }
            visited[face.index()] = Some(inside);
            if inside {
                triangles.push(face.positions());
            }
            for edge in face.adjacent_edges() {
                if let Some(neighbor) = edge.rev().face().as_inner() {
                    queue.push_back((neighbor, inside ^ edge.is_constraint_edge()));
                }
            }
        }
        Some(triangles)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::prelude::Cuboid;

    fn cut(origin: DVec3, normal: DVec3) -> Cut {
        Cut::new(Plane { origin, normal }, Transform::IDENTITY, 2.)
    }

    fn positions(mesh: &Mesh) -> Vec<DVec3> {
        mesh.attribute(Mesh::ATTRIBUTE_POSITION)
            .unwrap()
            .as_float3()
            .unwrap()
            .iter()
            .map(|&p| Vec3::from_array(p).as_dvec3())
            .collect()
    }

    #[test]
    fn section_interpolates_surface_attributes_and_caps_a_box_with_outward_winding() {
        let source: Mesh = Cuboid::from_size(Vec3::splat(2.)).into();
        let original = positions(&source);
        let mut cut = cut(DVec3::new(0.25, 0., 0.), DVec3::X);
        let Surface::Clipped(surface) = cut.clip(&source) else {
            panic!("expected clipped box");
        };
        let surface_positions = positions(&surface);
        assert!(surface_positions.iter().all(|p| p.x <= 0.25));
        assert_eq!(
            surface.attribute(Mesh::ATTRIBUTE_UV_0).unwrap().len(),
            surface_positions.len()
        );
        let cap = cut.finish().unwrap();
        let cap_positions = positions(&cap);
        assert!(cap_positions.iter().all(|p| (p.x - 0.25).abs() < 1e-6));
        let area: f64 = cap_positions
            .as_chunks::<3>()
            .0
            .iter()
            .map(|p| (p[1] - p[0]).cross(p[2] - p[0]).dot(DVec3::X) * 0.5)
            .sum();
        assert!((area - 4.).abs() < 1e-6);
        assert_eq!(original, positions(&source));
    }

    #[test]
    fn cap_retains_nested_openings_and_separate_islands() {
        let mut contour = Contour::default();
        for (start, end) in [(0., 10.), (2., 8.), (4., 6.), (12., 13.)] {
            let square = [
                [start, start],
                [end, start],
                [end, end],
                [start, end],
                [start, start],
            ];
            for edge in square.windows(2) {
                contour.add([edge[0], edge[1]].map(DVec2::from_array), 1e-9);
            }
        }
        let area: f64 = contour
            .fill()
            .unwrap()
            .iter()
            .map(|p| {
                let [a, b, c] = p.map(|point| DVec2::new(point.x, point.y));
                (b - a).perp_dot(c - a) * 0.5
            })
            .sum();
        assert!((area - 69.).abs() < 1e-9);
    }

    #[test]
    fn tangent_and_open_sheets_do_not_create_caps() {
        let source: Mesh = Cuboid::from_size(Vec3::splat(2.)).into();
        let mut tangent = cut(DVec3::X, DVec3::X);
        assert!(matches!(tangent.clip(&source), Surface::Whole));
        assert!(tangent.finish().is_none());
        let mut removed = cut(DVec3::X * -1.5, DVec3::X);
        assert!(matches!(removed.clip(&source), Surface::Hidden));
        assert!(removed.finish().is_none());
        let mut contour = Contour::default();
        contour.add([DVec2::ZERO, DVec2::X], 1e-9);
        assert!(contour.fill().is_none());
    }
}
