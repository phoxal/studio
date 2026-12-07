//! Direct controls for the same draft values shown in the repetition Task Panel.

use super::{
    ANGLE, COUNT, CadMirrorPlane, CadPatternAxis, CadPlane, DQuat, DVec3, Editor, Fields,
    HoleReference, INITIAL_SPACING, Kind, LengthInput, ObjectId, SECOND_COUNT, SourceGeometry,
    Task, egui, quantity, show_count, widgets,
};
use crate::construction::{
    cad_canvas::{self, Control, Drag, Handle},
    sketch,
};
use crate::source::{CadBase, CadRepetition, CadSweep, Geometry};
use bevy::math::DVec2;

const CARD: egui::Vec2 = egui::vec2(217., 82.);

#[derive(Default)]
pub(super) struct Handles {
    first: Drag,
    second: Drag,
    angle: Drag,
    offset: Drag,
}

#[derive(Clone, Copy)]
pub(super) struct Footprint {
    center: DVec3,
    corners: [DVec3; 4],
}

impl Footprint {
    fn new(low: DVec2, high: DVec2, in_solid: impl Fn(DVec2) -> DVec3) -> Self {
        Self {
            center: in_solid(low.midpoint(high)),
            corners: [
                low,
                DVec2::new(high.x, low.y),
                high,
                DVec2::new(low.x, high.y),
            ]
            .map(in_solid),
        }
    }
}

#[derive(Clone, Copy)]
struct Guide {
    origin: DVec3,
    card_clearance: [egui::Rect; 2],
}

pub(super) fn show(
    ui: &mut egui::Ui,
    editor: &Editor,
    solid: &ObjectId,
    task: &mut Task,
    allowed: bool,
) -> bool {
    let Some(source) = task.source.map(|index| &task.sources[index]) else {
        return false;
    };
    let Some(graph) = &editor.graph else {
        return false;
    };
    let Some(body) = graph.bodies.get(&crate::assembly::Address {
        scope: editor.occurrence.clone(),
        object: solid.clone(),
    }) else {
        return false;
    };
    let Some(frame) = graph.placements.get(&editor.occurrence) else {
        return false;
    };
    let bounds = solid_bounds(editor, body);
    let footprint = match &source.geometry {
        SourceGeometry::Sweep(footprint) => *footprint,
        SourceGeometry::Hole(hole) => {
            let Some(bounds) = bounds else {
                return false;
            };
            hole_footprint(hole, bounds)
        }
    };
    let pose = crate::mechanics::relative(*frame, body.pose);
    let in_occurrence =
        |point: DVec3| DVec3::from_array(crate::mechanics::point(pose, point.to_array()));
    let origin = in_occurrence(footprint.center);
    if task.original.is_some() {
        paint_saved_reference(ui, editor, task, origin, pose);
    }
    let source = project_bounds(editor, footprint.corners.map(in_occurrence));
    let solid_bounds = bounds
        .and_then(|bounds| crate::viewport::projected_pose_bounds(editor, pose, bounds))
        .unwrap_or(egui::Rect::NOTHING);
    let guide = Guide {
        origin,
        card_clearance: [source, solid_bounds],
    };
    let rotation = DQuat::from_array(pose.rotation);
    let (dirty, blocking) = match task.kind {
        Kind::Linear => linear(ui, editor, task, allowed, guide, rotation),
        Kind::Circular => circular(ui, editor, task, allowed, guide, pose),
        Kind::Mirror => mirror(ui, editor, task, allowed, guide, pose),
    };
    if dirty {
        task.feedback = None;
        task.reveal_feedback = false;
        ui.ctx().request_repaint();
    }
    blocking
}

fn project_bounds(editor: &Editor, points: impl IntoIterator<Item = DVec3>) -> egui::Rect {
    points
        .into_iter()
        .filter_map(|point| crate::workbench::spatial::project(editor, point))
        .fold(egui::Rect::NOTHING, |bounds, point| {
            bounds.union(egui::Rect::from_pos(point))
        })
}

fn solid_bounds(editor: &Editor, body: &crate::assembly::Body) -> Option<([f64; 3], [f64; 3])> {
    crate::assets::key(&body.source, &body.solid.geometry)
        .and_then(|key| editor.assets.ready.get(&key))
        .map(|asset| asset.bounds)
        .or_else(|| {
            let Geometry::Cad(cad) = &body.solid.geometry else {
                return None;
            };
            let CadBase::Box { size, .. } = cad.base else {
                return None;
            };
            Some((
                size.map(|value| -value * 0.5),
                size.map(|value| value * 0.5),
            ))
        })
}

fn hole_footprint(hole: &HoleReference, (low, high): ([f64; 3], [f64; 3])) -> Footprint {
    let [u, v] = hole.side.plane_indices();
    let perpendicular = 3 - u - v;
    let surface = if hole.side.vector()[perpendicular] > 0. {
        high[perpendicular]
    } else {
        low[perpendicular]
    };
    let center = DVec2::from_array(hole.center);
    let radius = DVec2::splat(hole.radius);
    Footprint::new(center - radius, center + radius, |point| {
        let mut local = [0.; 3];
        local[u] = point.x;
        local[v] = point.y;
        local[perpendicular] = surface;
        DVec3::from_array(local)
    })
}

pub(super) fn sweep_footprint(sweep: &CadSweep) -> Footprint {
    let profile = sweep.evaluated_sketch();
    let mut points = sketch::outline(&profile.profile)
        .into_iter()
        .map(DVec2::from_array);
    let (low, high) = points.next().map_or((DVec2::ZERO, DVec2::ZERO), |first| {
        points.fold((first, first), |(low, high), point| {
            (low.min(point), high.max(point))
        })
    });
    let frame = sketch::offset_plane(profile.plane, profile.offset.metres());
    Footprint::new(low, high, |point| {
        DVec3::from_array(crate::mechanics::point(frame, [point.x, point.y, 0.]))
    })
}

fn linear(
    ui: &mut egui::Ui,
    editor: &Editor,
    task: &mut Task,
    allowed: bool,
    guide: Guide,
    rotation: DQuat,
) -> (bool, bool) {
    let direction = |axis: CadPatternAxis| rotation * DVec3::from_array(axis.direction().vector());
    let first_labels = if task.second.is_some() {
        AxisCard {
            id: "pattern-first",
            count_key: COUNT,
            count: "Count 1",
            spacing: "Spacing 1",
            handle: "Drag first spacing",
        }
    } else {
        AxisCard {
            id: "pattern-first",
            count_key: COUNT,
            count: "Count",
            spacing: "Spacing",
            handle: "Drag spacing",
        }
    };
    let axis = direction(task.linear_axis.value);
    let mut first = LinearInput {
        spacing: &mut task.spacing,
        count: &mut task.count,
        fields: &mut task.fields,
        labels: first_labels,
    };
    let (anchor, mut changed, mut blocking) = first.handle(
        ui,
        editor,
        (guide.origin, axis),
        &mut task.handles.first,
        &task.parameters,
        allowed,
    );
    let mut second = task.second.as_mut().map(|second| {
        (
            direction(second.axis.value),
            LinearInput {
                spacing: &mut second.spacing,
                count: &mut second.count,
                fields: &mut second.fields,
                labels: AxisCard {
                    id: "pattern-second",
                    count_key: SECOND_COUNT,
                    count: "Count 2",
                    spacing: "Spacing 2",
                    handle: "Drag second spacing",
                },
            },
        )
    });
    // Place both axis handles before either card can displace an arrow.
    let second_anchor = second.as_mut().and_then(|(axis, input)| {
        let (anchor, edited, blocked) = input.handle(
            ui,
            editor,
            (guide.origin, *axis),
            &mut task.handles.second,
            &task.parameters,
            allowed,
        );
        changed |= edited;
        blocking |= blocked;
        anchor
    });
    let (edited, pointed) = first.card(ui, editor, anchor, &guide.card_clearance);
    changed |= edited;
    blocking |= pointed;
    let (rows, step) = second.map_or((1, DVec3::ZERO), |(axis, mut input)| {
        let (edited, pointed) = input.card(ui, editor, second_anchor, &guide.card_clearance);
        changed |= edited;
        blocking |= pointed;
        (
            *input.count as usize,
            axis * metres(input.spacing, &task.parameters),
        )
    });
    let along = axis * metres(&task.spacing, &task.parameters);
    let columns = task.count as usize;
    if rows * columns <= usize::from(CadRepetition::MAX_COUNT) {
        let positions = (0..rows).flat_map(|row| {
            (0..columns).map(move |column| guide.origin + row as f64 * step + column as f64 * along)
        });
        paint_positions(ui, editor, positions.skip(1));
    }
    (changed, blocking)
}

struct AxisCard {
    id: &'static str,
    count_key: &'static str,
    count: &'static str,
    spacing: &'static str,
    handle: &'static str,
}

struct LinearInput<'a> {
    spacing: &'a mut LengthInput,
    count: &'a mut f64,
    fields: &'a mut Fields,
    labels: AxisCard,
}

impl LinearInput<'_> {
    fn handle(
        &mut self,
        ui: &mut egui::Ui,
        editor: &Editor,
        frame: (DVec3, DVec3),
        drag: &mut Drag,
        parameters: &std::collections::BTreeMap<String, f64>,
        allowed: bool,
    ) -> (Option<egui::Pos2>, bool, bool) {
        let (anchor, value, blocking) = cad_canvas::length_handle(
            ui,
            editor,
            frame,
            drag,
            Control {
                id: egui::Id::new(self.labels.id).with("handle"),
                label: self.labels.handle,
                value: metres(self.spacing, parameters),
                range: -1e3..=1e3,
                enabled: allowed,
            },
        );
        let changed = value.is_some_and(|value| {
            let value = if value.abs() < 1e-6 {
                1e-6_f64.copysign(value)
            } else {
                value
            };
            self.spacing.set_from_pointer(ui.ctx(), value)
        });
        (anchor, changed, blocking)
    }

    fn card(
        &mut self,
        ui: &mut egui::Ui,
        editor: &Editor,
        anchor: Option<egui::Pos2>,
        clearance: &[egui::Rect],
    ) -> (bool, bool) {
        let mut changed = false;
        let rect = cad_canvas::anchored_avoiding(
            ui,
            editor,
            self.labels.id,
            anchor,
            CARD,
            clearance,
            |ui| {
                ui.columns(2, |columns| {
                    let before = *self.count;
                    *self.count = show_count(
                        self.fields,
                        &mut columns[0],
                        self.labels.count_key,
                        self.labels.count,
                        *self.count,
                    );
                    changed |= *self.count != before;
                    changed |= self.spacing.edit(
                        &mut columns[1],
                        self.labels.spacing,
                        widgets::text_field::labeled,
                    );
                });
            },
        );
        (changed, pointed(ui, rect))
    }
}

fn circular(
    ui: &mut egui::Ui,
    editor: &Editor,
    task: &mut Task,
    allowed: bool,
    Guide {
        origin,
        card_clearance,
    }: Guide,
    pose: crate::source::Pose,
) -> (bool, bool) {
    let (center, axis) = rotation_reference(task, origin, pose);
    let radial = origin - center;
    let minimum = (f64::from(editor.view.distance) * 0.055).max(1e-6);
    let guide = radial
        .try_normalize()
        .unwrap_or_else(|| axis.any_orthonormal_vector())
        * (radial.length() + minimum);
    let project = |degrees: f64| {
        crate::workbench::spatial::project(editor, center + turn(axis, degrees, guide))
    };
    let handle = project(task.angle).map(|anchor| {
        let tangent = project(task.angle + 2.).map_or(egui::Vec2::ZERO, |end| end - anchor);
        let points = tangent.length();
        Handle {
            path: (0..=48)
                .filter_map(|step| project(task.angle * f64::from(step) / 48.))
                .collect(),
            anchor,
            direction: if points > 0.05 {
                tangent / points
            } else {
                egui::Vec2::X
            },
            units_per_point: 2. / f64::from(points.max(0.5)),
            angle: true,
            arrow_follows_sign: true,
        }
    });
    let mut changed = false;
    let (anchor, blocking) = handle.map_or((None, false), |handle| {
        let (anchor, value, blocking) = handle.show(
            ui,
            editor,
            editor.canvas.shrink(18.),
            &mut task.handles.angle,
            Control {
                id: egui::Id::new("pattern-sweep-handle"),
                label: "Drag sweep angle",
                value: task.angle,
                range: -360.0..=360.0,
                enabled: allowed,
            },
        );
        if let Some(value) = value {
            let value = if value.abs() < 0.01 {
                0.01_f64.copysign(value)
            } else {
                value
            };
            task.angle = value;
            let (unit, factor) = quantity::preferred(ui.ctx(), "deg", 1.);
            let field = format!("construction.{ANGLE}@{unit}");
            task.fields
                .values
                .insert(field.clone(), (value / factor).to_string());
            task.fields.dirty.insert(field.clone());
            task.fields.invalid.remove(&field);
            task.fields.baselines.remove(&field);
            changed = true;
        }
        (Some(anchor), blocking)
    });
    let rect = cad_canvas::anchored_avoiding(
        ui,
        editor,
        "pattern-sweep-exact",
        anchor,
        CARD,
        &card_clearance,
        |ui| {
            let before = (task.count, task.angle);
            ui.columns(2, |columns| {
                task.count = show_count(
                    &mut task.fields,
                    &mut columns[0],
                    COUNT,
                    "Count",
                    task.count,
                );
                task.angle =
                    super::show_angle(&mut task.fields, &mut columns[1], "Angle", task.angle);
            });
            changed |= before != (task.count, task.angle);
        },
    );
    let count = task.count as usize;
    let divisions = if task.angle.abs() == 360. {
        count
    } else {
        count - 1
    };
    paint_positions(
        ui,
        editor,
        (1..count)
            .map(|index| center + turn(axis, task.angle * index as f64 / divisions as f64, radial)),
    );
    (changed, blocking || pointed(ui, rect))
}

fn mirror(
    ui: &mut egui::Ui,
    editor: &Editor,
    task: &mut Task,
    allowed: bool,
    Guide {
        origin,
        card_clearance,
    }: Guide,
    pose: crate::source::Pose,
) -> (bool, bool) {
    let (base, axis) = mirror_reference(task, origin, pose);
    let offset = task
        .mirror_offset
        .parse(&task.parameters)
        .map_or(0., |value| value.metres());
    let (anchor, value, blocking) = cad_canvas::length_handle(
        ui,
        editor,
        (base, axis),
        &mut task.handles.offset,
        Control {
            id: egui::Id::new("mirror-offset-handle"),
            label: "Drag plane offset",
            value: offset,
            range: -1e3..=1e3,
            enabled: allowed,
        },
    );
    let mut changed =
        value.is_some_and(|value| task.mirror_offset.set_from_pointer(ui.ctx(), value));
    let rect = cad_canvas::anchored_avoiding(
        ui,
        editor,
        "mirror-offset-exact",
        anchor,
        egui::vec2(166., 82.),
        &card_clearance,
        |ui| {
            changed |= task
                .mirror_offset
                .edit(ui, "Plane offset", widgets::text_field::labeled);
        },
    );
    let offset = task
        .mirror_offset
        .parse(&task.parameters)
        .map_or(offset, |value| value.metres());
    let reflected = origin + axis * (2. * (offset - (origin - base).dot(axis)));
    paint_positions(ui, editor, [reflected]);
    (changed, blocking || pointed(ui, rect))
}

fn rotation_reference(task: &Task, origin: DVec3, pose: crate::source::Pose) -> (DVec3, DVec3) {
    let axis = DQuat::from_array(pose.rotation)
        * DVec3::from_array(task.circular_axis.value.direction().vector());
    let center = DVec3::from_array(crate::mechanics::point(pose, task.center));
    (center + axis * (origin - center).dot(axis), axis)
}

fn mirror_reference(task: &Task, origin: DVec3, pose: crate::source::Pose) -> (DVec3, DVec3) {
    let (axis, distance) = match task.mirror_plane.value {
        CadMirrorPlane::Principal(CadPlane::Xy) => (DVec3::Z, 0.),
        CadMirrorPlane::Principal(CadPlane::Xz) => (DVec3::Y, 0.),
        CadMirrorPlane::Principal(CadPlane::Yz) => (DVec3::X, 0.),
        CadMirrorPlane::Face { normal, distance_m } => {
            (DVec3::from_array(normal.vector()), distance_m)
        }
    };
    let axis = DQuat::from_array(pose.rotation) * axis;
    let plane = DVec3::from_array(pose.position) + axis * distance;
    (origin - axis * (origin - plane).dot(axis), axis)
}

fn paint_saved_reference(
    ui: &mut egui::Ui,
    editor: &Editor,
    task: &Task,
    origin: DVec3,
    pose: crate::source::Pose,
) {
    let painter = ui.painter_at(editor.canvas);
    let stroke = egui::Stroke::new(1.5, super::theme::ACCENT.color().gamma_multiply(0.85));
    let radius = f64::from(editor.view.distance) * 0.045;
    let project = |point| crate::workbench::spatial::project(editor, point);
    match task.kind {
        Kind::Circular if task.circular_axis.picked.is_none() => {
            let (center, axis) = rotation_reference(task, origin, pose);
            if let [Some(start), Some(end)] =
                [center - axis * radius, center + axis * radius].map(project)
            {
                painter.line_segment([start, end], stroke);
            }
            if let Some(center) = project(center) {
                painter.circle_filled(center, 2.5, stroke.color);
            }
        }
        Kind::Mirror if task.mirror_plane.picked.is_none() => {
            let (center, normal) = mirror_reference(task, origin, pose);
            let (u, v) = normal.any_orthonormal_pair();
            let points = [u, v, -u, -v, u]
                .map(|offset| center + offset * radius)
                .map(project);
            if let [Some(a), Some(b), Some(c), Some(d), Some(e)] = points {
                painter.line(vec![a, b, c, d, e], stroke);
            }
        }
        _ => {}
    }
}

fn metres(input: &LengthInput, parameters: &std::collections::BTreeMap<String, f64>) -> f64 {
    input
        .parse(parameters)
        .map_or(INITIAL_SPACING, |length| length.metres())
}

fn pointed(ui: &egui::Ui, rect: egui::Rect) -> bool {
    ui.input(|input| {
        input
            .pointer
            .interact_pos()
            .is_some_and(|point| rect.contains(point))
    })
}

fn turn(axis: DVec3, degrees: f64, radial: DVec3) -> DVec3 {
    DQuat::from_axis_angle(axis, degrees.to_radians()) * radial
}

fn paint_positions(ui: &egui::Ui, editor: &Editor, positions: impl IntoIterator<Item = DVec3>) {
    let paint = ui.painter_at(editor.canvas);
    let stroke = egui::Stroke::new(1.5, super::theme::ACCENT.color());
    for point in positions {
        if let Some(at) = crate::workbench::spatial::project(editor, point)
            && editor.canvas.contains(at)
        {
            paint.circle_filled(at, 5., super::theme::VIEWPORT_SURFACE.color());
            paint.circle_stroke(at, 5., stroke);
        }
    }
}
