//! Test shares one resizable bottom panel while the capture Inspector stays beside the viewport.
use super::*;
use crate::{run_ui::charts, scenario_ui as results, ui::panels};
use results::Drawer;

const STRIP_HEIGHT: f32 = 30.;
const COMPACT_DEFAULT_HEIGHT: f32 = 180.;
const DEFAULT_HEIGHT: f32 = 240.;
const MIN_HEIGHT: f32 = 120.;
const DETAIL_WIDTH: f32 = 650.;
// Keep the existing panel identity across the replacement of the results-only host.
const PANEL: &str = "scenario-results";

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum View {
    Results,
    Charts,
    Logs,
    Problems,
}

impl View {
    fn label(self) -> &'static str {
        match self {
            Self::Results => "Test results",
            Self::Charts => "Charts",
            Self::Logs => "Logs",
            Self::Problems => "Problems",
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
    let state = &mut editor.activity.test_tray;
    state.selected = Some(view);
    if view != View::Results && state.auxiliary == Drawer::Collapsed {
        state.auxiliary = Drawer::Expanded;
    }
}

pub(super) fn selected(editor: &Editor, view: View) -> bool {
    editor.activity.test_tray.selected.unwrap_or(View::Results) == view
}

pub(super) fn logs_open(editor: &Editor) -> bool {
    selected(editor, View::Logs) && editor.activity.test_tray.auxiliary != Drawer::Collapsed
}

pub(super) fn collapse_auxiliary(editor: &mut Editor) -> bool {
    let tray = &mut editor.activity.test_tray;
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
        editor.activity.test_tray.auxiliary = drawer;
    }
}

pub(super) fn show(root: &mut egui::Ui, editor: &mut Editor, has_model: bool) {
    let report = results::tray_drawer(editor);
    let chart = charts::available(editor);
    let detached_logs = panels::layout(root.ctx(), "console").detached;
    let state = &editor.activity.test_tray;
    if !has_model && report.is_none() && state.selected.is_none() {
        return;
    }
    let mut available = Vec::with_capacity(4);
    if report.is_some() {
        available.push(View::Results);
    }
    if chart {
        available.push(View::Charts);
    }
    if !detached_logs {
        available.push(View::Logs);
    }
    available.push(View::Problems);
    let requested = state.selected.unwrap_or(View::Results);
    let view = if available.contains(&requested) {
        requested
    } else {
        available[0]
    };
    let drawer = if view == View::Results {
        report.unwrap_or_default()
    } else if state.selected == Some(view) {
        state.auxiliary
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
            .inspect(|height| editor.activity.test_tray.height = Some(*height))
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
            strip(ui, editor, &available, view, drawer, header);
            if drawer == Drawer::Collapsed || height <= STRIP_HEIGHT {
                return;
            }
            let body = egui::Rect::from_min_max(
                egui::pos2(rect.left() + 8., header.bottom() + 4.),
                egui::pos2(rect.right() - 8., rect.bottom() - 4.),
            );
            ui.scope_builder(egui::UiBuilder::new().max_rect(body), |ui| {
                ui.set_clip_rect(body.intersect(ui.clip_rect()));
                match view {
                    View::Results => results::tray_body(ui, editor, rect.width() < DETAIL_WIDTH),
                    View::Charts => charts::tray(ui, editor),
                    View::Logs => console::tray_content(ui, editor, console::TrayView::Logs),
                    View::Problems => {
                        console::tray_content(ui, editor, console::TrayView::Problems)
                    }
                }
            });
        });
    if drawer == Drawer::Expanded {
        panels::dock_grip(root, response.response.rect, panels::ResizeEdge::Top);
    }
}

fn strip(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    views: &[View],
    current: View,
    drawer: Drawer,
    rect: egui::Rect,
) {
    use widgets::button::toolbar_icon;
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
            } else if current == View::Logs && panels::dock_button(ui, "console").clicked() {
                editor.console = true;
                editor.activity.test_tray.auxiliary = Drawer::Collapsed;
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
                if views.contains(&View::Results) && ui.available_width() > 36. {
                    ui.separator();
                    let include_details = is_results && rect.width() >= DETAIL_WIDTH;
                    results::tray_summary(ui, editor, include_details, compact);
                }
            });
        },
    );
}

fn activate(editor: &mut Editor, view: View) {
    select(editor, view);
    if view == View::Results && results::tray_drawer(editor) != Some(Drawer::Maximized) {
        results::set_tray_drawer(editor, Drawer::Expanded);
    }
}
