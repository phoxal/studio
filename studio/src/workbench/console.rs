//! Shared Console for current issues and retained application messages.
mod problems;
mod reveal;

use super::*;
use crate::diagnostics::{Log, Message};
use std::collections::BTreeSet;
use tracing::Level;

pub struct Console {
    pub(super) log: Log,
    enabled: [bool; 4],
    collapse: bool,
    expanded: BTreeSet<u64>,
    search: String,
    current: problems::Current,
    filter: Filter,
    severity: Option<Severity>,
}
impl Default for Console {
    fn default() -> Self {
        Self {
            log: crate::diagnostics::application_log(),
            enabled: [true; 4],
            collapse: false,
            expanded: BTreeSet::new(),
            search: String::new(),
            current: problems::Current::default(),
            filter: Filter::CurrentIssues,
            severity: None,
        }
    }
}
impl Console {
    pub(super) fn show_current(&mut self, severity: Option<Severity>) {
        self.filter = Filter::CurrentIssues;
        self.severity = severity;
    }

    pub(super) fn show_all(&mut self) {
        self.filter = Filter::AllMessages;
    }

    pub(super) fn issue_count(&self, severity: Severity) -> usize {
        self.current.count(severity)
    }

    fn rows(&self) -> Vec<Row> {
        let query = self.search.to_lowercase();
        // Collapse before filtering so hidden intervening messages remain a boundary.
        let mut rows: Vec<Row> = Vec::new();
        for entry in self.log.messages() {
            if self.collapse
                && let Some(last) = rows.last_mut()
                && last.entry.level == entry.level
                && last.entry.target == entry.target
                && last.entry.message == entry.message
                && last.entry.fields == entry.fields
            {
                last.count += 1;
                last.last_time = entry.triggered_at.clone();
            } else {
                rows.push(Row {
                    last_time: entry.triggered_at.clone(),
                    entry,
                    count: 1,
                });
            }
        }
        rows.retain(|row| {
            self.enabled[Category::of(&row.entry) as usize]
                && (query.is_empty() || row.entry.message.to_lowercase().contains(&query))
        });
        rows
    }
}
#[cfg(test)]
mod qualification {
    use super::*;
    use tracing_subscriber::prelude::*;
    #[test]
    fn retained_log_filtering_preserves_categories_details_and_duplicate_boundaries() {
        let log = Log::default();
        let subscriber = tracing_subscriber::registry().with(log.layer());
        tracing::subscriber::with_default(subscriber, || {
            tracing::info!(target: "runtime", object="base", "Ready");
            tracing::info!(target: "runtime", object="base", "Ready");
            tracing::warn!(target: "runtime", "Supply disconnected");
            tracing::info!(target: "runtime", object="base", "Ready");
            tracing::error!(target: "runtime", "Driver failed");
            tracing::info!(target: "phoxal_studio::authoring", "Source saved");
        });
        let mut console = Console {
            log,
            ..Default::default()
        };
        assert_eq!(console.rows().len(), 6);
        console.collapse = true;
        let rows = console.rows();
        assert_eq!(rows.len(), 5);
        assert_eq!(rows[0].count, 2);
        assert_eq!(
            rows[2].count, 1,
            "an intervening event ends a duplicate group"
        );
        assert_eq!(rows[0].entry.fields["object"], "base");
        console.search = "rEaDy".into();
        assert_eq!(console.rows().len(), 2);
        console.enabled[Category::Messages as usize] = false;
        assert!(console.rows().is_empty());
        console.search.clear();
        assert_eq!(console.rows().len(), 3);
        console.enabled[Category::Warnings as usize] = false;
        console.enabled[Category::Editor as usize] = false;
        assert_eq!(console.rows()[0].entry.message, "Driver failed");
        console.log.clear();
        assert!(console.rows().is_empty());
    }

    #[test]
    fn current_issues_follow_authoring_independently_of_console_history() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(
            folder.path().join("component.xml"),
            r#"<component schema="1" uid="uid://fivcukrkfivcukrkfivcukrkfi" name="Console review">
              <solid id="body" geometry="box" size="0.1 0.1 0.1"/><primary body="body"/>
            </component>"#,
        )
        .unwrap();
        let session = crate::documents::DocumentSession::open(folder.path()).unwrap();
        let mut editor = Editor::testing(session);
        let log = Log::default();
        let dispatch = tracing::Dispatch::new(tracing_subscriber::registry().with(log.layer()));
        editor.console_view.log = log.clone();

        let messages = |editor: &mut Editor, filter| {
            let ctx = egui::Context::default();
            crate::ui::install(&ctx);
            ctx.enable_accesskit();
            let frame = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(800., 180.),
                    )),
                    ..Default::default()
                },
                |ui| filtered_content(ui, editor, filter),
            );
            let labels = frame
                .platform_output
                .accesskit_update
                .as_ref()
                .unwrap()
                .nodes
                .iter()
                .filter_map(|(_, node)| node.label().or_else(|| node.value()).map(str::to_owned))
                .collect::<Vec<_>>();
            frame.drop_without_applying_deltas();
            labels
        };

        let asset_problem = "Cannot load the authored mesh";
        editor.assets.errors.push(asset_problem.to_owned().into());
        tracing::dispatcher::with_default(&dispatch, || collect(&mut editor));
        assert_eq!(editor.console_view.issue_count(Severity::Error), 1);
        assert!(log.messages().iter().any(|m| m.message == asset_problem));
        log.clear();
        let labels = messages(&mut editor, Filter::CurrentIssues);
        assert!(
            labels.iter().any(|label| label == asset_problem),
            "{labels:?}"
        );

        editor.assets.errors.clear();
        let retained_warning = "Previous run lost its Host";
        tracing::dispatcher::with_default(&dispatch, || {
            tracing::warn!(target: "runtime", "{retained_warning}");
            collect(&mut editor);
        });
        assert_eq!(editor.console_view.issue_count(Severity::Error), 0);
        let labels = messages(&mut editor, Filter::CurrentIssues);
        assert!(labels.iter().any(|label| label == "No current issues."));
        assert!(!labels.iter().any(|label| label == retained_warning));
        let labels = messages(&mut editor, Filter::AllMessages);
        assert!(
            labels.iter().any(|label| label == retained_warning),
            "{labels:?}"
        );
    }
}
#[derive(Clone, Copy)]
#[repr(usize)]
enum Category {
    Messages,
    Errors,
    Warnings,
    Editor,
}
impl Category {
    const ALL: [Self; 4] = [Self::Messages, Self::Errors, Self::Warnings, Self::Editor];
    fn of(entry: &Message) -> Self {
        match entry.level {
            Level::ERROR => Self::Errors,
            Level::WARN => Self::Warnings,
            _ if matches!(
                entry.target.as_str(),
                "phoxal_studio::editor" | "phoxal_studio::workbench" | "phoxal_studio::authoring"
            ) =>
            {
                Self::Editor
            }
            _ => Self::Messages,
        }
    }
    fn presentation(self) -> (Icon, &'static str, egui::Color32) {
        match self {
            Self::Messages => (Icon::Info, "Messages", theme::TEXT.color()),
            Self::Errors => (Icon::Error, "Errors", theme::ERROR.color()),
            Self::Warnings => (Icon::Warning, "Warnings", theme::WARNING.color()),
            Self::Editor => (Icon::FileCode, "Editor messages", theme::SECONDARY.color()),
        }
    }
}
struct Row {
    entry: Message,
    count: usize,
    last_time: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Filter {
    CurrentIssues,
    AllMessages,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Severity {
    Error,
    Warning,
}

impl Severity {
    pub(super) const ALL: [Self; 2] = [Self::Error, Self::Warning];

    fn level(self) -> Level {
        match self {
            Self::Error => Level::ERROR,
            Self::Warning => Level::WARN,
        }
    }

    pub(super) fn plural(self) -> &'static str {
        match self {
            Self::Error => "errors",
            Self::Warning => "warnings",
        }
    }

    pub(super) fn name(self, count: usize) -> &'static str {
        match (self, count) {
            (Self::Error, 1) => "error",
            (Self::Warning, 1) => "warning",
            _ => self.plural(),
        }
    }

    pub(super) fn appearance(self) -> (Icon, egui::Color32) {
        match self {
            Self::Error => (Icon::Error, theme::ERROR.color()),
            Self::Warning => (Icon::Warning, theme::WARNING.color()),
        }
    }
}

fn filtered_content(ui: &mut egui::Ui, editor: &mut Editor, filter: Filter) {
    match filter {
        Filter::AllMessages => panel(ui, &mut editor.console_view),
        Filter::CurrentIssues => problems::show(ui, editor, editor.console_view.severity),
    }
}

fn scope_controls(ui: &mut egui::Ui, console: &mut Console) {
    if let Some(selected) = widgets::tabs::inline(
        ui,
        ui.make_persistent_id("console-scope"),
        usize::from(console.filter == Filter::AllMessages),
        &[
            ("Current issues", "Current issues"),
            ("All messages", "All messages"),
        ],
    ) {
        if selected == 0 {
            console.show_current(None);
        } else {
            console.show_all();
        }
    }
    if console.filter == Filter::CurrentIssues
        && let Some(severity) = console.severity
    {
        ui.separator();
        let label = match severity {
            Severity::Error => "Errors only",
            Severity::Warning => "Warnings only",
        };
        ui.colored_label(severity.appearance().1, label);
        if widgets::button::toolbar_icon(
            ui,
            Icon::Close,
            "Show all severities",
            "Clear the severity filter",
            None,
            true,
        )
        .clicked()
        {
            console.show_current(None);
        }
    }
}

pub fn panel(ui: &mut egui::Ui, console: &mut Console) {
    ui.spacing_mut().item_spacing.y = 2.;
    let mut counts = [0; 4];
    for entry in console.log.messages() {
        counts[Category::of(&entry) as usize] += 1;
    }
    let widths = Category::ALL
        .map(|category| widgets::button::toolbar_count_width(ui, counts[category as usize]));
    let filters_width = widths.iter().sum::<f32>() + 12.;
    let wide = ui.available_width() >= filters_width + 72. + 120.;
    let mut filter_rows = 1;
    let mut used = 0.;
    for width in widths {
        if used > 0. && used + 4. + width > ui.available_width() {
            filter_rows += 1;
            used = width;
        } else {
            used += if used > 0. { 4. + width } else { width };
        }
    }
    let footer = if wide {
        48.
    } else {
        48. + filter_rows as f32 * 36.
    };
    let output_height = (ui.available_height() - footer).max(0.);
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), output_height),
        egui::Layout::top_down(egui::Align::Min),
        |ui| {
            output(ui, console);
        },
    );
    ui.separator();
    toolbar(ui, console, counts, filters_width, wide);
}
fn toolbar(
    ui: &mut egui::Ui,
    console: &mut Console,
    counts: [usize; 4],
    filters_width: f32,
    wide: bool,
) {
    ui.spacing_mut().item_spacing = egui::vec2(4., 4.);
    ui.horizontal(|ui| {
        actions(ui, console);
        let reserved = if wide { filters_width + 4. } else { 0. };
        search(ui, console, (ui.available_width() - reserved).max(40.));
        if wide {
            filters(ui, console, counts);
        }
    });
    if !wide {
        ui.horizontal_wrapped(|ui| filters(ui, console, counts));
    }
}
fn actions(ui: &mut egui::Ui, console: &mut Console) {
    let messages = console.log.messages();
    if widgets::button::toolbar_icon(
        ui,
        Icon::Clear,
        "Clear",
        "Clear Console history",
        None,
        !messages.is_empty(),
    )
    .clicked()
    {
        console.log.clear();
        console.expanded.clear();
    }
    if widgets::button::toolbar_icon(
        ui,
        Icon::Collapse,
        "Collapse duplicates",
        "Collapse consecutive identical messages and show their occurrence count",
        Some(console.collapse),
        true,
    )
    .clicked()
    {
        console.collapse = !console.collapse;
    }
}
fn filters(ui: &mut egui::Ui, console: &mut Console, counts: [usize; 4]) {
    for category in Category::ALL {
        let (icon, label, color) = category.presentation();
        let i = category as usize;
        if widgets::button::toolbar_count(ui, icon, label, counts[i], console.enabled[i], color)
            .clicked()
        {
            console.enabled[i] = !console.enabled[i];
        }
    }
}
fn search(ui: &mut egui::Ui, console: &mut Console, width: f32) {
    let response = ui.add_sized(
        [width, 30.],
        egui::TextEdit::singleline(&mut console.search)
            .hint_text("Filter messages…")
            .margin(egui::Margin {
                left: 8,
                right: 30,
                top: 5,
                bottom: 5,
            }),
    );
    response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::TextEdit,
            ui.is_enabled(),
            "Filter messages",
        )
    });
    if console.search.is_empty() {
        crate::ui::icons::paint(
            ui.painter(),
            response.rect.right_center() - egui::vec2(15., 0.),
            Icon::Search,
            theme::SECONDARY.color(),
        );
    } else {
        let rect = egui::Rect::from_center_size(
            response.rect.right_center() - egui::vec2(15., 0.),
            egui::vec2(26., 28.),
        );
        let clear = ui.interact(rect, response.id.with("clear"), egui::Sense::click());
        clear.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::WidgetType::Button,
                ui.is_enabled(),
                "Clear message filter",
            )
        });
        crate::ui::icons::paint(
            ui.painter(),
            rect.center(),
            Icon::Close,
            if clear.hovered() {
                theme::TEXT.color()
            } else {
                theme::SECONDARY.color()
            },
        );
        if clear.on_hover_text("Clear message filter").clicked() {
            console.search.clear();
            response.request_focus();
        }
    }
}
fn output(ui: &mut egui::Ui, console: &mut Console) {
    let retained = console
        .log
        .messages()
        .into_iter()
        .map(|m| m.id)
        .collect::<BTreeSet<_>>();
    console.expanded.retain(|id| retained.contains(id));
    let omitted = console.log.omitted();
    if omitted > 0 {
        ui.colored_label(
            theme::WARNING.color(),
            format!("{omitted} older messages omitted from Console history."),
        );
    }
    egui::ScrollArea::vertical()
        .id_salt("console-output")
        .min_scrolled_height(0.)
        .auto_shrink([false, false])
        .stick_to_bottom(console.expanded.is_empty())
        .show(ui, |ui| {
            let rows = console.rows();
            if rows.is_empty() {
                ui.weak(if console.log.messages().is_empty() {
                    "Console is clear. Application output appears here."
                } else {
                    "No matching messages. Adjust the filters to show more output."
                });
            }
            for row in rows {
                let entry = row.entry;
                ui.push_id(entry.id, |ui| {
                    let expanded = console.expanded.contains(&entry.id);
                    let (icon, color) = match entry.level {
                        Level::ERROR => (Some(Icon::Error), theme::ERROR.color()),
                        Level::WARN => (Some(Icon::Warning), theme::WARNING.color()),
                        _ => (None, theme::TEXT.color()),
                    };
                    let response = widgets::log_row::LogRow {
                        message: &entry.message,
                        icon,
                        color,
                        occurrences: row.count,
                        expanded,
                    }
                    .show(ui);
                    if response.clicked() {
                        if expanded {
                            console.expanded.remove(&entry.id);
                        } else {
                            console.expanded.insert(entry.id);
                            // Keep the clicked message reachable when its details grow the log.
                            response.scroll_to_me(Some(egui::Align::Min));
                        }
                    }
                    if console.expanded.contains(&entry.id) {
                        egui::Frame::new()
                            .fill(theme::INPUT.color())
                            .inner_margin(8.)
                            .show(ui, |ui| {
                                ui.set_min_width((ui.available_width() - 16.).max(0.));
                                detail(ui, "Triggered", &entry.triggered_at);
                                detail(ui, "Source", &entry.target);
                                detail(ui, "Level", entry.level.as_str());
                                if row.count > 1 {
                                    detail(
                                        ui,
                                        "Occurrences",
                                        &format!(
                                            "{} · {} to {}",
                                            row.count, entry.triggered_at, row.last_time
                                        ),
                                    );
                                }
                                for (key, value) in &entry.fields {
                                    detail(
                                        ui,
                                        key,
                                        &value
                                            .as_str()
                                            .map(str::to_owned)
                                            .unwrap_or_else(|| value.to_string()),
                                    );
                                }
                            });
                    }
                });
            }
        });
}
fn detail(ui: &mut egui::Ui, key: &str, value: &str) {
    ui.horizontal_top(|ui| {
        ui.add_sized(
            [80., 18.],
            egui::Label::new(
                egui::RichText::new(key)
                    .small()
                    .color(theme::SECONDARY.color()),
            ),
        );
        ui.add(
            egui::Label::new(egui::RichText::new(value).monospace().size(11.))
                .selectable(true)
                .wrap(),
        );
    });
}

pub fn show(root: &mut egui::Ui, editor: &mut Editor) {
    use ui::panels::{ResizeEdge, dock_grip, dock_resize};

    const PANEL: &str = "app-console";
    const MIN_HEIGHT: f32 = 140.;
    if crate::ui::panels::request(root.ctx(), "console", "Console") {
        return;
    }
    let maximum = (root.available_height() - 160.).max(MIN_HEIGHT);
    let mut height = editor.preferences.console_height.clamp(MIN_HEIGHT, maximum);
    if let Some(resized) = dock_resize(root, PANEL, ResizeEdge::Top, height, MIN_HEIGHT..=maximum) {
        editor.preferences.console_height = resized;
        height = resized;
    }
    let response = egui::Panel::bottom(PANEL)
        .resizable(false)
        .exact_size(height)
        .frame(
            widgets::surface::Surface::Console
                .frame()
                .inner_margin(egui::Margin::symmetric(8, 2)),
        )
        .show(root, |ui| {
            // Panel measures its contents. Fill the granted height so a sparse log
            // cannot shrink the user's resize back to its natural content height.
            ui.set_min_height(ui.available_height());
            header(ui, editor);
            filtered_content(ui, editor, editor.console_view.filter);
        });
    dock_grip(root, response.response.rect, ResizeEdge::Top);
}
fn header(ui: &mut egui::Ui, editor: &mut Editor) {
    let mut close = false;
    let mut redock = false;
    ui.horizontal(|ui| {
        scope_controls(ui, &mut editor.console_view);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            close = widgets::button::toolbar_icon(
                ui,
                Icon::Close,
                "Close Console",
                "Hide Console",
                None,
                true,
            )
            .clicked();
            let detached = crate::ui::panels::native(ui.ctx(), "console");
            redock = crate::ui::panels::dock_button(ui, "console").clicked() && detached;
        });
    });
    if close {
        editor.console = false;
    } else if redock {
        restore_work_area(editor);
    }
    ui.separator();
}
pub fn detached(ctx: &egui::Context, editor: &mut Editor) {
    egui::CentralPanel::default()
        .frame(widgets::surface::Surface::Console.frame().inner_margin(12.))
        .show(
            &mut egui::Ui::new(
                ctx.clone(),
                "detached-console".into(),
                egui::UiBuilder::new().max_rect(ctx.viewport_rect()),
            ),
            |ui| {
                header(ui, editor);
                filtered_content(ui, editor, editor.console_view.filter);
            },
        );
}

/// Persistent authoring diagnostics enter tracing once per transition.
pub(super) fn collect(editor: &mut Editor) {
    let issues = problems::capture(editor);
    editor.console_view.current.replace(issues);
}
