//! Workbench controls for current and recent Run observations.
pub(crate) mod charts;
pub(crate) mod events;
mod pins;
pub(crate) use charts::{controller_charts, pinned as pinned_charts, signals};
use pins::CapturePins;
pub(crate) use pins::{MAX_PLOT_PINS, Pin, PlotLane, SignalKey};

use bevy_egui::egui;

use crate::app::Editor;
use crate::run_observation::Entry;
use crate::ui::{theme, widgets};
use phoxal::model::identity::ExecutionIdentity;

#[derive(Default)]
pub(crate) struct State {
    pub(crate) camera: Option<crate::run_ui::camera_view::Target>,
    pub live_logs: events::LiveFilter,
    pub live_execution: events::LiveFilter,
    chart_run: Option<ExecutionIdentity>,
    chart_window: charts::TimelineWindow,
    free_plot: CapturePins,
    scenario_plot: CapturePins,
}

impl State {
    pub(crate) fn chart_window(&mut self, run: &ExecutionIdentity) -> &mut charts::TimelineWindow {
        if self.chart_run.as_ref() != Some(run) {
            self.chart_run = Some(run.clone());
            self.chart_window = charts::TimelineWindow::default();
        }
        &mut self.chart_window
    }

    pub(crate) fn plot_pins(
        &mut self,
        lane: PlotLane,
        capture: &ExecutionIdentity,
    ) -> &mut CapturePins {
        match lane {
            PlotLane::Free => &mut self.free_plot,
            PlotLane::Scenario => &mut self.scenario_plot,
        }
        .for_capture(capture)
    }
}

pub(crate) fn event_list<'a>(
    ui: &mut egui::Ui,
    entries: impl Iterator<Item = &'a Entry>,
    is_log: bool,
    scope: events::Scope<'_>,
    occurrence_name: impl Fn(&[phoxal::model::identity::InstanceId]) -> Option<&'a str>,
    filter: &mut events::Filter,
) {
    let (label, hint, singular, empty) = if is_log {
        (
            "Search Driver logs",
            "Message or occurrence",
            "Message",
            "No Driver messages",
        )
    } else {
        (
            "Search execution",
            "Port, Host, occurrence or result",
            "Event and outcome",
            "No execution events",
        )
    };
    let changed = events::filters(
        ui,
        label,
        hint,
        &mut filter.search,
        &mut filter.level,
        scope.scoped().then_some((
            &mut filter.whole_run,
            if scope.host.is_some() {
                "Selected Host"
            } else {
                "Selected occurrence"
            },
        )),
    );
    events::scroll_rows(ui, ("run-events", scope, is_log), changed, |ui| {
        let search = filter.search.trim().to_lowercase();
        let mut elsewhere = false;
        let mut in_scope = false;
        let mut matches = Vec::new();
        for entry in entries.filter(|entry| entry.log == is_log) {
            if !filter.whole_run && !scope.includes(entry) {
                elsewhere = true;
                continue;
            }
            in_scope = true;
            let name = occurrence_name(&entry.scope);
            let path = scope_path(&entry.scope);
            if filter
                .level
                .is_none_or(|level| events::recorded_level(&entry.level) == Some(level))
                && (search.is_empty()
                    || name.is_some_and(|name| name.to_lowercase().contains(&search))
                    || path.to_lowercase().contains(&search)
                    || !is_log
                        && (scope_path(&entry.target_scope)
                            .to_lowercase()
                            .contains(&search)
                            || occurrence_name(&entry.target_scope)
                                .is_some_and(|name| name.to_lowercase().contains(&search)))
                    || entry.display_text().to_lowercase().contains(&search))
            {
                matches.push((entry, name, path));
                if matches.len() == 65 {
                    break;
                }
            }
        }
        if matches.is_empty() {
            if in_scope {
                events::empty(ui, "No matches", "Try a different search or severity.");
            } else if elsewhere {
                events::empty(
                    ui,
                    "No events for this occurrence",
                    "Other occurrences have recent events in this run.",
                );
                if ui.button("Show whole run").clicked() {
                    *filter = events::Filter {
                        whole_run: true,
                        ..Default::default()
                    };
                    ui.ctx().request_repaint();
                }
            } else {
                events::empty(
                    ui,
                    empty,
                    if is_log {
                        "This run contains no Driver log entries."
                    } else {
                        "This run contains no observed transfers, calls or faults."
                    },
                );
            }
        } else {
            ui.weak(if matches.len() > 64 {
                "Showing the 64 most recent matches. Search to find earlier entries.".to_owned()
            } else {
                let count = matches.len();
                let label = match (is_log, count) {
                    (true, 1) => "message",
                    (true, _) => "messages",
                    (false, 1) => "event",
                    (false, _) => "events",
                };
                format!("{count} {label}")
            });
            let columns = events::EventColumns::new(ui);
            columns.headings(ui, singular);
            for (entry, name, path) in matches.into_iter().take(64) {
                let level = match events::recorded_level(&entry.level) {
                    Some(level) => events::level_label(level),
                    None => entry.level.as_str(),
                };
                columns.row(
                    ui,
                    events::EventRow {
                        time_ns: entry.time_ns,
                        level,
                        scope: name.unwrap_or(&path),
                        occurrence_id: name.filter(|name| *name != path).map(|_| path.as_str()),
                        message: &entry.message,
                        detail: None,
                        diagnostic: entry.diagnostic.as_ref(),
                    },
                );
            }
        }
    })
}

fn scope_path(scope: &[phoxal::model::identity::InstanceId]) -> String {
    if scope.is_empty() {
        "Root".to_owned()
    } else {
        scope
            .iter()
            .map(|id| id.as_str())
            .collect::<Vec<_>>()
            .join("/")
    }
}

pub(crate) const PANEL_ROUTE: &str = "run-analysis";

pub(crate) fn beside_viewport(ctx: &egui::Context, editor: &Editor) -> bool {
    crate::scenario_ui::visual_active(editor)
        && !crate::ui::panels::layout(ctx, PANEL_ROUTE).detached
        && crate::run_ui::dock_visible(ctx, editor)
}

pub(crate) fn panel(root: &mut egui::Ui, editor: &mut Editor) {
    if !crate::run_ui::dock_visible(root.ctx(), editor) {
        return;
    }
    if crate::ui::panels::request(root.ctx(), PANEL_ROUTE, "Run data") {
        return;
    }
    if !crate::scenario_ui::visual_active(editor) {
        let area = editor.canvas;
        if area.width() < 50. || area.height() < 50. {
            return;
        }
        let (rect, ()) = crate::ui::panels::WorkspacePanel::Simulation.show(
            root.ctx(),
            area,
            egui::Id::new("simulation-details"),
            root.is_enabled(),
            |ui| content(ui, editor, false),
        );
        crate::ui::annotations::protect(root.ctx(), rect);
        return;
    }
    use crate::ui::panels::{self, ResizeEdge};
    let id = "runtime-analysis";
    let edge = ResizeEdge::Left;
    let maximum = (root.available_width() - 402.).max(180.);
    let limits = maximum.min(280.)..=maximum;
    let mut sizes = panels::layout(root.ctx(), PANEL_ROUTE)
        .size
        .unwrap_or([398., 445.]);
    let size = sizes[0].clamp(*limits.start(), *limits.end());
    let resized = panels::dock_resize(root, id, edge, size, limits);
    if let Some(size) = resized {
        sizes[0] = size;
        panels::update(root.ctx(), PANEL_ROUTE, |layout| layout.size = Some(sizes));
    }
    let response = egui::Panel::right(id)
        .resizable(false)
        .exact_size(resized.unwrap_or(size))
        .frame(panel_frame())
        .show(root, |ui| {
            // The rail's allocation and its resize edge must stay aligned even
            // when an individual widget needs more room than the dock grants.
            let rect = ui.available_rect_before_wrap();
            let mut dock = ui.new_child(egui::UiBuilder::new().id_salt("content").max_rect(rect));
            dock.set_clip_rect(rect.intersect(ui.clip_rect()));
            content(&mut dock, editor, false);
            ui.advance_cursor_after_rect(rect);
        });
    panels::dock_grip(root, response.response.rect, edge);
}

fn panel_frame() -> egui::Frame {
    widgets::surface::Surface::Analysis
        .frame()
        .inner_margin(egui::Margin::same(10))
}

pub(crate) fn detached(ctx: &egui::Context, editor: &mut Editor) {
    if !crate::run_ui::dock_visible(ctx, editor) {
        return;
    }
    let mut root = egui::Ui::new(
        ctx.clone(),
        "detached-run-analysis".into(),
        egui::UiBuilder::new().max_rect(ctx.viewport_rect()),
    );
    if crate::ui::modal::blocks_owner(editor) {
        root.disable();
    }
    egui::CentralPanel::default()
        .frame(panel_frame())
        .show(&mut root, |ui| {
            content(ui, editor, true);
        });
}

fn content(ui: &mut egui::Ui, editor: &mut Editor, detached: bool) {
    ui.spacing_mut().item_spacing.y = 6.;
    let compact = ui.available_width() < 260.;
    ui.horizontal(|ui| {
        ui.heading(
            egui::RichText::new(if crate::scenario_ui::visual_active(editor) {
                "Run data"
            } else {
                "Simulation only"
            })
            .color(theme::ANALYSIS_HEADING.color()),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if !detached
                && widgets::button::toolbar_icon(
                    ui,
                    crate::ui::icons::Icon::Close,
                    "Close analysis",
                    "Hide run analysis",
                    None,
                    true,
                )
                .clicked()
            {
                crate::run_ui::close_inspection(editor);
            }
            crate::ui::panels::dock_button(ui, PANEL_ROUTE);
            if !detached && !compact {
                charts_button(ui, editor);
            }
        });
    });
    if !detached && compact {
        ui.horizontal(|ui| charts_button(ui, editor));
    }
    ui.separator();
    crate::run_ui::analysis_content(ui, editor, detached);
}

fn charts_button(ui: &mut egui::Ui, editor: &mut Editor) {
    if widgets::button::icon_action(
        ui,
        crate::ui::icons::Icon::View,
        "Show Charts",
        widgets::Action::Ordinary,
        crate::run_ui::charts::available(editor),
    )
    .on_hover_text("Open charts for the displayed capture in the Test tray.")
    .on_disabled_hover_text("Start a simulation or test to capture signals.")
    .clicked()
    {
        crate::workbench::show_test_charts(editor);
    }
}
