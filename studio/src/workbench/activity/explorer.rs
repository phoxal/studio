//! Persistent navigation between Project definitions.
use super::{entities, navigation, *};
use std::path::{Path, PathBuf};

const ID: &str = "project-explorer";
const MIN_WIDTH: f32 = 188.;
const MAX_WIDTH: f32 = 360.;
const GROUPS: [(Kind, &str); 5] = [
    (Kind::System, "System"),
    (Kind::Component, "Components"),
    (Kind::Scene, "Scenes"),
    (Kind::Scenario, "Scenarios"),
    (Kind::Behavior, "Behaviors"),
];

pub(in crate::workbench) fn reveal(editor: &mut Editor, kind: Kind) {
    if entities::can_browse(editor) {
        super::super::restore_work_area(editor);
        editor.preferences.project_explorer.collapsed = false;
        editor.activity.explorer_focus = Some(kind);
    }
}

pub(in crate::workbench) fn show(root: &mut egui::Ui, editor: &mut Editor) {
    use ui::panels::{ResizeEdge, dock_grip, dock_resize};

    let Some(manifest) = navigation::project_manifest(editor).map(Path::to_owned) else {
        return;
    };
    if !visible(editor) {
        return;
    }
    let width = {
        let maximum = (root.available_width() * 0.31).clamp(MIN_WIDTH, MAX_WIDTH);
        let width = editor
            .preferences
            .project_explorer
            .width
            .clamp(MIN_WIDTH, maximum);
        if let Some(resized) = dock_resize(root, ID, ResizeEdge::Right, width, MIN_WIDTH..=maximum)
        {
            editor.preferences.project_explorer.width = resized;
            resized
        } else {
            width
        }
    };
    let panel = egui::Panel::left(ID)
        .show_separator_line(false)
        .exact_size(width)
        .frame(
            widgets::surface::Surface::Structure
                .frame()
                .inner_margin(egui::Margin::symmetric(10, 0)),
        )
        .show(root, |ui| {
            header(ui, editor);
            contents(ui, editor, &manifest)
        });
    dock_grip(root, panel.response.rect, ResizeEdge::Right);
    apply_choice(editor, &manifest, panel.inner);
}

fn apply_choice(editor: &mut Editor, manifest: &Path, choice: Option<Choice>) {
    match choice {
        Some(Choice::Inspect(preview)) => workspace::inspect(editor, preview),
        Some(Choice::Open(path)) => editor.activity.panels.destination = Some(path),
        Some(Choice::Create(kind)) => {
            crate::project_settings::Action::Create(kind).open(editor, manifest)
        }
        None => {}
    }
}

enum Choice {
    Inspect(workspace::Preview),
    Open(PathBuf),
    Create(Kind),
}

pub(crate) fn visible(editor: &Editor) -> bool {
    available(editor)
        && !editor.preferences.project_explorer.collapsed
        && !work_area_maximized(editor)
}

pub(crate) fn available(editor: &Editor) -> bool {
    navigation::project_manifest(editor).is_some()
}

pub(crate) fn toggle_visibility(editor: &mut Editor) {
    if available(editor) {
        let visible = visible(editor);
        if !visible {
            super::super::restore_work_area(editor);
        }
        editor.preferences.project_explorer.collapsed = visible;
    }
}

pub(in crate::workbench) fn toggle(ui: &mut egui::Ui, editor: &mut Editor) {
    if !available(editor) {
        return;
    }
    let visible = visible(editor);
    let label = if visible {
        "Hide Project"
    } else {
        "Show Project"
    };
    if widgets::button::toolbar_icon(ui, Icon::PanelLeft, label, label, Some(visible), true)
        .clicked()
    {
        toggle_visibility(editor);
        ui.ctx().request_repaint();
    }
}

fn header(ui: &mut egui::Ui, editor: &mut Editor) {
    widgets::panel_header::section(ui, "Project", |ui| {
        widgets::button::toolbar_menu(
            ui,
            Icon::More,
            "Project menu",
            "Manage the open Project.",
            true,
            |ui| super::super::file_actions::project_menu(ui, editor),
        );
    });
    if let Some(name) = super::super::header::work_name(editor) {
        ui.add(egui::Label::new(egui::RichText::new(name).small().weak()).truncate())
            .on_hover_text(name);
    }
    ui.add_space(6.);
}

fn contents(ui: &mut egui::Ui, editor: &mut Editor, manifest: &Path) -> Option<Choice> {
    ui.add_space(5.);
    let targets = match super::super::design_targets::poll(editor, manifest, ui.ctx()) {
        Some(Ok(targets)) => targets.clone(),
        Some(Err(error)) => {
            ui.colored_label(theme::ERROR.color(), error);
            return None;
        }
        None => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.weak("Loading definitions…");
            });
            return None;
        }
    };

    let blocked = entities::navigation_blocker(editor);
    let focus = editor.activity.explorer_focus.take();
    let mut preferences = editor.preferences.project_explorer.clone();
    let project_directory = manifest.parent().unwrap_or(manifest);
    let has_system = targets.iter().any(|target| target.kind == Kind::System);
    let mut action = None;
    egui::ScrollArea::vertical()
        .auto_shrink(false)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 3.;
            for (index, (kind, title)) in GROUPS.into_iter().enumerate() {
                let icon = Icon::definition(kind);
                let entries: Vec<_> = targets
                    .iter()
                    .filter(|target| target.kind == kind)
                    .collect();
                if kind == Kind::Behavior && entries.is_empty() {
                    continue;
                }
                let can_add = kind != Kind::Behavior && (kind != Kind::System || !has_system);

                let mut add = false;
                let response = ui
                    .horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 2.;
                        let name = format!("{title} in Project");
                        if widgets::tree::disclosure(ui, &name, Some(preferences.expanded[index])) {
                            preferences.expanded[index] = !preferences.expanded[index];
                        }
                        let inspected = matches!(&editor.activity.panels.preview, Some(workspace::Preview::Project(k, None)) if *k == kind);
                        let count = entries.len().to_string();
                        let response = ui.add_enabled_ui(blocked.is_none(), |ui| {
                            widgets::tree::branch(ui, icon, title, &count, inspected, can_add)
                        }).inner.on_disabled_hover_text(blocked.unwrap_or_default());
                        ui.ctx().accesskit_node_builder(response.id, |node| node.set_label(name));
                        if can_add {
                            add = create_button(ui, editor, kind, has_system, true);
                        }
                        response
                    })
                    .inner;
                if focus == Some(kind) {
                    preferences.expanded[index] = true;
                    response.request_focus();
                    response.scroll_to_me(Some(egui::Align::Center));
                } else if response.clicked() {
                    action = Some(Choice::Inspect(workspace::Preview::Project(kind, None)));
                }
                if add {
                    preferences.expanded[index] = true;
                    action = Some(Choice::Create(kind));
                }
                if !preferences.expanded[index] {
                    continue;
                }
                widgets::tree::children(ui, (ID, kind.label()), |ui| {
                    if entries.is_empty() {
                        if kind == Kind::Scenario && !has_system {
                            ui.weak("Add a System to create Scenarios.");
                        } else {
                            ui.weak("No definitions yet");
                        }
                        return;
                    }
                    if let Some(selected) = definition_rows(ui, editor, project_directory, kind, entries) {
                        action = Some(selected);
                    }

                });
            }
        });
    editor.preferences.project_explorer = preferences;
    action
}

pub(in crate::workbench) fn inspect(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    kind: Kind,
    target: Option<(String, PathBuf)>,
) {
    let Some(manifest) = navigation::project_manifest(editor).map(Path::to_owned) else {
        return;
    };
    if let Some((name, path)) = target {
        workspace::identity(ui, &name, kind, "Project");
        widgets::inspector::caption(ui, "SOURCE");
        ui.label(
            path.strip_prefix(manifest.parent().unwrap_or(&manifest))
                .unwrap_or(&path)
                .display()
                .to_string(),
        );
        ui.add_space(theme::GAP);
        if editor.session.as_ref().is_some_and(|s| s.entry == path) {
            ui.weak(if editor.editing_in_room() {
                "Double-click the room in Project to return."
            } else {
                "Current document"
            });
        } else if workspace::tab_button(ui, editor, editor.has_document_tab(&path), &name, None) {
            editor.activity.panels.destination = Some(path);
            super::super::clear_inspection(editor);
        }
        return;
    }
    let Some(targets) = super::super::design_targets::poll(editor, &manifest, ui.ctx()).cloned()
    else {
        ui.spinner();
        return;
    };
    let targets = match targets {
        Ok(targets) => targets,
        Err(error) => {
            ui.colored_label(theme::ERROR.color(), error);
            return;
        }
    };
    let entries = targets
        .iter()
        .filter(|t| t.kind == kind)
        .collect::<Vec<_>>();
    let title = GROUPS.iter().find(|g| g.0 == kind).unwrap().1;
    workspace::identity(ui, title, kind, "Project");
    if entries.is_empty() {
        ui.weak("No definitions yet.");
    }
    let has_system = targets.iter().any(|t| t.kind == Kind::System);
    let choice = if (kind != Kind::System || !has_system)
        && create_button(ui, editor, kind, has_system, false)
    {
        Some(Choice::Create(kind))
    } else {
        definition_rows(
            ui,
            editor,
            manifest.parent().unwrap_or(&manifest),
            kind,
            entries,
        )
    };
    apply_choice(editor, &manifest, choice);
}

fn create_button(
    ui: &mut egui::Ui,
    editor: &Editor,
    kind: Kind,
    has_system: bool,
    compact: bool,
) -> bool {
    if kind == Kind::Behavior {
        return false;
    }
    let blocked = entities::navigation_blocker(editor)
        .or_else(|| (!editor.can_save_work()).then_some("This Project is read-only."))
        .or_else(|| {
            (kind == Kind::Scenario && !has_system)
                .then_some("Create a Project System before adding a Project Scenario.")
        });
    let label = format!("Create Project {}…", kind.label());
    let button = if compact {
        widgets::button::toolbar_icon(
            ui,
            Icon::Plus,
            &format!("Add {} to Project", kind.label()),
            &label,
            None,
            blocked.is_none(),
        )
    } else {
        widgets::button::icon_action(
            ui,
            Icon::Plus,
            &label,
            widgets::Action::Ordinary,
            blocked.is_none(),
        )
    };
    button
        .on_disabled_hover_text(blocked.unwrap_or_default())
        .clicked()
}

fn definition_rows(
    ui: &mut egui::Ui,
    editor: &Editor,
    project_directory: &Path,
    kind: Kind,
    entries: Vec<&super::super::design_targets::Target>,
) -> Option<Choice> {
    let session = editor.session.as_ref()?;
    let icon = Icon::definition(kind);
    let blocked = entities::navigation_blocker(editor);
    let name = |target: &super::super::design_targets::Target| {
        editor
            .tab_session(&target.path)
            .map(|s| s.root().header().name.clone())
            .unwrap_or_else(|| {
                session.files().get(&target.path).map_or_else(
                    || target.name.clone(),
                    |state| state.document.header().name.clone(),
                )
            })
    };
    let mut entries: Vec<_> = entries
        .into_iter()
        .map(|target| (name(target), target))
        .collect();
    entries.sort_by(|(left, a), (right, b)| left.cmp(right).then(a.path.cmp(&b.path)));
    for (name, target) in &entries {
        let relative = target
            .path
            .strip_prefix(project_directory)
            .unwrap_or(&target.path);
        let suffix = workspace::distinguishing_path(
            &target.path,
            entries
                .iter()
                .filter(|(other, t)| other == name && t.path != target.path)
                .map(|(_, t)| t.path.as_path()),
        );
        let title = if !suffix.is_empty() {
            format!("{name} · {}", relative.display())
        } else {
            name.clone()
        };
        let current = session.entry == target.path;
        let inspected = match &editor.activity.panels.preview {
            Some(workspace::Preview::Project(_, target_info)) => target_info
                .as_ref()
                .is_some_and(|(_, path)| path == &target.path),
            _ => current,
        };
        let (row, open) = ui
            .push_id(&target.path, |ui| {
                ui.add_enabled_ui(blocked.is_none(), |ui| {
                    let entry = widgets::tree::TreeRow {
                        label: name,
                        icon,
                        icon_color: theme::document(kind).color(),
                        selected: inspected,
                        muted: false,
                    };
                    let draw = |ui: &mut egui::Ui| {
                        if suffix.is_empty() {
                            entry.show_wrapped(ui)
                        } else {
                            entry.editable(ui, "", &suffix, false).response
                        }
                    };
                    if current {
                        (draw(ui), false)
                    } else {
                        workspace::linked_row(ui, editor, &target.path, &title, inspected, draw)
                    }
                })
                .inner
            })
            .inner;
        ui.ctx().accesskit_node_builder(row.id, |node| {
            node.set_label(format!("{title}, Project {} definition", kind.label()));
        });
        if open || row.double_clicked() {
            return Some(Choice::Open(target.path.clone()));
        } else if row
            .on_hover_ui(|ui| {
                ui.label(name);
                ui.weak(relative.display().to_string());
            })
            .on_disabled_hover_text(blocked.unwrap_or_default())
            .clicked()
        {
            return Some(Choice::Inspect(workspace::Preview::Project(
                kind,
                Some((name.clone(), target.path.clone())),
            )));
        }
    }
    None
}
