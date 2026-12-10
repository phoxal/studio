//! Source workspace panels share their document's buffer and navigation state.
use super::*;

pub(super) fn browser(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    state: &mut State,
    root: &Path,
    kind: Kind,
) {
    egui::Panel::left("source-browser")
        .resizable(true)
        .default_size(210.)
        .size_range(150.0..=360.0)
        .frame(Surface::Structure.frame().inner_margin(10.))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.strong(if kind == Kind::System {
                    "Controller Browser".into()
                } else {
                    format!("{} Browser", kind.label())
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if widgets::button::toolbar_icon(
                        ui,
                        Icon::Plus,
                        "New Rust file",
                        "Create an authored Rust file",
                        None,
                        editor.editable() && editor.recovery.is_none(),
                    )
                    .clicked()
                    {
                        state.new_file = Some("src/".into());
                    }
                });
            });
            if let Some(mut name) = state.new_file.take() {
                ui.label("Package-relative file name");
                let field = ui.text_edit_singleline(&mut name);
                state.new_file = Some(name.clone());
                ui.horizontal(|ui| {
                    if ui.button("Create file").clicked()
                        || field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))
                    {
                        let path = root.join(name.as_str());
                        let result = editor.verify_write_owner().and_then(|()| {
                            editor.session.as_mut().unwrap().create_rust_file(&path)
                        });
                        match result {
                            Ok(()) => {
                                state.files.push(path.clone());
                                state.files.sort();
                                state.files.dedup();
                                state.new_file = None;
                                if let Err(error) = state.select(editor, &path) {
                                    editor.fail(error);
                                }
                            }
                            Err(error) => editor.fail(error),
                        }
                    } else if ui.button("Cancel").clicked() {
                        state.new_file = None;
                    }
                });
            }
            ui.separator();
            egui::ScrollArea::vertical().show(ui, |ui| {
                let mut select = None;
                for (member, label) in [
                    (
                        "",
                        if kind == Kind::Component {
                            "Shared API"
                        } else {
                            "Source"
                        },
                    ),
                    ("hardware", "Hardware"),
                    ("simulation", "Simulation"),
                ] {
                    let group = root.join(member);
                    let files: Vec<_> = state
                        .files
                        .iter()
                        .filter_map(|path| {
                            let relative = path.strip_prefix(&group).ok()?;
                            (!relative.starts_with("hardware")
                                && !relative.starts_with("simulation"))
                            .then_some((path, relative))
                        })
                        .collect();
                    if files.is_empty() {
                        continue;
                    }
                    egui::CollapsingHeader::new(label)
                        .default_open(true)
                        .show(ui, |ui| {
                            for (path, relative) in files {
                                if ui
                                    .selectable_label(
                                        state.selected.as_ref() == Some(path),
                                        relative.display().to_string(),
                                    )
                                    .clicked()
                                {
                                    select = Some(path.clone());
                                }
                            }
                        });
                }
                for (group, symbols) in &state.outline.groups {
                    egui::CollapsingHeader::new(*group)
                        .default_open(*group == "Ports")
                        .show(ui, |ui| {
                            for symbol in symbols {
                                if ui
                                    .selectable_label(false, &symbol.name)
                                    .on_hover_text(&symbol.detail)
                                    .clicked()
                                {
                                    state.jump = Some((symbol.line, 1));
                                }
                            }
                        });
                }
                if let Some(file) = select
                    && let Err(error) = state.select(editor, &file)
                {
                    editor.fail(error);
                }
            });
        });
}

pub(super) fn toolbar(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    state: &mut State,
    owner: &Path,
    manifest: &Path,
    kind: Kind,
) {
    egui::Panel::top("source-toolbar")
        .frame(Surface::Chrome.frame().inner_margin(6.))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                if kind != Kind::Behavior
                    && widgets::button::icon_action(
                        ui,
                        Icon::Back,
                        match kind {
                            Kind::Scenario => "Setup",
                            Kind::System => "Composition",
                            _ => "Driver",
                        },
                        widgets::Action::Ordinary,
                        true,
                    )
                    .clicked()
                {
                    state.shown = false;
                }
                if widgets::button::toolbar_icon(
                    ui,
                    Icon::Search,
                    "Find in file",
                    "Find in file (⌘F)",
                    None,
                    state.selected.is_some(),
                )
                .clicked()
                    || ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::F))
                {
                    state.find.get_or_insert_with(String::new);
                    state.find_focus = true;
                }
                insight::controls(ui, editor, state);
                if widgets::button::icon_action(
                    ui,
                    Icon::Check,
                    if editor.dirty() && !editor.untitled() {
                        "Save and Check"
                    } else if crate::driver_check::needs_setup() {
                        "Set up and check"
                    } else {
                        "Check"
                    },
                    widgets::Action::Ordinary,
                    (!editor.dirty() || editor.can_save_work() && !editor.untitled())
                        && state.conflict.is_none()
                        && state.check.is_none(),
                )
                .on_disabled_hover_text(
                    "Save your changes and resolve external edits before checking.",
                )
                .clicked()
                {
                    if editor.dirty()
                        && let Err(error) = editor.save_work()
                    {
                        editor.fail(error);
                    } else {
                        state.check(owner.to_owned());
                    }
                }
                if widgets::button::icon_action(
                    ui,
                    Icon::PopOut,
                    "External editor",
                    widgets::Action::Ordinary,
                    !editor.dirty() && !crate::code_editor::launching(editor) && !editor.untitled(),
                )
                .on_hover_text("Open the saved package in your configured application.")
                .clicked()
                    && let Err(error) = crate::code_editor::external(editor, owner, manifest)
                {
                    editor.fail(error);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    header::save(ui, editor);
                    for (redo, icon, name) in
                        [(true, Icon::Redo, "Redo"), (false, Icon::Undo, "Undo")]
                    {
                        if widgets::button::toolbar_icon(
                            ui,
                            icon,
                            name,
                            name,
                            None,
                            editable_history(state, editor, redo),
                        )
                        .clicked()
                        {
                            state.history_request = Some(redo);
                        }
                    }
                    if !editor.editable() || editor.recovery.is_some() {
                        ui.weak("Read-only");
                    }
                });
            });
        });
}

fn diagnostics(ui: &mut egui::Ui, editor: &mut Editor, state: &mut State, root: &Path) {
    if state.check.is_some() {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(
                state
                    .progress
                    .stage()
                    .map_or_else(|| "Checking Rust…".into(), |stage| stage.label()),
            );
            if ui.button("Cancel check").clicked() {
                state.check = None;
            }
        });
    }
    let Some(result) = &state.output else { return };
    let passed = result.as_ref().is_ok_and(|r| r.passed);
    let mut reveal = None;
    let dismiss = ui
        .horizontal(|ui| {
            ui.strong(if passed {
                "Check passed"
            } else if state.check_outdated {
                "Previous check failed"
            } else {
                "Check failed"
            });
            ui.small_button("Dismiss").clicked()
        })
        .inner;
    egui::ScrollArea::vertical()
        .id_salt("compiler-output")
        .max_height(190.)
        .show(ui, |ui| match result {
            Err(error) => {
                ui.label(error);
            }
            Ok(report) => {
                for (file, line, column, description) in &report.locations {
                    let name = file.strip_prefix(root).unwrap_or(file).display();
                    if ui
                        .add_enabled(
                            !state.check_outdated,
                            egui::Link::new(format!("{name}:{line}:{column}   {description}")),
                        )
                        .clicked()
                    {
                        reveal = Some((file.clone(), *line, *column));
                    }
                }
                egui::CollapsingHeader::new("Compiler output")
                    .default_open(!passed && report.locations.is_empty())
                    .show(ui, |ui| ui.monospace(&report.diagnostics));
            }
        });
    if dismiss {
        state.output = None;
    }
    if let Some((path, line, column)) = reveal {
        match state.select(editor, &path) {
            Ok(()) => state.jump = Some((line, column)),
            Err(error) => editor.fail(error),
        }
    }
}

pub(super) fn canvas(ui: &mut egui::Ui, editor: &mut Editor, state: &mut State, root: &Path) {
    egui::CentralPanel::default()
        .frame(Surface::Canvas.frame().inner_margin(8.))
        .show(ui, |ui| {
            tabs(ui, editor, state, root);
            overlays(ui, editor, state, root);
            text_editor(ui, editor, state);
        });
}

/// Transient tools float over the editor. Its galley and scroll origin stay fixed.
fn overlays(ui: &mut egui::Ui, editor: &mut Editor, state: &mut State, root: &Path) {
    let find_open = state.find.is_some();
    let check_open = state.check.is_some() || state.output.is_some();
    let insight_open = state.insight.has_panel();
    if !(find_open || check_open || insight_open || state.conflict.is_some()) {
        insight::results(ui, editor, state);
        return;
    }
    let bounds = ui.available_rect_before_wrap().shrink(4.);
    let wide = find_open || state.output.is_some() || state.conflict.is_some();
    let width = (if wide { 420_f32 } else { 270_f32 }).min((bounds.width() - 24.).max(80.));
    egui::Area::new(ui.id().with("source-tools-overlay"))
        .order(egui::Order::Middle)
        .pivot(egui::Align2::RIGHT_TOP)
        .fixed_pos(bounds.right_top())
        .constrain_to(bounds)
        .movable(false)
        .show(ui.ctx(), |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_width(width);
                egui::ScrollArea::vertical()
                    .id_salt("source-tools-body")
                    .auto_shrink([false, true])
                    .max_height((bounds.height() - 20.).max(60.))
                    .show(ui, |ui| {
                        if state.conflict.is_some() {
                            conflict(ui, editor, state);
                        }
                        if find_open {
                            find(ui, editor, state);
                        }
                        if check_open {
                            if state.conflict.is_some() || find_open {
                                ui.separator();
                            }
                            diagnostics(ui, editor, state, root);
                        }
                        if insight_open && (check_open || find_open || state.conflict.is_some()) {
                            ui.separator();
                        }
                        insight::results(ui, editor, state);
                    });
            });
        });
}

fn conflict(ui: &mut egui::Ui, editor: &mut Editor, state: &mut State) {
    if let Some(message) = &state.conflict {
        ui.colored_label(theme::WARNING.color(), message);
        if let Some(path) = state.selected.as_ref()
            && ui.button("Discard local text and reload").clicked()
        {
            match editor
                .session
                .as_mut()
                .unwrap()
                .reload_rust_file(path)
                .and_then(|()| editor.persist_recovery())
            {
                Ok(()) => {
                    state.conflict = None;
                    state.outline_changed = true;
                    state.invalidate_check();
                }
                Err(error) => editor.fail(error),
            }
        } else if state.selected.is_none() && ui.button("Retry").clicked() {
            state.owner = None;
        }
    }
}

fn tabs(ui: &mut egui::Ui, editor: &mut Editor, state: &mut State, root: &Path) {
    let Some(session) = editor.session.as_ref() else {
        return;
    };
    let mut select = None;
    let mut close = None;
    egui::ScrollArea::horizontal()
        .id_salt("source-tabs")
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                for (path, buffer) in session
                    .rust_buffers()
                    .iter()
                    .filter(|(_, file)| file.owner == session.entry)
                {
                    let name = path.strip_prefix(root).unwrap_or(path).display();
                    if ui
                        .selectable_label(
                            state.selected.as_ref() == Some(path),
                            format!("{name}{}", if buffer.dirty() { " •" } else { "" }),
                        )
                        .clicked()
                    {
                        select = Some(path.clone());
                    }
                    if widgets::button::toolbar_icon(
                        ui,
                        Icon::Close,
                        "Close file",
                        "Close saved source file",
                        None,
                        !buffer.dirty(),
                    )
                    .on_disabled_hover_text("Save the file before closing it.")
                    .clicked()
                    {
                        close = Some(path.clone());
                    }
                }
            });
        });
    if let Some(path) = close {
        let session = editor.session.as_mut().unwrap();
        session.close_rust_file(&path);
        if state.selected.as_ref() == Some(&path) {
            state.selected = session
                .rust_buffers()
                .iter()
                .find(|(_, file)| file.owner == session.entry)
                .map(|(path, _)| path.clone());
            state.outline_changed = true;
            state.history = [false; 2];
            state.cursor = None;
            state.conflict = None;
        }
    }
    if let Some(path) = select
        && let Err(error) = state.select(editor, &path)
    {
        editor.fail(error);
    }
    ui.separator();
}

fn find(ui: &mut egui::Ui, editor: &mut Editor, state: &mut State) {
    let Some(query) = &mut state.find else { return };
    let Some(file) = state
        .selected
        .as_ref()
        .and_then(|path| editor.session.as_ref()?.rust_buffers().get(path))
    else {
        return;
    };
    let mut close = false;
    let mut replaced = None;
    let mut too_large = false;
    ui.horizontal_wrapped(|ui| {
        let field = ui.add(egui::TextEdit::singleline(query).hint_text("Find in file"));
        if std::mem::take(&mut state.find_focus) {
            field.request_focus();
        }
        if field.changed() {
            state.find_offset = 0;
        }
        let matches = !query.is_empty() && file.text.contains(query.as_str());
        if ui.add_enabled(matches, egui::Button::new("Next")).clicked()
            || matches && field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))
        {
            let offset = state.find_offset.min(file.text.len());
            let start = file
                .text
                .get(offset..)
                .and_then(|rest| rest.find(query.as_str()))
                .map(|i| i + offset)
                .or_else(|| file.text.find(query.as_str()))
                .unwrap();
            let index = file.text[..start].chars().count();
            state.match_range = Some(egui::text::CCursorRange::two(
                egui::text::CCursor::new(index),
                egui::text::CCursor::new(index + query.chars().count()),
            ));
            state.find_offset = start + query.len();
        }
        if !matches && !query.is_empty() {
            ui.weak("No matches");
        }
        if editor.editable()
            && editor.recovery.is_none()
            && ui
                .selectable_label(state.replacement.is_some(), "Replace")
                .clicked()
        {
            if state.replacement.is_some() {
                state.replacement = None;
            } else {
                state.replacement = Some(String::new());
            }
        }
        close =
            widgets::button::toolbar_icon(ui, Icon::Close, "Close Find", "Close Find", None, true)
                .clicked()
                || ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
    });
    if let Some(replacement) = &mut state.replacement
        && editor.editable()
        && editor.recovery.is_none()
    {
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(replacement).hint_text("Replace with"));
            let count = if query.is_empty() {
                0
            } else {
                file.text.matches(query.as_str()).count()
            };
            if ui
                .add_enabled(
                    count > 0,
                    egui::Button::new(format!("Replace all ({count})")),
                )
                .clicked()
            {
                let length = file.text.len() - query.len() * count;
                if replacement
                    .len()
                    .saturating_mul(count)
                    .saturating_add(length)
                    <= phoxal_project::MAX_SOURCE_BYTES
                {
                    replaced = Some(file.text.replace(query.as_str(), replacement.as_str()));
                } else {
                    too_large = true;
                }
            }
        });
    }
    if too_large {
        editor.fail("Replacement exceeds the 1 MiB editor limit.".into());
    }
    if let Some(text) = replaced
        && let Some(path) = state.selected.clone()
    {
        if let Err(error) = record_edit(editor, state, &path, text, false) {
            editor.fail(error);
        }
        state.find_offset = 0;
        state.match_range = None;
    }
    if close {
        state.find = None;
        state.replacement = None;
    }
}

fn text_editor(ui: &mut egui::Ui, editor: &mut Editor, state: &mut State) {
    let Some(path) = state.selected.clone() else {
        ui.weak("Select a source file.");
        return;
    };
    let editable = editor.editable() && editor.recovery.is_none();
    let Some(file) = editor
        .session
        .as_ref()
        .and_then(|s| s.rust_buffers().get(&path))
    else {
        return;
    };
    let mut text = file.text.clone();
    let code_theme = if ui.visuals().dark_mode {
        CodeTheme::dark(14.)
    } else {
        CodeTheme::light(14.)
    };
    let mut layouter = |ui: &egui::Ui, buffer: &dyn egui::TextBuffer, _width: f32| {
        let job = highlight(
            ui.ctx(),
            ui.style(),
            &code_theme,
            buffer.as_str(),
            if path.extension().is_some_and(|ext| ext == "rs") {
                "rs"
            } else {
                "toml"
            },
        );
        ui.fonts_mut(|fonts| fonts.layout_job(job))
    };
    egui::ScrollArea::both()
        .id_salt(&path)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.horizontal_top(|ui| {
                let row_height =
                    ui.fonts_mut(|fonts| fonts.row_height(&egui::FontId::monospace(14.)));
                let count = text.bytes().filter(|byte| *byte == b'\n').count() + 1;
                let width = (count.to_string().len() as f32 * 9.).max(26.);
                let (gutter, _) = ui.allocate_exact_size(
                    egui::vec2(width, count as f32 * row_height),
                    egui::Sense::hover(),
                );
                let id = egui::Id::new(("rust-source-buffer", &path));
                let mut edit_state = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
                let mut history_changed = false;
                if let Some(redo) = state.history_request.take() {
                    let mut undoer = edit_state.undoer();
                    let current = (
                        edit_state.cursor.char_range().unwrap_or_default(),
                        text.clone(),
                    );
                    let next = if redo {
                        undoer.redo(&current)
                    } else {
                        undoer.undo(&current)
                    };
                    if let Some((range, previous)) = next {
                        text.clone_from(previous);
                        edit_state.cursor.set_char_range(Some(*range));
                        edit_state.set_undoer(undoer);
                        history_changed = true;
                    }
                }
                let jump = state.jump.take().map(|(line, column)| {
                    let index: usize = text
                        .split_inclusive('\n')
                        .take(line.saturating_sub(1))
                        .map(|l| l.chars().count())
                        .sum();
                    egui::text::CCursor::new(index + column.saturating_sub(1))
                });
                let matched = state.match_range.take();
                if let Some(range) = matched {
                    edit_state.cursor.set_char_range(Some(range));
                } else if let Some(cursor) = jump {
                    edit_state
                        .cursor
                        .set_char_range(Some(egui::text::CCursorRange::one(cursor)));
                    ui.memory_mut(|m| m.request_focus(id));
                }
                if editable && ui.memory(|m| m.has_focus(id)) {
                    ui.input_mut(|input| {
                        for event in &mut input.events {
                            if matches!(event, egui::Event::Key { key: egui::Key::Enter, pressed: true, modifiers, .. } if modifiers.is_none()) {
                                let cursor = edit_state.cursor.char_range().unwrap_or_default().sorted_cursors()[0];
                                *event = egui::Event::Text(indented_newline(&text, cursor.index.into()));
                            }
                        }
                    });
                }
                edit_state.store(ui.ctx(), id);
                let mut read_only = text.as_str();
                let buffer: &mut dyn egui::TextBuffer = if editable { &mut text } else { &mut read_only };
                let response = egui::TextEdit::multiline(buffer)
                    .id(id)
                    .code_editor()
                    .frame(egui::Frame::NONE)
                    .margin(egui::Margin::ZERO)
                    .desired_width(ui.available_width().max(120.))
                    .desired_rows(1)
                    .layouter(&mut layouter)
                    .show(ui);
                let rows = &response.galley.rows;
                let visible = ui.clip_rect();
                let start = rows.partition_point(|row| {
                    row.rect().bottom() + response.galley_pos.y < visible.top()
                });
                for (i, row) in rows.iter().enumerate().skip(start) {
                    let y = response.galley_pos.y + row.pos.y;
                    if y > visible.bottom() {
                        break;
                    }
                    ui.painter().text(
                        egui::pos2(gutter.right() - 5., y),
                        egui::Align2::RIGHT_TOP,
                        (i + 1).to_string(),
                        egui::FontId::monospace(14.),
                        theme::SECONDARY.color(),
                    );
                }
                if let Some(cursor) = jump.or(matched.map(|r| r.primary)) {
                    ui.scroll_to_rect(
                        response
                            .galley
                            .pos_from_cursor(cursor)
                            .translate(response.galley_pos.to_vec2()),
                        Some(egui::Align::Center),
                    );
                }
                let range = response.state.cursor.char_range().unwrap_or_default();
                state.insight.caret_anchor = Some(
                    response.galley.pos_from_cursor(range.primary)
                        .translate(response.galley_pos.to_vec2()).left_bottom(),
                );
                let caret = response.galley.layout_from_cursor(range.primary);
                state.cursor = Some((caret.row + 1, caret.column.0 + 1));
                if response.response.has_focus() || history_changed {
                    let current = (range, text.clone());
                    let undoer = response.state.undoer();
                    state.history = [undoer.has_undo(&current), undoer.has_redo(&current)];
                }
                if editable && (response.response.changed() || history_changed) {
                    let trigger = ui.input(|input| input.events.iter().any(|event| {
                        matches!(event, egui::Event::Text(s) if s.ends_with(|c: char| c.is_alphanumeric() || matches!(c, '.' | ':' | '_')))
                    }));
                    if let Err(error) = record_edit(editor, state, &path, text, trigger) {
                        editor.fail(error);
                    } else if trigger {
                        ui.ctx().request_repaint_after(Duration::from_millis(310));
                    }
                }
            });
        });
}

fn indented_newline(text: &str, cursor: usize) -> String {
    let end = text
        .char_indices()
        .nth(cursor)
        .map_or(text.len(), |(byte, _)| byte);
    let line = text[..end].rsplit('\n').next().unwrap_or_default();
    let mut insert = String::from("\n");
    insert.extend(line.chars().take_while(|c| matches!(c, ' ' | '\t')));
    if line.trim_end().ends_with(['{', '(', '[']) {
        insert.push_str("    ");
    }
    insert
}

pub(super) fn record_edit(
    editor: &mut Editor,
    state: &mut State,
    path: &Path,
    text: String,
    typed: bool,
) -> Result<(), String> {
    insight::changed(state, path, typed);
    state.outline_changed = true;
    state.invalidate_check();
    editor
        .session
        .as_mut()
        .unwrap()
        .edit_rust_file(path, text)?;
    editor.persist_recovery()
}
