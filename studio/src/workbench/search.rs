//! A transient navigator over authored Project content and existing application actions.
pub(super) mod actions;
mod project;

use crate::{
    app::Editor,
    preparation::Job,
    ui::{icons, icons::Icon, theme, typography, widgets},
};
use bevy_egui::egui;
use std::time::Duration;

const WIDTH: f32 = 568.;
const ROW_HEIGHT: f32 = 41.;
const MAX_VISIBLE_ROWS: usize = 7;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Project,
    Action,
}

impl Mode {
    const ALL: [Self; 2] = [Self::Project, Self::Action];

    fn label(self) -> &'static str {
        match self {
            Self::Project => "Search Project",
            Self::Action => "Find Action",
        }
    }

    fn icon(self) -> Icon {
        match self {
            Self::Project => Icon::Search,
            Self::Action => Icon::FileCode,
        }
    }

    fn shortcut(self) -> egui::KeyboardShortcut {
        let modifiers = match self {
            Self::Project => egui::Modifiers::COMMAND,
            Self::Action => egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
        };
        egui::KeyboardShortcut::new(modifiers, egui::Key::P)
    }

    fn available(self, editor: &Editor) -> bool {
        self == Self::Action || super::activity::project_manifest(editor).is_some()
    }

    fn help(self) -> &'static str {
        match self {
            Self::Project => "Find authored content in the open Project.",
            Self::Action => "Find commands available in the current workspace.",
        }
    }
}

pub(super) struct Search {
    mode: Mode,
    query: String,
    selected: usize,
    focus: bool,
    reset_scroll: bool,
    project: Option<Result<project::Index, String>>,
    loading: Option<Job<project::Index>>,
}

impl Search {
    fn new(mode: Mode) -> Self {
        Self {
            mode,
            query: String::new(),
            selected: 0,
            focus: true,
            reset_scroll: true,
            project: None,
            loading: None,
        }
    }

    fn switch(&mut self, mode: Mode) {
        if mode != self.mode {
            self.mode = mode;
            self.query.clear();
            self.selected = 0;
            self.focus = true;
        }
    }
}

pub(super) fn active(editor: &Editor) -> bool {
    editor.activity.search.is_some()
}

fn can_open(editor: &Editor) -> bool {
    editor.session.is_some()
        && editor.design_draft.is_none()
        && !editor.navigation_has_edit()
        && !super::devices::has_cable_draft(editor)
        && !crate::scenario_ui::has_draft(editor)
        && !crate::ui::modal::task_owns_input(editor)
        && editor.native_utility_focus.is_none()
        && editor.run.grabbed.is_none()
}

fn open(editor: &mut Editor, mode: Mode) {
    editor.cancel_viewport_command();
    if let Some(search) = &mut editor.activity.search {
        search.switch(mode);
    } else {
        editor.activity.search = Some(Search::new(mode));
    }
}

#[cfg(target_os = "macos")]
pub(crate) fn native_available(editor: &Editor, project: bool) -> bool {
    can_open(editor) && (!project || Mode::Project.available(editor))
}

#[cfg(target_os = "macos")]
pub(crate) fn open_native(editor: &mut Editor, project: bool) {
    if native_available(editor, project) {
        open(editor, if project { Mode::Project } else { Mode::Action });
    }
}

pub(super) fn shortcuts(ctx: &egui::Context, editor: &mut Editor) {
    if !can_open(editor)
        || egui::Popup::is_any_open(ctx)
        || (!active(editor) && ctx.text_edit_focused())
    {
        return;
    }
    for mode in [Mode::Action, Mode::Project] {
        if ctx.input_mut(|input| input.consume_shortcut(&mode.shortcut())) {
            if mode.available(editor) {
                open(editor, mode);
            }
            return;
        }
    }
}

pub(super) fn toolbar(ui: &mut egui::Ui, editor: &mut Editor) {
    let available = can_open(editor);
    let button = widgets::button::toolbar_icon(
        ui,
        Icon::Search,
        "Search",
        "Search Project or Find Action",
        None,
        available,
    )
    .on_disabled_hover_text("Finish the current task to search.");
    widgets::submenu::popup(&button, |ui| {
        for mode in Mode::ALL {
            let mode_available = mode.available(editor);
            if widgets::submenu::command(
                ui,
                mode.icon(),
                mode.label(),
                &ui.ctx().format_shortcut(&mode.shortcut()),
                available && mode_available,
                if mode_available {
                    mode.help()
                } else {
                    "Open a Project to search its contents."
                },
            ) {
                open(editor, mode);
            }
        }
    });
}

enum ResultRow<'a> {
    Project(&'a project::Entry),
    Action(&'a actions::Action),
}

impl ResultRow<'_> {
    fn content(&self) -> (&str, &str, Icon) {
        match self {
            Self::Project(entry) => (&entry.label, &entry.detail, entry.icon),
            Self::Action(action) => (action.label, action.detail, action.icon),
        }
    }
}

pub(super) fn show(ctx: &egui::Context, editor: &mut Editor) {
    let Some(mut search) = editor.activity.search.take() else {
        return;
    };
    if crate::ui::modal::task_owns_input(editor) || editor.session.is_none() {
        return;
    }
    if search.mode == Mode::Project && search.project.is_none() && search.loading.is_none() {
        search.loading = Some(project::entries(editor));
    }
    if let Some(job) = &mut search.loading {
        if let Some(result) = job.poll() {
            search.project = Some(result);
            search.loading = None;
        } else {
            ctx.request_repaint_after(Duration::from_millis(35));
        }
    }

    let id = egui::Id::new("workspace-search");
    let frame = widgets::surface::Surface::Card
        .frame()
        .inner_margin(egui::Margin::same(12))
        .shadow(egui::epaint::Shadow {
            offset: [0, 8],
            blur: 26,
            spread: 0,
            color: egui::Color32::from_black_alpha(80),
        });
    let response = egui::Modal::new(id)
        .area(egui::Modal::default_area(id).anchor(
            egui::Align2::CENTER_TOP,
            egui::vec2(0., 100_f32.min(ctx.viewport_rect().height() * 0.16)),
        ))
        .frame(frame)
        .backdrop_color(egui::Color32::from_black_alpha(68))
        .show(ctx, |ui| contents(ui, editor, &mut search));

    match response.inner {
        Choice::Action(action) => action.invoke(editor),
        Choice::Project(index) => {
            if let Some(entry) = search
                .project
                .as_ref()
                .and_then(|result| result.as_ref().ok())
                .and_then(|project| project.rows.get(index))
                && !project::reveal(editor, ctx, entry)
                && !crate::ui::modal::task_owns_input(editor)
            {
                search.focus = true;
                editor.activity.search = Some(search);
            }
        }
        Choice::Stay if !response.should_close() => {
            editor.activity.search = Some(search);
        }
        Choice::Close | Choice::Stay => {}
    }
}

enum Choice {
    Stay,
    Close,
    Project(usize),
    Action(&'static actions::Action),
}

fn contents(ui: &mut egui::Ui, editor: &Editor, search: &mut Search) -> Choice {
    ui.set_width(WIDTH.min(ui.ctx().viewport_rect().width() - 48.));
    let query_id = ui.make_persistent_id("workspace-search-query");
    let (movement, confirm) = if ui.memory(|memory| memory.has_focus(query_id)) {
        ui.input_mut(|input| {
            let down = input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown);
            let up = input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp);
            let confirm = input.consume_key(egui::Modifiers::NONE, egui::Key::Enter);
            (i32::from(down) - i32::from(up), confirm)
        })
    } else {
        (0, false)
    };
    let (mode, close) = ui
        .horizontal(|ui| {
            let mut chosen = search.mode;
            for mode in Mode::ALL {
                if ui
                    .add_enabled(
                        mode.available(editor),
                        egui::Button::selectable(mode == search.mode, mode.label()),
                    )
                    .on_hover_text(ui.ctx().format_shortcut(&mode.shortcut()))
                    .on_disabled_hover_text("Open a Project to search its contents.")
                    .clicked()
                {
                    chosen = mode;
                }
            }
            let close = ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                widgets::button::toolbar_icon(
                    ui,
                    Icon::Close,
                    "Close search",
                    "Close search · Esc",
                    None,
                    true,
                )
                .clicked()
            });
            (chosen, close.inner)
        })
        .inner;
    if close {
        return Choice::Close;
    }
    search.switch(mode);
    let project = search.mode == Mode::Project;
    let start = std::mem::take(&mut search.focus);
    ui.add_space(5.);
    let input = ui.add(
        egui::TextEdit::singleline(&mut search.query)
            .id(query_id)
            .desired_width(f32::INFINITY)
            .min_size(egui::vec2(0., 34.))
            .margin(egui::Margin::symmetric(10, 6))
            .vertical_align(egui::Align::Center)
            .hint_text(if project {
                "Search names and paths…"
            } else {
                "Search available actions…"
            }),
    );
    input.widget_info(|| {
        egui::WidgetInfo::text_edit(true, &search.query, &search.query, search.mode.label())
    });
    if start {
        input.request_focus();
    }

    let mut ranked = Vec::new();
    let query = search.query.to_lowercase();
    let terms: Vec<_> = query.split_whitespace().collect();
    if project {
        if let Some(Ok(entries)) = &search.project {
            ranked.extend(
                entries
                    .rows
                    .iter()
                    .enumerate()
                    .filter_map(|(index, entry)| {
                        let row = ResultRow::Project(entry);
                        rank(&row, &query, &terms).map(|rank| (rank, index, row))
                    }),
            );
        }
    } else {
        ranked.extend(
            actions::ACTIONS
                .iter()
                .enumerate()
                .filter(|(_, action)| action.available(editor))
                .filter_map(|(index, action)| {
                    let row = ResultRow::Action(action);
                    rank(&row, &query, &terms).map(|rank| (rank, index, row))
                }),
        );
    }
    ranked.sort_by_key(|(rank, _, _)| *rank);
    if start || input.changed() {
        search.selected = 0;
        search.reset_scroll = true;
    }
    let last = ranked.len().saturating_sub(1);
    search.selected = search
        .selected
        .saturating_add_signed(movement as isize)
        .min(last);
    let height = (ROW_HEIGHT * ranked.len().min(MAX_VISIBLE_ROWS) as f32)
        .min(ui.ctx().viewport_rect().height() * 0.49);
    let mut chosen = if confirm && input.has_focus() {
        ranked.get(search.selected).map(|(_, index, _)| *index)
    } else {
        None
    };
    let has_results = !ranked.is_empty();
    if !has_results {
        ui.allocate_ui(egui::vec2(ui.available_width(), 58.), |ui| {
            ui.set_min_height(58.);
            ui.add_space(10.);
            if project {
                match &search.project {
                    None => {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.weak("Reading Project sources…");
                        });
                        return;
                    }
                    Some(Err(error)) => {
                        ui.colored_label(theme::ERROR.color(), "Could not read Project sources.");
                        widgets::diagnostics::disclosure(ui, "Details", error);
                        if ui.button("Retry").clicked() {
                            search.project = None;
                            ui.ctx().request_repaint();
                        }
                        return;
                    }
                    _ => {}
                }
            }
            ui.weak(if project {
                "No matches. Try an object name, ID, or path."
            } else {
                "No available actions match this search."
            });
        });
    } else {
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 0.;
            let mut list = egui::ScrollArea::vertical()
                .id_salt("workbench-search-results")
                .max_height(height)
                .min_scrolled_height(height)
                .auto_shrink([false, false]);
            if std::mem::take(&mut search.reset_scroll) {
                list = list.vertical_scroll_offset(0.);
            } else if movement != 0 {
                let list_id = ui.make_persistent_id(egui::IdSalt::new("workbench-search-results"));
                let old_offset = egui::scroll_area::State::load(ui.ctx(), list_id)
                    .map_or(0., |state| state.offset.y);
                let top = search.selected as f32 * ROW_HEIGHT;
                list = list.vertical_scroll_offset(
                    old_offset.clamp((top + ROW_HEIGHT - height).max(0.), top),
                );
            }
            list.show_rows(ui, ROW_HEIGHT, ranked.len(), |ui, rows| {
                for position in rows {
                    let (_, index, result) = &ranked[position];
                    let (label, detail, icon) = result.content();
                    let hint = match result {
                        ResultRow::Action(action) => {
                            action.shortcut.map(|key| ui.ctx().format_shortcut(&key))
                        }
                        ResultRow::Project(_) => None,
                    };
                    let response = ui
                        .push_id(index, |ui| {
                            row(
                                ui,
                                label,
                                detail,
                                icon,
                                hint.as_deref(),
                                position == search.selected,
                            )
                        })
                        .inner;
                    if response.clicked() {
                        chosen = Some(*index);
                    }
                }
            });
        });
    }
    if project
        && let Some(Ok(index)) = &search.project
        && index.skipped != 0
    {
        ui.label(
            egui::RichText::new(format!(
                "Could not resolve {} Project sources.",
                index.skipped
            ))
            .small()
            .color(theme::WARNING.color()),
        );
    }
    ui.separator();
    ui.horizontal(|ui| {
        if has_results {
            ui.label(egui::RichText::new("↑ ↓  Choose").small().weak());
            ui.add_space(6.);
            ui.label(
                egui::RichText::new(if project {
                    "Return  Open"
                } else {
                    "Return  Run action"
                })
                .small()
                .weak(),
            );
            ui.add_space(6.);
        }
        ui.label(egui::RichText::new("Esc  Close").small().weak());
    });
    match chosen {
        Some(index) if project => Choice::Project(index),
        Some(index) => Choice::Action(&actions::ACTIONS[index]),
        None => Choice::Stay,
    }
}

fn rank(row: &ResultRow<'_>, query: &str, terms: &[&str]) -> Option<u8> {
    if terms.is_empty() {
        return Some(0);
    }
    let (label, detail, _) = row.content();
    let label = label.to_lowercase();
    let detail = detail.to_lowercase();
    if !terms.iter().all(|term| {
        label.contains(term)
            || match row {
                ResultRow::Action(_) => detail
                    .split(|c: char| !c.is_alphanumeric())
                    .any(|word| word.starts_with(term)),
                ResultRow::Project(_) => detail.contains(term),
            }
    }) {
        return None;
    }
    Some(if label == query.trim() {
        0
    } else if label.starts_with(query.trim()) {
        1
    } else if terms.iter().all(|term| label.contains(term)) {
        2
    } else {
        3
    })
}

fn row(
    ui: &mut egui::Ui,
    label: &str,
    detail: &str,
    icon: Icon,
    hint: Option<&str>,
    selected: bool,
) -> egui::Response {
    let response = ui.add(
        egui::Button::new("")
            .frame(false)
            .min_size(egui::vec2(ui.available_width(), ROW_HEIGHT)),
    );
    let rect = response.rect;
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    if selected || response.hovered() {
        painter.rect_filled(
            rect,
            theme::BUTTON_RADIUS,
            if selected {
                theme::SELECTED
            } else {
                theme::HOVER
            }
            .color(),
        );
    }
    if response.has_focus() {
        painter.rect_stroke(
            rect.shrink(1.),
            theme::BUTTON_RADIUS,
            egui::Stroke::new(1., theme::ACCENT.color()),
            egui::StrokeKind::Inside,
        );
    }
    let main = theme::TEXT.color();
    let secondary = theme::SECONDARY.color();
    icons::paint_sized(
        &painter,
        rect.left_center() + egui::vec2(17., 0.),
        icon,
        secondary,
        16.,
    );
    let mut right = rect.right() - 9.;
    if let Some(hint) = hint {
        let galley =
            painter.layout_no_wrap(hint.to_owned(), egui::FontId::proportional(11.), secondary);
        right -= galley.size().x;
        painter.galley(
            egui::pos2(right, rect.center().y - galley.size().y / 2.),
            galley,
            secondary,
        );
        right -= 12.;
    }
    let left = rect.left() + 34.;
    for (text, y, font, color) in [
        (
            label,
            -8.,
            typography::semibold(typography::ITEM_TITLE),
            main,
        ),
        (detail, 8., egui::FontId::proportional(11.), secondary),
    ] {
        let mut job =
            egui::text::LayoutJob::simple(text.to_owned(), font, color, (right - left).max(1.));
        job.wrap.max_rows = 1;
        let galley = painter.layout_job(job);
        painter.galley(
            egui::pos2(left, rect.center().y + y - galley.size().y / 2.),
            galley,
            color,
        );
    }
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::SelectableLabel,
            true,
            selected,
            format!("{label} · {detail}"),
        )
    });
    response.on_hover_text(format!("{label}\n{detail}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui_qualification::{context, frame};

    fn key(key: egui::Key, modifiers: egui::Modifiers) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }
    }

    #[test]
    fn search_for_move_play_and_pause_uses_the_room_controls() {
        let directory = tempfile::tempdir().unwrap();
        let entry = crate::setup::starter::instantiate(directory.path()).unwrap();
        let mut editor = Editor::testing(crate::documents::DocumentSession::open(entry).unwrap());
        let ctx = context();
        let select = |editor: &mut Editor, command: &str| {
            frame(&ctx, editor, vec![]);
            frame(&ctx, editor, vec![]);
            assert!(can_open(editor), "cannot open search for {command}");
            frame(
                &ctx,
                editor,
                vec![key(
                    egui::Key::P,
                    egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
                )],
            );
            frame(&ctx, editor, vec![]);
            assert!(active(editor), "search stayed closed for {command}");
            let results = frame(&ctx, editor, vec![egui::Event::Text(command.to_owned())]);
            assert!(
                results
                    .keys()
                    .any(|label| label.starts_with(&format!("{command} · "))),
                "{:?}",
                results.keys()
            );
            assert!(!results.keys().any(|label| label.starts_with("Frame All ·")));
            frame(
                &ctx,
                editor,
                vec![key(egui::Key::Enter, egui::Modifiers::NONE)],
            );
            assert!(!active(editor));
        };
        editor.select(phoxal::model::identity::ObjectId::new("crate").unwrap());
        select(&mut editor, "Move");
        assert!(super::super::spatial::room_move(&editor));
        frame(
            &ctx,
            &mut editor,
            vec![key(egui::Key::Escape, egui::Modifiers::NONE)],
        );
        assert!(!super::super::spatial::room_move(&editor));
        select(&mut editor, "Play");
        assert!(editor.run.preparing);
        let deadline = std::time::Instant::now() + Duration::from_secs(8);
        let wait = |editor: &mut Editor, mode| {
            while editor.run.state.mode != mode {
                assert!(
                    std::time::Instant::now() < deadline,
                    "{:?} {:?}",
                    editor.error,
                    editor.run.error
                );
                std::thread::sleep(Duration::from_millis(5));
                editor.poll();
            }
        };
        wait(&mut editor, crate::run::Mode::Running);
        select(&mut editor, "Pause");
        wait(&mut editor, crate::run::Mode::Paused);
        select(&mut editor, "Stop");
        assert_eq!(editor.run.state.mode, crate::run::Mode::Stopped);
    }

    #[test]
    fn inspecting_wiring_or_hardware_never_starts_simulation() {
        let mut editor = Editor::testing(
            crate::documents::DocumentSession::open(crate::test_data::path(
                "examples/robotics/differential-drive/system.xml",
            ))
            .unwrap(),
        );
        for label in ["Open wiring", "Edit design", "Open hardware", "Edit design"] {
            let action = actions::ACTIONS
                .iter()
                .find(|action| action.label == label)
                .unwrap();
            assert!(action.available(&editor), "{label}");
            action.invoke(&mut editor);
            assert!(!editor.run.preparing && editor.run.state.mode == crate::run::Mode::Stopped);
            assert_eq!(editor.document_tabs().len(), 1);
        }
    }

    #[test]
    fn action_search_routes_the_active_command_and_owns_escape_and_return() {
        use super::super::activity::Activity;

        let (_directory, mut editor) = Editor::testing_rover();
        let ctx = context();
        let original = editor.document().unwrap().digest();
        frame(
            &ctx,
            &mut editor,
            vec![key(
                egui::Key::P,
                egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
            )],
        );
        assert!(editor.activity.search.as_ref().unwrap().mode == Mode::Action);
        frame(&ctx, &mut editor, vec![]);
        let labels = frame(
            &ctx,
            &mut editor,
            vec![egui::Event::Text("start hardware".to_owned())],
        );
        assert!(labels.contains_key("No available actions match this search."));
        frame(
            &ctx,
            &mut editor,
            vec![key(egui::Key::Escape, egui::Modifiers::NONE)],
        );
        assert!(!active(&editor));
        assert_eq!(Activity::current(&editor), Activity::Design);

        frame(
            &ctx,
            &mut editor,
            vec![key(
                egui::Key::P,
                egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
            )],
        );
        frame(&ctx, &mut editor, vec![]);
        let labels = frame(
            &ctx,
            &mut editor,
            vec![egui::Event::Text("open".to_owned())],
        );
        assert!(
            labels
                .keys()
                .any(|label| label.starts_with("Open wiring ·"))
        );
        assert!(
            labels
                .keys()
                .any(|label| label.starts_with("Open hardware ·"))
        );
        frame(
            &ctx,
            &mut editor,
            vec![key(egui::Key::ArrowDown, egui::Modifiers::NONE)],
        );
        assert_eq!(editor.activity.search.as_ref().unwrap().selected, 1);
        frame(
            &ctx,
            &mut editor,
            vec![key(egui::Key::ArrowUp, egui::Modifiers::NONE)],
        );
        assert_eq!(editor.activity.search.as_ref().unwrap().selected, 0);
        frame(&ctx, &mut editor, vec![egui::Event::Text(" wiring".into())]);
        frame(
            &ctx,
            &mut editor,
            vec![key(egui::Key::Enter, egui::Modifiers::NONE)],
        );
        assert!(!active(&editor));
        assert_eq!(Activity::current(&editor), Activity::Wiring);
        assert_eq!(editor.document().unwrap().digest(), original);
    }
}
