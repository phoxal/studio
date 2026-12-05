//! Draft geometry and direct controls for linked Sketch sweeps.

use super::{Editor, egui, linked, outline, paint_rotation_axis, theme, viewport_plane};
use crate::construction::cad_canvas::{Control, Handle};
use crate::source::{CadSweepOperation, ComponentSketch, SketchProfile};
use bevy::math::{DQuat, DVec3};

struct Shape {
    start: DVec3,
    direction: DVec3,
    origin: DVec3,
    angle: f64,
    depth: f64,
}

impl Shape {
    fn new(operation: &CadSweepOperation, sketch: &ComponentSketch) -> Self {
        match operation {
            CadSweepOperation::Extrude { depth, symmetric } => {
                let depth = depth.metres();
                Self {
                    start: if *symmetric {
                        DVec3::Z * (-depth / 2.)
                    } else {
                        DVec3::ZERO
                    },
                    direction: DVec3::Z,
                    origin: DVec3::ZERO,
                    angle: 0.,
                    depth,
                }
            }
            CadSweepOperation::Revolve {
                axis,
                offset,
                angle,
            } => {
                let along_y = sketch.plane.axes()[1] == *axis;
                Self {
                    start: DVec3::ZERO,
                    direction: if along_y { DVec3::Y } else { DVec3::X },
                    origin: (if along_y { DVec3::X } else { DVec3::Y }) * offset.metres(),
                    angle: angle.radians(),
                    depth: 0.,
                }
            }
        }
    }

    fn apply(&self, point: DVec3, fraction: f64) -> DVec3 {
        if self.angle == 0. {
            point + self.start + self.direction * self.depth * fraction
        } else {
            self.origin
                + DQuat::from_axis_angle(self.direction, self.angle * fraction)
                    * (point - self.origin)
        }
    }
}

pub(super) fn frame(
    editor: &mut Editor,
    task: &linked::Task,
    sketch: &ComponentSketch,
    profile: &SketchProfile,
) {
    let Ok(operation) = task.authored_operation() else {
        return;
    };
    let shape = Shape::new(&operation, sketch);
    let frame = task.profile_frame(sketch);
    viewport_plane::orient_preview(&mut editor.view, frame);
    let rotation = DQuat::from_array(frame.rotation);
    let origin = DVec3::from_array(frame.position);
    let points = outline(&profile.exterior);
    let steps = if shape.angle == 0. { 1 } else { 24 };
    let mut swept = Vec::with_capacity(points.len() * (steps + 1));
    for step in 0..=steps {
        for &point in &points {
            let at = origin + rotation * shape.apply(planar(point), step as f64 / steps as f64);
            swept.push(crate::camera::point(at.to_array()));
        }
    }
    crate::viewport::fit_model_points(editor, &swept, editor.canvas.width());
    // Reserve room for the tool controls and nearby exact input.
    editor.view.distance *= 1.24;
}

pub(super) fn show(
    ui: &mut egui::Ui,
    editor: &Editor,
    task: &mut linked::Task,
    (sketch, profile): (&ComponentSketch, &SketchProfile),
    clear: egui::Rect,
    exact_ready: bool,
    enabled: bool,
) -> (bool, bool) {
    let exterior = outline(&profile.exterior);
    let Some(&first) = exterior.first() else {
        return (false, false);
    };
    let (low, high) = exterior
        .iter()
        .copied()
        .map(planar)
        .fold((planar(first), planar(first)), |(low, high), point| {
            (low.min(point), high.max(point))
        });
    let center = low.midpoint(high);
    let span = (high - low).max_element().max(1e-6);
    let frame = task.profile_frame(sketch);
    let Some(project) = viewport_plane::projector(editor, frame) else {
        return (false, false);
    };
    let Ok(operation) = task.authored_operation() else {
        return (false, false);
    };
    let painter = ui.painter_at(editor.canvas);
    if let CadSweepOperation::Revolve { axis, offset, .. } = &operation {
        let color = if task.axis_crossing() {
            theme::ERROR.color()
        } else {
            theme::ACCENT.color()
        };
        paint_rotation_axis(
            &painter,
            editor,
            frame,
            &profile.exterior,
            usize::from(sketch.plane.axes()[1] == *axis),
            offset.metres(),
            color,
        );
    }
    let shape = Shape::new(&operation, sketch);
    if !exact_ready {
        paint_wire(&painter, profile, &shape, &project);
    }
    let handle = build_handle(editor, center, span, &shape, project);
    let mut handle_bounds = clear.shrink(16.);
    if handle_bounds.width() > 152. {
        handle_bounds.max.x -= 137.;
    }
    let anchor = handle.map_or(handle_bounds.center(), |handle| {
        let control = Control {
            id: egui::Id::new("sweep-viewport-handle"),
            label: if handle.angle {
                "Drag angle"
            } else {
                "Drag depth"
            },
            value: task.exact_number(),
            range: if handle.angle {
                0.01..=360.
            } else {
                -1e3..=1e3
            },
            enabled: enabled && task.can_drag(),
        };
        let (anchor, value, _) =
            handle.show(ui, editor, handle_bounds, &mut task.manipulator, control);
        if let Some(value) = value {
            task.drag_number(if !handle.angle && value.abs() < 1e-6 {
                1e-6_f64.copysign(value)
            } else {
                value
            });
        }
        anchor
    });
    let field_size = egui::vec2(132., 52.);
    let at =
        (anchor + egui::vec2(19., -23.)).clamp(clear.min, (clear.max - field_size).max(clear.min));
    let mut keys = (false, false);
    crate::ui::panels::anchored(
        ui.ctx(),
        egui::Id::new("sweep-exact-entry"),
        egui::Rect::from_min_size(at, field_size),
        ui.is_enabled(),
        |ui| keys = task.show_exact(ui),
    );
    keys
}

fn build_handle(
    editor: &Editor,
    center: DVec3,
    span: f64,
    shape: &Shape,
    project: impl Fn(DVec3) -> Option<egui::Pos2>,
) -> Option<Handle> {
    let local_scale = (f64::from(editor.view.distance) * 0.08).max(1e-7);
    if shape.angle == 0. {
        let base = project(center)?;
        let end = shape.apply(center, 1.);
        let at = project(end).unwrap_or(base);
        let vector =
            project(end + DVec3::Z * local_scale).map_or(egui::Vec2::ZERO, |next| next - at);
        let projected = vector.length();
        let direction = if projected > 3. {
            vector.normalized()
        } else {
            -egui::Vec2::Y
        };
        let points = projected.max(8.);
        let multiplier = if shape.start == DVec3::ZERO { 1. } else { 2. };
        let tip = at + direction * shape.depth.signum() as f32 * 22.;
        return Some(Handle {
            path: vec![base, tip],
            anchor: tip,
            direction,
            units_per_point: multiplier * local_scale / f64::from(points),
            angle: false,
        });
    }
    let axis_point = shape.origin + shape.direction * center.dot(shape.direction);
    let radius = (center - axis_point).length().max(span * 0.55) + local_scale;
    let unsigned = if shape.direction == DVec3::X {
        DVec3::Y
    } else {
        DVec3::X
    };
    let radial = unsigned * radius.copysign((center - axis_point).dot(unsigned));
    let point = |angle| axis_point + DQuat::from_axis_angle(shape.direction, angle) * radial;
    let anchor = project(point(shape.angle))?;
    let path = (0..=48)
        .filter_map(|step| project(point(shape.angle * f64::from(step) / 48.)))
        .collect();
    let tangent =
        project(point(shape.angle + 0.1)).map_or(egui::Vec2::ZERO, |point| point - anchor);
    let tangent_length = tangent.length();
    let direction = if tangent_length > 0.7 {
        tangent.normalized()
    } else {
        egui::Vec2::X
    };
    Some(Handle {
        path,
        anchor,
        direction,
        units_per_point: 0.1_f64.to_degrees() / f64::from(tangent_length.max(2.)),
        angle: true,
    })
}

fn paint_wire(
    painter: &egui::Painter,
    profile: &SketchProfile,
    shape: &Shape,
    project: impl Fn(DVec3) -> Option<egui::Pos2>,
) {
    let color = theme::ACCENT.color();
    let outline_stroke = egui::Stroke::new(1.6, color);
    let connector = egui::Stroke::new(1., color.gamma_multiply(0.65));
    let project_at = |point, fraction| project(shape.apply(point, fraction));
    let segment = |a: Option<_>, b: Option<_>, stroke| {
        if let (Some(a), Some(b)) = (a, b) {
            painter.line_segment([a, b], stroke);
        }
    };
    for loop_profile in std::iter::once(&profile.exterior).chain(&profile.cutouts) {
        let points: Vec<_> = outline(loop_profile).into_iter().map(planar).collect();
        for edge in points.windows(2) {
            segment(
                project_at(edge[0], 0.),
                project_at(edge[1], 0.),
                outline_stroke,
            );
            segment(
                project_at(edge[0], 1.),
                project_at(edge[1], 1.),
                outline_stroke,
            );
        }
        let steps = if shape.angle == 0. { 1 } else { 24 };
        for &point in points.iter().step_by((points.len() / 8).max(1)) {
            let mut last = project_at(point, 0.);
            for step in 1..=steps {
                let next = project_at(point, f64::from(step) / f64::from(steps));
                segment(last, next, connector);
                last = next;
            }
        }
    }
}

fn planar([x, y]: [f64; 2]) -> DVec3 {
    DVec3::new(x, y, 0.)
}
