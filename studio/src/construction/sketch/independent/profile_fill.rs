//! Cached viewport shading for closed sketch regions and their cutouts.

use super::{Outline, egui, theme};
use spade::{ConstrainedDelaunayTriangulation, Point2, Triangulation};

type Point = [f64; 2];

#[derive(Default)]
pub(super) struct Cache {
    outlines: Vec<Vec<Point>>,
    triangles: Vec<[Point; 3]>,
}

impl Cache {
    pub(super) fn paint(
        &mut self,
        view: &Outline,
        exterior: Vec<Point>,
        cutouts: impl Iterator<Item = Vec<Point>>,
    ) {
        let outlines: Vec<_> = std::iter::once(exterior).chain(cutouts).collect();
        if self.outlines != outlines {
            self.triangles = triangulate(&outlines).unwrap_or_default();
            self.outlines = outlines;
        }
        if self.triangles.is_empty() {
            return;
        }
        let color =
            theme::ACCENT
                .color()
                .gamma_multiply(if theme::is_dark() { 0.13 } else { 0.08 });
        let mut mesh = egui::Mesh::default();
        for triangle in &self.triangles {
            let first = mesh.vertices.len() as u32;
            for &point in triangle {
                mesh.colored_vertex(view.project(point), color);
            }
            mesh.add_triangle(first, first + 1, first + 2);
        }
        view.painter.add(egui::Shape::mesh(mesh));
    }
}

fn triangulate(outlines: &[Vec<Point>]) -> Option<Vec<[Point; 3]>> {
    let mut vertices = Vec::new();
    let mut edges = Vec::new();
    for outline in outlines {
        let count = outline.len().checked_sub(1)?;
        if count < 3 || outline.first() != outline.last() {
            return None;
        }
        let base = vertices.len();
        for &[x, y] in &outline[..count] {
            let vertex = Point2::new(x, y);
            if vertices.len() == base || vertices.last() != Some(&vertex) {
                vertices.push(vertex);
            }
        }
        let count = vertices.len() - base;
        if count < 3 {
            return None;
        }
        edges.extend((0..count).map(|index| [base + index, base + (index + 1) % count]));
    }
    let mut crossing = false;
    let mesh = ConstrainedDelaunayTriangulation::<_>::try_bulk_load_cdt(vertices, edges, |_| {
        crossing = true;
    })
    .ok()?;
    if crossing {
        return None;
    }
    let (exterior, cutouts) = outlines.split_first()?;
    Some(
        mesh.inner_faces()
            .filter_map(|face| {
                let center = face.center();
                let point = [center.x, center.y];
                (inside(exterior, point) && !cutouts.iter().any(|hole| inside(hole, point)))
                    .then(|| face.positions().map(|vertex| [vertex.x, vertex.y]))
            })
            .collect(),
    )
}

fn inside(outline: &[Point], [x, y]: Point) -> bool {
    let mut inside = false;
    for edge in outline.windows(2) {
        let [[ax, ay], [bx, by]] = [edge[0], edge[1]];
        if (ay > y) != (by > y) && x < (bx - ax) * (y - ay) / (by - ay) + ax {
            inside = !inside;
        }
    }
    inside
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shade_covers_a_concave_profile_and_keeps_its_cutout_clear() {
        let exterior = vec![
            [0., 0.],
            [8., 0.],
            [8., 3.],
            [3., 3.],
            [3., 8.],
            [0., 8.],
            [0., 0.],
        ];
        let cutout = vec![[1., 1.], [2., 1.], [2., 2.], [1., 2.], [1., 1.]];
        let triangles = triangulate(&[exterior, cutout]).unwrap();
        let area: f64 = triangles
            .into_iter()
            .map(|[[ax, ay], [bx, by], [cx, cy]]| {
                ((bx - ax) * (cy - ay) - (by - ay) * (cx - ax)).abs() / 2.
            })
            .sum();
        assert_eq!(area, 38.);
    }

    #[test]
    fn a_circle_uses_one_closed_display_loop() {
        let outline = super::super::cutouts::outline(&super::super::Profile::Circle(0.02), [0.; 2]);
        let triangles = triangulate(&[outline]).unwrap();
        assert_eq!(triangles.len(), 46);
    }
}
