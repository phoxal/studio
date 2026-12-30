//! Human shortcuts belong to the bundled room. Other setups get controls for
//! their actual devices and camera feeds without assuming any drive geometry.
mod camera;
mod catalog;
use catalog::Robot;
pub(crate) use catalog::objects;
pub(super) use catalog::{Catalog, offers_first_drive};
mod overlay;
use super::manual;
use super::{Editor, Mode, egui, theme, widgets};
use crate::run::Prepared;
use crate::{
    assembly::Address,
    run::{
        Purpose,
        live_inspector::{Direct, Setting},
    },
};
use overlay::Panel;
use phoxal::model::identity::InstanceId;
use phoxal::physical::Validity;

const FIRST_DRIVE: &str = "starter-initial-focus";

/// Only request focus during the frame that replaces the cold launch screen.
/// A returning tab or an explicit open must never inherit it.
pub(crate) fn focus_first_drive(ctx: &egui::Context) {
    let frame = ctx.cumulative_frame_nr();
    ctx.data_mut(|data| data.insert_temp(egui::Id::new(FIRST_DRIVE), frame));
}

fn robot(ui: &mut egui::Ui, editor: &mut Editor, choices: &[Robot]) -> Option<InstanceId> {
    let selected = editor
        .run
        .subject
        .as_ref()
        .and_then(|id| choices.iter().find(|c| &c.id == id));
    if let [only] = choices {
        if editor.run.subject.as_ref() != Some(&only.id) {
            editor.run.subject = Some(only.id.clone());
        }
        let (_, mark) = ui.allocate_space(egui::vec2(23., 20.));
        crate::ui::icons::paint(
            ui.painter(),
            mark.center(),
            super::Icon::System,
            theme::ACCENT.color(),
        );
        let follow = crate::viewport::system_camera::follow_available(editor, &only.id);
        let width = (ui.available_width() - if follow { 36. } else { 0. }).max(0.);
        ui.allocate_ui_with_layout(
            egui::vec2(width, 28.),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.set_min_width(width);
                let name = ui.add(
                    egui::Label::new(
                        egui::RichText::new(&only.label).font(crate::ui::typography::semibold(15.)),
                    )
                    .truncate(),
                );
                if ui
                    .painter()
                    .layout_no_wrap(
                        only.label.clone(),
                        crate::ui::typography::semibold(15.),
                        theme::TEXT.color(),
                    )
                    .size()
                    .x
                    > width
                {
                    name.on_hover_text(&only.label);
                }
            },
        );
        if follow {
            crate::viewport::system_camera::follow_control(ui, editor, &only.id);
        }
        return Some(only.id.clone());
    }
    let mut pick = selected.map(|c| &c.id);
    ui.add_enabled_ui(
        !editor.run.replay.active() && !editor.run.preparing && !editor.run.state.resetting,
        |ui| {
            let selector = widgets::form::combo(
                ui,
                "controlled-robot",
                selected.map_or("Choose a robot", |c| c.label.as_str()),
                |ui| {
                    ui.set_max_width(320.);
                    for choice in choices {
                        let option = widgets::form::menu_choice(
                            ui,
                            &mut pick,
                            Some(&choice.id),
                            &choice.label,
                        );
                        ui.ctx().accesskit_node_builder(option.id, |node| {
                            node.set_label(format!("Control {}", choice.label));
                        });
                    }
                },
            );
            if let Some(robot) = selected {
                ui.ctx().accesskit_node_builder(selector.id, |node| {
                    node.set_label("Robot to control");
                    node.set_value(robot.label.as_str());
                });
            }
        },
    );
    if let Some(id) = pick.filter(|id| Some(*id) != editor.run.subject.as_ref()) {
        if crate::viewport::runtime(editor) {
            if let Err(error) = editor.run.select_subject(id.clone()) {
                editor.fail(error);
            }
        } else {
            editor.run.subject = Some(id.clone());
            if let Ok(object) = phoxal::model::identity::ObjectId::new(id.as_str()) {
                editor.select(object);
            }
        }
        return editor.run.subject.clone();
    }
    selected.map(|c| c.id.clone())
}

pub(crate) fn panel(ui: &mut egui::Ui, editor: &mut Editor) -> bool {
    if !super::scene_visible(editor)
        || crate::scenario_ui::visual_active(editor)
        || editor.run.purpose != Purpose::Manual
        || editor.run.editing_start
        || editor.displayed_capture().is_some_and(|(p, _)| {
            p.purpose != Purpose::Manual && editor.run.state.mode != Mode::Stopped
        })
    {
        return false;
    }
    let choices = Catalog::for_editor(editor);
    if choices.is_empty() {
        return false;
    }
    let current = match choices.as_ref() {
        [only] => Some(only),
        _ => choices
            .iter()
            .find(|r| Some(&r.id) == editor.run.subject.as_ref()),
    };
    let pair = current.and_then(|r| r.pair.as_ref());
    let live = crate::viewport::runtime(editor)
        && !editor.run.preparing
        && !editor.run.state.resetting
        && matches!(editor.run.state.mode, Mode::Running | Mode::Paused);
    let switch = live && pair.is_some();
    let devices = live && (pair.is_none() || editor.run.inspector.manual.devices);
    let attached = editor.run.attached();
    let extra = match current {
        None => 0.,
        Some(robot) if devices => robot
            .devices
            .height(editor.canvas, editor.run.inspector.manual.checking()),
        Some(_) if pair.is_some() => 98.,
        Some(_) if editor.run.state.mode == Mode::Stopped => 24.,
        _ => 0.,
    };
    let key = egui::Id::new((
        "manual-robot",
        ui.ctx().viewport_id(),
        editor.active.as_ref(),
    ));
    let Some(panel) = Panel::drive(
        ui,
        key,
        editor.canvas,
        extra + if attached { 36. } else { 0. },
    ) else {
        return false;
    };
    let mut selected = None;
    let title = if pair.is_none() {
        "device controls"
    } else {
        "drive controls"
    };
    let mut child = panel.show(ui, title, |ui| {
        if switch {
            let width = (ui.available_width() - 35.).max(60.);
            ui.allocate_ui_with_layout(
                egui::vec2(width, 30.),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.set_min_width(width);
                    selected = robot(ui, editor, &choices);
                },
            );
            let (icon, label, help) = if devices {
                (
                    super::Icon::Forward,
                    "Drive controls",
                    "Show the starter rover's directional controls.",
                )
            } else {
                (
                    super::Icon::Settings,
                    "Device controls",
                    "Choose devices, set targets and check their motion.",
                )
            };
            if widgets::button::toolbar_icon(ui, icon, label, help, None, true).clicked() {
                editor.run.inspector.manual.devices = !devices;
                panel.unfold(ui);
            }
        } else {
            selected = robot(ui, editor, &choices);
        }
    });
    let blocked = panel.blocks(ui);
    let Some(choice) = current.filter(|r| Some(&r.id) == selected.as_ref()) else {
        return blocked;
    };
    if !panel.folded {
        let ui = &mut child;
        if attached {
            ui.horizontal(|ui| {
                ui.colored_label(theme::WARNING.color(), "Attached");
                if widgets::button::action(ui, "Release control", widgets::Action::Ordinary, true)
                    .on_hover_text("End the attached command now. You can also press Escape.")
                    .clicked()
                {
                    super::direct::release(editor);
                }
            });
            ui.ctx().request_repaint_after(crate::run::input::RENEW);
        }
        if devices {
            choice.devices.show(ui, editor);
        } else if let Some(pair) = pair {
            drive(ui, editor, pair);
        } else if editor.run.state.mode == Mode::Stopped && extra > 0. {
            ui.weak("Press Play to use the devices.");
        }
    }
    camera::show(ui, editor, &choice.id, &choice.cameras, panel.rect.top()) || blocked
}

/// Signs are explicit for this fixture. Settings or limits may reduce the
/// requested speed, never increase it above the gentle initial value.
fn speed(editor: &Editor, address: &Address) -> f64 {
    // At this speed both cameras can still see the crate after a five-second drive.
    const SPEED: f64 = 1.4;
    let limit = editor
        .displayed_capture()
        .filter(|_| crate::viewport::runtime(editor))
        .map_or(SPEED, |(_, obs)| {
            obs.tuning.get(address, Setting::MaximumSpeed, SPEED)
        });
    limit.clamp(0., SPEED)
}

fn drive(ui: &mut egui::Ui, editor: &mut Editor, pair: &[Address; 2]) {
    let velocity = speed(editor, &pair[0]).min(speed(editor, &pair[1]));
    let blocked = if editor.run.attached() {
        Some("Release control to drive here.")
    } else if editor.run.replay.active() {
        Some("Choose Back to live to drive.")
    } else if editor.run.state.resetting {
        Some("Resetting…")
    } else if editor.run.preparing && editor.run.input.is_none() {
        Some("Starting simulation…")
    } else if editor.run.state.mode == Mode::Faulted {
        Some("Reset the run to try again.")
    } else if editor.run.state.mode == Mode::Paused {
        Some("Resume to drive.")
    } else if editor.edit_in_progress_except_occurrence_inspection() || editor.recovery.is_some() {
        Some("Finish editing to drive.")
    } else if velocity == 0. {
        Some("Raise the motor speed limit to drive.")
    } else {
        None
    };
    let width = ui.available_width();
    let third = ((width - 2. * ui.spacing().item_spacing.x) / 3.).floor();
    let first = ui.data(|d| d.get_temp::<u64>(egui::Id::new(FIRST_DRIVE)))
        == Some(ui.ctx().cumulative_frame_nr());
    let mut focused = false;
    let mut control = |ui: &mut egui::Ui, direction: Direction, size| {
        let response = direction.button(ui, size, blocked);
        if first && response.enabled() && matches!(direction, Direction::Forward) {
            response.request_focus();
            return false;
        }
        focused |= response.has_focus();
        super::direct::hold(
            ui,
            editor,
            &response,
            || {
                pair.iter()
                    .zip(direction.signs())
                    .map(|(axis, sign)| (axis.clone(), Direct::Velocity(velocity * sign)))
                    .collect()
            },
            direction.label(),
            true,
        )
    };
    let mut held = control(ui, Direction::Forward, width);
    ui.horizontal(|ui| {
        held |= control(ui, Direction::Left, third);
        held |= control(ui, Direction::Reverse, third);
        held |= control(ui, Direction::Right, ui.available_width());
    });
    let runtime = crate::viewport::runtime(editor);
    if held && editor.run.preparing {
        ui.weak("Starting simulation…");
    } else if let Some(reason) = blocked {
        ui.add(egui::Label::new(egui::RichText::new(reason).weak()).truncate())
            .on_hover_text(reason);
    } else if runtime {
        encoders(ui, editor, pair);
    } else if focused {
        ui.weak("Hold Space. Release to coast.");
    } else {
        ui.weak("Hold to start. Release to coast.");
    }
}

fn encoders(ui: &mut egui::Ui, editor: &Editor, pair: &[Address; 2]) {
    let sample = editor.displayed_capture().map(|(_, obs)| obs);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.;
        for (axis, label) in pair.iter().zip(["Left", "Right"]) {
            let value = sample
                .and_then(|obs| obs.powered.encoders.get(axis))
                .filter(|s| s.validity == Validity::Fresh)
                .and_then(|s| s.value)
                .map(|r| super::manual::signed_speed(r.velocity));
            ui.small(label);
            ui.add(
                egui::Label::new(
                    egui::RichText::new(value.as_deref().unwrap_or("n/a"))
                        .monospace()
                        .size(12.),
                )
                .truncate(),
            )
            .on_hover_text(format!(
                "{label} encoder · {axis} · {}",
                value.as_deref().unwrap_or("Unavailable")
            ));
        }
        ui.small("rad/s")
            .on_hover_text("Measured wheel speeds. The motors face opposite ways.");
    });
}

#[derive(Clone, Copy)]
enum Direction {
    Forward,
    Left,
    Reverse,
    Right,
}

impl Direction {
    fn signs(self) -> [f64; 2] {
        match self {
            Self::Forward => [1., -1.],
            Self::Left => [-1., -1.],
            Self::Reverse => [-1., 1.],
            Self::Right => [1., 1.],
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Forward => "Hold to drive",
            Self::Left => "Turn left",
            Self::Reverse => "Reverse",
            Self::Right => "Turn right",
        }
    }

    fn button(self, ui: &mut egui::Ui, width: f32, blocked: Option<&str>) -> egui::Response {
        let forward = matches!(self, Self::Forward);
        let (text, axis) = match self {
            Self::Forward => (self.label(), egui::Vec2::UP),
            Self::Left => ("Left", egui::Vec2::LEFT),
            Self::Reverse => ("Back", egui::Vec2::DOWN),
            Self::Right => ("Right", egui::Vec2::RIGHT),
        };
        let size = egui::vec2(width, if forward { 34. } else { 30. });
        let response = ui.add_enabled(
            blocked.is_none(),
            egui::Button::new("")
                .min_size(size)
                .sense(egui::Sense::click_and_drag())
                .frame(false),
        );
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, response.enabled(), self.label())
        });
        let (background, ink) = if !response.enabled() {
            (theme::RAISED.color(), theme::DISABLED.color())
        } else if forward {
            (theme::ACCENT.color(), theme::CANVAS.color())
        } else if response.is_pointer_button_down_on() {
            (theme::SELECTED.color(), theme::ACCENT.color())
        } else {
            (
                if response.hovered() {
                    theme::HOVER.color()
                } else {
                    theme::RAISED.color()
                },
                theme::TEXT.color(),
            )
        };
        let p = ui.painter();
        let rect = response.rect;
        p.rect_filled(rect, theme::BUTTON_RADIUS, background);
        if response.hovered() || response.is_pointer_button_down_on() {
            p.rect_stroke(
                rect,
                theme::BUTTON_RADIUS,
                egui::Stroke::new(
                    if response.is_pointer_button_down_on() {
                        2.
                    } else {
                        1.
                    },
                    ink,
                ),
                egui::StrokeKind::Inside,
            );
        }
        let title = p.layout_no_wrap(
            if forward && response.is_pointer_button_down_on() {
                "Release to coast"
            } else {
                text
            }
            .into(),
            crate::ui::typography::semibold(if forward { 14. } else { 13. }),
            ink,
        );
        let show_label = title.size().x + 26. <= rect.width();
        let center = rect.center();
        let arrow = if show_label {
            p.galley(
                center - egui::vec2((title.size().x - 18.) / 2., title.size().y / 2.),
                title.clone(),
                ink,
            );
            center - egui::vec2((title.size().x + 6.) / 2., 0.)
        } else {
            center
        };
        let tip = arrow + axis * 5.;
        let stroke = egui::Stroke::new(1.6, ink);
        p.line_segment([arrow - axis * 5., tip], stroke);
        for sign in [-1., 1.] {
            p.line_segment([tip, arrow + axis.rot90() * (4.5 * sign)], stroke);
        }
        theme::focus(ui, &response);
        let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
        if !show_label {
            response.on_hover_text(self.label())
        } else {
            response
        }
        .on_disabled_hover_text(blocked.unwrap_or_default())
    }
}
