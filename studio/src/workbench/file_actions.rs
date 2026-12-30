//! File commands shared by the Project panel and the platform menus.
use super::search::actions::{EMPTY_ROOM, LIBRARY, NEW_PROJECT, OPEN_PROJECT, SAVE, STARTER};
use super::*;
use std::path::Path;

#[derive(Clone, Copy)]
pub(crate) enum FileAction {
    EmptyRoom,
    Starter,
    NewProject,
    NewStandalone(Kind),
    Open,
    Library,
    Save,
    Close,
    ProjectSettings,
    Release,
    ShowFolder,
    DefinitionDetails,
    BillOfMaterials,
    RelatedScenarios,
    RunFolderTests,
    CopyDefinition,
    CopyProgress,
}

impl FileAction {
    pub(crate) const STANDALONE: [Kind; 3] = [Kind::System, Kind::Component, Kind::Scene];
    pub(crate) const PROJECT: [Self; 4] = [
        Self::ProjectSettings,
        Self::Release,
        Self::ShowFolder,
        Self::Close,
    ];
    pub(crate) const DEFINITION: [Self; 6] = [
        Self::DefinitionDetails,
        Self::CopyDefinition,
        Self::CopyProgress,
        Self::BillOfMaterials,
        Self::RelatedScenarios,
        Self::RunFolderTests,
    ];

    pub(crate) fn label(self, editor: &Editor) -> &'static str {
        match self {
            Self::NewProject => "New Project…",
            Self::NewStandalone(Kind::Component) => "Component…",
            Self::NewStandalone(Kind::Scene) => "Scene…",
            Self::EmptyRoom => EMPTY_ROOM.label,
            Self::Starter => STARTER.label,
            Self::NewStandalone(kind) => kind.label(),
            Self::Open => "Open Document…",
            Self::Library => "Browse Library…",
            Self::Save if editor.untitled() => "Save…",
            Self::Save => "Save",
            Self::Close => "Close Document",
            Self::ProjectSettings => "Project Settings…",
            Self::Release => "Create Release…",
            Self::ShowFolder if project_manifest(editor).is_some() => "Show Project Folder",
            Self::ShowFolder => "Show Containing Folder",
            Self::DefinitionDetails => "Definition Details…",
            Self::BillOfMaterials => "Bill of Materials…",
            Self::RelatedScenarios => "Related Scenarios…",
            Self::RunFolderTests => "Run Folder Tests…",
            Self::CopyDefinition if editor.editable() => "Create Independent Copy…",
            Self::CopyDefinition => "Make Editable Copy…",
            Self::CopyProgress => "Source Copy Progress…",
        }
    }

    pub(crate) fn available(self, editor: &Editor) -> bool {
        if ui::modal::blocks_owner(editor) {
            return false;
        }
        let source = editor.document();
        let kind = source.as_ref().map(|doc| doc.kind());
        let authoring = editor.design_draft.is_none() && !crate::scenario_ui::visual_active(editor);
        let can_leave =
            editor.design_draft.is_none() && hardware_navigation_allowed(editor).is_ok();
        match self {
            Self::Starter
            | Self::EmptyRoom
            | Self::NewProject
            | Self::NewStandalone(_)
            | Self::Open => authoring && editor.tab_navigation_allowed().is_ok(),
            Self::Library => authoring && LIBRARY.available(editor),
            Self::Save => SAVE.available(editor),
            Self::Close => editor.session.is_some() && can_leave,
            Self::ProjectSettings => {
                editor.design_draft.is_none() && project_manifest(editor).is_some()
            }
            Self::Release => authoring && !editor.untitled() && project_manifest(editor).is_some(),
            Self::ShowFolder => !editor.untitled() && containing_folder(editor).is_some(),
            Self::DefinitionDetails | Self::CopyDefinition => authoring && source.is_some(),
            Self::CopyProgress => crate::reuse_ui::progress_available(editor),
            Self::BillOfMaterials => {
                authoring
                    && kind == Some(Kind::System)
                    && editor.occurrence.is_empty()
                    && editor
                        .resolved
                        .as_ref()
                        .is_some_and(|root| root.root().kind() == Kind::System)
            }
            Self::RelatedScenarios => authoring && kind.is_some_and(Kind::is_assembly),
            Self::RunFolderTests => {
                authoring
                    && !editor.untitled()
                    && kind == Some(Kind::Scenario)
                    && crate::scenario_ui::can_run(editor)
            }
        }
    }

    pub(crate) fn invoke(self, editor: &mut Editor) {
        if !self.available(editor) {
            return;
        }
        match self {
            Self::EmptyRoom => EMPTY_ROOM.invoke(editor),
            Self::Starter => STARTER.invoke(editor),
            Self::NewProject => NEW_PROJECT.invoke(editor),
            Self::NewStandalone(kind) => editor.new_document(kind),
            Self::Open => OPEN_PROJECT.invoke(editor),
            Self::Library => LIBRARY.invoke(editor),
            Self::Save => SAVE.invoke(editor),
            Self::Close => editor.request(Intent::Close),
            Self::ProjectSettings | Self::Release => {
                if let Some(path) = project_manifest(editor).map(Path::to_owned) {
                    if matches!(self, Self::ProjectSettings) {
                        crate::project_settings::Action::Settings.open(editor, &path);
                    } else {
                        crate::release::ui::open(editor, &path);
                    }
                }
            }
            Self::ShowFolder => {
                if let Some(folder) = containing_folder(editor)
                    && let Err(error) = super::header::reveal(folder)
                {
                    editor.fail(format!("Cannot reveal {}: {error}", folder.display()));
                }
            }
            Self::DefinitionDetails => editor.properties = true,
            Self::BillOfMaterials => crate::integration_ui::open_bom(editor),
            Self::RelatedScenarios => crate::scenario_ui::related(editor),
            Self::RunFolderTests => {
                if let Err(error) = crate::scenario_ui::open_suite(editor) {
                    editor.fail(error);
                }
            }
            Self::CopyDefinition => crate::reuse_ui::begin_definition(editor),
            Self::CopyProgress => crate::reuse_ui::show_progress(editor),
        }
    }

    fn icon(self) -> Icon {
        match self {
            Self::NewProject | Self::EmptyRoom => Icon::Plus,
            Self::Starter => Icon::Scene,
            Self::NewStandalone(kind) => Icon::definition(kind),
            Self::Open | Self::ShowFolder => Icon::Folder,
            Self::Save | Self::Release => Icon::Save,
            Self::Close => Icon::Close,
            Self::ProjectSettings => Icon::Settings,
            Self::Library => Icon::Tags,
            Self::DefinitionDetails => Icon::Info,
            Self::BillOfMaterials => Icon::Box,
            Self::RelatedScenarios => Icon::Experiment,
            Self::RunFolderTests => Icon::Play,
            Self::CopyDefinition | Self::CopyProgress => Icon::Duplicate,
        }
    }

    pub(crate) fn row(self, ui: &mut egui::Ui, editor: &mut Editor) {
        let help = match self {
            Self::ProjectSettings => "Manage Project preferences, resources and dependencies.",
            Self::Release => "Package the saved Project and selected builds into a ZIP.",
            Self::ShowFolder => "Open the containing folder in the file manager.",
            Self::Close => "Close this tab.",
            Self::RunFolderTests => "Run the automated checks in this folder and its subfolders.",
            _ => "",
        };
        if widgets::submenu::command(
            ui,
            self.icon(),
            self.label(editor),
            "",
            self.available(editor),
            help,
        ) {
            self.invoke(editor);
        }
    }
}

pub(in crate::workbench) fn project_menu(ui: &mut egui::Ui, editor: &mut Editor) {
    for action in FileAction::PROJECT {
        action.row(ui, editor);
    }
}

#[cfg(not(target_os = "macos"))]
pub(super) fn portable_menu(ui: &mut egui::Ui, editor: &mut Editor) {
    use FileAction::*;
    use widgets::submenu::{branch, separator};

    EmptyRoom.row(ui, editor);
    Starter.row(ui, editor);
    NewProject.row(ui, editor);
    branch(
        ui,
        Icon::Plus,
        "New Standalone",
        "",
        "Create a standalone definition.",
        |ui| {
            for kind in FileAction::STANDALONE {
                NewStandalone(kind).row(ui, editor);
            }
        },
    );
    Open.row(ui, editor);
    if editor.preferences.show_recents && !editor.preferences.recents.is_empty() {
        branch(
            ui,
            Icon::Folder,
            "Open Recent",
            "",
            "Open recently used work.",
            |ui| {
                recent_menu(ui, editor, 20);
            },
        );
    }
    Library.row(ui, editor);
    separator(ui);
    Save.row(ui, editor);
    Close.row(ui, editor);
    if project_manifest(editor).is_some() {
        branch(
            ui,
            Icon::Folder,
            "Project",
            "",
            "Commands for the open Project.",
            |ui| {
                project_menu(ui, editor);
            },
        );
    } else {
        ShowFolder.row(ui, editor);
    }
    branch(
        ui,
        Icon::Info,
        "Definition",
        "",
        "Commands for the active definition.",
        |ui| {
            for action in FileAction::DEFINITION {
                if action.available(editor) {
                    action.row(ui, editor);
                }
            }
        },
    );
    separator(ui);
    if widgets::submenu::command(ui, Icon::Close, "Quit Studio", "", true, "") {
        editor.request(Intent::Quit);
    }
}

pub(crate) fn project_manifest(editor: &Editor) -> Option<&Path> {
    Some(
        &editor
            .project_presentation
            .as_ref()?
            .project
            .as_ref()?
            .manifest,
    )
}

fn containing_folder(editor: &Editor) -> Option<&Path> {
    let identity = editor.project_presentation.as_ref()?;
    project_manifest(editor)
        .unwrap_or(&identity.entry)
        .parent()
        .filter(|path| path.is_dir())
}

pub(super) fn recent_menu(ui: &mut egui::Ui, editor: &mut Editor, count: usize) {
    // Resolve missing files and disambiguate names once per popup. A recent
    // file may be on a slow volume. Recheck the chosen path on activation.
    #[derive(Clone)]
    struct Menu {
        frame: u64,
        entries: std::sync::Arc<[(std::path::PathBuf, String)]>,
    }
    let frame = ui.ctx().cumulative_frame_nr();
    let key = ui.id().with("recent-files");
    let entries = ui
        .data_mut(|data| data.get_temp::<Menu>(key))
        .filter(|menu| frame.saturating_sub(menu.frame) <= 1)
        .map_or_else(
            || recent_labels(&editor.preferences).into(),
            |menu| menu.entries,
        );
    ui.data_mut(|data| {
        data.insert_temp(
            key,
            Menu {
                frame,
                entries: entries.clone(),
            },
        )
    });
    for (path, label) in entries.iter().take(count) {
        if widgets::submenu::command(
            ui,
            Icon::Folder,
            label,
            "",
            FileAction::Open.available(editor),
            &path.display().to_string(),
        ) {
            super::recent_files::open_recent(editor, path);
            break;
        }
    }
}

pub(crate) fn recent_entries(
    prefs: &crate::state::Preferences,
) -> impl Iterator<Item = (&Path, Option<&str>)> {
    prefs
        .recents
        .iter()
        .take(if prefs.show_recents { 20 } else { 0 })
        .map(|path| (path.as_path(), prefs.recent_title(path)))
}

pub(crate) fn recent_labels(
    prefs: &crate::state::Preferences,
) -> Vec<(std::path::PathBuf, String)> {
    let labels: Vec<_> = recent_entries(prefs)
        .map(|(path, title)| {
            let title = title.map(str::to_owned).unwrap_or_else(|| short_path(path));
            (path.to_path_buf(), title)
        })
        .collect();
    labels
        .iter()
        .map(|(path, title)| {
            let mut label = title.clone();
            let duplicates = labels
                .iter()
                .filter(|(other, name)| other != path && name == title);
            for (other, _) in duplicates {
                let folder = |p: &Path| {
                    p.parent()
                        .and_then(Path::file_name)
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned()
                };
                if folder(other) == folder(path) {
                    label = format!("{title} · {}", path.display());
                    break;
                }
                label = format!("{title} · {}", folder(path));
            }
            if !path.is_file() {
                label = format!("Missing · {label}");
            }
            (path.clone(), label)
        })
        .collect()
}

fn short_path(path: &Path) -> String {
    let file = path
        .file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy();
    path.parent().and_then(Path::file_name).map_or_else(
        || file.to_string(),
        |folder| format!("{} / {file}", folder.to_string_lossy()),
    )
}
