//! Translate editor commands and selections into versioned requests against one managed session.
use super::*;
use crate::language::{self, Action, Answer, Client, Completion, Location, Position, Request};
use std::collections::BTreeMap;

enum ResultView {
    Choices(Request, Vec<Completion>),
    Locations(Vec<Location>),
    Source(Location, String),
    Notice(String),
}

enum Reply {
    Action(Request, Answer),
    Source(Location, String),
}

#[derive(Default)]
pub(super) struct Insight {
    client: Option<Client>,
    task: Option<Job<(Client, Reply)>>,
    result: Option<ResultView>,
    progress: crate::software_check::CheckProgress,
    issue: Option<String>,
    selected: usize,
    automatic: Option<Instant>,
    pending: Option<Action>,
    last_used: Option<Instant>,
    pub(super) caret_anchor: Option<egui::Pos2>,
    preview_offset: bool,
}

fn position(state: &State, source: &str) -> Option<Position> {
    let (line, col) = state.cursor.unwrap_or((1, 1));
    let line = line.checked_sub(1)?;
    let value = source.split('\n').nth(line)?;
    let character = value
        .chars()
        .take(col.saturating_sub(1))
        .map(char::len_utf16)
        .sum();
    Some(Position { line, character })
}

fn launch(editor: &Editor, state: &mut State, action: Action) -> Result<(), String> {
    let session = editor.session.as_ref().ok_or("Document closed.")?;
    if session
        .rust_buffers()
        .iter()
        .any(|(path, f)| path.extension().is_some_and(|ext| ext == "toml") && f.dirty())
    {
        return Err("Save the Cargo manifest before requesting Rust tools.".into());
    }
    let path = state.selected.clone().ok_or("Open a Rust file.")?;
    let buffers = session
        .rust_buffers()
        .iter()
        .filter(|(p, f)| f.owner == session.entry && p.extension().is_some_and(|ext| ext == "rs"))
        .map(|(p, f)| (p.clone(), f.text.clone()))
        .collect::<BTreeMap<_, _>>();
    let source = buffers.get(&path).ok_or("Open a Rust file.")?;
    let position = position(state, source).ok_or("Place the caret in the source.")?;
    let request = Request {
        action,
        path,
        position,
        buffers,
    };
    let insight = &mut state.insight;
    let client = insight.client.take();
    insight.progress = Default::default();
    let progress = insight.progress.clone();
    insight.result = None;
    insight.selected = 0;
    insight.automatic = None;
    let owner = session.entry.clone();
    insight.task = Some(Job::spawn(move |cancel| {
        let mut client = match client.filter(Client::current) {
            Some(client) => client,
            None => Client::open(&owner, &progress, &cancel)?,
        };
        let answer = client.request(&request, &cancel)?;
        Ok((client, Reply::Action(request, answer)))
    }));
    Ok(())
}

pub(super) fn changed(state: &mut State, path: &Path, typed: bool) {
    state.insight.result = None;
    state.insight.pending = None;
    state.insight.automatic = None;
    if path.extension().is_some_and(|ext| ext == "toml") {
        state.insight.suspend();
    } else if typed && state.insight.issue.is_none() && !crate::driver_check::needs_setup() {
        state.insight.automatic = Some(Instant::now() + Duration::from_millis(300));
    }
}

fn current(editor: &Editor, state: &State, request: &Request) -> bool {
    state.selected.as_ref() == Some(&request.path)
        && request.buffers.iter().all(|(path, text)| {
            editor
                .session
                .as_ref()
                .and_then(|s| s.rust_buffers().get(path))
                .is_some_and(|f| f.text == *text)
        })
        && (request.action == Action::Format
            || position(state, &request.buffers[&request.path]) == Some(request.position))
}

fn apply(
    editor: &mut Editor,
    state: &mut State,
    request: &Request,
    edits: &[language::TextEdit],
) -> Result<(), String> {
    if !editor.editable() || editor.recovery.is_some() || !current(editor, state, request) {
        return Err("Source changed. Request the Rust action again.".into());
    }
    if edits.is_empty() {
        return Ok(());
    }
    let original = &request.buffers[&request.path];
    let (text, caret) = language::apply_edits(original, edits)?;
    let jump = if request.action == Action::Complete {
        caret.and_then(|p| p.cursor(&text))
    } else {
        state.cursor
    };
    panels::record_edit(editor, state, &request.path, text, false)?;
    state.jump = jump;
    Ok(())
}

fn open_location(editor: &mut Editor, state: &mut State, location: Location) -> Result<(), String> {
    if let Some(path) = location.path().filter(|p| state.files.contains(p)) {
        state.select(editor, &path)?;
        if let Some(file) = editor
            .session
            .as_ref()
            .and_then(|s| s.rust_buffers().get(&path))
        {
            state.jump = location.range.start.cursor(&file.text);
        }
    } else {
        let mut client = state
            .insight
            .client
            .take()
            .ok_or("Run the Rust action again.")?;
        state.insight.task = Some(Job::spawn(move |cancel| {
            let text = client.source(&location, &cancel)?;
            Ok((client, Reply::Source(location, text)))
        }));
    }
    Ok(())
}

fn present(
    editor: &mut Editor,
    state: &mut State,
    request: Request,
    answer: Answer,
) -> Result<Option<ResultView>, String> {
    let view = match answer {
        Answer::Completions(choices) if choices.is_empty() => {
            ResultView::Notice("No matching completions.".into())
        }
        Answer::Completions(choices) => ResultView::Choices(request, choices),
        Answer::Locations(locations) if locations.is_empty() => {
            ResultView::Notice("No locations found.".into())
        }
        Answer::Locations(mut locations)
            if request.action == Action::Definition && locations.len() == 1 =>
        {
            open_location(editor, state, locations.remove(0))?;
            return Ok(None);
        }
        Answer::Locations(locations) => ResultView::Locations(locations),
        Answer::Format(edits) => {
            apply(editor, state, &request, &edits)?;
            ResultView::Notice(
                if edits.is_empty() {
                    "rustfmt returned no changes."
                } else {
                    "Formatted with rustfmt."
                }
                .into(),
            )
        }
    };
    Ok(Some(view))
}

pub(super) fn poll(editor: &mut Editor, state: &mut State) {
    if let Some(finished) = state.insight.task.as_mut().and_then(Job::poll) {
        state.insight.task = None;
        state.insight.last_used = Some(Instant::now());
        let result = finished.and_then(|(client, reply)| {
            state.insight.client = Some(client);
            match reply {
                Reply::Source(location, text) => {
                    state.insight.preview_offset = true;
                    Ok(Some(ResultView::Source(location, text)))
                }
                Reply::Action(request, answer) if current(editor, state, &request) => {
                    present(editor, state, request, answer)
                }
                Reply::Action(..) => Ok(None),
            }
        });
        match result {
            Ok(view) => state.insight.result = view,
            Err(error) => {
                state.insight.issue = Some(error);
                state.insight.automatic = None;
            }
        }
    }
    if state.insight.task.is_none() {
        let action = state.insight.pending.take().or_else(|| {
            state
                .insight
                .automatic
                .filter(|at| Instant::now() >= *at)
                .map(|_| Action::Complete)
        });
        if let Some(action) = action {
            state.insight.automatic = None;
            if let Err(e) = launch(editor, state, action) {
                state.insight.issue = Some(e)
            }
        } else if state
            .insight
            .last_used
            .is_some_and(|at| at.elapsed() > Duration::from_secs(180))
            && state.insight.result.is_none()
        {
            state.insight.client = None;
        }
    }
}

pub(super) fn controls(ui: &mut egui::Ui, editor: &Editor, state: &mut State) {
    let rust = state
        .selected
        .as_ref()
        .is_some_and(|p| p.extension().is_some_and(|e| e == "rs"));
    let writable = editor.editable() && editor.recovery.is_none();
    let actions = [
        (
            Action::Complete,
            egui::Modifiers::CTRL,
            egui::Key::Space,
            "Ctrl+Space",
        ),
        (
            Action::Definition,
            egui::Modifiers::NONE,
            egui::Key::F12,
            "F12",
        ),
        (
            Action::References,
            egui::Modifiers::SHIFT,
            egui::Key::F12,
            "Shift+F12",
        ),
        (
            Action::Format,
            egui::Modifiers::COMMAND | egui::Modifiers::ALT,
            egui::Key::L,
            "⌘⌥L",
        ),
    ];
    let allowed =
        |a: Action| rust && (writable || matches!(a, Action::Definition | Action::References));
    let mut action = None;
    ui.add_enabled_ui(rust, |ui| {
        ui.menu_button("Code", |ui| {
            for (a, _, _, shortcut) in actions {
                if ui
                    .add_enabled(
                        allowed(a),
                        egui::Button::new(a.label()).shortcut_text(shortcut),
                    )
                    .clicked()
                {
                    action = Some(a);
                    ui.close();
                }
            }
        });
    });
    let text_focused = state.selected.as_ref().is_some_and(|path| {
        ui.memory(|m| m.has_focus(egui::Id::new(("rust-source-buffer", path))))
    });
    if text_focused {
        for (a, modifiers, key, _) in actions.into_iter().rev() {
            if allowed(a) && ui.input_mut(|i| i.consume_key(modifiers, key)) {
                action = Some(a);
                break;
            }
        }
    }
    if let Some(action) = action {
        state.insight.automatic = None;
        state.insight.pending = Some(action);
        ui.ctx().request_repaint();
    }
}

pub(super) fn results(ui: &mut egui::Ui, editor: &mut Editor, state: &mut State) {
    if let Some(message) = &state.insight.issue {
        ui.colored_label(theme::WARNING.color(), "Rust tools");
        ui.label(message);
        if ui.small_button("Dismiss issue").clicked() {
            state.insight.issue = None;
        }
    }
    if matches!(&state.insight.result,Some(ResultView::Choices(request,_)) if !current(editor,state,request))
    {
        state.insight.result = None;
    }
    if state.insight.task.is_some() {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(
                state
                    .insight
                    .progress
                    .stage()
                    .map_or_else(|| "Analyzing Rust…".into(), |stage| stage.label()),
            );
            if ui.button("Cancel").clicked() {
                state.insight.task = None;
                state.insight.pending = None;
                state.insight.automatic = None;
            }
        });
    }
    let Some(view) = &state.insight.result else {
        return;
    };
    let mut chosen = None;
    let mut location = None;
    let mut dismiss = ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
    if !matches!(view, ResultView::Choices(..)) {
        ui.horizontal(|ui| {
            ui.strong(match view {
                ResultView::Choices(..) => "Completions",
                ResultView::Locations(_) => "Locations",
                ResultView::Source(..) => "Dependency source · Read-only",
                ResultView::Notice(message) => message,
            });
            if ui.small_button("Close").clicked() {
                dismiss = true
            }
        });
    }
    match view {
        ResultView::Choices(request, items) => {
            let selected = &mut state.insight.selected;
            let previous = *selected;
            if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown)) {
                *selected = (*selected + 1).min(items.len() - 1);
            }
            if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp)) {
                *selected = selected.saturating_sub(1);
            }
            if ui.input_mut(|i| {
                i.consume_key(egui::Modifiers::NONE, egui::Key::Enter)
                    || i.consume_key(egui::Modifiers::NONE, egui::Key::Tab)
            }) {
                chosen = Some((request.clone(), items[*selected].edits.clone()));
            }
            let anchor = state.insight.caret_anchor.unwrap_or(ui.cursor().min);
            egui::Area::new(ui.id().with("rust-completions"))
                .order(egui::Order::Foreground)
                .fixed_pos(anchor)
                .show(ui.ctx(), |ui| {
                    egui::Frame::popup(ui.style()).show(ui, |ui| {
                        ui.set_min_width(210.);
                        ui.set_max_width(380.);
                        egui::ScrollArea::vertical()
                            .id_salt("completion-list")
                            .max_height(136.)
                            .show(ui, |ui| {
                                for (i, item) in items.iter().enumerate() {
                                    let row = ui
                                        .selectable_label(i == *selected, &item.label)
                                        .on_hover_text(&item.detail);
                                    if row.clicked() {
                                        chosen = Some((request.clone(), item.edits.clone()));
                                    }
                                    if i == *selected && previous != *selected {
                                        row.scroll_to_me(None);
                                    }
                                }
                            });
                    });
                });
        }
        ResultView::Locations(items) => {
            egui::ScrollArea::vertical()
                .id_salt("reference-list")
                .auto_shrink([false, true])
                .max_height(136.)
                .show(ui, |ui| {
                    for item in items {
                        let Some(path) = item.path() else { continue };
                        let root = state
                            .owner
                            .as_deref()
                            .and_then(Path::parent)
                            .unwrap_or(Path::new(""));
                        let name = path.strip_prefix(root).unwrap_or(&path);
                        if ui
                            .link(format!(
                                "{}:{}:{}",
                                name.display(),
                                item.range.start.line + 1,
                                item.range.start.character + 1
                            ))
                            .clicked()
                        {
                            location = Some(item.clone());
                        }
                    }
                });
        }
        ResultView::Source(loc, text) => {
            ui.weak(loc.path().unwrap_or_default().display().to_string());
            let row_height = ui.text_style_height(&egui::TextStyle::Monospace);
            let mut scroll = egui::ScrollArea::both().id_salt(&loc.uri).max_height(240.);
            if std::mem::take(&mut state.insight.preview_offset) {
                scroll = scroll.vertical_scroll_offset(
                    loc.range.start.line.saturating_sub(3) as f32
                        * (row_height + ui.spacing().item_spacing.y),
                );
            }
            scroll.show_rows(
                ui,
                ui.text_style_height(&egui::TextStyle::Monospace),
                text.lines().count(),
                |ui, range| {
                    for (i, line) in text.lines().enumerate().skip(range.start).take(range.len()) {
                        let text = egui::RichText::new(format!("{} {line}", i + 1)).monospace();
                        ui.label(if i == loc.range.start.line {
                            text.background_color(ui.visuals().selection.bg_fill)
                        } else {
                            text
                        });
                    }
                },
            );
        }
        ResultView::Notice(_) => {}
    }
    if dismiss {
        state.insight.result = None;
    }
    if let Some((request, edits)) = chosen {
        state.insight.result = None;
        if let Err(e) = apply(editor, state, &request, &edits) {
            state.insight.issue = Some(e);
        }
    }
    if let Some(location) = location
        && let Err(e) = open_location(editor, state, location)
    {
        state.insight.issue = Some(e);
    }
}

impl Insight {
    pub fn suspend(&mut self) {
        self.task = None;
        self.client = None;
        self.result_reset();
    }

    pub fn has_panel(&self) -> bool {
        self.task.is_some()
            || self.issue.is_some()
            || self
                .result
                .as_ref()
                .is_some_and(|v| !matches!(v, ResultView::Choices(..)))
    }
    pub fn result_reset(&mut self) {
        self.result = None;
        self.pending = None;
        self.automatic = None;
    }
}
