//! File commands shared by the Project panel and the platform menus.
use super::search::actions::{LIBRARY, NEW_PROJECT, OPEN_PROJECT, SAVE};
use super::*;
use std::path::Path;

#[derive(Clone, Copy)]
pub(crate) enum FileAction {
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
    ClosePreview,
    CopyDefinition,
    CopyProgress,
}

impl FileAction {
    pub(crate) const STANDALONE: [Kind; 3] = [Kind::Component, Kind::Scene, Kind::Scenario];
    pub(crate) const PROJECT: [Self; 4] = [
        Self::ProjectSettings,
        Self::Release,
        Self::ShowFolder,
        Self::Close,
    ];
    pub(crate) const DEFINITION: [Self; 7] = [
        Self::DefinitionDetails,
        Self::CopyDefinition,
        Self::CopyProgress,
        Self::BillOfMaterials,
        Self::RelatedScenarios,
        Self::RunFolderTests,
        Self::ClosePreview,
    ];

    pub(crate) fn label(self, editor: &Editor) -> &'static str {
        match self {
            Self::NewProject => "New Project…",
            Self::NewStandalone(Kind::Component) => "Component…",
            Self::NewStandalone(Kind::Scene) => "Scene…",
            Self::NewStandalone(Kind::Scenario) => "Scenario…",
            Self::NewStandalone(kind) => kind.label(),
            Self::Open => "Open Project or File…",
            Self::Library => "Browse Library…",
            Self::Save if crate::try_system::active(editor) => "Save as Scenario…",
            Self::Save if editor.untitled() => "Save…",
            Self::Save => "Save",
            Self::Close if project_manifest(editor).is_some() => "Close Project",
            Self::Close => "Close Definition",
            Self::ProjectSettings => "Project Settings…",
            Self::Release => "Create Release…",
            Self::ShowFolder if project_manifest(editor).is_some() => "Show Project Folder",
            Self::ShowFolder => "Show Containing Folder",
            Self::DefinitionDetails => "Definition Details…",
            Self::BillOfMaterials => "Bill of Materials…",
            Self::RelatedScenarios => "Related Scenarios…",
            Self::RunFolderTests => "Run Folder Tests…",
            Self::ClosePreview => "Close Simulation Preview…",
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
            Self::NewProject | Self::NewStandalone(_) | Self::Open => authoring && can_leave,
            Self::Library => authoring && LIBRARY.available(editor),
            Self::Save => SAVE.available(editor),
            Self::Close => editor.session.is_some() && can_leave,
            Self::ProjectSettings => {
                editor.design_draft.is_none() && project_manifest(editor).is_some()
            }
            Self::Release => authoring && project_manifest(editor).is_some(),
            Self::ShowFolder => containing_folder(editor).is_some(),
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
                    && kind == Some(Kind::Scenario)
                    && !crate::try_system::active(editor)
                    && crate::scenario_ui::can_run(editor)
            }
            Self::ClosePreview => {
                can_leave && (crate::try_system::active(editor) || editor.has_preview_return())
            }
        }
    }

    pub(crate) fn invoke(self, editor: &mut Editor) {
        if !self.available(editor) {
            return;
        }
        match self {
            Self::NewProject => NEW_PROJECT.invoke(editor),
            Self::NewStandalone(kind) => editor.new_document(kind),
            Self::Open => OPEN_PROJECT.invoke(editor),
            Self::Library => LIBRARY.invoke(editor),
            Self::Save => SAVE.invoke(editor),
            Self::Close => editor.request(Intent::Close),
            Self::ProjectSettings | Self::Release => {
                if let Some(path) = project_manifest(editor).map(Path::to_owned) {
                    if matches!(self, Self::ProjectSettings) {
                        crate::project_settings::open(editor, &path);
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
            Self::ClosePreview => editor.request(Intent::ClosePreview),
            Self::CopyDefinition => crate::reuse_ui::begin_definition(editor),
            Self::CopyProgress => crate::reuse_ui::show_progress(editor),
        }
    }

    fn icon(self) -> Icon {
        match self {
            Self::NewProject => Icon::Plus,
            Self::NewStandalone(kind) => Icon::definition(kind),
            Self::Open | Self::ShowFolder => Icon::Folder,
            Self::Save | Self::Release => Icon::Save,
            Self::Close | Self::ClosePreview => Icon::Close,
            Self::ProjectSettings => Icon::Settings,
            Self::Library => Icon::Tags,
            Self::DefinitionDetails => Icon::Info,
            Self::BillOfMaterials => Icon::Box,
            Self::RelatedScenarios => Icon::Experiment,
            Self::RunFolderTests => Icon::Play,
            Self::CopyDefinition | Self::CopyProgress => Icon::Duplicate,
        }
    }

    fn row(self, ui: &mut egui::Ui, editor: &mut Editor) {
        let help = match self {
            Self::ProjectSettings => "Manage Project preferences, resources and dependencies.",
            Self::Release => "Package the saved Project and selected builds into a ZIP.",
            Self::ShowFolder => "Open the containing folder in the file manager.",
            Self::Close => "Close the open work and return to Recent work.",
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
    if !editor.preferences.recents.is_empty() {
        branch(
            ui,
            Icon::Folder,
            "Open Recent",
            "",
            "Open recently used work.",
            |ui| {
                let recent = editor
                    .preferences
                    .recents
                    .iter()
                    .take(20)
                    .cloned()
                    .collect::<Vec<_>>();
                for path in recent {
                    if widgets::submenu::command(
                        ui,
                        Icon::FileCode,
                        &recent_label(&path),
                        "",
                        Open.available(editor),
                        &path.display().to_string(),
                    ) {
                        editor.request(Intent::Open(path));
                    }
                }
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

pub(crate) fn recent_label(path: &Path) -> String {
    let file = path
        .file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy();
    path.parent().and_then(Path::file_name).map_or_else(
        || file.to_string(),
        |folder| format!("{} / {file}", folder.to_string_lossy()),
    )
}
