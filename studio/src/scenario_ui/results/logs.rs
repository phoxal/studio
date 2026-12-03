//! Captured Driver messages for the selected Scenario case.

use crate::{
    analysis_ui::events::{self, EventColumns, EventRow, Filter},
    app::Editor,
    scenario::{Report, SessionLog},
    ui::{icons::Icon, widgets},
    workbench::captured_driver::Destination,
};
use bevy_egui::egui;
use std::{collections::BTreeMap, path::Path};

const DISPLAY_LIMIT: usize = 64;
const SOURCE_WIDTH: f32 = 135.;
const OPEN_DRIVER: &str = "Open Driver in Develop";

#[derive(Clone, Default)]
struct View {
    filter: Filter,
    source: Option<u64>,
    error: Option<String>,
}

pub(super) fn selected(ui: &mut egui::Ui, case: &Report, index: usize) -> bool {
    if case.logs.is_empty() && case.dropped_logs == 0 {
        return false;
    }
    let id = ui.make_persistent_id((
        &case.scenario_source,
        &case.run,
        case.seed,
        index,
        "case-view",
    ));
    let current = ui.data(|data| data.get_temp::<usize>(id)).unwrap_or(0);
    let tabs = [("Checks", "Checks"), ("Driver logs", "Driver logs")];
    let next = ui
        .horizontal(|ui| widgets::tabs::inline(ui, id, current, &tabs))
        .inner
        .unwrap_or(current);
    ui.data_mut(|data| data.insert_temp(id, next));
    next == 1
}

pub(super) fn show(ui: &mut egui::Ui, editor: &mut Editor, case: &Report) {
    let id = ui.make_persistent_id((
        &case.scenario_source,
        &case.run,
        case.seed,
        "driver-log-view",
    ));
    let mut view = ui
        .data(|data| data.get_temp::<View>(id))
        .unwrap_or_default();
    let sources = sources(case);
    controls(ui, editor, case, &sources, &mut view);
    let source = view
        .source
        .and_then(|record| sources.values().find(|log| log.record == record).copied());
    let search = view.filter.search.trim().to_lowercase();
    let matches = case
        .logs
        .iter()
        .filter(|log| {
            source.is_none_or(|selected| source_key(log) == source_key(selected))
                && view.filter.level.is_none_or(|level| log.level == level)
                && (search.is_empty()
                    || log.message.to_lowercase().contains(&search)
                    || occurrence(log).to_lowercase().contains(&search))
        })
        .collect::<Vec<_>>();
    if case.dropped_logs > 0 {
        ui.weak(format!("{} older messages discarded", case.dropped_logs));
    }
    if matches.len() > DISPLAY_LIMIT {
        ui.weak(format!(
            "Showing latest {DISPLAY_LIMIT} of {} matches",
            matches.len()
        ));
    } else if source.is_some() || !search.is_empty() || view.filter.level.is_some() {
        ui.weak(format!(
            "{} of {} messages match",
            matches.len(),
            case.logs.len()
        ));
    } else {
        ui.weak(format!("{} captured messages", case.logs.len()));
    }
    if matches.is_empty() {
        let guidance = if case.logs.is_empty() {
            "This case has no retained Driver messages."
        } else {
            "Change the Driver, search or severity."
        };
        events::empty(ui, "No Driver messages", guidance);
    } else {
        let columns = EventColumns::new(ui);
        if ui.clip_rect().height() >= 190. {
            columns.headings(ui, "Message");
        } else {
            ui.separator();
        }
        for log in matches.into_iter().rev().take(DISPLAY_LIMIT) {
            let scope = occurrence(log);
            let detail = format!(
                "Captured definition {}\n{}\nComputing {}/{} · generation {}\nDriver slot {} · callback {} · record {}",
                log.definition,
                log.source.display(),
                log.host_scope.join("/"),
                log.host_capability,
                log.host_generation,
                log.driver_slot,
                log.sequence,
                log.record,
            );
            columns.row(
                ui,
                EventRow {
                    time_ns: log.time_ns,
                    level: events::level_label(log.level),
                    scope: &scope,
                    occurrence_id: None,
                    message: &log.message,
                    detail: Some(&detail),
                    diagnostic: None,
                },
            );
        }
    }
    ui.data_mut(|data| data.insert_temp(id, view));
}

type SourceKey<'a> = (&'a [String], &'a str, &'a Path);

fn source_key(log: &SessionLog) -> SourceKey<'_> {
    (&log.scope, &log.definition, &log.source)
}

fn sources(case: &Report) -> BTreeMap<SourceKey<'_>, &SessionLog> {
    let mut by_source = BTreeMap::new();
    for log in &case.logs {
        by_source.entry(source_key(log)).or_insert(log);
    }
    by_source
}

fn occurrence(log: &SessionLog) -> String {
    if log.scope.is_empty() {
        "Root Driver".into()
    } else {
        log.scope.join("/")
    }
}

fn controls(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    case: &Report,
    sources: &BTreeMap<SourceKey<'_>, &SessionLog>,
    view: &mut View,
) {
    let actions_width = if sources.is_empty() {
        0.
    } else {
        SOURCE_WIDTH + widgets::button::action_size(ui, OPEN_DRIVER).x
    };
    let reserved = actions_width + 108. + 4. * ui.spacing().item_spacing.x;
    let search_width = ui.available_width() - reserved;
    let use_one_row = search_width >= 114.;
    let search = |ui: &mut egui::Ui, value: &mut String| {
        events::search_field(
            ui,
            value,
            "Search captured Driver logs",
            "Message or occurrence",
        );
    };
    if !use_one_row {
        search(ui, &mut view.filter.search);
    }
    ui.horizontal_wrapped(|ui| {
        if !sources.is_empty() {
            choose_source(ui, sources, view);
        }
        if use_one_row {
            ui.allocate_ui_with_layout(
                egui::vec2(search_width, 30.),
                egui::Layout::top_down(egui::Align::Min),
                |ui| search(ui, &mut view.filter.search),
            );
        }
        events::severity(ui, &mut view.filter.level);
        if !sources.is_empty() {
            open_driver(ui, editor, case, sources, view);
        }
    });
    if let Some(error) = &view.error {
        ui.colored_label(crate::ui::theme::WARNING.color(), error);
    }
}

fn choose_source(
    ui: &mut egui::Ui,
    sources: &BTreeMap<SourceKey<'_>, &SessionLog>,
    view: &mut View,
) {
    let before = view.source;
    let caption = sources
        .values()
        .find(|log| Some(log.record) == before)
        .map_or_else(|| "All Drivers".into(), |log| occurrence(log));
    let button = ui
        .allocate_ui_with_layout(
            egui::vec2(SOURCE_WIDTH, 32.),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.set_max_width(SOURCE_WIDTH);
                widgets::button::dropdown_action(
                    ui,
                    Icon::Driver,
                    &caption,
                    widgets::Action::Ordinary,
                    true,
                )
            },
        )
        .inner
        .on_hover_text(&caption);
    ui.ctx().accesskit_node_builder(button.id, |node| {
        node.set_label("Driver occurrence");
        node.set_value(caption.clone());
    });
    widgets::submenu::popup_above(&button, |ui| {
        egui::ScrollArea::vertical()
            .max_height(208.)
            .show(ui, |ui| {
                if widgets::submenu::choice(ui, Icon::Driver, "All Drivers", before.is_none(), "") {
                    view.source = None;
                    ui.close();
                }
                for log in sources.values() {
                    let name_conflicts = sources
                        .keys()
                        .filter(|(scope, _, _)| *scope == log.scope)
                        .take(2)
                        .count()
                        > 1;
                    let label = if name_conflicts {
                        format!("{} · {}", occurrence(log), log.definition)
                    } else {
                        occurrence(log)
                    };
                    ui.push_id(log.record, |ui| {
                        let description = log.source.display().to_string();
                        if widgets::submenu::choice(
                            ui,
                            Icon::Driver,
                            &label,
                            before == Some(log.record),
                            &description,
                        ) {
                            view.source = Some(log.record);
                            ui.close();
                        }
                    });
                }
            });
    });
    if before != view.source {
        view.error = None;
    }
}

fn open_driver(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    case: &Report,
    sources: &BTreeMap<SourceKey<'_>, &SessionLog>,
    view: &mut View,
) {
    let selected = sources
        .values()
        .find(|log| sources.len() == 1 || Some(log.record) == view.source)
        .copied();
    let button = widgets::action(
        ui,
        OPEN_DRIVER,
        widgets::Action::Ordinary,
        selected.is_some(),
    )
    .on_hover_text("Open the current authored Driver for this captured occurrence.")
    .on_disabled_hover_text("Choose a Driver occurrence.");
    if button.clicked()
        && let Some(log) = selected
    {
        view.error = Destination::for_log(editor, case, log)
            .and_then(|target| target.open(editor, ui.ctx()))
            .err();
    }
}
