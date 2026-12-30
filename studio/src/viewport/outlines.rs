//! Depth-tested design edges and selection outlines in the room.

use super::{camera, selection::SurfaceMaterial, update_camera};
use crate::{app::Editor, source::Geometry};
type DisplaySegment = [[f64; 3]; 2];
use bevy::prelude::*;
use std::sync::Arc;

#[derive(Component)]
pub(crate) struct Outline(Arc<[DisplaySegment]>);

impl Outline {
    pub(super) fn primitive(geometry: &Geometry) -> Option<Self> {
        let segments: Vec<_> = match geometry {
            Geometry::Box(size) => {
                let corners: [[f64; 3]; 8] = std::array::from_fn(|bits| {
                    std::array::from_fn(|axis| {
                        size[axis] * if bits & (1 << axis) == 0 { -0.5 } else { 0.5 }
                    })
                });
                (0..8)
                    .flat_map(|start| {
                        (0..3)
                            .filter(move |axis| start & (1 << axis) == 0)
                            .map(move |axis| [corners[start], corners[start | (1 << axis)]])
                    })
                    .collect()
            }
            Geometry::Cylinder { radius, length } => [-length * 0.5, length * 0.5]
                .into_iter()
                .flat_map(|z| {
                    let point = move |step| {
                        let angle = f64::from(step % 48) * std::f64::consts::TAU / 48.;
                        [radius * angle.cos(), radius * angle.sin(), z]
                    };
                    (0..48).map(move |step| [point(step), point(step + 1)])
                })
                .collect(),
            _ => return None,
        };
        Some(Self(segments.into()))
    }

    pub(super) fn from_asset(asset: &crate::imported::Asset) -> Option<Self> {
        let edges = asset.creases();
        (!edges.is_empty()).then(|| Self(edges.clone()))
    }

    pub(super) fn sectioned(self, cut: Option<&super::section::Cut>) -> Option<Self> {
        let Some(cut) = cut else { return Some(self) };
        let segments: Vec<_> = self
            .0
            .iter()
            .filter_map(|segment| {
                cut.line(segment.map(camera::point))
                    .map(|line| line.map(camera::canonical))
            })
            .collect();
        (!segments.is_empty()).then(|| Self(segments.into()))
    }
}

#[derive(Default, Reflect, GizmoConfigGroup)]
struct EdgeGizmos;

pub(super) fn install(app: &mut App) {
    app.insert_gizmo_config(
        EdgeGizmos,
        GizmoConfig {
            depth_bias: -0.00002,
            line: GizmoLineConfig {
                width: 1.75,
                ..default()
            },
            ..default()
        },
    )
    .add_systems(Update, draw.after(update_camera));
}

pub(super) fn enabled(editor: &Editor) -> bool {
    use crate::workbench::activity;
    !editor.view.collision_only
        && (activity::setup_active(editor)
            || (activity::design_active(editor) && !super::runtime(editor)))
}

fn draw(
    editor: Res<Editor>,
    outlines: Query<(&Outline, &Transform, Option<&SurfaceMaterial>)>,
    mut gizmos: Gizmos<EdgeGizmos>,
) {
    if !enabled(&editor) {
        return;
    }
    // A selected object should keep the same material color in the room and
    // in the onboard image. Ordinary unselected objects need no edge overlay.
    let shaded_only = crate::workbench::activity::setup_active(&editor)
        || editor.view.surface_style == camera::SurfaceStyle::Shaded;
    let default_color = if crate::ui::theme::is_dark() {
        Color::srgba(0.55, 0.61, 0.69, 0.81)
    } else {
        Color::srgba(0.18, 0.23, 0.30, 0.78)
    };
    let [red, green, blue, _] = crate::ui::theme::ACCENT.color().to_array();
    let selection_color = Color::srgb_u8(red, green, blue);
    for (outline, transform, surface) in &outlines {
        let color = if surface.is_some_and(SurfaceMaterial::outlined) {
            selection_color
        } else if shaded_only {
            continue;
        } else {
            default_color
        };
        for segment in outline.0.iter() {
            let [start, end] = segment.map(|point| transform.transform_point(camera::point(point)));
            gizmos.line(start, end, color);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn primitive_edges_follow_boundaries_without_face_triangles_or_round_seams() {
        let cube = Outline::primitive(&Geometry::Box([2., 4., 6.])).unwrap();
        assert_eq!(cube.0.len(), 12);
        assert!(
            cube.0
                .iter()
                .all(|[a, b]| (0..3).filter(|&axis| a[axis] != b[axis]).count() == 1)
        );
        let cylinder = Outline::primitive(&Geometry::Cylinder {
            radius: 2.,
            length: 6.,
        })
        .unwrap();
        assert_eq!(cylinder.0.len(), 96);
        assert!(
            cylinder
                .0
                .iter()
                .all(|[a, b]| a[2] == b[2] && a[2].abs() == 3.)
        );
        assert!(Outline::primitive(&Geometry::Sphere(1.)).is_none());
        assert!(
            Outline::primitive(&Geometry::Capsule {
                radius: 1.,
                length: 3.
            })
            .is_none()
        );
    }
}
