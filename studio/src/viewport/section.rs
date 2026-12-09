//! Transient viewport-only Section Analysis in the current Design frame.
mod cut;

use super::Editor;
use crate::{
    assets::PlanarFace,
    preparation::Job,
    source::{CadPlane, Pose},
    ui::{icons::Icon, quantity, theme, widgets},
};
use bevy::{
    math::{DQuat, DVec3},
    prelude::Transform,
};
use bevy_egui::egui;
use cut::Plane;
use phoxal::model::identity::{InstanceId, SourceDigest};
use serde::{Serialize, Serializer};
use std::{path::PathBuf, sync::atomic::AtomicBool};

pub(super) use cut::{Cut, Surface};

#[derive(Clone, Copy)]
enum Datum {
    Principal(CadPlane),
    Face(Plane),
}

impl Datum {
    fn from_face(face: Pose) -> Self {
        Self::Face(Plane {
            origin: DVec3::from_array(face.position),
            normal: DQuat::from_array(face.rotation).normalize() * DVec3::Z,
        })
    }

    fn label(self) -> &'static str {
        match self {
            Self::Principal(CadPlane::Xy) => "XY Plane",
            Self::Principal(CadPlane::Xz) => "XZ Plane",
            Self::Principal(CadPlane::Yz) => "YZ Plane",
            Self::Face(_) => "Planar Face",
        }
    }

    fn plane(self) -> Plane {
        let normal = match self {
            Self::Principal(CadPlane::Xy) => DVec3::Z,
            Self::Principal(CadPlane::Xz) => DVec3::Y,
            Self::Principal(CadPlane::Yz) => DVec3::X,
            Self::Face(plane) => return plane,
        };
        Plane {
            origin: DVec3::ZERO,
            normal,
        }
    }
}

#[derive(Serialize)]
pub(crate) struct SavedSection {
    pub plane: SavedPlane,
    pub offset_mm: Option<f64>,
    pub flipped: bool,
}

#[derive(Serialize)]
#[serde(untagged)]
pub(crate) enum SavedPlane {
    Principal(#[serde(serialize_with = "serialize_plane")] CadPlane),
    Face(SavedFace),
}

#[derive(Serialize)]
pub(crate) struct SavedFace {
    solid: String,
    ray_origin_m: [f64; 3],
    ray_direction: [f64; 3],
    root_plane: Option<FacePlane>,
}

#[derive(Serialize)]
struct FacePlane {
    origin_m: [f64; 3],
    normal: [f64; 3],
}

fn serialize_plane<S: Serializer>(plane: &CadPlane, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(plane.name())
}

impl SavedFace {
    pub(crate) fn new(solid: String, ray_origin_m: [f64; 3], ray_direction: [f64; 3]) -> Self {
        Self {
            solid,
            ray_origin_m,
            ray_direction,
            root_plane: None,
        }
    }

    fn resolve(&mut self, editor: &Editor, cancel: &AtomicBool) -> Result<Datum, String> {
        let body = super::bodies(editor)
            .into_iter()
            .find(|body| body.address.to_string() == self.solid)
            .ok_or_else(|| {
                format!(
                    "Unknown Solid {:?}. Use its occurrence path and Solid ID.",
                    self.solid
                )
            })?;
        let asset = body
            .asset
            .as_ref()
            .and_then(|key| super::asset(editor, key));
        let rotation = DQuat::from_array(body.pose.rotation).normalize();
        let origin = crate::mechanics::point(body.pose, self.ray_origin_m);
        let direction = (rotation * DVec3::from_array(self.ray_direction)).to_array();
        let face = crate::assets::pick_planar_face(
            &body.geometry,
            asset.map(AsRef::as_ref),
            body.pose,
            origin,
            direction,
            10.,
            cancel,
        )
        .map_err(|error| format!("{}: {error}", self.solid))?;
        let datum = Datum::from_face(face);
        let plane = datum.plane();
        self.root_plane = Some(FacePlane {
            origin_m: plane.origin.to_array(),
            normal: plane.normal.to_array(),
        });
        Ok(datum)
    }
}

impl SavedSection {
    pub(super) fn configure(
        &mut self,
        editor: &mut Editor,
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        if self.offset_mm.is_some_and(|offset| !offset.is_finite()) {
            return Err("The section offset must be a finite number of millimetres.".into());
        }
        if !available(editor) {
            return Err("Section rendering requires a saved Component or System.".into());
        }
        let datum = match &mut self.plane {
            SavedPlane::Principal(plane) => Datum::Principal(*plane),
            SavedPlane::Face(face) => face.resolve(editor, cancel)?,
        };
        let offset_mm = self.offset_mm.unwrap_or_else(|| match datum {
            Datum::Principal(_) => first_offset(editor, datum) * 1000.,
            Datum::Face(_) => 0.,
        });
        if !open(editor, datum, offset_mm * 0.001, self.flipped) {
            return Err("Section rendering requires a saved Component or System.".into());
        }
        self.offset_mm = Some(offset_mm);
        Ok(())
    }
}

pub(crate) struct State {
    root: PathBuf,
    owner: PathBuf,
    occurrence: Vec<InstanceId>,
    datum: Datum,
    offset: f64,
    flipped: bool,
    editing: String,
    unit: &'static str,
    unit_scale: f64,
    picking: bool,
    pending: Option<(SourceDigest, Job<PlanarFace>)>,
    face_revision: Option<(u64, SourceDigest)>,
    message: Option<String>,
    drag: Option<Drag>,
    scrub_start: Option<f64>,
}

struct Drag {
    offset: f64,
    previous: egui::Pos2,
    direction: egui::Vec2,
    metres_per_point: f64,
}

impl State {
    fn plane(&self) -> Plane {
        let mut plane = self.datum.plane();
        plane.origin += plane.normal * self.offset;
        if self.flipped {
            plane.normal = -plane.normal;
        }
        plane
    }

    fn set_offset(&mut self, offset: f64) {
        self.offset = offset;
        self.editing = (self.offset / self.unit_scale).to_string();
    }

    fn set_datum(&mut self, datum: Datum) {
        self.datum = datum;
        self.set_offset(0.);
        self.picking = false;
        self.pending = None;
        self.face_revision = None;
        self.message = None;
        self.drag = None;
        self.scrub_start = None;
    }
}

pub(crate) fn available(editor: &Editor) -> bool {
    !editor.navigation_has_edit()
        && !editor.view.collision_only
        && super::measurement::available(editor)
}

pub(crate) fn active(editor: &Editor) -> bool {
    editor.section.as_ref().is_some_and(|state| {
        available(editor)
            && !editor.edit_in_progress()
            && editor
                .resolved
                .as_ref()
                .is_some_and(|root| root.entry == state.root)
            && editor.active.as_ref() == Some(&state.owner)
            && editor.occurrence == state.occurrence
    })
}

pub(crate) fn begin(editor: &mut Editor) {
    let datum = Datum::Principal(CadPlane::Xy);
    open(editor, datum, first_offset(editor, datum), false);
}

fn open(editor: &mut Editor, datum: Datum, offset: f64, flipped: bool) -> bool {
    if available(editor)
        && !editor.edit_in_progress()
        && let (Some(root), Some(owner)) = (&editor.resolved, &editor.active)
    {
        editor.section = Some(State {
            root: root.entry.clone(),
            owner: owner.clone(),
            occurrence: editor.occurrence.clone(),
            datum,
            offset,
            flipped,
            editing: (offset * 1000.).to_string(),
            unit: "mm",
            unit_scale: 0.001,
            picking: false,
            pending: None,
            face_revision: None,
            message: None,
            drag: None,
            scrub_start: None,
        });
        super::measurement::cancel(editor);
        true
    } else {
        false
    }
}

fn first_offset(editor: &Editor, datum: Datum) -> f64 {
    let bodies = super::bodies(editor);
    let Some(points) = super::frame_points(editor, &super::FrameTarget::All, &bodies) else {
        return 0.;
    };
    let normal = render_axes(datum.plane().normal);
    let (low, high) = points
        .into_iter()
        .map(|point| point.as_dvec3().dot(normal))
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), point| {
            (low.min(point), high.max(point))
        });
    if !low.is_finite() || !high.is_finite() {
        return 0.;
    }
    let tolerance = (high - low) * f64::from(f32::EPSILON) * 4.;
    if low >= -tolerance || high <= tolerance {
        low.midpoint(high)
    } else {
        0.
    }
}

pub(crate) fn close(editor: &mut Editor) -> bool {
    editor.section.take().is_some()
}

pub(crate) fn escape(editor: &mut Editor) -> bool {
    if let Some(state) = &mut editor.section
        && state.picking
    {
        state.picking = false;
        state.pending = None;
        state.message = None;
        true
    } else {
        close(editor)
    }
}

pub(crate) fn poll(editor: &mut Editor) {
    if !active(editor) {
        close(editor);
        return;
    }
    let Some(mut state) = editor.section.take() else {
        return;
    };
    if let Some((checked, digest)) = &mut state.face_revision
        && *checked != editor.revision
    {
        if !editor
            .authoring_digest()
            .is_ok_and(|value| value == *digest)
        {
            return;
        }
        *checked = editor.revision;
    }
    if let Some((revision, job)) = &mut state.pending
        && let Some(result) = job.poll()
    {
        if editor
            .authoring_digest()
            .is_ok_and(|value| value == *revision)
        {
            match result {
                Ok(face) => {
                    let digest = *revision;
                    state.set_datum(Datum::from_face(face.plane));
                    state.face_revision = Some((editor.revision, digest));
                }
                Err(_) => state.message = Some("Choose a flat face on exact CAD geometry.".into()),
            }
        } else {
            state.message = Some("Geometry changed. Pick the face again.".into());
        }
        state.pending = None;
    }
    editor.section = Some(state);
}

pub(crate) fn pick(editor: &mut Editor, response: &egui::Response) {
    if !editor
        .section
        .as_ref()
        .is_some_and(|state| state.picking && state.pending.is_none())
        || !response.clicked()
        || crate::ui::click_modifiers(&response.ctx, response).alt
    {
        return;
    }
    let Some(pointer) = response.interact_pointer_pos() else {
        return;
    };
    let pick = (|| {
        let surface =
            super::alignment_surface(editor, pointer)?.ok_or("No face here. Click a flat face.")?;
        Ok::<_, String>((editor.authoring_digest()?, surface.plane()))
    })();
    let state = editor.section.as_mut().expect("active Section Analysis");
    match pick {
        Ok(job) => {
            state.pending = Some(job);
            state.message = None;
        }
        Err(error) => state.message = Some(error),
    }
}

// Use the same axis mapping as camera::point, keeping section distance in double precision.
fn render_axes(point: DVec3) -> DVec3 {
    DVec3::new(-point.y, point.z, -point.x)
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Projection(Plane);

pub(super) fn projection(editor: &Editor) -> Option<Projection> {
    if let Some(frame) = crate::construction::sketch::slice_plane(editor) {
        let plane = Datum::from_face(frame).plane();
        return Some(Projection(Plane {
            origin: render_axes(plane.origin),
            normal: render_axes(plane.normal),
        }));
    }
    let section = editor.section.as_ref()?;
    if section.picking || !active(editor) {
        return None;
    }
    let plane = section.plane();
    Some(Projection(Plane {
        origin: render_axes(plane.origin),
        normal: render_axes(plane.normal),
    }))
}

impl Projection {
    pub(super) fn cut(self, transform: Transform, span: f64) -> Cut {
        Cut::new(self.0, transform, span)
    }
}

pub(crate) fn toolbar_height(editor: &Editor, width: f32) -> f32 {
    let narrow = width < 410.;
    let notice = editor
        .section
        .as_ref()
        .is_some_and(|section| section.picking);
    40. + f32::from(narrow) * 34. + f32::from(notice) * 34.
}

pub(crate) fn toolbar(ui: &mut egui::Ui, editor: &mut Editor, width: f32) {
    let Some(state) = &mut editor.section else {
        return;
    };
    let mut done = false;
    let mut plane = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.;
        ui.label(egui::RichText::new("Section Analysis").strong());
        if width >= 410. {
            controls(ui, state, &mut plane);
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            done = widgets::button::icon_action(
                ui,
                Icon::Close,
                "Close",
                widgets::Action::Ordinary,
                true,
            )
            .on_hover_text("Close Section Analysis (Esc)")
            .clicked();
        });
    });
    if width < 410. {
        ui.horizontal(|ui| controls(ui, state, &mut plane));
    }
    if state.picking {
        ui.horizontal(|ui| {
            let label = if state.pending.is_some() {
                ui.spinner();
                "Checking face…"
            } else {
                state
                    .message
                    .as_deref()
                    .unwrap_or("Click a flat face in the viewport.")
            };
            let mut text = egui::RichText::new(label).color(theme::SECONDARY.color());
            if state.message.is_some() {
                text = text.color(theme::WARNING.color());
            }
            ui.add(egui::Label::new(text).truncate());
            if widgets::action(ui, "Cancel", widgets::Action::Ordinary, true).clicked() {
                state.picking = false;
                state.pending = None;
                state.message = None;
            }
        });
    }
    if done {
        close(editor);
    } else if let Some(datum) = plane {
        let offset = first_offset(editor, datum);
        let state = editor.section.as_mut().expect("active Section Analysis");
        state.set_datum(datum);
        state.set_offset(offset);
    }
}

fn controls(ui: &mut egui::Ui, state: &mut State, selected_plane: &mut Option<Datum>) {
    let label = if state.picking {
        "Pick Face"
    } else {
        state.datum.label()
    };
    egui::ComboBox::from_id_salt("section-datum")
        .selected_text(label)
        .width(91.)
        .show_ui(ui, |ui| {
            for plane in [CadPlane::Xy, CadPlane::Xz, CadPlane::Yz] {
                let datum = Datum::Principal(plane);
                if ui
                    .selectable_label(
                        !state.picking && state.datum.label() == datum.label(),
                        datum.label(),
                    )
                    .clicked()
                {
                    *selected_plane = Some(datum);
                    ui.close();
                }
            }
            ui.separator();
            if ui
                .selectable_label(state.picking, "Pick Planar Face")
                .clicked()
            {
                state.picking = true;
                state.drag = None;
                state.message = None;
                ui.close();
            }
        })
        .response
        .on_hover_text("Section plane");
    let (unit, scale) = quantity::preferred(ui.ctx(), "mm", 0.001);
    if state.unit != unit {
        state.unit = unit;
        state.unit_scale = scale;
        state.set_offset(state.offset);
    }
    ui.add_enabled_ui(!state.picking, |ui| {
        ui.label("Offset");
        let mut spec = widgets::numeric::Spec::for_geometry(ui.ctx(), unit, 0.001 / scale);
        spec.show_unit = true;
        let id = ui.id().with(("section-offset", state.datum.label()));
        let edit = widgets::numeric::show(
            ui,
            id,
            "Section offset",
            None,
            &mut state.editing,
            &spec,
            102.,
        );
        if edit.drag_started {
            state.scrub_start = Some(state.offset);
        }
        let lost_focus = edit
            .response
            .as_ref()
            .is_some_and(|field| field.lost_focus());
        if edit.cancel {
            let offset = state.scrub_start.take().unwrap_or(state.offset);
            state.set_offset(offset);
        } else if edit.apply || (edit.changed && edit.dragging) || lost_focus {
            if let Ok(value) = spec.parse(&state.editing) {
                state.set_offset(value * scale);
            } else if lost_focus {
                state.set_offset(state.offset);
            }
        }
        if edit.drag_stopped {
            state.scrub_start = None;
        }
        if ui
            .add(
                egui::Button::new("Flip")
                    .selected(state.flipped)
                    .min_size(widgets::button::action_size(ui, "Flip")),
            )
            .on_hover_text("Show the other side of the plane.")
            .clicked()
        {
            state.flipped = !state.flipped;
        }
    });
}

pub(crate) fn handle(ui: &mut egui::Ui, editor: &mut Editor, input: bool) -> bool {
    if !active(editor) {
        return false;
    }
    let state = editor.section.as_mut().expect("active Section Analysis");
    if state.picking {
        return false;
    }
    let dragging = advance_drag(ui, state);
    let plane = state.plane();
    let datum = state.datum.plane();
    let pivot = DVec3::from_array(editor.view.pivot);
    let anchor = pivot - plane.normal * (pivot - plane.origin).dot(plane.normal);
    let world_step = f64::from(editor.view.distance) * 0.10;
    let project =
        |point| crate::workbench::spatial::project_view(&editor.view, editor.canvas, point);
    let Some(center) = project(anchor) else {
        return dragging;
    };
    let Some(tip) = project(anchor + datum.normal * world_step) else {
        return dragging;
    };
    let delta = tip - center;
    let (direction, metres_per_point) = if delta.length() >= 8. {
        (delta.normalized(), world_step / f64::from(delta.length()))
    } else {
        (
            egui::Vec2::UP,
            world_step / f64::from(editor.canvas.height().max(1.) * 0.15),
        )
    };
    let tip = center + direction * delta.length().clamp(34., 58.);
    if !editor.canvas.shrink(16.).contains(tip) {
        return dragging;
    }
    let hit = egui::Rect::from_center_size(tip, egui::Vec2::splat(30.));
    let response = ui.interact(
        hit,
        egui::Id::new("section-offset-handle"),
        if input {
            egui::Sense::drag()
        } else {
            egui::Sense::hover()
        },
    );
    let response = response
        .on_hover_cursor(egui::CursorIcon::Grab)
        .on_hover_text("Drag to move the section plane. Hold Shift for fine adjustment.");
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, input, "Move section plane")
    });
    // The full canvas owns navigation. Hit-test the press here so it cannot also
    // capture a gesture that starts on the handle, even in a coalesced frame.
    if input && !dragging {
        let press = ui.input(|input| {
            input.events.iter().find_map(|event| match event {
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers,
                } if !modifiers.alt => Some(*pos),
                _ => None,
            })
        });
        if let Some(previous) = press.filter(|&position| {
            hit.contains(position) && ui.ctx().layer_id_at(position) == Some(ui.layer_id())
        }) {
            state.drag = Some(Drag {
                offset: state.offset,
                previous,
                direction,
                metres_per_point,
            });
            advance_drag(ui, state);
        }
    }
    let color = theme::ACCENT.color();
    let painter = ui.painter().with_clip_rect(editor.canvas);
    painter.line_segment([center, tip], egui::Stroke::new(2., color));
    painter.circle_filled(center, 3., color);
    painter.circle(
        tip,
        12.,
        theme::SURFACE.color(),
        egui::Stroke::new(1.5, color),
    );
    let arrow = 6. * direction;
    painter.arrow(tip - arrow, 2. * arrow, egui::Stroke::new(1.5, color));
    dragging || response.contains_pointer() || state.drag.is_some()
}

fn advance_drag(ui: &egui::Ui, state: &mut State) -> bool {
    let Some(mut drag) = state.drag.take() else {
        return false;
    };
    let (cancel, pointer, down, fine) = ui.input(|input| {
        (
            !input.focused || input.key_pressed(egui::Key::Escape),
            input.pointer.interact_pos(),
            input.pointer.primary_down(),
            if input.modifiers.shift { 0.1 } else { 1. },
        )
    });
    if cancel {
        state.set_offset(drag.offset);
        ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
    } else {
        if let Some(pointer) = pointer {
            let distance = f64::from((pointer - drag.previous).dot(drag.direction));
            let offset = state.offset + distance * drag.metres_per_point * fine;
            if offset.is_finite() {
                state.set_offset(offset);
            }
            drag.previous = pointer;
        }
        if down {
            state.drag = Some(drag);
        }
    }
    true
}
