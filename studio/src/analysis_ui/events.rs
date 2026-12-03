//! Responsive controls and rows for live and recorded diagnostics.
use bevy_egui::egui;
use phoxal::driver::Level;
use phoxal::model::identity::InstanceId;

use crate::run_observation::{Diagnostic, Entry};
use crate::ui::{theme, widgets};

#[derive(Clone, Default)]
pub(crate) struct Filter {
    pub search: String,
    pub level: Option<Level>,
    pub whole_run: bool,
}

#[derive(Clone, Copy, Debug, Default, Hash)]
pub(crate) struct Scope<'a> {
    pub occurrence: &'a [InstanceId],
    pub host: Option<&'a str>,
}

impl Scope<'_> {
    pub(crate) fn scoped(self) -> bool {
        !self.occurrence.is_empty() || self.host.is_some()
    }

    pub(crate) fn includes(self, entry: &Entry) -> bool {
        if let (Some(host), Some(diagnostic)) = (self.host, &entry.diagnostic) {
            return diagnostic.matches_host(host);
        }
        if self.occurrence.is_empty()
            || entry.scope.starts_with(self.occurrence)
            || !entry.log && entry.target_scope.starts_with(self.occurrence)
        {
            return true;
        }
        matches!(&entry.diagnostic, Some(Diagnostic::HostFault { drivers, .. })
            if drivers.iter().any(|driver| driver.scope.starts_with(self.occurrence)))
    }
}

#[derive(Clone, Default)]
pub(crate) struct LiveFilter {
    identity: Option<phoxal::model::identity::ExecutionIdentity>,
    filter: Filter,
}

impl LiveFilter {
    pub(crate) fn for_run(
        &mut self,
        identity: &phoxal::model::identity::ExecutionIdentity,
    ) -> &mut Filter {
        if self.identity.as_ref() != Some(identity) {
            self.identity = Some(identity.clone());
            self.filter = Filter::default();
        }
        &mut self.filter
    }
}

pub(super) const LEVELS: [(Level, &str); 4] = [
    (Level::Debug, "Debug"),
    (Level::Info, "Info"),
    (Level::Warning, "Warning"),
    (Level::Error, "Error"),
];

pub(crate) fn level_label(level: Level) -> &'static str {
    LEVELS
        .iter()
        .find(|(value, _)| *value == level)
        .map_or("Unknown", |(_, label)| label)
}

pub(super) fn recorded_level(level: &str) -> Option<Level> {
    match level {
        "DEBUG" => Some(Level::Debug),
        "INFO" => Some(Level::Info),
        "WARN" => Some(Level::Warning),
        "ERROR" => Some(Level::Error),
        _ => None,
    }
}

pub(crate) fn filters(
    ui: &mut egui::Ui,
    label: &str,
    hint: &str,
    search: &mut String,
    level: &mut Option<Level>,
    all: Option<(&mut bool, &str)>,
) -> bool {
    let before_level = *level;
    let before_scope = all.as_ref().is_some_and(|(whole_run, _)| **whole_run);
    let has_scope = all.is_some();
    let controls = |ui: &mut egui::Ui, search: &mut String, level: &mut Option<Level>| {
        severity(ui, level);
        let scope_changed = if let Some((whole_run, selection)) = all {
            let scope = egui::ComboBox::from_id_salt("event-scope")
                .selected_text(if *whole_run { "Whole run" } else { selection })
                .width(133.)
                .show_ui(ui, |ui| {
                    widgets::form::menu_choice(ui, whole_run, false, selection);
                    widgets::form::menu_choice(ui, whole_run, true, "Whole run");
                });
            scope.response.on_hover_text("Filter by occurrence");
            *whole_run != before_scope
        } else {
            false
        };
        let cleared = (!search.is_empty() || level.is_some()) && {
            let clear = ui
                .button("Clear")
                .on_hover_text("Clear search and severity");
            ui.ctx()
                .accesskit_node_builder(clear.id, |node| node.set_label("Clear filters"));
            clear.clicked()
        };
        if cleared {
            search.clear();
            *level = None;
        }
        cleared || scope_changed || *level != before_level
    };
    let width = ui.available_width();
    if width >= if has_scope { 590. } else { 440. } {
        ui.horizontal(|ui| {
            let reserved = if has_scope { 302. } else { 162. };
            let search_changed = ui
                .allocate_ui_with_layout(
                    egui::vec2(width - reserved, 30.),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| search_field(ui, search, label, hint),
                )
                .inner;
            controls(ui, search, level) || search_changed
        })
        .inner
    } else {
        let search_changed = search_field(ui, search, label, hint);
        ui.horizontal_wrapped(|ui| controls(ui, search, level))
            .inner
            || search_changed
    }
}

pub(crate) fn search_field(
    ui: &mut egui::Ui,
    search: &mut String,
    label: &str,
    hint: &str,
) -> bool {
    let response = widgets::text_field::search(ui, search, label, hint);
    if search.len() > 1024 {
        search.truncate(search.floor_char_boundary(1024));
    }
    response.changed()
}

pub(crate) fn severity(ui: &mut egui::Ui, level: &mut Option<Level>) {
    let severity = egui::ComboBox::from_id_salt("event-severity")
        .selected_text(level.map_or("All levels", level_label))
        .width(87.)
        .show_ui(ui, |ui| {
            widgets::form::menu_choice(ui, level, None, "All levels");
            for (value, label) in LEVELS {
                widgets::form::menu_choice(ui, level, Some(value), label);
            }
        });
    ui.ctx()
        .accesskit_node_builder(severity.response.id, |node| node.set_label("Severity"));
    severity.response.on_hover_text("Filter by severity");
}

pub(crate) fn scroll_rows<R>(
    ui: &mut egui::Ui,
    id: impl egui::AsIdSalt,
    reset: bool,
    contents: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    ui.separator();
    let mut scroll = egui::ScrollArea::vertical()
        .id_salt(id)
        .auto_shrink([false, false]);
    if reset {
        scroll = scroll.vertical_scroll_offset(0.);
    }
    scroll.show(ui, contents).inner
}

pub(crate) struct EventColumns {
    width: f32,
    wide: bool,
    occurrence: f32,
}

impl EventColumns {
    pub(crate) fn new(ui: &egui::Ui) -> Self {
        let width = ui.available_width();
        Self {
            width,
            wide: width >= 580.,
            occurrence: (width * 0.20).clamp(115., 230.),
        }
    }

    pub(crate) fn headings(&self, ui: &mut egui::Ui, message: &str) {
        if self.wide {
            self.line(
                ui,
                |ui| self.label(ui, "Time", 86.),
                "Level",
                "Occurrence",
                |ui| {
                    ui.weak(message);
                },
            );
            ui.separator();
        }
    }

    fn label(&self, ui: &mut egui::Ui, text: &str, width: f32) {
        ui.add_sized(
            [width, 24.],
            egui::Label::new(egui::RichText::new(text).color(theme::SECONDARY.color())).truncate(),
        )
        .on_hover_text(text);
    }

    fn line(
        &self,
        ui: &mut egui::Ui,
        time: impl FnOnce(&mut egui::Ui),
        level: &str,
        scope: &str,
        message: impl FnOnce(&mut egui::Ui),
    ) {
        ui.horizontal_top(|ui| {
            ui.set_min_width(self.width);
            time(ui);
            self.label(ui, level, 62.);
            self.label(ui, scope, self.occurrence);
            message(ui);
        });
    }

    pub(crate) fn row(&self, ui: &mut egui::Ui, row: EventRow<'_>) {
        let time = event_time(row.time_ns);
        let time_control = |ui: &mut egui::Ui| self.label(ui, &time, 86.);
        let color = match row.level {
            "Error" => theme::ERROR.color(),
            "Warning" => theme::WARNING.color(),
            _ => theme::TEXT.color(),
        };
        let body = |ui: &mut egui::Ui| {
            ui.vertical(|ui| {
                let response = ui.add(egui::Label::new(row.message).selectable(true).wrap());
                if let Some(detail) = row.detail {
                    response.on_hover_text(detail);
                }
                if let Some(id) = row.occurrence_id {
                    ui.add(
                        egui::Label::new(egui::RichText::new(format!("Occurrence ID {id}")).weak())
                            .selectable(true)
                            .wrap(),
                    );
                }
                if let Some(diagnostic) = row.diagnostic {
                    ui.weak(diagnostic.context());
                }
            });
        };
        if self.wide {
            self.line(ui, time_control, row.level, row.scope, body);
        } else {
            ui.horizontal_wrapped(|ui| {
                time_control(ui);
                ui.colored_label(color, row.level);
                ui.weak(row.scope);
            });
            body(ui);
        }
        ui.separator();
    }
}

pub(crate) struct EventRow<'a> {
    pub time_ns: u64,
    pub level: &'a str,
    pub scope: &'a str,
    pub occurrence_id: Option<&'a str>,
    pub message: &'a str,
    pub detail: Option<&'a str>,
    pub diagnostic: Option<&'a Diagnostic>,
}

fn event_time(ns: u64) -> String {
    format!("{} s", crate::ui::quantity::simulation_seconds(ns, 3))
}

pub(crate) fn empty(ui: &mut egui::Ui, title: &str, explanation: &str) {
    widgets::surface::Surface::Inset.show_full(ui, |ui| {
        ui.strong(title);
        ui.weak(explanation);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::run_observation::FaultDriver;
    use std::collections::BTreeMap;

    #[test]
    fn compact_filters_stay_above_scrolling_execution_rows() {
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        ctx.enable_accesskit();
        let entries = (0..32)
            .map(|index| Entry {
                time_ns: index * 1_000_000,
                scope: vec![InstanceId::new("motor").unwrap()],
                level: "ERROR".into(),
                message: format!("Execution event {index}"),
                log: false,
                target_scope: Vec::new(),
                diagnostic: None,
            })
            .collect::<Vec<_>>();
        let mut filter = Filter {
            level: Some(Level::Error),
            ..Default::default()
        };
        let mut frame = |events| {
            let output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(354., 300.),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    crate::analysis_ui::event_list(
                        ui,
                        entries.iter(),
                        false,
                        Scope {
                            occurrence: &entries[0].scope,
                            host: None,
                        },
                        |_| None,
                        &mut filter,
                    );
                },
            );
            let controls = output
                .platform_output
                .accesskit_update
                .as_ref()
                .unwrap()
                .nodes
                .iter()
                .filter_map(|(_, node)| {
                    Some((
                        node.label().or_else(|| node.value())?.to_owned(),
                        node.bounds()?,
                    ))
                })
                .collect::<BTreeMap<_, _>>();
            output.drop_without_applying_deltas();
            controls
        };
        frame(vec![]);
        let before = frame(vec![]);
        frame(vec![egui::Event::PointerMoved(egui::pos2(200., 180.))]);
        for _ in 0..3 {
            frame(vec![egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                phase: egui::TouchPhase::Move,
                delta: egui::vec2(0., -130.),
                modifiers: egui::Modifiers::NONE,
            }]);
        }
        let after = frame(vec![]);
        for label in ["Search execution", "Severity", "Clear filters"] {
            assert_eq!(
                before[label], after[label],
                "{label} must stay above the scroll area"
            );
        }
        assert!(
            (before["Clear filters"].y0 - before["Severity"].y0).abs() < 2.,
            "Clear must fit the compact filter row"
        );
        assert_ne!(
            before.get("Execution event 0"),
            after.get("Execution event 0")
        );
    }

    #[test]
    fn host_and_occurrence_filters_select_port_traffic_and_host_faults() {
        use crate::run_observation::ports::{Endpoint, Transfer};
        use phoxal::port::{Delivery, Epoch};

        let west = [InstanceId::new("west").unwrap()];
        let controller = [west[0].clone(), InstanceId::new("controller").unwrap()];
        let west_indicator = [west[0].clone(), InstanceId::new("indicator").unwrap()];
        let east_indicator = [InstanceId::new("east").unwrap(), west_indicator[1].clone()];
        let selected = |host| Scope {
            occurrence: &west,
            host: Some(host),
        };
        let occurrence = |occurrence| Scope {
            occurrence,
            host: None,
        };
        let mut entry = Entry {
            time_ns: 422_000_000,
            scope: controller.to_vec(),
            level: "INFO".into(),
            message: "Set indicator".into(),
            log: false,
            target_scope: west_indicator.to_vec(),
            diagnostic: Some(Diagnostic::PortTransfer(Transfer {
                from: Endpoint::Program {
                    scope: controller.to_vec(),
                    port: "light.state".into(),
                    host: "west/brain".into(),
                },
                to: Endpoint::Program {
                    scope: west_indicator.to_vec(),
                    port: "state".into(),
                    host: "west/brain".into(),
                },
                delivery: Delivery::State,
                epoch: Epoch {
                    run: 1,
                    host: Some(1),
                },
                published_at_ns: 420_000_000,
                valid_until_ns: Some(460_000_000),
                payload: serde_json::value::RawValue::from_string("true".into()).unwrap(),
            })),
        };
        assert!(selected("west/brain").includes(&entry));
        assert!(!selected("east/brain").includes(&entry));
        assert!(occurrence(&controller).includes(&entry));
        assert!(occurrence(&west_indicator).includes(&entry));
        assert!(!occurrence(&east_indicator).includes(&entry));

        entry.scope = west.to_vec();
        entry.target_scope.clear();
        entry.diagnostic = Some(Diagnostic::HostFault {
            host: "west/brain".into(),
            drivers: vec![FaultDriver {
                scope: west_indicator.to_vec(),
                name: "West indicator".into(),
            }],
        });
        assert!(selected("west/brain").includes(&entry));
        assert!(!selected("east/brain").includes(&entry));
        assert!(occurrence(&west_indicator).includes(&entry));
        assert!(!occurrence(&east_indicator).includes(&entry));
    }

    #[test]
    fn event_times_keep_sub_millisecond_digits() {
        assert_eq!(event_time(422_000_000), "0.422 s");
        assert_eq!(event_time(422_500_000), "0.4225 s");
        assert_eq!(event_time(422_500_001), "0.422500001 s");
    }

    #[test]
    fn diagnostics_search_uses_the_available_width_and_empty_scope_can_open_the_whole_run() {
        let entries = [Entry {
            time_ns: 250_000_000,
            scope: vec![InstanceId::new("controller").unwrap()],
            level: "WARN".into(),
            message: "Driver is waiting for input".into(),
            log: true,
            target_scope: Vec::new(),
            diagnostic: None,
        }];
        let selected = [InstanceId::new("unrelated").unwrap()];
        for width in [360., 1050.] {
            let ctx = egui::Context::default();
            crate::ui::install(&ctx);
            ctx.enable_accesskit();
            let mut filter = Filter::default();
            let mut frame = |events| {
                let output = ctx.run_ui(
                    egui::RawInput {
                        events,
                        focused: true,
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(width, 540.),
                        )),
                        ..Default::default()
                    },
                    |ui| {
                        egui::CentralPanel::default().show(ui, |ui| {
                            crate::analysis_ui::event_list(
                                ui,
                                entries.iter(),
                                true,
                                Scope {
                                    occurrence: &selected,
                                    host: None,
                                },
                                |_| Some("Bench brain"),
                                &mut filter,
                            );
                        });
                    },
                );
                let labels = output
                    .platform_output
                    .accesskit_update
                    .as_ref()
                    .unwrap()
                    .nodes
                    .iter()
                    .filter_map(|(_, node)| {
                        let bounds = node.bounds()?;
                        let rect = egui::Rect::from_min_max(
                            egui::pos2(bounds.x0 as f32, bounds.y0 as f32),
                            egui::pos2(bounds.x1 as f32, bounds.y1 as f32),
                        );
                        node.label()
                            .or_else(|| node.value())
                            .map(|label| (label.to_owned(), rect))
                    })
                    .collect::<BTreeMap<_, _>>();
                output.drop_without_applying_deltas();
                labels
            };
            let labels = frame(vec![]);
            assert!(labels["Search Driver logs"].width() > width * 0.50);
            assert!(labels.contains_key("No events for this occurrence"));
            let click = |pos, pressed| egui::Event::PointerButton {
                pos,
                pressed,
                button: egui::PointerButton::Primary,
                modifiers: egui::Modifiers::NONE,
            };
            let at = labels["Show whole run"].center();
            frame(vec![egui::Event::PointerMoved(at), click(at, true)]);
            frame(vec![click(at, false)]);
            let labels = frame(vec![]);
            assert!(labels.contains_key("Driver is waiting for input"));
            assert!(labels.contains_key("Bench brain"));
            assert!(labels.contains_key("Occurrence ID controller"));
            assert_eq!(labels.contains_key("Occurrence"), width > 580.);
            let search = labels["Search Driver logs"].center();
            frame(vec![egui::Event::PointerMoved(search), click(search, true)]);
            frame(vec![click(search, false)]);
            let labels = frame(vec![egui::Event::Text("bench brain".into())]);
            assert!(labels.contains_key("Driver is waiting for input"));
            let clear = labels["Clear filters"].center();
            frame(vec![egui::Event::PointerMoved(clear), click(clear, true)]);
            frame(vec![click(clear, false)]);
            frame(vec![egui::Event::PointerMoved(search), click(search, true)]);
            frame(vec![click(search, false)]);
            let labels = frame(vec![egui::Event::Text("controller".into())]);
            assert!(labels.contains_key("Driver is waiting for input"));
            assert!(labels.contains_key("0.250 s"));
        }
    }
}
