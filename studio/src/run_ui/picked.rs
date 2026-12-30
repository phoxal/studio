//! A manual pick exposes one device at the selected robot. The full inspector
//! remains available for tuning, plots and detailed observations.
use super::{Editor, Icon, Mode, Selection, egui, live_inspector, manual, theme, widgets};
use crate::{
    assembly::Address,
    run::{Observation, Prepared, live_inspector::Direct},
    ui::annotations,
};

enum Control {
    Motor(Address, manual::Motor),
    Light(Address),
    Switch(phoxal::model::identity::InstanceId),
    None,
}

fn control(
    ui: &egui::Ui,
    editor: &Editor,
    prepared: &Prepared,
    observation: &Observation,
    selection: &Selection,
) -> Control {
    let (Selection::Actuation(addr) | Selection::Light(addr)) = selection else {
        return Control::None;
    };
    if !prepared.allows_direct()
        || editor.run.attached()
        || editor.run.replay.active()
        || !matches!(editor.run.state.mode, Mode::Running | Mode::Paused)
        || editor.run.inspector.manual.shows_single_control(ui, addr)
    {
        return Control::None;
    }
    let Some(subject) = addr.scope.first() else {
        return Control::None;
    };
    if editor.run.subject.as_ref() != Some(subject) {
        return Control::Switch(subject.clone());
    }
    if matches!(selection, Selection::Light(_)) {
        return Control::Light(addr.clone());
    }
    prepared
        .graph
        .constraints
        .iter()
        .find(|c| &c.address == addr)
        .and_then(|c| c.joint.as_ref())
        .and_then(|joint| manual::Motor::from_joint(joint, observation, addr))
        .map_or(Control::None, |motor| Control::Motor(addr.clone(), motor))
}

pub(crate) fn show(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    name: &str,
    bounds: egui::Rect,
    placed: &[egui::Rect],
) -> Option<egui::Rect> {
    if editor.run.inspector.open
        || editor.run.preparing
        || editor.run.state.resetting
        || editor.run.grab_tool
        || editor.run.grabbed.as_ref().is_some_and(|g| g.dragging)
    {
        return None;
    }
    let (prepared, observation) = editor.displayed_capture()?;
    if prepared.purpose != crate::run::Purpose::Manual {
        return None;
    }
    let selection = editor.run.inspector.selection.as_ref()?;
    let control = control(ui, editor, prepared, observation, selection);
    let extra = match &control {
        Control::None => 0.,
        Control::Switch(_) | Control::Light(_) => 34.,
        Control::Motor(..) => 68.,
    };
    let mut available = editor.canvas.shrink(12.);
    available.max.y -= 48.;
    let size = egui::vec2(332., 48. + extra);
    let (title, context) = match selection {
        Selection::Actuation(addr) | Selection::Light(addr) => (
            manual::device_name(prepared, addr).to_owned(),
            Some(addr.to_string()),
        ),
        _ => (name.to_owned(), None),
    };
    let key = egui::Id::new((
        "selected-device",
        ui.ctx().viewport_id(),
        editor.active.as_ref(),
        selection.scope(),
        selection.joint(),
        context.as_deref(),
    ));
    // A held control must not run away from the mouse as the robot moves.
    let previous = ui.data(|d| d.get_temp::<(u64, egui::Rect)>(key));
    let frame = ui.ctx().cumulative_frame_nr();
    let pointer = ui.input(|i| i.pointer.interact_pos());
    let last = previous.filter(|(n, r)| {
        frame <= n + 1
            && r.size() == size
            && available.contains_rect(*r)
            && pointer.is_some_and(|at| r.expand(5.).contains(at))
            && !placed.iter().any(|o| o.intersects(*r))
    });
    let rect = last
        .map(|(_, r)| r)
        .or_else(|| annotations::position(bounds, available, size, placed, true))?;
    ui.data_mut(|d| d.insert_temp(key, (frame, rect)));
    let observation = editor.displayed_run().observation.clone()?;
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .id(key)
            .max_rect(rect.shrink(9.))
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    let ui = &mut child;
    ui.set_clip_rect(ui.clip_rect().intersect(rect));
    ui.spacing_mut().item_spacing = egui::vec2(4., 4.);
    ui.interact(rect, key.with("back"), egui::Sense::click_and_drag());
    ui.painter().add(
        widgets::surface::Surface::Viewport
            .frame()
            .inner_margin(0.)
            .paint(rect),
    );
    annotations::protect(ui.ctx(), rect);
    let changed = ui
        .horizontal(|ui| {
            if widgets::button::toolbar_icon(
                ui,
                Icon::Locate,
                "Frame picked part",
                "Fit this selection in view.",
                None,
                true,
            )
            .clicked()
            {
                crate::viewport::fit(editor);
            }
            let width =
                (ui.available_width() - widgets::button::action_size(ui, "Inspect").x - 76.)
                    .max(40.);
            ui.allocate_ui_with_layout(
                egui::vec2(width, 30.),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.set_min_width(width);
                    let name = ui.add(
                        egui::Label::new(
                            egui::RichText::new(&title)
                                .font(crate::ui::typography::semibold(14.))
                                .color(theme::ACCENT.color()),
                        )
                        .truncate(),
                    );
                    if let Some(full) = context {
                        name.on_hover_text(format!("{title} · {full}"));
                    }
                },
            );
            if widgets::button::action(ui, "Inspect", widgets::Action::Ordinary, true).clicked() {
                super::open_inspection(editor);
                return true;
            }
            let edit = super::Control::EditStart;
            if widgets::button::toolbar_icon(
                ui,
                Icon::Move,
                "Edit starting placement",
                "Pause the run and change this object's starting pose.",
                None,
                edit.available(editor),
            )
            .clicked()
            {
                edit.invoke(editor);
                return true;
            }
            if widgets::button::toolbar_icon(
                ui,
                Icon::Close,
                "Clear viewport selection",
                "Clear the selection.",
                None,
                true,
            )
            .clicked()
            {
                editor.run.inspector.selection = None;
                if let Some(session) = &mut editor.session {
                    session.selection = None;
                }
                editor.revision = editor.revision.wrapping_add(1);
                return true;
            }
            false
        })
        .inner;
    if !changed {
        match control {
            Control::Motor(address, motor) => {
                let command = motor.control(ui, &mut editor.run.inspector.manual, &address);
                live_inspector::hold_control(ui, editor, &observation, &address, command);
            }
            Control::Light(address) => {
                live_inspector::hold_control(
                    ui,
                    editor,
                    &observation,
                    &address,
                    (Direct::Illuminate, "Hold to illuminate"),
                );
            }
            Control::Switch(participant) => {
                if widgets::button::action(
                    ui,
                    "Control this robot",
                    widgets::Action::Ordinary,
                    true,
                )
                .on_hover_text("Switch manual control to the selected robot.")
                .clicked()
                    && let Err(error) = editor.run.select_subject(participant)
                {
                    editor.fail(error);
                }
            }
            Control::None => {}
        }
    }
    Some(rect)
}
