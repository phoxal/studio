//! Direct cylinder placement on the construction plane or a visible Solid face.

use super::{DQuat, DVec3, Editor, Geometry, Pose, Solid, egui, theme, widgets};
use crate::{camera, viewport, workbench::spatial};

const MIN_LENGTH: f64 = 1e-6;
const MAX_LENGTH: f64 = 1e3;

#[derive(Clone, Copy)]
struct Anchor {
    point: DVec3,
    normal: DVec3,
    snapped: bool,
}

#[derive(Default)]
pub(super) struct Cylinder {
    anchor: Option<Anchor>,
    fields: [String; 2],
    focused_dimension: Option<usize>,
    handles: [super::cad_canvas::Drag; 2],
}

impl Cylinder {
    pub(super) fn prompt(&self) -> &'static str {
        if self.anchor.is_some() {
            "Drag radius or length · Tab for exact input · Return to create"
        } else {
            "Pick a face or plane point · Esc to cancel"
        }
    }
}

pub(super) fn initial_extent(editor: &Editor) -> f64 {
    let bodies = viewport::bodies(editor);
    let extent = bodies
        .iter()
        .filter_map(|body| viewport::body_bounds(editor, body))
        .map(|(low, high)| (DVec3::from_array(high) - DVec3::from_array(low)).max_element())
        .fold(0., f64::max);
    if extent > 0. {
        (extent * 0.2).clamp(0.0001, 100.)
    } else {
        0.02
    }
}

fn placement(editor: &Editor, pointer: egui::Pos2) -> Option<Anchor> {
    if let Some(hit) = viewport::surface(editor, pointer)
        && let Some(body) = viewport::bodies(editor)
            .into_iter()
            .find(|body| body.address == hit.body)
    {
        let normal = DVec3::from_array(hit.normal).try_normalize()?;
        let point = DVec3::from_array(hit.position);
        let mut anchor = Anchor {
            point,
            normal,
            snapped: false,
        };
        if let Some((low, high)) = viewport::body_bounds(editor, &body) {
            let local_center = (DVec3::from_array(low) + DVec3::from_array(high)) * 0.5;
            let center = DVec3::from_array(body.pose.position)
                + DQuat::from_array(body.pose.rotation) * local_center;
            let candidate = center + normal * (point - center).dot(normal);
            if let Some(screen) = spatial::project(editor, candidate)
                && screen.distance(pointer) <= 24.
                && let Some(proof) = viewport::surface(editor, screen)
                && proof.body == hit.body
                && DVec3::from_array(proof.normal).dot(normal) > 0.999
                && (DVec3::from_array(proof.position) - candidate).length() < 1e-5
            {
                anchor.point = candidate;
                anchor.snapped = true;
            }
        }
        return Some(anchor);
    }
    let (origin, ray) = editor.view.ray(editor.canvas, pointer);
    let origin = DVec3::from_array(camera::canonical(origin));
    let ray = DVec3::from_array(camera::canonical(ray));
    if ray.z.abs() < 1e-9 {
        return None;
    }
    let distance = -origin.z / ray.z;
    (distance >= 0.).then(|| Anchor {
        point: origin + ray * distance,
        normal: DVec3::Z,
        snapped: false,
    })
}

fn position(solid: &mut Solid, anchor: Anchor, radius: f64, length: f64) {
    solid.geometry = Geometry::Cylinder { radius, length };
    solid.pose = Pose {
        position: (anchor.point + anchor.normal * length * 0.5).to_array(),
        rotation: DQuat::from_rotation_arc(DVec3::Z, anchor.normal).to_array(),
    };
}

pub(crate) fn canvas(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    canvas: &egui::Response,
    enabled: bool,
) -> bool {
    let Some(mut task) = editor.construction.cylinder.take() else {
        return false;
    };
    let Some(mut solid) = editor.construction.placing.clone() else {
        return false;
    };
    let Geometry::Cylinder { radius, length } = solid.geometry else {
        return false;
    };
    let ctx = ui.ctx().clone();
    let mut accept = false;
    let mut cancel = enabled
        && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
    if let Some(anchor) = task.anchor {
        let (unit, factor) = super::length_display(editor);
        let mut spec = widgets::numeric::Spec::for_geometry(&ctx, unit, 0.1);
        spec.show_unit = true;
        spec.hard_range = Some(MIN_LENGTH / factor..=MAX_LENGTH / factor);
        let frame = DQuat::from_array(solid.pose.rotation);
        let center = anchor.point + anchor.normal * length;
        let radial = [DVec3::X, DVec3::Y, DVec3::NEG_X, DVec3::NEG_Y]
            .into_iter()
            .map(|axis| frame * axis)
            .filter_map(|axis| Some((axis, spatial::project(editor, center + radius * axis)?)))
            .max_by(|(_, a), (_, b)| a.x.total_cmp(&b.x));
        if let Some(tip) = spatial::project(editor, center)
            && let Some((radial, _)) = radial
        {
            for (index, (origin, direction, value, label)) in [
                (center, radial, radius, "Drag radius"),
                (anchor.point, anchor.normal, length, "Drag length"),
            ]
            .into_iter()
            .enumerate()
            {
                let (_, changed, _) = super::cad_canvas::length_handle(
                    ui,
                    editor,
                    (origin, direction),
                    &mut task.handles[index],
                    super::cad_canvas::Control {
                        id: canvas.id.with(("cylinder-handle", index)),
                        label,
                        value,
                        range: MIN_LENGTH..=MAX_LENGTH,
                        enabled,
                    },
                );
                if let Some(changed) = changed {
                    task.fields[index] = (changed / factor).to_string();
                }
            }
            let safe = crate::workbench::design_overlay::frame_rect(editor).shrink(10.);
            let offset = egui::vec2(24., 26.);
            let min = safe.min;
            let max = (safe.max - egui::vec2(218., 128.)).max(min);
            let at = (tip + offset).clamp(min, max);
            let (field_accept, field_cancel) =
                egui::Area::new(canvas.id.with("cylinder-dimensions"))
                    .fixed_pos(at)
                    .constrain(false)
                    .order(egui::Order::Foreground)
                    .enabled(enabled || ctx.text_edit_focused())
                    .show(&ctx, |ui| {
                        widgets::surface::Surface::Floating
                            .frame()
                            .inner_margin(8.)
                            .show(ui, |ui| {
                                let ids = [
                                    canvas.id.with("cylinder-radius"),
                                    canvas.id.with("cylinder-length"),
                                ];
                                let modifiers = ui.input(|input| input.modifiers);
                                if !modifiers.command
                                    && !modifiers.alt
                                    && ui.input_mut(|input| {
                                        input.consume_key(modifiers, egui::Key::Tab)
                                    })
                                {
                                    let index = task
                                        .focused_dimension
                                        .map_or(usize::from(modifiers.shift), |index| 1 - index);
                                    ui.memory_mut(|memory| {
                                        memory.move_focus(egui::FocusDirection::None);
                                        memory.request_focus(ids[index]);
                                    });
                                }
                                let mut cancel = false;
                                let mut apply = false;
                                for (index, label) in ["Radius", "Length"].into_iter().enumerate() {
                                    ui.horizontal(|ui| {
                                        ui.add_sized([44., 22.], egui::Label::new(label));
                                        let edit = widgets::numeric::show(
                                            ui,
                                            ids[index],
                                            label,
                                            None,
                                            &mut task.fields[index],
                                            &spec,
                                            104.,
                                        );
                                        apply |= edit.apply && !edit.drag_stopped;
                                        cancel |= edit.cancel;
                                    });
                                }
                                task.focused_dimension = ui.memory(|memory| {
                                    let focused = memory.focused();
                                    ids.iter().position(|id| Some(*id) == focused)
                                });
                                if let Some(index) = task.focused_dimension {
                                    ui.memory_mut(|memory| {
                                        memory.set_focus_lock_filter(
                                            ids[index],
                                            egui::EventFilter {
                                                tab: true,
                                                ..Default::default()
                                            },
                                        )
                                    });
                                }
                                let valid =
                                    task.fields.iter().all(|field| spec.parse(field).is_ok());
                                let actions =
                                    super::cad_task::actions(ui, "Create Cylinder", valid);
                                (actions.accept || apply, actions.cancel || cancel)
                            })
                            .inner
                    })
                    .inner;
            cancel |= field_cancel;
            accept = field_accept
                || (enabled
                    && ctx.input_mut(|input| {
                        input.consume_key(egui::Modifiers::NONE, egui::Key::Enter)
                    }));
        }
        let dimensions = [spec.parse(&task.fields[0]), spec.parse(&task.fields[1])];
        if let [Ok(radius), Ok(length)] = dimensions {
            position(&mut solid, anchor, radius * factor, length * factor);
        } else {
            accept = false;
        }
    } else if enabled {
        let anchor = canvas
            .hover_pos()
            .and_then(|pointer| placement(editor, pointer))
            .or_else(|| {
                ctx.input(|input| input.key_pressed(egui::Key::Enter))
                    .then_some(Anchor {
                        point: DVec3::ZERO,
                        normal: DVec3::Z,
                        snapped: false,
                    })
            });
        if let Some(anchor) = anchor {
            position(&mut solid, anchor, radius, length);
            if let Some(point) = spatial::project(editor, anchor.point) {
                ui.painter()
                    .circle_stroke(point, 6., egui::Stroke::new(2., theme::ACCENT.color()));
                if anchor.snapped {
                    ui.painter().text(
                        point + egui::vec2(12., -12.),
                        egui::Align2::LEFT_CENTER,
                        "Face center",
                        egui::FontId::proportional(12.),
                        theme::TEXT.color(),
                    );
                }
            }
            if (canvas.clicked() && !ctx.input(|input| input.modifiers.alt))
                || ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Enter))
            {
                task.anchor = Some(anchor);
                let factor = super::length_display(editor).1;
                task.fields = [radius, length]
                    .map(|value| crate::ui::quantity::compact_trimmed(value / factor, 8));
            }
        }
    }
    if cancel {
        super::cancel_placement(editor);
    } else {
        if editor.construction.placing.as_ref() != Some(&solid) {
            editor.construction.placing = Some(solid);
            editor.revision = editor.revision.wrapping_add(1);
        }
        if accept {
            super::accept_placement(editor);
        } else {
            editor.construction.cylinder = Some(task);
        }
    }
    true
}

pub(super) struct Duplicate {
    pub(super) label: String,
    origin: DVec3,
    offsets: [String; 3],
    handles: [super::cad_canvas::Drag; 3],
}

impl Duplicate {
    pub(super) fn new(label: String, pose: Pose) -> Self {
        Self {
            label,
            origin: DVec3::from_array(pose.position),
            offsets: ["0".into(), "0".into(), "0".into()],
            handles: Default::default(),
        }
    }
}

pub(crate) fn duplicate_canvas(ui: &mut egui::Ui, editor: &mut Editor, enabled: bool) -> bool {
    let Some(mut draft) = editor.construction.duplicate.take() else {
        return false;
    };
    let Some(mut solid) = editor.construction.placing.clone() else {
        return false;
    };
    let (unit, factor) = super::length_display(editor);
    let ctx = ui.ctx().clone();
    let mut spec = widgets::numeric::Spec::for_geometry(&ctx, unit, 0.1);
    spec.show_unit = true;
    spec.hard_range = Some(-1e3 / factor..=1e3 / factor);
    let mut actions = super::cad_task::Actions {
        accept: false,
        cancel: false,
    };
    let mut keyboard_submit = false;
    let mut keyboard_cancel = false;
    let origin = DVec3::from_array(solid.pose.position);
    let start = (f64::from(editor.view.distance) * 0.06).clamp(1e-5, 1.);
    for (index, (axis, label)) in [
        (DVec3::X, "Move copy on X"),
        (DVec3::Y, "Move copy on Y"),
        (DVec3::Z, "Move copy on Z"),
    ]
    .into_iter()
    .enumerate()
    {
        let value = spec.parse(&draft.offsets[index]).unwrap_or(0.) * factor;
        if let (_, Some(next), _) = super::cad_canvas::length_handle(
            ui,
            editor,
            (
                draft.origin + (origin - draft.origin).reject_from_normalized(axis),
                axis,
            ),
            &mut draft.handles[index],
            super::cad_canvas::Control {
                id: egui::Id::new(("duplicate-translation", index)),
                label,
                value: value + start,
                range: -1e3 + start..=1e3 + start,
                enabled,
            },
        ) {
            draft.offsets[index] = ((next - start) / factor).to_string();
        }
    }
    let anchor = spatial::project(editor, origin);
    super::cad_canvas::anchored(
        ui,
        editor,
        "duplicate-offsets",
        anchor,
        egui::vec2(270., 158.),
        |ui| {
            ui.strong("Duplicate and move");
            for (index, (axis, label)) in [("X", "Offset X"), ("Y", "Offset Y"), ("Z", "Offset Z")]
                .into_iter()
                .enumerate()
            {
                let color = theme::AXES[index];
                let edit = widgets::numeric::show(
                    ui,
                    egui::Id::new(("duplicate-offset", index)),
                    label,
                    Some((axis, color)),
                    &mut draft.offsets[index],
                    &spec,
                    112.,
                );
                keyboard_submit |= edit.apply && !edit.drag_stopped;
                keyboard_cancel |= edit.cancel;
            }
            let valid = draft.offsets.iter().all(|value| spec.parse(value).is_ok());
            actions = super::cad_task::actions(ui, "Create copy", valid);
        },
    );
    let cancel = actions.cancel
        || keyboard_cancel
        || ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
    if cancel {
        super::cancel_placement(editor);
        return true;
    }
    let offsets = draft.offsets.each_ref().map(|value| spec.parse(value));
    let accept = actions.accept
        || keyboard_submit
        || ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
    if let [Ok(x), Ok(y), Ok(z)] = offsets {
        solid.pose.position = (draft.origin + DVec3::new(x, y, z) * factor).to_array();
        if editor.construction.placing.as_ref() != Some(&solid) {
            editor.construction.placing = Some(solid);
            editor.revision = editor.revision.wrapping_add(1);
        }
        if accept {
            editor.construction.duplicate = Some(draft);
            super::accept_placement(editor);
            return true;
        }
    }
    editor.construction.duplicate = Some(draft);
    true
}
