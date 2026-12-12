//! Source workspace panels share their document's buffer and navigation state.
use super::*;

fn new_file_button(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    state: &mut State,
    member: &str,
    label: &str,
) {
    let blocked = if !editor.editable() {
        Some("This package is read-only.")
    } else if editor.recovery.is_some() {
        Some("Resolve recovery first.")
    } else if state.new_file.is_some() {
        Some("Finish creating the current file first.")
    } else {
        None
    };
    if widgets::button::toolbar_icon(ui, Icon::Plus, label, label, None, blocked.is_none())
        .on_disabled_hover_text(blocked.unwrap_or_default())
        .clicked()
    {
        crate::workbench::clear_inspection(editor);
        editor.activity.source_shown = true;
        state.file_group = None;
        state.new_file = Some(if member.is_empty() {
            "src/".into()
        } else {
            format!("{member}/src/")
        });
        state.focus_new_file = true;
    }
}

fn group_files(
    files: &[PathBuf],
    root: &Path,
    member: &str,
    label: &str,
    query: &str,
) -> Vec<(PathBuf, String)> {
    let group = root.join(member);
    files
        .iter()
        .filter_map(|path| {
            let relative = path.strip_prefix(&group).ok()?;
            if member.is_empty()
                && (relative.starts_with("hardware") || relative.starts_with("simulation"))
            {
                return None;
            }
            let name = relative.display().to_string();
            (query.is_empty() || workspace::matches(query, &format!("{label} {name}")))
                .then(|| (path.clone(), name))
        })
        .collect()
}

fn file_rows(
    ui: &mut egui::Ui,
    files: &[(PathBuf, String)],
    state: &State,
    editing: bool,
) -> Option<PathBuf> {
    let mut select = None;
    for (path, name) in files {
        let row = widgets::tree::TreeRow {
            label: name,
            icon: if path.extension().is_some_and(|ext| ext == "rs") {
                Icon::FileCode
            } else {
                Icon::Settings
            },
            icon_color: theme::SECONDARY.color(),
            selected: editing
                && state.file_group.is_none()
                && state.selected.as_ref() == Some(path),
            muted: false,
        };
        if row.show_wrapped(ui).clicked() {
            select = Some(path.clone());
        }
    }
    select
}

pub(super) fn browser(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    state: &mut State,
    root: &Path,
    kind: Kind,
    query: &str,
) -> usize {
    let mut count = 0;
    let editing = visible(editor, Activity::current(editor));
    if query.is_empty() {
        ui.horizontal(|ui| {
            widgets::inspector::caption(
                ui,
                if kind == Kind::System {
                    "CONTROLLER SOURCE"
                } else {
                    "FILES"
                },
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if kind != Kind::Component {
                    new_file_button(ui, editor, state, "", "New Rust file");
                }
            });
        });
    }
    if let Some(mut name) = state.new_file.take() {
        ui.label("New Rust file");
        ui.weak("Creates a file on disk immediately.")
            .on_hover_text(root.display().to_string());
        let field = ui.add(
            egui::TextEdit::singleline(&mut name)
                .desired_width(f32::INFINITY)
                .hint_text("src/file.rs"),
        );
        if std::mem::take(&mut state.focus_new_file) {
            field.request_focus();
            field.scroll_to_me(None);
        }
        state.new_file = Some(name.clone());
        let path = root.join(name.as_str());
        let valid = editor.editable()
            && editor.recovery.is_none()
            && !std::path::Path::new(&name).is_absolute()
            && editor
                .session
                .as_ref()
                .is_some_and(|s| s.validate_new_rust_file(&path).is_ok());
        if !valid {
            ui.weak("Choose a new .rs file in an existing source folder.");
        }
        ui.horizontal_wrapped(|ui| {
            if widgets::button::action(ui, "Create file", widgets::Action::Primary, valid).clicked()
                || valid && field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))
            {
                let result = editor
                    .verify_write_owner()
                    .and_then(|()| editor.session.as_mut().unwrap().create_rust_file(&path));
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
            } else if widgets::button::action(ui, "Cancel", widgets::Action::Ordinary, true)
                .clicked()
                || field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Escape))
            {
                state.new_file = None;
            }
        });
    }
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
        let files = group_files(&state.files, root, member, label, query);
        if files.is_empty() {
            continue;
        }
        count += files.len();
        if kind == Kind::Component && query.is_empty() {
            let id = ui.make_persistent_id(("source-group", root, member));
            let mut disclosure = egui::collapsing_header::CollapsingState::load_with_default_open(
                ui.ctx(),
                id,
                true,
            );
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.;
                if widgets::tree::disclosure(ui, label, Some(disclosure.is_open())) {
                    disclosure.toggle(ui);
                }
                let selected = state.file_group == Some((member, label));
                if widgets::tree::branch(
                    ui,
                    Icon::Folder,
                    label,
                    &files.len().to_string(),
                    selected,
                    true,
                )
                .clicked()
                {
                    crate::workbench::clear_inspection(editor);
                    editor.preferences.inspector_hidden = false;
                    state.file_group = Some((member, label));
                }
                new_file_button(
                    ui,
                    editor,
                    state,
                    member,
                    &format!("New Rust file in {label}"),
                );
            });
            disclosure.show_body_unindented(ui, |ui| {
                widgets::tree::children(ui, id, |ui| {
                    if let Some(file) = file_rows(ui, &files, state, editing) {
                        select = Some(file);
                    }
                });
            });
        } else if let Some(file) = file_rows(ui, &files, state, editing) {
            select = Some(file);
        }
    }
    if editing {
        if kind == Kind::System
            && query.is_empty()
            && let Some(owner) = &state.owner
        {
            captured_activity(ui, editor, owner);
            sdk_help(ui, kind);
        }
        if query.is_empty()
            && state
                .selected
                .as_ref()
                .and_then(|path| path.file_name())
                .is_some_and(|name| name == "Cargo.toml")
        {
            dependencies::show(ui, editor, state);
        }
        count += outline(ui, state, query, |group| {
            kind == Kind::System || matches!(group, "Payloads" | "Callbacks")
        });
    }
    if let Some(file) = select {
        open_file(editor, state, &file);
    }
    count
}

fn outline(
    ui: &mut egui::Ui,
    state: &mut State,
    query: &str,
    include: impl Fn(&str) -> bool,
) -> usize {
    let mut count = 0;
    for (group, symbols) in &state.outline.groups {
        let show =
            |name: &str| query.is_empty() || workspace::matches(query, &format!("{group} {name}"));
        if !include(group) || !symbols.iter().any(|symbol| show(&symbol.name)) {
            continue;
        }
        egui::CollapsingHeader::new(*group)
            .default_open(true)
            .open((!query.is_empty()).then_some(true))
            .id_salt((&state.selected, *group))
            .show(ui, |ui| {
                for symbol in symbols.iter().filter(|symbol| show(&symbol.name)) {
                    count += 1;
                    if ui
                        .selectable_label(
                            false,
                            widgets::tree::highlighted(&symbol.name, query, ui),
                        )
                        .on_hover_text(&symbol.detail)
                        .clicked()
                    {
                        state.jump = Some((symbol.line, 1));
                    }
                    if !symbol.detail.is_empty() {
                        ui.add(
                            egui::Label::new(egui::RichText::new(&symbol.detail).small().weak())
                                .wrap(),
                        );
                    }
                }
            });
    }
    count
}

fn open_file(editor: &mut Editor, state: &mut State, file: &Path) {
    crate::workbench::clear_inspection(editor);
    editor.activity.source_shown = true;
    state.file_group = None;
    if state.selected.as_deref() != Some(file)
        && let Err(error) = state.select(editor, file)
    {
        editor.fail(error);
    }
}

pub(super) fn context(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    state: &mut State,
    doc: &crate::source::SourceDocument,
    root: &Path,
) {
    egui::ScrollArea::vertical()
        .id_salt(("source-context", &state.selected))
        .show(ui, |ui| {
            if let Some((member, label)) = state.file_group {
                ui.horizontal(|ui| {
                    ui.strong(label);
                    new_file_button(
                        ui,
                        editor,
                        state,
                        member,
                        &format!("New Rust file in {label}"),
                    );
                });
                ui.colored_label(
                    theme::document(doc.kind()).color(),
                    format!("Driver · {}", doc.header().name),
                );
                let files = group_files(&state.files, root, member, label, "");
                if let Some(file) = file_rows(ui, &files, state, false) {
                    open_file(editor, state, &file);
                }
                return;
            }
            workspace::identity(
                ui,
                &doc.header().name,
                doc.kind(),
                match doc.kind() {
                    Kind::Behavior => "Definition",
                    Kind::Component => "Driver",
                    Kind::Scenario => "Test program",
                    _ => "Source",
                },
            );
            if visible(editor, Activity::current(editor)) {
                if state.outline.groups.is_empty() {
                    ui.weak("No declarations to show in this file.");
                }
                outline(ui, state, "", |group| {
                    !matches!(group, "Payloads" | "Callbacks")
                });
            }
            if let Some(owner) = &state.owner {
                usage(ui, editor, owner);
                captured_activity(ui, editor, owner);
            }
            if visible(editor, Activity::current(editor)) {
                sdk_help(ui, doc.kind());
            }
        });
}

/// Match by captured package and occurrence, even when two instances share a source file.
fn captured_activity(ui: &mut egui::Ui, editor: &Editor, owner: &Path) {
    use crate::{analysis_ui::events::Scope, powered::build::authored_source};
    for (run, observation) in editor.parked_captures() {
        let Some(trace) = &observation.trace else {
            continue;
        };
        let plan = &run.powered.plan;
        for driver in &plan.drivers {
            if authored_source(&run.root, plan, driver).is_none_or(|source| source != owner) {
                continue;
            }
            let scope = Scope {
                occurrence: &driver.scope,
                host: None,
            };
            egui::CollapsingHeader::new(format!(
                "Captured · {}",
                run.graph.scope_name(&driver.scope)
            ))
            .id_salt((&observation.identity, &driver.scope))
            .show(ui, |ui| {
                ui.weak(format!(
                    "{} · {:.3} s",
                    run.root.root().header().name,
                    observation.time_ns as f64 / 1e9
                ));
                let Ok(recent) = trace.recent.try_lock() else {
                    ui.weak("Reading activity…");
                    ui.ctx().request_repaint();
                    return;
                };
                let mut entries = recent.entries();
                drop(recent);
                entries
                    .retain(|entry| entry.time_ns <= observation.time_ns && scope.includes(entry));
                entries.sort_by_key(|entry| entry.time_ns);
                if entries.is_empty() {
                    ui.weak("No recent activity for this occurrence.");
                }
                for entry in entries.iter().rev().take(8) {
                    ui.weak(format!(
                        "{:.3} s · {}",
                        entry.time_ns as f64 / 1e9,
                        entry.level
                    ));
                    let text = entry.display_text();
                    ui.add(egui::Label::new(&text).wrap().selectable(true));
                }
            });
        }
    }
}

fn sdk_help(ui: &mut egui::Ui, kind: Kind) {
    ui.add_space(theme::GAP);
    ui.collapsing("SDK guide", |ui| {
        match kind {
            Kind::Behavior | Kind::System => {
                ui.strong("Initialization");
                ui.label("Derive Initialize to accept ports and optional settings. Other fields start with Default.");
                ui.strong("Callbacks");
                ui.label("#[step(hz = 10)] runs on logical time. An #[on(input)] method can take a Command<T> or Stamped<T> before an optional &Context.");
                ui.label("Forward commands with map to preserve authority and the original deadline. Read State freshness with remaining_validity.");
                ui.strong("Settings");
                ui.label("Use #[initial(Angle::degrees(90.0))] for a quantity default. Ranges use SI units. Set per-instance values in the System.");
            }
            Kind::Component => {
                ui.label("Request named hardware resources in bind_resources. Use fresh_at(now_ns) to read a measurement during its original validity window.");
                ui.label("Use context.now_ns() for logical time and context.log for diagnostics.");
            }
            Kind::Scenario => {
                ui.label("Read simulation ground truth with ctx.body(solid).await?. Use ctx.check_range(name, observed, min..=max) for quantities with matching units.");
                ui.label("Use check_with_bodies to link an assertion to the Solids to inspect when it fails.");
            }
            _ => {}
        }
    });
}

fn usage(ui: &mut egui::Ui, editor: &mut Editor, owner: &Path) {
    let mut destination = None;
    let mut first = true;
    for root in editor.parked_systems() {
        let Some(integration) = root.root().definition().integration() else {
            continue;
        };
        let behaviors = root
            .behavior_sources
            .iter()
            .filter(|((system, _), source)| system == &root.entry && *source == owner)
            .filter_map(|((_, id), _)| crate::source::RelativeOccurrencePath::parse(id.as_str()));
        let drivers = root
            .occurrences
            .iter()
            .filter(|item| item.source == owner)
            .filter_map(|item| {
                crate::source::RelativeOccurrencePath::from_instances(&item.path.instances)
            });
        for (index, instance) in behaviors.chain(drivers).enumerate() {
            if first {
                ui.add_space(theme::SECTION_GAP);
                widgets::inspector::caption(ui, "USED BY");
                first = false;
            }
            if index == 0 {
                ui.horizontal(|ui| {
                    if workspace::tab_button(ui, editor, true, &root.root().header().name, None) {
                        destination = Some(root.entry.clone());
                    }
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(format!("{} · System", root.root().header().name))
                                .color(theme::document(Kind::System).color())
                                .strong(),
                        )
                        .truncate(),
                    );
                });
            }
            ui.add_space(theme::GAP);
            let name = instance.to_string();
            ui.strong(&name);
            let program = integration.programs().find(|p| p.id.as_str() == name);
            if let Some(program) = program {
                super::super::system::program_settings::overrides(ui, program);
            }
            let dirty = editor.session.as_ref().is_some_and(|session| {
                session
                    .rust_buffers()
                    .values()
                    .any(|buffer| buffer.owner == owner && buffer.dirty())
            });
            if dirty {
                ui.weak("Unsaved source · Save and validate the System to refresh contracts.");
            } else if let Some(inventory) = crate::software_check::source_inventory(editor, root) {
                ui.push_id((&root.entry, &name), |ui| {
                    ui.collapsing("Last validated contract", |ui| {
                        for port in inventory
                            .ports
                            .iter()
                            .filter(|port| port.reference.owner == instance)
                        {
                            let direction = match port.direction {
                                phoxal::port::Direction::Input => "in",
                                phoxal::port::Direction::Output => "out",
                            };
                            let delivery = if port.command_delivery
                                == Some(phoxal::port::Delivery::Continuous)
                            {
                                "continuous "
                            } else {
                                ""
                            };
                            ui.label(format!(
                                "{} · {delivery}{} {direction}",
                                port.reference.port, port.kind
                            ));
                            ui.weak(port.payload.label());
                        }
                        if let Some(fields) = inventory.settings.get(&instance) {
                            for field in fields {
                                super::super::system::program_settings::contract(ui, field);
                            }
                        }
                    })
                });
            } else {
                ui.weak("Validate this System to see compiled ports and settings.");
            }
            if let Some(crate::source::Controller::Exports(exports)) = &integration.controller {
                for export in exports
                    .iter()
                    .filter(|export| export.target.owner == instance)
                {
                    ui.weak(format!(
                        "{} · Controller.{}",
                        export.target.port, export.port
                    ));
                }
            }
            for connection in &integration.connections {
                if connection.from.owner == instance {
                    ui.weak(format!("{} to {}", connection.from.port, connection.to));
                }
                if connection.to.owner == instance {
                    ui.weak(format!("{} from {}", connection.to.port, connection.from));
                }
            }
        }
    }
    if destination.is_some() {
        editor.activity.panels.destination = destination;
    }
}

pub(super) fn tools(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    state: &mut State,
    owner: &Path,
    manifest: &Path,
) -> bool {
    let root = manifest.parent().unwrap();
    let space = ui.available_width() - 416.;
    if space >= 120. {
        ui.allocate_ui_with_layout(
            egui::vec2(space, 32.),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| tabs(ui, editor, state, root),
        );
    }
    egui::ScrollArea::horizontal()
        .id_salt("source-commands")
        .show(ui, |ui| {
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                source_commands(ui, editor, state, owner, manifest);
            });
        });
    space < 120.
}

fn source_commands(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    state: &mut State,
    owner: &Path,
    manifest: &Path,
) {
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
    .on_disabled_hover_text("Save your changes and resolve external edits before checking.")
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
    if !editor.editable() || editor.recovery.is_some() {
        ui.weak("Read-only");
    }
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
                for Diagnostic {
                    file,
                    line,
                    column,
                    description,
                    ..
                } in &report.locations
                {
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

pub(super) fn canvas(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    state: &mut State,
    root: &Path,
    separate_tabs: bool,
) {
    egui::CentralPanel::default()
        .frame(Surface::Canvas.frame().inner_margin(8.))
        .show(ui, |ui| {
            if separate_tabs {
                tabs(ui, editor, state, root);
            }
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
    let reveal = super::super::header::reveal_tab(ui, state.selected.as_deref());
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
                    let selected = state.selected.as_ref() == Some(path);
                    let tab = ui.selectable_label(
                        selected,
                        format!("{name}{}", if buffer.dirty() { " •" } else { "" }),
                    );
                    if reveal && selected {
                        tab.scroll_to_me(Some(egui::Align::Center));
                    }
                    if tab.clicked() && !selected {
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
        ui.weak("Select a source file in the Browser.");
        if (editor.preferences.structure_collapsed || crate::workbench::work_area_maximized(editor))
            && ui.button("Show files").clicked()
        {
            crate::workbench::restore_work_area(editor);
            editor.preferences.structure_collapsed = false;
        }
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
                let report = state.output.as_ref().and_then(|result| result.as_ref().ok())
                    .filter(|_| !state.check_outdated && !history_changed && !response.response.changed());
                for (i, row) in rows.iter().enumerate().skip(start) {
                    let y = response.galley_pos.y + row.pos.y;
                    if y > visible.bottom() {
                        break;
                    }
                    let mut color = theme::SECONDARY.color();
                    if let Some(issue) = report.and_then(|report| report.locations.iter()
                        .find(|issue| issue.file == path && issue.line == i+1)) {
                        color = if issue.warning {theme::WARNING.color()} else {theme::ERROR.color()};
                        let mark = egui::Rect::from_min_size(egui::pos2(gutter.left(), y),egui::vec2(gutter.width(),row.size.y));
                        let x = |column:usize| response.galley_pos.x + row.pos.x + row.x_offset(column.saturating_sub(1).into());
                        let start = x(issue.column);
                        let end = x(issue.end).max(start + 6.);
                        let bottom = mark.bottom() - 1.;
                        ui.painter().hline(start..=end,bottom,egui::Stroke::new(1.5,color));
                        ui.painter().rect_filled(mark, 2., color.gamma_multiply(0.13));
                        if ui.interact(mark,id.with(("diagnostic",i)),egui::Sense::click())
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .on_hover_text(&issue.description).clicked() {
                            state.jump = Some((issue.line,issue.column));
                        }
                        if ui.rect_contains_pointer(egui::Rect::from_x_y_ranges(start..=end, y..=bottom)) {
                            egui::Response::clone(&response.response).on_hover_text(&issue.description);
                        }
                    }
                    ui.painter().text(
                        egui::pos2(gutter.right() - 5., y),
                        egui::Align2::RIGHT_TOP,
                        (i + 1).to_string(),
                        egui::FontId::monospace(14.),
                        color,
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
