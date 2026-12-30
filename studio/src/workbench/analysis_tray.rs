//! Charts, robot data and test results share a resizable panel in the room.
use super::*;
use crate::run_ui::live_controls;
use crate::{run_ui::charts, scenario_ui as results, ui::panels};
use results::Drawer;

const STRIP_HEIGHT: f32 = 30.;
const COMPACT_DEFAULT_HEIGHT: f32 = 208.;
const DEFAULT_HEIGHT: f32 = 248.;
const MIN_HEIGHT: f32 = 120.;
const DETAIL_WIDTH: f32 = 650.;
// Keep the existing panel identity across the replacement of the results-only host.
const PANEL: &str = "scenario-results";

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum View {
    Results,
    Charts,
    Controller,
}

impl View {
    fn label(self) -> &'static str {
        match self {
            Self::Results => "Test results",
            Self::Charts => "Charts",
            Self::Controller => "Robot data",
        }
    }
}

#[derive(Default)]
pub(super) struct State {
    selected: Option<View>,
    auxiliary: Drawer,
    height: Option<f32>,
}

pub(super) fn select(editor: &mut Editor, view: View) {
    let state = &mut editor.activity.analysis_tray;
    state.selected = Some(view);
    if view != View::Results && state.auxiliary == Drawer::Collapsed {
        state.auxiliary = Drawer::Expanded;
    }
}

pub(super) fn selected(editor: &Editor, view: View) -> bool {
    editor
        .activity
        .analysis_tray
        .selected
        .unwrap_or(View::Results)
        == view
}

pub(super) fn collapse_auxiliary(editor: &mut Editor) -> bool {
    let tray = &mut editor.activity.analysis_tray;
    if tray.selected.is_none_or(|view| view == View::Results) || tray.auxiliary == Drawer::Collapsed
    {
        return false;
    }
    tray.auxiliary = Drawer::Collapsed;
    true
}

fn set_drawer(editor: &mut Editor, view: View, drawer: Drawer) {
    if view == View::Results {
        results::set_tray_drawer(editor, drawer);
    } else {
        editor.activity.analysis_tray.auxiliary = drawer;
    }
}

pub(super) fn show(root: &mut egui::Ui, editor: &mut Editor) {
    let dashboard = dashboard::active(editor);
    let report = results::tray_drawer(editor);
    // Stopping leaves the last observation available for inspection. Its mere
    // presence should never open a bottom panel on the starting arrangement.
    let live = !dashboard && live_controls::visible(editor);
    if report.is_none() && !live && !selected(editor, View::Charts) {
        return;
    }
    let chart = charts::available(editor);
    let state = &editor.activity.analysis_tray;
    let mut available = Vec::with_capacity(3);
    if report.is_some() {
        available.push(View::Results);
    }
    if live {
        available.push(View::Controller);
    }
    if chart {
        available.push(View::Charts);
    }
    if available.is_empty() {
        return;
    }
    let requested =
        state
            .selected
            .unwrap_or(if live && chart && !live_controls::has_outputs(editor) {
                View::Charts
            } else {
                View::Results
            });
    let view = if available.contains(&requested) {
        requested
    } else {
        available[0]
    };
    let drawer = if view == View::Results {
        report.unwrap_or_default()
    } else if state.selected == Some(view) {
        state.auxiliary
    } else if live {
        Drawer::Expanded
    } else {
        Drawer::Collapsed
    };
    let available_height = root.available_height().max(0.);
    let max = available_height * 0.5;
    let limits = MIN_HEIGHT.min(max)..=max;
    let default_height = egui::remap_clamp(
        root.ctx().viewport_rect().height(),
        640. ..=900.,
        COMPACT_DEFAULT_HEIGHT..=DEFAULT_HEIGHT,
    );
    let height = match drawer {
        Drawer::Collapsed => STRIP_HEIGHT.min(available_height),
        Drawer::Expanded => state
            .height
            .unwrap_or(default_height)
            .clamp(*limits.start(), *limits.end()),
        Drawer::Maximized => available_height,
    };
    let height = if drawer == Drawer::Expanded {
        panels::dock_resize(root, PANEL, panels::ResizeEdge::Top, height, limits)
            .inspect(|height| editor.activity.analysis_tray.height = Some(*height))
            .unwrap_or(height)
    } else {
        height
    };
    let response = egui::Panel::bottom(PANEL)
        .resizable(false)
        .show_separator_line(false)
        .exact_size(height)
        .frame(widgets::surface::Surface::Analysis.frame())
        .show(root, |ui| {
            let rect = ui.available_rect_before_wrap();
            let header =
                egui::Rect::from_min_size(rect.min, egui::vec2(rect.width(), STRIP_HEIGHT));
            ui.allocate_rect(header, egui::Sense::hover());
            let (mut entity, inline) = strip(ui, editor, &available, view, drawer, header);
            if drawer == Drawer::Collapsed || height <= STRIP_HEIGHT {
                return;
            }
            let body = egui::Rect::from_min_max(
                egui::pos2(rect.left() + 8., header.bottom() + 4.),
                egui::pos2(rect.right() - 8., rect.bottom() - 4.),
            );
            ui.scope_builder(egui::UiBuilder::new().max_rect(body), |ui| {
                ui.set_clip_rect(body.intersect(ui.clip_rect()));
                if !inline && view != View::Results {
                    ui.horizontal(|ui| entity = picker(ui, editor, view));
                }
                match view {
                    View::Results => results::tray_body(ui, editor, rect.width() < DETAIL_WIDTH),
                    View::Charts => charts::tray(ui, editor, entity),
                    View::Controller => crate::run_ui::live_controls::data(ui, editor),
                }
            });
        });
    if drawer == Drawer::Expanded {
        panels::dock_grip(root, response.response.rect, panels::ResizeEdge::Top);
    }
}

fn picker(ui: &mut egui::Ui, editor: &mut Editor, view: View) -> Option<String> {
    match view {
        View::Charts => charts::picker(ui, editor),
        View::Controller => {
            live_controls::picker(ui, editor);
            None
        }
        View::Results => None,
    }
}

fn strip(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    views: &[View],
    current: View,
    drawer: Drawer,
    rect: egui::Rect,
) -> (Option<String>, bool) {
    use widgets::button::toolbar_icon;
    let mut entity = None;
    let mut inline = false;
    ui.scope_builder(
        egui::UiBuilder::new()
            .id_salt("test-tray-tabs")
            .max_rect(rect)
            .layout(egui::Layout::right_to_left(egui::Align::Center)),
        |ui| {
            ui.set_clip_rect(rect.intersect(ui.clip_rect()));
            ui.spacing_mut().item_spacing = egui::vec2(3., 0.);
            let is_results = current == View::Results;
            let (icon, next, label) = match (drawer, is_results) {
                (Drawer::Collapsed, true) => (Icon::View, Drawer::Expanded, "Expand results"),
                (Drawer::Collapsed, false) => (Icon::View, Drawer::Expanded, "Expand bottom panel"),
                (_, true) => (Icon::Collapse, Drawer::Collapsed, "Collapse results"),
                (_, false) => (Icon::Collapse, Drawer::Collapsed, "Collapse bottom panel"),
            };
            if toolbar_icon(ui, icon, label, label, None, true).clicked() {
                select(editor, current);
                set_drawer(editor, current, next);
            }
            let (icon, next, label) = match (drawer, is_results) {
                (Drawer::Maximized, true) => (Icon::Dock, Drawer::Expanded, "Restore results"),
                (Drawer::Maximized, false) => {
                    (Icon::Dock, Drawer::Expanded, "Restore bottom panel")
                }
                (_, true) => (Icon::Maximize, Drawer::Maximized, "Maximize results"),
                (_, false) => (Icon::Maximize, Drawer::Maximized, "Maximize bottom panel"),
            };
            if toolbar_icon(ui, icon, label, label, None, true).clicked() {
                select(editor, current);
                set_drawer(editor, current, next);
            }
            if is_results {
                results::tray_export(ui, editor);
            }
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.add_space(6.);
                let compact = rect.width() < 460.;
                if compact {
                    ui.spacing_mut().button_padding.x = 4.;
                }
                let tabs: Vec<_> = views
                    .iter()
                    .map(|&view| {
                        let label = view.label();
                        let visible = if compact && view == View::Results {
                            "Results"
                        } else if view == View::Charts
                            && views.contains(&View::Controller)
                            && !compact
                        {
                            "Simulation charts"
                        } else {
                            label
                        };
                        (visible, label)
                    })
                    .collect();
                let selected = views.iter().position(|view| *view == current).unwrap_or(0);
                if let Some(index) =
                    widgets::tabs::inline(ui, ui.id().with("destinations"), selected, &tabs)
                {
                    activate(editor, views[index]);
                }
                if matches!(current, View::Controller | View::Charts)
                    && drawer != Drawer::Collapsed
                    && ui.available_width() > 140.
                {
                    ui.separator();
                    inline = true;
                    entity = picker(ui, editor, current);
                } else if is_results && ui.available_width() > 36. {
                    ui.separator();
                    let include_details = rect.width() >= DETAIL_WIDTH;
                    results::tray_summary(ui, editor, include_details, compact);
                }
            });
        },
    );
    (entity, inline)
}

fn activate(editor: &mut Editor, view: View) {
    select(editor, view);
    if view == View::Results && results::tray_drawer(editor) != Some(Drawer::Maximized) {
        results::set_tray_drawer(editor, Drawer::Expanded);
    }
}
