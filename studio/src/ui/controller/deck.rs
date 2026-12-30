//! One set of typed inputs per captured Controller. Only the visible names persist.
use super::{
    Command, CommandForm, ControllerDelivery, PublicControllerPort, Value, egui, theme, widgets,
};
use crate::{state::Preferences, ui::icons::Icon};
use std::collections::{BTreeMap, VecDeque};

#[derive(Default)]
struct Row {
    form: CommandForm,
    history: VecDeque<(u64, Value)>,
    issue: Option<String>,
}

#[derive(Default)]
pub(crate) struct Deck {
    rows: BTreeMap<String, Row>,
    pinned: Option<Vec<String>>,
    pending: Option<(String, Value)>,
    pub input: Option<String>,
    pub output: usize,
    pub reveal: bool,
}

impl Deck {
    pub fn holding(&self) -> bool {
        self.rows.values().any(|row| row.form.held.is_some())
    }

    pub fn release(&mut self) {
        for row in self.rows.values_mut() {
            row.form.release();
        }
    }

    pub fn submitted(&mut self, port: &str, value: &Value) {
        self.pending = Some((port.into(), value.clone()));
        self.rows.entry(port.into()).or_default().issue = None;
    }

    pub fn renewing(&self, commands: &[PublicControllerPort], now: u64) -> bool {
        let Some((name, value)) = &self.pending else {
            return false;
        };
        commands
            .iter()
            .any(|port| port.name == *name && port.delivery == Some(ControllerDelivery::Continuous))
            && self
                .rows
                .get(name)
                .and_then(|row| row.history.back())
                .is_some_and(|(last, old)| old == value && now.saturating_sub(*last) < 250_000_000)
    }

    pub fn resolve(&mut self, result: Result<u64, String>) {
        let Some((name, value)) = self.pending.take() else {
            return;
        };
        let row = self.rows.entry(name).or_default();
        match result {
            Ok(ns) => {
                if row.history.len() == 1200 {
                    row.history.pop_front();
                }
                row.history.push_back((ns, value));
                row.issue = None;
            }
            Err(error) => row.issue = Some(error),
        }
    }

    pub fn browser(
        &mut self,
        ui: &mut egui::Ui,
        commands: &[PublicControllerPort],
        outputs: &[PublicControllerPort],
        query: &str,
    ) -> (bool, usize) {
        let mut count = 0;
        let mut clicked = false;
        for (ports, title, icon) in [
            (commands, "Controller inputs", Icon::Connect),
            (outputs, "State and events", Icon::Realtime),
        ] {
            let mut first = true;
            for (i, p) in ports.iter().enumerate() {
                if !query.is_empty()
                    && !widgets::tree::matches(query, &format!("{title} {}", p.name))
                {
                    continue;
                }
                count += 1;
                if first {
                    ui.add_space(5.);
                    ui.strong(title);
                    first = false;
                }
                let command = p.kind == super::ControllerPortKind::Command;
                let selected = if command {
                    self.input.as_ref() == Some(&p.name)
                } else {
                    self.input.is_none() && self.output == i
                };
                ui.push_id((title, &p.name), |ui| {
                    if (widgets::tree::TreeRow {
                        label: &p.name,
                        icon,
                        icon_color: theme::SECONDARY.color(),
                        selected,
                        muted: false,
                    })
                    .show(ui)
                    .clicked()
                    {
                        if !command {
                            self.output = i;
                        }
                        self.input = command.then(|| p.name.clone());
                        clicked = true;
                    }
                });
            }
        }
        (clicked, count)
    }

    /// The same selection remains available when the Browser is collapsed.
    pub fn picker(
        &mut self,
        ui: &mut egui::Ui,
        commands: &[PublicControllerPort],
        outputs: &[PublicControllerPort],
    ) {
        if outputs.is_empty() && self.input.is_none() {
            self.input = commands.first().map(|p| p.name.clone());
        }
        let Some(label) = self
            .input
            .as_deref()
            .or_else(|| outputs.get(self.output).map(|p| p.name.as_str()))
        else {
            return;
        };
        let icon = if self.input.is_some() {
            Icon::Realtime
        } else {
            Icon::Connect
        };
        let picker =
            widgets::button::dropdown_action(ui, icon, label, widgets::Action::Toolbar, true)
                .on_hover_text(label);
        widgets::submenu::popup_above(&picker, |ui| {
            if self.browser(ui, commands, outputs, "").0 {
                ui.close();
            }
        });
    }

    pub fn history(
        &mut self,
        ui: &mut egui::Ui,
        commands: &[PublicControllerPort],
        clock: &str,
        cursor: Option<u64>,
    ) -> bool {
        let Some(port) = commands
            .iter()
            .find(|p| self.input.as_ref() == Some(&p.name))
        else {
            return false;
        };
        ui.weak(format!("Accepted inputs · {clock}"));
        let Some(row) = self.rows.get(&port.name).filter(|r| !r.history.is_empty()) else {
            ui.weak("No inputs yet.");
            return true;
        };
        let history = row
            .history
            .iter()
            .filter(|(ns, _)| cursor.is_none_or(|t| *ns <= t));
        if history.clone().next().is_none() {
            ui.weak("No commands at this time.");
            return true;
        }
        super::chart(ui, &port.payload, history.clone().map(|(ns, v)| (*ns, v)));
        let mut entries = history.rev().peekable();
        for index in 0..24 {
            let Some((last, value)) = entries.next() else {
                break;
            };
            let mut first = last;
            let mut count = 1;
            if port.delivery == Some(ControllerDelivery::Continuous) {
                while let Some((stamp, _)) = entries
                    .next_if(|(stamp, v)| v == value && first.saturating_sub(*stamp) < 250_000_000)
                {
                    count += 1;
                    first = stamp;
                }
            }
            ui.push_id(index, |ui| {
                ui.horizontal_wrapped(|ui| {
                    if count > 1 {
                        ui.weak(format!(
                            "{:.3} to {:.3} s · {count} updates",
                            *first as f64 / 1e9,
                            *last as f64 / 1e9
                        ));
                    } else {
                        ui.weak(format!("{:.3} s", *last as f64 / 1e9));
                    }
                    super::command_summary(ui, &port.payload, value);
                })
            });
        }
        true
    }

    pub fn show<'a>(
        &mut self,
        ui: &mut egui::Ui,
        ports: &'a [PublicControllerPort],
        preferences: &mut Preferences,
        owner: &str,
        unavailable: Option<&str>,
        ttl: u64,
    ) -> Option<Command<'a>> {
        if ports.is_empty() {
            return None;
        }
        let mut names = self.pinned.take().unwrap_or_else(|| {
            let saved = preferences.controller_inputs.get(owner);
            let mut visible: Vec<_> = ports
                .iter()
                .filter(|p| saved.is_some_and(|s| s.contains(&p.name)))
                .map(|p| p.name.clone())
                .collect();
            if visible.is_empty() && saved.is_none_or(|s| !s.is_empty()) {
                visible.extend(ports.iter().take(2).map(|p| p.name.clone()));
            }
            visible
        });
        let mut changed = false;
        if ports.len() != 1 || names.is_empty() {
            ui.horizontal_wrapped(|ui| {
                let picker = widgets::button::icon_action(
                    ui,
                    Icon::Settings,
                    &format!("Inputs {} / {}", names.len(), ports.len()),
                    widgets::Action::Toolbar,
                    true,
                );
                widgets::submenu::popup(&picker, |ui| {
                    widgets::submenu::section(ui, "Show inputs");
                    for p in ports {
                        let mut visible = names.contains(&p.name);
                        if widgets::submenu::toggle(
                            ui,
                            Icon::Connect,
                            &p.name,
                            &mut visible,
                            "Show this command in the Controller.",
                        )
                        .changed()
                        {
                            if visible {
                                names.push(p.name.clone());
                            } else {
                                names.retain(|n| n != &p.name);
                            }
                            changed = true;
                        }
                    }
                });
            });
        }
        if names.is_empty() {
            ui.weak("Choose inputs to show commands here.");
        }
        let mut send = None;
        let pending = self.pending.as_ref().map(|(name, _)| name);
        for port in ports {
            let row = self.rows.entry(port.name.clone()).or_default();
            if !names.contains(&port.name) {
                row.form.release();
                continue;
            }
            ui.push_id(&port.name, |ui| {
                let single = ports.len() == 1;
                if !single {
                    ui.separator();
                }
                ui.horizontal(|ui| {
                    let width = (ui.available_width()
                        - widgets::button::icon_action_size(ui, "History").x
                        - if single { 8. } else { 44. })
                    .max(60.);
                    ui.allocate_ui_with_layout(
                        egui::vec2(width, 26.),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.set_width(width);
                            ui.add(
                                egui::Label::new(egui::RichText::new(&port.name).strong())
                                    .truncate(),
                            )
                            .on_hover_text(&port.name);
                        },
                    );
                    if widgets::button::icon_action(
                        ui,
                        Icon::Realtime,
                        "History",
                        widgets::Action::Toolbar,
                        true,
                    )
                    .on_hover_text("Show the inputs accepted for delivery.")
                    .clicked()
                    {
                        self.input = Some(port.name.clone());
                        self.reveal = true;
                    }
                    if ports.len() > 1
                        && widgets::button::toolbar_icon(
                            ui,
                            Icon::Close,
                            &format!("Hide {}", port.name),
                            "Hide input",
                            None,
                            true,
                        )
                        .clicked()
                    {
                        names.retain(|n| n != &port.name);
                        changed = true;
                    }
                });
                let queued = self.pending.as_ref().filter(|(name, _)| name == &port.name);
                let last = row.history.back().filter(|_| row.issue.is_none());
                let status = if queued.is_some() {
                    Some("Awaiting receipt…".into())
                } else {
                    last.map(|(ns, _)| {
                        let time = *ns as f64 / 1e9;
                        if port.delivery == Some(ControllerDelivery::Continuous) {
                            format!("Released · Last input at {time:.3} s")
                        } else {
                            format!("Accepted at {time:.3} s")
                        }
                    })
                };
                let staged = queued.map(|(_, v)| v).or_else(|| last.map(|(_, v)| v));
                if let Some(command) = row.form.show(
                    ui,
                    port,
                    (unavailable, status.as_deref(), staged),
                    pending.is_some() || send.is_some(),
                    ttl,
                ) {
                    send = Some(command);
                }
                if let Some(issue) = &row.issue {
                    ui.colored_label(theme::ERROR.color(), issue);
                }
            });
        }
        if changed {
            preferences
                .controller_inputs
                .insert(owner.into(), names.clone());
            if let Err(message) = preferences.save() {
                ui.colored_label(theme::ERROR.color(), message);
            }
        }
        self.pinned = Some(names);
        send
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::accesskit::{Action, ActionRequest, TreeId};
    use phoxal_host::management::hardware::ControllerPortKind;

    #[test]
    fn paused_or_released_program_commands_require_a_new_unmodified_press() {
        let ctx = crate::ui_qualification::context();
        let ports = [PublicControllerPort {
            name: "actuate".into(),
            kind: ControllerPortKind::Command,
            delivery: Some(ControllerDelivery::Continuous),
            payload: serde_json::json!({"type":"unit"}),
        }];
        let mut deck = Deck::default();
        let mut preferences = Preferences::default();
        let mut draw = |deck: &mut Deck, enabled: bool, events| {
            let mut sent = false;
            let mut out = ctx.run_ui(
                egui::RawInput {
                    focused: true,
                    events,
                    ..Default::default()
                },
                |ui| {
                    let blocked = (!enabled).then_some("Paused");
                    sent |= deck
                        .show(ui, &ports, &mut preferences, "test", blocked, 250)
                        .is_some();
                },
            );
            let nodes = out.platform_output.accesskit_update.take().unwrap().nodes;
            out.drop_without_applying_deltas();
            let expected = if !enabled {
                "Paused"
            } else if deck.holding() {
                "Holding · Release to stop sending"
            } else if deck.rows["actuate"].history.is_empty() {
                "Release to stop sending."
            } else {
                "Released · Last input at 1.250 s"
            };
            assert!(
                nodes
                    .iter()
                    .any(|(_, n)| n.label() == Some(expected) || n.value() == Some(expected)),
                "{expected}"
            );
            let id = nodes
                .iter()
                .find(|(_, n)| n.label() == Some("Hold to apply"))
                .unwrap()
                .0;
            (sent, id)
        };
        let (sent, target_node) = draw(&mut deck, true, vec![]);
        assert!(!sent);
        let focus = || {
            egui::Event::AccessKitActionRequest(ActionRequest {
                action: Action::Focus,
                target_tree: TreeId::ROOT,
                target_node,
                data: None,
            })
        };
        let space = |pressed, modifiers| egui::Event::Key {
            key: egui::Key::Space,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers,
        };
        let press = || space(true, egui::Modifiers::NONE);
        let release = || space(false, egui::Modifiers::NONE);
        draw(&mut deck, true, vec![focus()]);
        assert!(draw(&mut deck, true, vec![press()]).0);
        deck.submitted("actuate", &Value::Null);
        deck.resolve(Ok(1_250_000_000));
        assert!(!draw(&mut deck, false, vec![]).0);
        assert!(
            !draw(&mut deck, true, vec![focus()]).0,
            "resumed a paused command"
        );
        assert!(!draw(&mut deck, true, vec![]).0);
        draw(&mut deck, true, vec![release()]);
        assert!(draw(&mut deck, true, vec![press()]).0);
        deck.release();
        assert!(!draw(&mut deck, true, vec![]).0, "rearmed after release");
        draw(&mut deck, true, vec![release()]);
        assert!(!draw(&mut deck, true, vec![space(true, egui::Modifiers::COMMAND)]).0);
        assert!(!draw(&mut deck, true, vec![]).0);
    }

    #[test]
    fn expanding_a_continuous_command_keeps_its_fields_and_action_in_the_palette() {
        let ports = [PublicControllerPort {
            name: "velocity".into(),
            kind: ControllerPortKind::Command,
            delivery: Some(ControllerDelivery::Continuous),
            payload: serde_json::json!({"type":"enum","variants":{
                "Move":{"type":"record","fields":{
                    "angular":{"type":"quantity","unit":"rad/s"},
                    "linear":{"type":"quantity","unit":"m/s"}
                }},"Release":null
            }}),
        }];
        for (width, has_data) in [(950., false), (1130., false), (1024., true)] {
            let ctx = crate::ui_qualification::context();
            let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 444.));
            let column = has_data.then(|| rect.with_min_x(625.));

            let mut deck = Deck::default();
            let mut preferences = Preferences::default();
            let mut draw = |events| {
                let mut out = ctx.run_ui(
                    egui::RawInput {
                        focused: true,
                        screen_rect: Some(rect),
                        events,
                        ..Default::default()
                    },
                    |ui| {
                        let mut readings = column;
                        super::super::floating(ui, rect, readings.as_mut(), "Test System", |ui| {
                            assert!(
                                deck.show(ui, &ports, &mut preferences, "test", None, 250)
                                    .is_none()
                            );
                        });
                        if let Some(readings) = readings {
                            assert!(
                                readings.top() > 100. && readings.height() >= 120.,
                                "{readings:?}"
                            );
                        }
                    },
                );
                let nodes = out.platform_output.accesskit_update.take().unwrap().nodes;
                out.drop_without_applying_deltas();
                nodes
            };
            draw(vec![]);
            let first = draw(vec![]);
            let target_node = first
                .iter()
                .find(|(_, n)| n.label() == Some("Move"))
                .unwrap()
                .0;
            draw(vec![egui::Event::AccessKitActionRequest(ActionRequest {
                action: Action::Click,
                target_tree: TreeId::ROOT,
                target_node,
                data: None,
            })]);
            let nodes = draw(vec![]);
            let bounds = |name| {
                nodes
                    .iter()
                    .find_map(|(_, node)| {
                        (node.label().or_else(|| node.value()) == Some(name))
                            .then(|| node.bounds())
                            .flatten()
                    })
                    .unwrap_or_else(|| panic!("missing {name}"))
            };
            let angular = bounds("angular (rad/s)");
            let linear = bounds("linear (m/s)");
            assert_eq!(angular.y0, linear.y0);
            assert!(angular.x1 < linear.x0);
            for b in [angular, linear, bounds("History"), bounds("Hold to apply")] {
                assert!(
                    b.x0 >= column.unwrap_or(rect).left() as f64
                        && b.x1 <= column.map_or(350., |c| c.right()) as f64
                        && b.y1 <= rect.bottom() as f64,
                    "{b:?} outside palette in {column:?}"
                );
            }
        }
    }

    #[test]
    fn only_identical_held_commands_are_renewals() {
        let mut deck = Deck::default();
        let mut ports = [PublicControllerPort {
            name: "arbitrary".into(),
            kind: ControllerPortKind::Command,
            delivery: Some(ControllerDelivery::Continuous),
            payload: Value::Null,
        }];
        let value = serde_json::json!({"position":42});
        deck.submitted("arbitrary", &value);
        assert!(!deck.renewing(&ports, 0));
        deck.resolve(Ok(0));
        deck.submitted("arbitrary", &value);
        assert!(deck.renewing(&ports, 32_000_000));
        assert!(!deck.renewing(&ports, 300_000_000));
        ports[0].delivery = Some(ControllerDelivery::Discrete);
        assert!(!deck.renewing(&ports, 32_000_000));
    }

    #[test]
    fn separate_inputs_keep_their_payload_and_receipts_and_only_persist_visibility() {
        let ports = ["drive", "strange.key", "other"].map(|name| PublicControllerPort {
            name: name.into(),
            kind: ControllerPortKind::Command,
            delivery: Some(ControllerDelivery::Discrete),
            payload: serde_json::json!({"type":"boolean"}),
        });
        let ctx = crate::ui_qualification::context();
        let mut deck = Deck::default();
        let mut preferences = Preferences::default();
        let mut frame = |deck: &mut Deck, click: Option<egui::accesskit::NodeId>| {
            let mut sent = None;
            let mut out = ctx.run_ui(
                egui::RawInput {
                    focused: true,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(970., 550.),
                    )),
                    events: click
                        .map(|target_node| {
                            egui::Event::AccessKitActionRequest(ActionRequest {
                                action: Action::Click,
                                target_tree: TreeId::ROOT,
                                target_node,
                                data: None,
                            })
                        })
                        .into_iter()
                        .collect(),
                    ..Default::default()
                },
                |ui| {
                    if let Some(cmd) = deck.show(ui, &ports, &mut preferences, "test", None, 250) {
                        sent = Some((cmd.port.name.clone(), cmd.value));
                    }
                },
            );
            let nodes = out.platform_output.accesskit_update.take().unwrap().nodes;
            out.drop_without_applying_deltas();
            (nodes, sent)
        };
        let (nodes, _) = frame(&mut deck, None);
        let id = |label: &str, index| {
            let mut matching: Vec<_> = nodes
                .iter()
                .filter(|(_, n)| n.label() == Some(label))
                .collect();
            matching.sort_by_key(|(_, n)| n.bounds().unwrap().y0 as i32);
            matching
                .into_iter()
                .nth(index)
                .unwrap_or_else(|| panic!("missing {label}"))
                .0
        };
        assert_eq!(deck.pinned.as_deref().unwrap(), ["drive", "strange.key"]);
        for (index, name, value) in [(1, "strange.key", false), (0, "drive", true)] {
            let switch = id(if value { "On" } else { "Off" }, index);
            let (_, command) = frame(&mut deck, Some(switch));
            assert_eq!(command, Some((name.into(), Value::Bool(value))));
            deck.submitted(name, &Value::Bool(value));
            assert!(frame(&mut deck, Some(switch)).1.is_none());
            deck.resolve(Ok(500));
            assert!(frame(&mut deck, Some(switch)).1.is_none());
            assert_eq!(deck.rows[name].history[0], (500, Value::Bool(value)));
        }
        deck.submitted("strange.key", &Value::Bool(true));
        deck.resolve(Err("Unconfirmed".into()));
        assert_eq!(deck.rows["strange.key"].history.len(), 1);
        assert!(deck.rows["drive"].issue.is_none());
        frame(&mut deck, Some(id("Hide drive", 0)));
        let mut fresh = Deck::default();
        frame(&mut fresh, None);
        assert_eq!(fresh.pinned.unwrap(), ["strange.key"]);
        assert!(fresh.rows["strange.key"].history.is_empty());
        assert_eq!(preferences.controller_inputs["test"], ["strange.key"]);
    }
}
