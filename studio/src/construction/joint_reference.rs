//! Choose a point or normal directly on either joint body.
use super::{Fields, JointForm, JointKind};
use crate::{app::Editor, viewport};
use bevy::math::DVec3;
use bevy_egui::egui;

#[derive(Clone, Copy)]
enum Pick {
    Point,
    Face,
}

struct Reference {
    origin: [f64; 3],
    axis: Option<[f64; 3]>,
    label: String,
}

impl Reference {
    fn point(origin: [f64; 3], label: impl Into<String>) -> Self {
        Self {
            origin,
            axis: None,
            label: label.into(),
        }
    }

    fn direction(origin: [f64; 3], axis: [f64; 3], label: impl Into<String>) -> Self {
        Self {
            origin,
            axis: Some(axis),
            label: label.into(),
        }
    }

    fn apply(self, form: &mut JointForm) {
        for (index, value) in self.origin.into_iter().enumerate() {
            set(
                &mut form.fields,
                &format!("construction.anchor{index}@"),
                "m",
                value,
            );
        }
        if let Some(axis) = self.axis {
            for (index, value) in axis.into_iter().enumerate() {
                set(
                    &mut form.fields,
                    &format!("construction.axis{index}@"),
                    "",
                    value,
                );
            }
            form.axis_confirmed = true;
        }
        form.preview_motion = None;
        form.motion_drag = Default::default();
        form.reference.label = Some(self.label);
        form.reference.cancel_pick();
    }
}

fn set(fields: &mut Fields, prefix: &str, unit: &str, value: f64) {
    fields.values.retain(|key, _| !key.starts_with(prefix));
    fields.originals.retain(|key, _| !key.starts_with(prefix));
    fields.baselines.retain(|key, _| !key.starts_with(prefix));
    fields.invalid.retain(|key| !key.starts_with(prefix));
    fields.dirty.retain(|key| !key.starts_with(prefix));
    fields.unreviewed.retain(|key| !key.starts_with(prefix));
    fields
        .values
        .insert(format!("{prefix}{unit}"), value.to_string());
}

#[derive(Default)]
pub(super) struct State {
    picking: Option<Pick>,
    label: Option<String>,
    error: Option<String>,
}

impl State {
    fn cancel_pick(&mut self) {
        self.picking = None;
        self.error = None;
    }

    pub(super) fn picking(&self) -> bool {
        self.picking.is_some()
    }

    pub(super) fn use_coordinates(&mut self) {
        self.label = Some("Coordinates".into());
    }
}

pub(super) fn controls(ui: &mut egui::Ui, form: &mut JointForm) {
    let mut reference = None;
    let mut pick = None;
    let default_anchor = if form.align {
        "Alignment point"
    } else {
        "Current placement"
    };
    ui.horizontal_wrapped(|ui| {
        ui.label("Anchor");
        egui::ComboBox::from_id_salt("joint-anchor-reference")
            .selected_text(form.reference.label.as_deref().unwrap_or(default_anchor))
            .show_ui(ui, |ui| {
                if ui.button("Point on surface…").clicked() {
                    pick = Some(Pick::Point);
                }
                if form.kind != JointKind::Fixed && ui.button("Surface normal…").clicked() {
                    pick = Some(Pick::Face);
                }
                if ui.button("Component origin").clicked() {
                    reference = Some(Reference::point([0.; 3], "Component origin"));
                }
            });
    });
    if let Some(pick) = pick {
        form.reference.cancel_pick();
        form.reference.picking = Some(pick);
        form.preview_motion = None;
        form.motion_drag = Default::default();
    }
    if let Some(reference) = reference {
        reference.apply(form);
    }
    if let Some(pick) = form.reference.picking {
        ui.horizontal_wrapped(|ui| {
            ui.weak(match pick {
                Pick::Point => "Choose a point on either body.",
                Pick::Face => "Pick the surface perpendicular to the joint axis.",
            });
            if ui.button("Cancel Pick").clicked() {
                form.reference.cancel_pick();
            }
        });
    }
    if let Some(error) = &form.reference.error {
        ui.colored_label(crate::ui::theme::ERROR.color(), error);
    }
}

pub(crate) fn canvas(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    response: &egui::Response,
    enabled: bool,
) -> bool {
    let Some(pick) = editor
        .construction
        .joint
        .as_ref()
        .and_then(|form| form.reference.picking)
    else {
        return false;
    };
    let mut form = editor.construction.joint.take().unwrap();
    if editor.active.as_ref() != Some(&form.source)
        || editor
            .document()
            .is_none_or(|document| document.digest() != form.revision)
        || (!egui::Popup::is_any_open(ui.ctx())
            && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)))
    {
        form.reference.cancel_pick();
    } else if enabled && let Some(cursor) = response.hover_pos() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
        let surface = viewport::surface(editor, cursor)
            .filter(|hit| hit.id == form.a.id || hit.id == form.b.id);
        if let Some(surface) = &surface
            && let Some(point) =
                crate::workbench::spatial::project(editor, DVec3::from_array(surface.position))
        {
            ui.painter().circle_stroke(
                point,
                6.,
                egui::Stroke::new(1.7, crate::ui::theme::ACCENT.color()),
            );
        }
        if response.clicked() && !ui.input(|input| input.modifiers.alt) {
            if let Some(hit) = surface {
                let reference = match pick {
                    Pick::Point => Reference::point(hit.position, "Surface point"),
                    Pick::Face => Reference::direction(hit.position, hit.normal, "Surface normal"),
                };
                reference.apply(&mut form);
            } else {
                form.reference.error = Some("Choose a surface on either joint body.".into());
            }
        }
    }
    editor.construction.joint = Some(form);
    true
}
