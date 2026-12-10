//! Draft geometry and direct controls for linked Sketch sweeps.

use super::{Editor, construction_line, egui, linked, outline, theme, viewport_plane};
use crate::construction::cad_canvas::{Control, Handle, clear_placement, control_obstacles};
use crate::source::{
    Assembly, CadRevolutionLine, CadSweepOperation, ComponentSketch, SketchProfile,
};
use bevy::math::{DQuat, DVec3};

struct Shape {
    direction: DVec3,
    origin: DVec3,
    angle: f64,
    depth: f64,
}

impl Shape {
    fn new(
        operation: &CadSweepOperation,
        sketch: &ComponentSketch,
        component: &Assembly,
    ) -> Option<Self> {
        Some(match operation {
            CadSweepOperation::Extrude { depth, symmetric } => {
                let depth = depth.metres();
                Self {
                    direction: DVec3::Z,
                    origin: if *symmetric {
                        DVec3::Z * (-depth / 2.)
                    } else {
                        DVec3::ZERO
                    },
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
                    direction: if along_y { DVec3::Y } else { DVec3::X },
                    origin: (if along_y { DVec3::X } else { DVec3::Y }) * offset.metres(),
                    angle: angle.radians(),
                    depth: 0.,
                }
            }
            CadSweepOperation::RevolveAboutLine {
                line,
                project_axis,
                angle,
            } => {
                let [start, end] = line
                    .resolve(sketch, &component.sketches, *project_axis)
                    .ok()?
                    .map(DVec3::from_array);
                Self {
                    direction: (end - start).normalize(),
                    origin: start,
                    angle: angle.radians(),
                    depth: 0.,
                }
            }
        })
    }

    fn apply(&self, point: DVec3, fraction: f64) -> DVec3 {
        if self.angle == 0. {
            point + self.origin + self.direction * self.depth * fraction
        } else {
            self.origin
                + DQuat::from_axis_angle(self.direction, self.angle * fraction)
                    * (point - self.origin)
        }
    }

    fn rotation_axis(
        &self,
        exterior: &[[f64; 2]],
        project: impl Fn(DVec3) -> Option<egui::Pos2>,
    ) -> Option<[egui::Pos2; 2]> {
        if self.angle <= 0. {
            return None;
        }
        let (low, high) = exterior
            .iter()
            .copied()
            .map(|point| (planar(point) - self.origin).dot(self.direction))
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), point| {
                (low.min(point), high.max(point))
            });
        let overhang = (high - low) * 0.40;
        let point = |distance| project(self.origin + self.direction * distance);
        Some([point(low - overhang)?, point(high + overhang)?])
    }
}

pub(super) enum AxisPick {
    Sketch(CadRevolutionLine),
    Solid(egui::Pos2),
}

pub(super) fn pick_axis_line(
    ui: &mut egui::Ui,
    editor: &Editor,
    response: &egui::Response,
    task: &linked::Task,
    component: &Assembly,
    pointer_free: bool,
) -> Option<AxisPick> {
    let (sketch, profile) = task.bound_profile(component)?;
    let frame = task.profile_frame(sketch);
    let project = |point| viewport_plane::project(editor, frame, point);
    let painter = ui.painter_at(editor.canvas);
    let mut boundary: Vec<_> = outline(&profile.exterior)
        .into_iter()
        .filter_map(project)
        .collect();
    if let Some(first) = boundary.first().copied() {
        boundary.push(first);
        painter.add(egui::Shape::line(
            boundary,
            egui::Stroke::new(1.3, ui.visuals().weak_text_color()),
        ));
    }
    let lines: Vec<_> = component
        .sketches
        .iter()
        .flat_map(|source| {
            let frame = task.profile_frame(source);
            sketch
                .revolution_lines(source)
                .filter_map(move |(line, [a, b])| {
                    let [a, b] = [
                        viewport_plane::project(editor, frame, a)?,
                        viewport_plane::project(editor, frame, b)?,
                    ];
                    let construction = source
                        .construction_lines
                        .iter()
                        .any(|guide| guide.id == line.segment.owner);
                    (a.distance_sq(b) >= 4.).then_some((line, [a, b], construction))
                })
        })
        .collect();
    let (hovered, ambiguous) =
        response
            .hover_pos()
            .filter(|_| pointer_free)
            .map_or((None, false), |pointer| {
                let nearby = || {
                    lines.iter().filter_map(|(key, [a, b], _)| {
                        let squared = super::profile_fields::screen_distance_sq(pointer, *a, *b);
                        (squared <= 36.).then(|| (key, squared.sqrt()))
                    })
                };
                let Some((nearest, distance)) = nearby().min_by(|(_, a), (_, b)| a.total_cmp(b))
                else {
                    return (None, false);
                };
                let ambiguous =
                    nearby().any(|(key, other)| key != nearest && other - distance < 1.);
                (if ambiguous { None } else { Some(nearest) }, ambiguous)
            });
    for (key, line, construction) in &lines {
        let active = hovered == Some(key) || task.axis_sketch_line() == Some(key);
        let color = if active {
            theme::ACCENT.color()
        } else {
            ui.visuals().weak_text_color()
        };
        let stroke = egui::Stroke::new(if active { 2.5 } else { 1.6 }, color);
        if *construction {
            construction_line::paint(&painter, *line, stroke);
        } else {
            painter.line_segment(*line, stroke);
        }
    }
    if let Some(line) = hovered {
        response.clone().on_hover_text(super::sweep::axis_line_name(
            sketch,
            &component.sketches,
            line,
        ));
        if line.sketch.is_some()
            && task.project_axis()
            && let Ok([[ax, ay, _], [bx, by, _]]) = line.resolve(sketch, &component.sketches, true)
            && let [Some(a), Some(b)] = [project([ax, ay]), project([bx, by])]
        {
            construction_line::paint(
                &painter,
                [a, b],
                egui::Stroke::new(1.5, theme::ACCENT.color()),
            );
        }
        if response.clicked_by(egui::PointerButton::Primary) {
            return Some(AxisPick::Sketch(line.clone()));
        }
    } else if ambiguous {
        response
            .clone()
            .on_hover_text("More than one edge here. Choose an axis from the list.");
    } else if pointer_free && response.clicked_by(egui::PointerButton::Primary) {
        return response.interact_pointer_pos().map(AxisPick::Solid);
    }
    None
}

pub(super) struct Input {
    pub(super) pointer: bool,
    pub(super) keyboard: bool,
}

pub(super) fn show(
    ui: &mut egui::Ui,
    editor: &Editor,
    task: &mut linked::Task,
    component: &Assembly,
    clear: egui::Rect,
    has_exact_preview: bool,
    input: Input,
) -> (bool, bool) {
    let Some((sketch, profile)) = task.bound_profile(component) else {
        return (false, false);
    };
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
    let Some(shape) = Shape::new(&operation, sketch, component) else {
        return (false, false);
    };
    let painter = ui.painter_at(editor.canvas);
    let axis = shape.rotation_axis(&exterior, &project);
    let axis_color = if task.axis_crossing() {
        theme::ERROR.color()
    } else {
        theme::ACCENT.color()
    };
    if let Some(axis) = axis {
        construction_line::paint(
            &painter,
            axis,
            egui::Stroke::new(4., theme::VIEWPORT_SURFACE.color()),
        );
        construction_line::paint(&painter, axis, egui::Stroke::new(1.8, axis_color));
    }
    if !has_exact_preview {
        paint_wire(&painter, profile, &shape, &project);
    }
    let handle = build_handle(editor, center, span, &shape, project);
    let handle_bounds = clear.shrink(16.);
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
            enabled: input.pointer && task.can_drag(),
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
    let field_size = egui::vec2(174., 66.);

    let mut keys = (false, false);
    crate::construction::cad_canvas::anchored(
        ui,
        editor,
        "sweep-exact-entry",
        Some(anchor),
        field_size,
        |ui| keys = task.show_exact(ui, input.keyboard),
    );
    if let Some(axis) = axis {
        paint_axis_label(&painter, axis, axis_color);
    }
    keys
}

fn paint_axis_label(painter: &egui::Painter, axis: [egui::Pos2; 2], color: egui::Color32) {
    let label = painter.layout_no_wrap(
        "Rotation axis".into(),
        egui::FontId::proportional(12.),
        color,
    );
    let padding = egui::vec2(4., 2.);
    let canvas = painter.clip_rect();
    let obstacles = control_obstacles(canvas);
    if let Some(rect) = axis_label_rect(
        axis,
        canvas.shrink(8.),
        label.size() + padding * 2.,
        &obstacles,
    ) {
        crate::ui::annotations::paint(painter, rect, || {
            painter.rect_filled(rect, 3., theme::VIEWPORT_SURFACE.color());
            painter.galley(rect.min + padding, label, color);
        });
    }
}

fn axis_label_rect(
    axis: [egui::Pos2; 2],
    bounds: egui::Rect,
    size: egui::Vec2,
    obstacles: &[egui::Rect],
) -> Option<egui::Rect> {
    construction_line::clip_segment(axis, bounds)?
        .into_iter()
        .filter_map(|endpoint| {
            let center = endpoint - egui::vec2(0., size.y / 2. + 4.);
            let preferred = egui::Rect::from_center_size(center, size);
            let placed = clear_placement(bounds, preferred, obstacles)?;
            Some((placed, placed.min.distance_sq(preferred.min)))
        })
        .min_by(|(_, first), (_, second)| first.total_cmp(second))
        .map(|(rect, _)| rect)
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
        let tip = at + direction * shape.depth.signum() as f32 * 22.;
        return Some(Handle {
            path: vec![base, tip],
            anchor: tip,
            direction: direction * shape.depth.signum() as f32,
            units_per_point: local_scale * shape.depth.signum() / f64::from(points)
                * if shape.origin == DVec3::ZERO { 1. } else { 2. },
            angle: false,
            arrow_follows_sign: false,
        });
    }
    let axis_point = shape.origin + shape.direction * (center - shape.origin).dot(shape.direction);
    let radius = (center - axis_point).length().max(span * 0.55) + local_scale;
    let unsigned = DVec3::Z.cross(shape.direction);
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
        arrow_follows_sign: false,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotation_axis_label_clears_the_task_panel_and_angle_entry() {
        let canvas = egui::Rect::from_min_max(egui::pos2(8., 154.), egui::pos2(1272., 506.));
        let task = egui::Rect::from_min_max(egui::pos2(825., 156.), egui::pos2(1157., 393.));
        let angle = egui::Rect::from_min_max(egui::pos2(597., 362.), egui::pos2(770., 428.));
        let size = egui::vec2(80., 18.);
        let axis = [egui::pos2(810., 249.), egui::pos2(810., 540.)];
        let previous = egui::Rect::from_center_size(axis[0] - egui::vec2(0., 13.), size);
        assert!(previous.intersects(task));

        let label = axis_label_rect(axis, canvas, size, &[task, angle]).unwrap();
        assert!(canvas.contains_rect(label));
        assert!(!label.intersects(task));
        assert!(!label.intersects(angle));
        assert!(label.x_range().contains(810.));

        let outside = axis.map(|point| point + egui::vec2(600., 0.));
        assert!(axis_label_rect(outside, canvas, size, &[task, angle]).is_none());
    }
}
