//! Click or drag parts from the same shelf in a room and its robot editor.
use super::*;
use crate::{
    assembly_ui::{Chassis, Contact},
    library_ui::{
        self, Mode,
        devices::{self, Device},
    },
    scene_ui::{self, RoomPart},
    ui::annotations,
};
use phoxal::model::identity::{InstanceId, SourceDigest};
use std::sync::Arc;

mod sample;

#[derive(Clone, Copy)]
enum Part {
    Room(RoomPart),
    Device(Device),
}

struct Drag {
    part: Part,
    source: std::path::PathBuf,
    scope: Vec<InstanceId>,
    revision: SourceDigest,
}

enum Shelf {
    Room,
    Robot(Arc<[devices::Choice]>),
}

impl Shelf {
    fn available(ctx: &egui::Context, editor: &Editor) -> Option<Self> {
        if !editor.editable() {
            return None;
        }
        if scene::active(editor) {
            return (scene::authoring_setup(editor) && !scene::parts::welcome(ctx, editor))
                .then_some(Self::Room);
        }
        if !activity::design_active(editor) || !editor.document()?.can_include_components() {
            return None;
        }
        Chassis::for_robot(editor)?;
        Some(Self::Robot(devices::choices(ctx, editor)?))
    }

    fn header(&self, ui: &mut egui::Ui, editor: &mut Editor) {
        let (title, mode, tip) = match self {
            Self::Room => ("Quick add", Mode::AddToRoom, "Browse parts and robots."),
            Self::Robot(_) => (
                "Fit a device",
                Mode::AddComponent,
                "Browse all available parts.",
            ),
        };
        ui.separator();
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(title).font(ui::typography::semibold(13.)));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if widgets::button::status_link(ui, "Library…", theme::ACCENT.color(), tip)
                    .clicked()
                {
                    library_ui::open(editor, mode);
                }
            });
        });
    }

    fn show(&self, ui: &mut egui::Ui, editor: &mut Editor, first: bool) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.;
            let size = egui::vec2(
                (ui.available_width() - 8.) * 0.5,
                if first { 92. } else { 74. },
            );
            let mut item = |part: Part| {
                let response = part.tile(ui, size, first);
                if response.drag_started_by(egui::PointerButton::Primary)
                    && let (Some(source), Ok(revision)) =
                        (&editor.active, editor.authoring_digest())
                {
                    response.dnd_set_drag_payload(Drag {
                        part,
                        source: source.clone(),
                        scope: editor.occurrence.clone(),
                        revision,
                    });
                }
                if response.clicked() {
                    let result = match part {
                        Part::Room(part) => part.begin(editor),
                        Part::Device(device) => preview(ui.ctx(), editor, device, None),
                    };
                    if let Err(error) = result {
                        editor.fail(error);
                    }
                }
            };
            match self {
                Self::Room => [RoomPart::Box, RoomPart::Chassis]
                    .into_iter()
                    .for_each(|part| item(Part::Room(part))),
                Self::Robot(choices) => choices
                    .iter()
                    .for_each(|choice| item(Part::Device(choice.device))),
            }
        });
    }
}

pub(super) fn sidebar(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    tree: impl FnOnce(&mut egui::Ui, &mut Editor),
) {
    if ui.available_height() < 274. || ui.available_width() < 170. {
        return tree(ui, editor);
    }
    let Some(shelf) = Shelf::available(ui.ctx(), editor) else {
        return tree(ui, editor);
    };
    let size = egui::vec2(ui.available_width(), ui.available_height() - 148.);
    ui.allocate_ui(size, |ui| {
        ui.set_min_height(size.y);
        tree(ui, editor);
    });
    let (enabled, hint) = match shelf {
        Shelf::Room => (
            scene_ui::can_add_part(editor),
            "Drag to place · Click to preview",
        ),
        Shelf::Robot(_) => (
            !editor.edit_in_progress_except_occurrence_inspection(),
            "Drag to a face · Click to preview",
        ),
    };
    ui.add_enabled_ui(enabled, |ui| {
        shelf.header(ui, editor);
        shelf.show(ui, editor, false);
        ui.add_space(3.);
        ui.add(egui::Label::new(egui::RichText::new(hint).small().weak()).truncate());
    })
    .response
    .on_disabled_hover_text("Apply or cancel your changes to add a part.");
}

pub(super) fn first_parts(ui: &mut egui::Ui, editor: &mut Editor) {
    Shelf::Room.show(ui, editor, true);
}

impl Part {
    fn enabled(self, editor: &Editor) -> bool {
        match self {
            Self::Room(_) => scene_ui::can_add_part(editor),
            Self::Device(_) => {
                activity::design_active(editor)
                    && editor.editable()
                    && !editor.edit_in_progress_except_occurrence_inspection()
            }
        }
    }

    fn tile(self, ui: &mut egui::Ui, size: egui::Vec2, first: bool) -> egui::Response {
        let (title, action, detail, help) = match self {
            Self::Room(RoomPart::Box) => (
                "Box",
                "Add a box",
                "Place a box",
                "Drag onto the floor or click to choose the drop height.",
            ),
            Self::Room(RoomPart::Chassis) => (
                "Chassis",
                "Add a chassis",
                "Build a robot",
                "Place a chassis, then attach motors and sensors from the Library.",
            ),
            Self::Device(Device::Motor) => (
                "DDSM115",
                "Fit DDSM115 motor",
                "",
                "Drag the hub motor onto the chassis. Click to try a free side.",
            ),
            Self::Device(Device::Camera) => (
                "D435",
                "Fit D435 camera",
                "",
                "Drag the RealSense camera onto the chassis. Click to preview it on top.",
            ),
        };
        let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click_and_drag());
        response.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::WidgetType::Button,
                response.enabled(),
                if first { detail } else { action },
            )
        });
        let active = response.hovered() || response.is_pointer_button_down_on();
        let (fill, edge) = if active {
            (theme::SELECTED, theme::ACCENT)
        } else {
            (theme::CANVAS, theme::DIVIDER)
        };
        ui.painter().rect(
            rect,
            8,
            fill.color(),
            egui::Stroke::new(1., edge.color()),
            egui::StrokeKind::Inside,
        );
        sample::paint(
            ui,
            rect.center() - egui::vec2(0., 10.),
            self,
            if first { 1.15 } else { 1. },
        );
        ui.painter().text(
            rect.center_bottom() - egui::vec2(0., 9.),
            egui::Align2::CENTER_BOTTOM,
            if first { detail } else { title },
            ui::typography::semibold(13.),
            theme::TEXT.color(),
        );
        theme::focus(ui, &response);
        if response.dragged() {
            response
        } else {
            response
                .on_hover_cursor(egui::CursorIcon::Grab)
                .on_hover_text(help)
        }
    }
}

fn preview(
    ctx: &egui::Context,
    editor: &mut Editor,
    device: Device,
    face: Option<Contact>,
) -> Result<(), String> {
    let choices = devices::choices(ctx, editor);
    let choice = choices
        .as_ref()
        .and_then(|options| options.iter().find(|c| c.device == device))
        .ok_or("This device is unavailable. Choose a part from the Library.")?;
    choice.preview(editor, face)
}

pub(super) fn drag(ui: &egui::Ui, editor: &mut Editor, allowed: bool) -> bool {
    let Some(drag) = egui::DragAndDrop::payload::<Drag>(ui.ctx()) else {
        return false;
    };
    let (pos, valid, released, mods) = ui.input(|i| {
        (
            i.pointer.interact_pos(),
            i.focused
                && !i.key_pressed(egui::Key::Escape)
                && !i.pointer.secondary_down()
                && !i.pointer.middle_down()
                && !i
                    .events
                    .iter()
                    .any(|e| matches!(e, egui::Event::PointerGone)),
            i.pointer.primary_released(),
            i.modifiers,
        )
    });
    if !valid
        || editor.active.as_ref() != Some(&drag.source)
        || !drag.part.enabled(editor)
        || editor.occurrence != drag.scope
    {
        egui::DragAndDrop::clear_payload(ui.ctx());
        return true;
    }
    let Some(pos) = pos
        .filter(|p| allowed && editor.canvas.contains(*p) && !annotations::covered(ui.ctx(), *p))
    else {
        return true;
    };

    if released {
        egui::DragAndDrop::clear_payload(ui.ctx());
        if editor.authoring_digest().ok() != Some(drag.revision) {
            editor.fail("The design changed. Drag the part again.".into());
            return true;
        }
    }
    match drag.part {
        Part::Room(part) => scene::parts::drop_on_floor(ui, editor, part, pos, mods, released),
        Part::Device(device) => drop_on_face(ui, editor, device, pos, released),
    }
    true
}

fn face_at(
    editor: &Editor,
    hit: &crate::viewport::SurfaceHit,
) -> Option<(Contact, Option<[bevy::math::DVec3; 4]>)> {
    let (parent, frame) = Chassis::for_robot(editor)?;
    if hit.body != parent {
        return None;
    }
    frame.surface(hit.position, hit.normal)
}

pub(super) fn device_menu(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    hit: &crate::viewport::SurfaceHit,
) {
    if !editor.editable()
        || !activity::design_active(editor)
        || editor.edit_in_progress_except_occurrence_inspection()
        || editor
            .document()
            .is_none_or(|doc| !doc.can_include_components())
    {
        return;
    }
    let Some((face, _)) = face_at(editor, hit) else {
        return;
    };
    let Some(parts) = devices::choices(ui.ctx(), editor) else {
        return;
    };
    for part in parts.iter() {
        let (icon, name) = match part.device {
            Device::Camera => (Icon::View, "camera"),
            Device::Motor => (Icon::Actuation, "hub motor"),
        };
        if widgets::submenu::command(
            ui,
            icon,
            &format!("Fit {} here", part.device.label()),
            "",
            true,
            &format!("Align the {name} to the chassis surface and review the fit."),
        ) && let Err(error) = part.preview(editor, Some(face))
        {
            editor.fail(error);
        }
    }
    widgets::submenu::separator(ui);
}

fn drop_on_face(
    ui: &egui::Ui,
    editor: &mut Editor,
    device: Device,
    pos: egui::Pos2,
    released: bool,
) {
    let surface = crate::viewport::surface(editor, pos).and_then(|hit| face_at(editor, &hit));
    let Some((face, corners)) = surface else {
        ui.ctx().set_cursor_icon(egui::CursorIcon::NotAllowed);
        annotations::feedback(
            ui,
            editor.canvas,
            pos,
            "Choose a chassis face",
            "Release here to cancel",
        );
        return;
    };
    if released {
        if let Err(error) = preview(ui.ctx(), editor, device, Some(face)) {
            editor.fail(error);
        }
        return;
    }
    ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    if let Some(corners) = corners
        && let [Some(a), Some(b), Some(c), Some(d)] = corners.map(|v| spatial::project(editor, v))
    {
        let color = theme::ACCENT.color();
        ui.painter()
            .with_clip_rect(editor.canvas)
            .add(egui::Shape::convex_polygon(
                vec![a, b, c, d],
                color.gamma_multiply(0.23),
                egui::Stroke::new(2., color),
            ));
    } else if let Some(point) = face.point {
        let painter = ui.painter().with_clip_rect(editor.canvas);
        let stroke = egui::Stroke::new(2., theme::ACCENT.color());
        let start = bevy::math::DVec3::from_array(point.position);
        let normal = bevy::math::DQuat::from_array(point.rotation) * bevy::math::DVec3::Z;
        if let Some(end) = spatial::project(
            editor,
            start + normal * f64::from(editor.view.distance) * 0.065,
        ) {
            painter.arrow(pos, end - pos, stroke);
        }
        painter.circle_stroke(pos, 8., stroke);
    }
    annotations::feedback(
        ui,
        editor.canvas,
        pos,
        &format!("{} · {}", device.label(), face.side.label()),
        "Release to review fit · Esc to cancel",
    );
}
