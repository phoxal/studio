//! Root workbench lifecycle. Source ownership stays in the native document session.
mod tabs;
#[cfg(test)]
use crate::run::PlaybackAction;
use crate::{
    camera,
    preparation::Job,
    state::{self, Preferences, Recovery},
};
use crate::{
    documents::{DocumentSession, Selection},
    resolution::{DefinitionSource, ResolvedRoot},
    source::{Definition, Edit, Kind, Reference, SourceDocument},
};
use bevy::{
    prelude::*,
    window::{ExitCondition, WindowCloseRequested},
    winit::{EventLoopProxyWrapper, UpdateMode, WinitSettings, WinitUserEvent},
};
use bevy_egui::{EguiContexts, EguiPlugin, EguiPrimaryContextPass, egui};
use phoxal::model::identity::{
    ConfigurationDigest, DefinitionUid, InstanceId, ObjectId, SourceDigest,
};
use phoxal_project::ownership::WriteLease;
use phoxal_tooling::project::{LengthDisplayUnit, Project};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};
pub(crate) use tabs::{SimulationTarget, TabLabel};

#[derive(Clone, Copy)]
pub enum UiAction {
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    SelectAll,
}
#[derive(Clone)]
pub enum Intent {
    Open(PathBuf),
    Untitled(Kind),
    ScenarioSetup(Option<ScenarioOrigin>),
    OpenSource(PathBuf),
    OpenAuthoredObject {
        path: PathBuf,
        object: Option<ObjectId>,
    },
    ReturnToScene,
    ReturnToScenarioTest,
    OpenSimulationPreview,
    FreeSimulation(Option<PathBuf>),
    ReturnFromTry,
    ClosePreview,
    ReturnScenarioOrigin,
    OpenResourceEditor {
        path: PathBuf,
        joint: Option<ObjectId>,
        issue: Option<crate::resources::Issue>,
        cargo: bool,
        timing_context: Option<crate::integration_ui::timing::Context>,
    },
    OpenResourceExposure(Box<crate::integration_ui::LinkedExposureOpen>),
    ReturnResourceExposure(Box<crate::integration_ui::LinkedExposureReturn>),
    New {
        project: bool,
        kind: Kind,
        directory: PathBuf,
        name: String,
        create_folder: bool,
        git_metadata: bool,
        edit_now: bool,
    },
    Close,
    Quit,
}
pub(crate) const DESIGN_DRAFT_FINISH: &str =
    "Use Finish Component or Cancel design before continuing.";
impl Intent {
    fn open_path(&self) -> Option<&PathBuf> {
        match self {
            Self::Open(path) => Some(path),
            _ => None,
        }
    }
}
#[derive(Clone, Debug)]
pub struct ScenarioOrigin {
    source: PathBuf,
    package: Option<PathBuf>,
    kind: Kind,
    name: String,
    uid: DefinitionUid,
    save_parent: Option<PathBuf>,
}

pub enum PickerPurpose {
    Open,
    NewLocation,
    ScenarioSystem,
    SceneTemplate,
    FreeSimulationScene {
        owner: PathBuf,
    },
    AddBehavior {
        owner: PathBuf,
        revision: SourceDigest,
    },
}
#[derive(Clone)]
pub struct Visit {
    pub source: PathBuf,
    pub kind: Kind,
    pub occurrence: Vec<InstanceId>,
    pub view: camera::View,
    pub selection: Option<Selection>,
    pub additional: BTreeSet<ObjectId>,
}

fn updated_library_occurrence<'a>(
    previous: &ResolvedRoot,
    current: &'a ResolvedRoot,
    cache: &Path,
    source: &Path,
    scope: &[InstanceId],
) -> Option<&'a DefinitionSource> {
    let previous_snapshot = phoxal_tooling::library::containing(cache, source)?;
    let previous_occurrence = previous
        .occurrences
        .iter()
        .find(|entry| entry.source == source && entry.path.instances == scope)?;
    let occurrence = current.occurrences.iter().find(|entry| {
        entry.path == previous_occurrence.path && entry.definition == previous_occurrence.definition
    })?;
    let snapshot = phoxal_tooling::library::containing(cache, &occurrence.source)?;
    let definition = current.definitions.get(&occurrence.source)?;
    (snapshot != previous_snapshot
        && !definition.editable
        && definition.document.kind() == previous.definitions.get(source)?.document.kind())
    .then_some(definition)
}

fn rebind_library_selection(
    source: &Path,
    definition: &DefinitionSource,
    selection: &mut Option<Selection>,
    additional: &mut BTreeSet<ObjectId>,
) {
    let exists = |id: &ObjectId| definition.document.object_element(id.as_str()).is_some();
    if let Some(selected) = selection
        .as_mut()
        .filter(|selected| selected.source == source)
    {
        if exists(&selected.object) {
            selected.source.clone_from(&definition.path);
        } else {
            *selection = None;
        }
    }
    additional.retain(exists);
}

#[derive(Clone)]
pub(crate) enum FirstSaveAction {
    OpenCode { owner: PathBuf, manifest: PathBuf },
    CreateBehavior { name: String, open_code: bool },
    CreateScenario,
    Simulate,
    FinishPending(Intent),
}
pub struct NewRoot {
    pub project: bool,
    pub kind: Kind,
    pub location: String,
    pub name: String,
    pub error: Option<String>,
    pub focus_name: bool,
    pub create_folder: bool,
    pub git_metadata: bool,
    pub edit_now: bool,
    pub parent_location: String,
    pub custom_location: bool,
    pub primary: Option<PathBuf>,
    pub primary_name: Option<String>,
    pub(crate) scenario_project: Option<Project>,
    pub first_save: bool,
    pub(crate) after_save: Option<FirstSaveAction>,
}
impl NewRoot {
    pub fn update_location(&mut self) {
        if self.custom_location {
            return;
        }
        let slug = folder_name(&self.name);
        self.location = if self.create_folder && !slug.is_empty() {
            format!("{}/{}", self.parent_location.trim_end_matches('/'), slug)
        } else {
            self.parent_location.clone()
        };
    }
    pub fn destination(&self) -> Result<PathBuf, String> {
        let name = self.name.trim();
        if name.is_empty() {
            return Err("Enter a name.".into());
        }
        if matches!(name, "." | "..") || name.contains(['/', '\\', '\0']) {
            return Err("Use a name without folder separators.".into());
        }
        let folder = folder_name(name);
        if folder.is_empty() {
            return Err("Use a name containing letters or numbers.".into());
        }
        if let Some(project) = &self.scenario_project {
            let destination = project.manifest.with_file_name("scenarios").join(folder);
            if destination.symlink_metadata().is_ok() {
                return Err("This Scenario folder already exists. Choose another name.".into());
            }
            return Ok(destination);
        }
        let location = crate::state::resolve_work_location(&self.location)?;
        if self.project {
            if std::fs::symlink_metadata(&location).is_ok() {
                return Err(
                    "This Project folder already exists. Choose another name or parent folder."
                        .into(),
                );
            }
        } else if self.create_folder && location.exists() {
            return Err(
                "Folder already exists. Turn off Create folder to use it, or choose another path."
                    .into(),
            );
        }
        if !self.create_folder && !location.is_dir() {
            return Err("Choose an existing folder or enable Create folder.".into());
        }
        Ok(location)
    }
}
/// Display names stay authored; only the suggested package directory is normalized.
pub(crate) fn folder_name(name: &str) -> String {
    let chars: Vec<_> = name.trim().chars().collect();
    let mut result = String::new();
    for (index, ch) in chars.iter().copied().enumerate() {
        if ch.is_alphanumeric() {
            let previous = index.checked_sub(1).map(|i| chars[i]);
            let next = chars.get(index + 1).copied();
            if ch.is_uppercase()
                && previous.is_some_and(|p| {
                    p.is_lowercase()
                        || p.is_numeric()
                        || p.is_uppercase() && next.is_some_and(char::is_lowercase)
                })
                && !result.ends_with('-')
            {
                result.push('-');
            }
            result.extend(ch.to_lowercase());
        } else if !result.is_empty() && !result.ends_with('-') {
            result.push('-');
        }
    }
    result.trim_matches('-').into()
}

fn scenario_has_execution(document: &SourceDocument, root: Option<&ResolvedRoot>) -> bool {
    let executable = |document: &SourceDocument| {
        document
            .definition()
            .integration()
            .is_some_and(|integration| {
                integration.driver.is_some() || integration.programs().next().is_some()
            })
    };
    executable(document)
        || root.is_some_and(|root| {
            root.definitions
                .values()
                .any(|definition| executable(&definition.document))
        })
}

fn initial_scenario_step(has_execution: bool) -> u64 {
    if has_execution {
        crate::source::Environment::DEFAULT_SCENE_STEP_NS
    } else {
        crate::source::Environment::DEFAULT_SCENARIO_STEP_NS
    }
}

/// Metadata is optional and never replaces an existing user's Git configuration.
fn git_metadata(directory: &std::path::Path) -> Result<Vec<PathBuf>, String> {
    use std::io::Write;
    let mut created = Vec::new();
    for (name, contents) in [
        (
            ".gitignore",
            "# Phoxal local caches and build outputs.\n.phoxal/\ntarget/\n.DS_Store\n",
        ),
        (
            ".gitattributes",
            "* text=auto\n*.xml text eol=lf\n*.rs text eol=lf\n*.glb binary\n",
        ),
    ] {
        let path = directory.join(name);
        let result = match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(mut file) => {
                created.push(path.clone());
                file.write_all(contents.as_bytes())
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists && path.is_file() => {
                continue;
            }
            Err(error) => Err(error),
        };
        if let Err(error) = result {
            for path in &created {
                let _ = std::fs::remove_file(path);
            }
            return Err(format!(
                "Cannot create Git metadata {}: {error}",
                path.display()
            ));
        }
    }
    Ok(created)
}
pub(crate) struct ProjectIdentity {
    pub manifest: PathBuf,
    pub name: String,
    pub library_release: Option<phoxal_tooling::library::Release>,
    length_unit: Option<LengthDisplayUnit>,
}

impl From<&Project> for ProjectIdentity {
    fn from(project: &Project) -> Self {
        Self {
            manifest: project.manifest.clone(),
            name: project.name.clone(),
            library_release: project
                .library
                .as_ref()
                .map(|library| library.release.clone()),
            length_unit: project.length_unit,
        }
    }
}

pub(crate) struct ProjectPresentation {
    pub entry: PathBuf,
    pub project: Option<ProjectIdentity>,
}

pub(crate) type AuthoringLease = Arc<WriteLease>;

struct OpenDocument {
    session: DocumentSession,
    resolved: ResolvedRoot,
    recovery: Option<Recovery>,
    owner: Option<AuthoringLease>,
}

impl OpenDocument {
    fn prepare(
        path: &Path,
        independent: bool,
        existing_owner: impl FnOnce(&Path) -> Option<AuthoringLease>,
    ) -> Result<Self, String> {
        let open = |path: &Path| {
            if independent {
                DocumentSession::open_independent(path)
            } else {
                DocumentSession::open(path)
            }
        };
        let mut session = open(path)?;
        let owner = if has_writable_sources(&session) {
            let lease = if let Some(lease) = existing_owner(session.journal_owner()) {
                lease
            } else {
                let lease = Arc::new(WriteLease::acquire(session.journal_owner())?);
                // Discard the baseline read before owning the package.
                session = open(path)?;
                if session.journal_owner() != lease.owner() || !has_writable_sources(&session) {
                    return Err(
                        "Source ownership changed while opening. Open the document again.".into(),
                    );
                }
                lease
            };
            Some(lease)
        } else {
            None
        };
        let recovery = Recovery::load(session.recovery_key())?;
        let resolved = session.resolve()?;
        if let Some(lease) = &owner {
            lease.verify_current()?;
        }
        Ok(Self {
            session,
            resolved,
            recovery,
            owner,
        })
    }
}

fn has_writable_sources(session: &DocumentSession) -> bool {
    session.files().values().any(|state| state.editable)
}

#[derive(Resource)]
pub struct Editor {
    pub session: Option<DocumentSession>,
    tabs: tabs::Tabs,
    scenario_save_parent: Option<PathBuf>,
    pub(crate) scenario_save_prompt: bool,
    pub(crate) design_draft: Option<crate::assembly_ui::design::Draft>,
    write_owner: Option<AuthoringLease>,
    pub resolved: Option<ResolvedRoot>,
    pub active: Option<PathBuf>,
    pub occurrence: Vec<InstanceId>,
    pub history: Vec<Visit>,
    source_return: Option<Visit>,
    scenario_return: Option<(Visit, crate::run::Controller)>,
    pub view: camera::View,
    pub canvas: egui::Rect,
    pub(crate) viewport_hover: Option<egui::Pos2>,
    pub pending_frame: Option<crate::viewport::PendingFrame>,
    pub(crate) system_follow: Option<crate::viewport::system_camera::Follow>,
    /// Deliberate framing requests are distinct from free camera gestures for floating tasks.
    pub frame_request: u64,
    pub revision: u64,
    pub preferences: Preferences,
    pub(crate) project_presentation: Option<ProjectPresentation>,
    pub(crate) modeling_context: Option<crate::viewport::modeling_context::State>,
    pub(crate) temporary_reference: Option<crate::viewport::modeling_context::TemporaryState>,
    pub(crate) measurement: Option<crate::viewport::measurement::State>,
    pub(crate) section: Option<crate::viewport::section::State>,
    pub console: bool,
    pub console_view: crate::workbench::console::Console,
    pub(crate) library: Option<crate::library_ui::Library>,
    pub settings: bool,
    pub settings_ui: crate::settings::State,
    pub(crate) project_settings: Option<crate::project_settings::State>,
    pub(crate) release: Option<crate::release::ui::State>,
    pub(crate) cache: crate::cache_ui::State,
    pub code_editor: crate::code_editor::State,
    pub driver_checks: crate::driver_check::State,
    pub(crate) software_check: crate::software_check::State,
    pub native_modal: Option<String>,
    pub native_utility_focus: Option<String>,
    pub properties: bool,
    pub error: Option<String>,
    pub(crate) open_failure: Option<PathBuf>,
    pub pending: Option<Intent>,
    pub quit: bool,
    pub picker: Option<(PickerPurpose, Job<Option<PathBuf>>)>,
    pub new_root: Option<NewRoot>,
    pub(crate) welcome: crate::workbench::welcome::State,
    pub(crate) activity: crate::workbench::activity::State,
    pub recovery: Option<Recovery>,
    pub last_watch: Instant,
    pub last_recovery: Instant,
    pub native_actions: Vec<UiAction>,
    pub assets: crate::assets::Preview,
    pub graph: Option<crate::assembly::Graph>,
    pub assembly: crate::assembly_ui::State,
    pub run: crate::run::Controller,
    pub scene: crate::scene_ui::State,
    pub scenarios: crate::scenario_ui::State,
    pub(crate) analysis: crate::analysis_ui::State,
    pub construction: crate::construction::State,
    pub(crate) materials: Option<crate::ui::material::Manager>,
    pub object_editor: crate::workbench::object_editor::State,
    pub mechanism: crate::mechanism_edit::State,
    pub spatial: crate::workbench::spatial::State,
    pub(crate) attachment_inspection: crate::workbench::attachment_inspection::State,
    pub integration: crate::integration_ui::State,
    pub reuse: crate::reuse_ui::State,
    pub(crate) try_system: Option<crate::try_system::Temporary>,
    /// Advisory Rust descriptions survive source navigation. Only a fresh Run capture admits code.
    pub software_metadata: BTreeMap<PathBuf, phoxal::driver::Metadata>,
    metadata_capture: Option<ConfigurationDigest>,
}
impl Editor {
    #[cfg(test)]
    pub(crate) fn testing(session: DocumentSession) -> Self {
        let mut editor = Self::new(None);
        // Qualification uses its own preferences and does not publish to the user's Viewer.
        editor.preferences = Preferences::default();
        editor.view = editor.preferences.view();
        editor.active = Some(session.entry.clone());
        editor.activity = crate::workbench::activity::State::for_source(session.root().kind());
        if has_writable_sources(&session) {
            editor.write_owner = Some(Arc::new(
                WriteLease::acquire(session.journal_owner()).unwrap(),
            ));
        }
        editor.session = Some(session);
        editor.refresh().unwrap();
        editor
    }
    #[cfg(test)]
    pub(crate) fn testing_rover() -> (tempfile::TempDir, Self) {
        let directory = tempfile::tempdir().unwrap();
        crate::run::testing::copy(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../tests/fixtures/workbench/rover"),
            directory.path(),
            &crate::bindings::sdk_directory().unwrap(),
        );
        let editor = Self::testing(DocumentSession::open(directory.path()).unwrap());
        (directory, editor)
    }
    #[cfg(test)]
    fn new(path: Option<PathBuf>) -> Self {
        let mut result = Self::empty(Preferences::load());
        if let Some(path) = path {
            result.request(Intent::Open(path));
        }
        result
    }

    fn empty(preferences: Preferences) -> Self {
        let view = preferences.view();
        Self {
            session: None,
            tabs: Default::default(),
            scenario_save_parent: None,
            scenario_save_prompt: false,
            design_draft: None,
            write_owner: None,
            resolved: None,
            active: None,
            occurrence: Vec::new(),
            history: Vec::new(),
            source_return: None,
            scenario_return: None,
            view,
            canvas: egui::Rect::NOTHING,
            viewport_hover: None,
            pending_frame: None,
            system_follow: None,
            frame_request: 0,
            revision: 0,
            preferences,
            modeling_context: None,
            temporary_reference: None,
            measurement: None,
            section: None,
            console: false,
            console_view: Default::default(),
            library: None,
            settings: false,
            settings_ui: Default::default(),
            project_settings: None,
            release: None,
            project_presentation: None,
            cache: Default::default(),
            code_editor: Default::default(),
            driver_checks: Default::default(),
            software_check: Default::default(),
            native_modal: None,
            native_utility_focus: None,
            properties: false,
            error: None,
            open_failure: None,
            pending: None,
            quit: false,
            picker: None,
            new_root: None,
            welcome: Default::default(),
            activity: Default::default(),
            recovery: None,
            last_watch: Instant::now(),
            last_recovery: Instant::now(),
            native_actions: Vec::new(),
            assets: Default::default(),
            graph: None,
            assembly: Default::default(),
            run: Default::default(),
            scene: Default::default(),
            scenarios: Default::default(),
            analysis: Default::default(),
            construction: Default::default(),
            materials: None,
            object_editor: Default::default(),
            mechanism: Default::default(),
            spatial: Default::default(),
            attachment_inspection: Default::default(),
            integration: Default::default(),
            reuse: Default::default(),
            try_system: None,
            software_metadata: Default::default(),
            metadata_capture: None,
        }
    }

    pub(crate) fn saved_view(
        path: &std::path::Path,
        cancel: &std::sync::atomic::AtomicBool,
    ) -> Result<Self, String> {
        let mut session = DocumentSession::open(path)?;
        let root = session.resolve()?;
        root.require_valid()?;
        if root.root().kind() == Kind::Behavior {
            return Err(
                "Viewport rendering requires a Component, System, Scene, or Scenario.".into(),
            );
        }
        let frames = crate::assets::mount_frames::prepare(&root, cancel)?;
        let graph = crate::assembly::Graph::build_with_mount_frames(&root, &frames);
        graph.require_valid()?;
        let (ready, errors) = crate::assets::prepare(crate::assets::requests(&root), cancel)?;
        if !errors.is_empty() {
            return Err(errors.join("\n"));
        }
        let mut editor = Self::empty(Preferences::default());
        editor.active = Some(session.entry.clone());
        editor.activity = crate::workbench::activity::State::for_source(session.root().kind());
        editor.session = Some(session);
        editor.graph = Some(graph);
        editor.resolved = Some(root);
        editor.assets.ready = ready;
        editor.assets.mount_frames = frames;
        Ok(editor)
    }
    pub fn fail(&mut self, error: String) {
        tracing::error!(target:"phoxal_studio::workbench",error=%error,message=%error);
        self.open_failure = None;
        self.error = Some(error);
        self.console = true;
    }
    fn fail_open(&mut self, path: PathBuf, error: String) {
        tracing::warn!(target: "phoxal_studio::workbench", %error, "Unable to open document");
        self.pending = None;
        self.error = Some(error);
        self.open_failure = Some(path);
    }
    /// Read-only renderer projection. The independent test never replaces the free Controller.
    pub fn displayed_run(&self) -> &crate::run::Readout {
        if crate::scenario_ui::visual_active(self) {
            &self.scenarios.snapshot.as_ref().unwrap().state
        } else {
            &self.run.state
        }
    }

    pub(crate) fn displayed_capture(
        &self,
    ) -> Option<(&crate::run::Prepared, &crate::run::Observation)> {
        let state = self.displayed_run();
        let prepared = state.prepared.as_deref()?;
        let owner = if crate::scenario_ui::visual_active(self) {
            &self.scenarios.snapshot.as_ref()?.owner
        } else {
            &prepared.root.entry
        };
        (self.active.as_ref()? == owner).then_some((prepared, state.observation.as_deref()?))
    }
    pub fn dirty(&self) -> bool {
        self.session.as_ref().is_some_and(state::dirty)
    }
    pub fn source_dirty(&self) -> bool {
        self.session.as_ref().is_some_and(state::source_dirty)
    }
    pub(crate) fn require_no_design_draft(&self) -> Result<(), String> {
        if self.design_draft.is_some() {
            return Err(DESIGN_DRAFT_FINISH.into());
        }
        Ok(())
    }
    pub(crate) fn live_authoring_session(&self) -> Option<&DocumentSession> {
        self.design_draft
            .as_ref()
            .map(|draft| &draft.parent)
            .or(self.session.as_ref())
    }
    fn has_non_construction_draft(&self) -> bool {
        crate::assembly_ui::mount::has_changes(self) || self.has_document_form_draft()
    }
    fn has_document_form_draft(&self) -> bool {
        crate::mechanism_edit::has_draft(self)
            || crate::integration_ui::has_draft(self)
            || crate::scene_ui::has_draft(self)
            || crate::ui::material::has_draft(self)
    }
    pub fn has_editor_draft(&self) -> bool {
        crate::construction::has_draft(self)
            || self.has_non_construction_draft()
            || self.has_file_drafts()
    }
    pub(crate) fn has_unapplied_editor_draft(&self) -> bool {
        crate::construction::has_unapplied_changes(self)
            || self.has_non_construction_draft()
            || self.has_file_drafts()
    }
    fn has_file_drafts(&self) -> bool {
        self.session.as_ref().is_some_and(|session| {
            session
                .files()
                .values()
                .any(|source| !source.drafts.is_empty())
        })
    }
    pub(crate) fn has_active_editor_draft(&self) -> bool {
        crate::construction::has_draft(self)
            || self.has_non_construction_draft()
            || self
                .active
                .as_ref()
                .and_then(|path| self.session.as_ref()?.files().get(path))
                .is_some_and(|source| !source.drafts.is_empty())
    }
    pub(crate) fn edit_in_progress(&self) -> bool {
        self.edit_in_progress_except_occurrence_inspection()
            || crate::assembly_ui::inspecting_occurrence(self)
    }
    pub(crate) fn edit_in_progress_except_occurrence_inspection(&self) -> bool {
        self.has_active_editor_draft()
            || crate::assembly_ui::has_task_outside_occurrence_inspection(self)
            || crate::construction::import_active(self)
            || self.construction.placing.is_some()
            || self.construction.connect_pick.is_some()
    }
    /// A viewport command owns its preview until another command or workspace takes over.
    pub(crate) fn viewport_command_active(&self) -> bool {
        crate::construction::feature_task_active(self)
            || crate::construction::sketch::active(self)
            || self.construction.placing.is_some()
            || self.construction.connect_pick.is_some()
            || crate::assembly_ui::tentative_active(self)
            || crate::workbench::spatial::has_draft(self)
            || crate::workbench::spatial::dragging(self)
    }

    pub(crate) fn cancel_viewport_command(&mut self) {
        crate::viewport::measurement::cancel(self);
        crate::viewport::section::close(self);
        if self.viewport_command_active() {
            crate::workbench::spatial::cancel(self);
            crate::construction::cancel(self);
            crate::assembly_ui::cancel(self);
        }
    }

    pub(crate) fn navigation_has_edit(&self) -> bool {
        if self.viewport_command_active() {
            // An independent editor may still own changes alongside a viewport preview.
            self.has_document_form_draft() || crate::assembly_ui::occurrence_has_changes(self)
        } else {
            self.edit_in_progress_except_occurrence_inspection()
        }
    }

    /// Undo the current unapplied task before consuming authored source history.
    pub(crate) fn discard_active_editor_draft(&mut self) -> Result<bool, String> {
        if !self.has_active_editor_draft() {
            return Ok(false);
        }
        self.materials = None;
        crate::construction::cancel(self);
        crate::mechanism_edit::cancel(self);
        crate::integration_ui::cancel(self);
        crate::scene_ui::cancel(self);
        crate::scenario_ui::cancel_native_task(self, true);
        crate::assembly_ui::cancel(self);
        crate::workbench::spatial::cancel(self);
        self.object_editor = Default::default();
        self.properties = false;
        if let (Some(path), Some(session)) = (&self.active, &mut self.session) {
            let keys = session
                .files()
                .get(path)
                .map(|source| source.drafts.keys().cloned().collect::<Vec<_>>())
                .unwrap_or_default();
            for key in keys {
                session.clear_draft(path, &key)?;
            }
        }
        self.error = None;
        self.persist_recovery()?;
        Ok(true)
    }
    /// The confirmation explicitly chooses what to keep before closing or navigating.
    pub(crate) fn continue_pending(&mut self, save: bool) -> Result<(), String> {
        self.require_no_design_draft()?;
        let intent = self.pending.clone().ok_or("No pending document action")?;
        if let Intent::Open(path) = &intent
            && let Err(error) = crate::resolution::read_source(path)
        {
            self.fail_open(path.clone(), error);
            return Ok(());
        }
        if save {
            self.save()?;
        }
        if !(matches!(intent, Intent::ClosePreview) && self.has_preview_return())
            && let Some(session) = &self.session
        {
            Recovery::discard(session.recovery_key())?;
        }
        let opening = intent.open_path().cloned();
        self.pending = None;
        if let Err(error) = self.execute(intent.clone()) {
            self.pending = Some(intent);
            if let Some(path) = opening {
                self.fail_open(path, error);
                return Ok(());
            }
            return Err(error);
        }
        self.new_root = None;
        self.error = None;
        Ok(())
    }
    pub fn document(&self) -> Option<Arc<SourceDocument>> {
        self.active
            .as_ref()
            .and_then(|p| self.session.as_ref()?.files().get(p))
            .map(|s| s.document.clone())
    }
    pub(crate) fn has_current_occurrence(&self) -> bool {
        self.active
            .as_ref()
            .zip(self.resolved.as_ref())
            .is_some_and(|(source, root)| {
                root.occurrences.iter().any(|occurrence| {
                    &occurrence.source == source && occurrence.path.instances == self.occurrence
                })
            })
    }
    pub fn authoring_digest(&self) -> Result<phoxal::model::identity::SourceDigest, String> {
        self.authoring_digest_with_assets(self.assets.ready.values().map(|asset| asset.cache_key))
    }

    pub(crate) fn authoring_digest_with_assets(
        &self,
        cache_keys: impl IntoIterator<Item = [u8; 32]>,
    ) -> Result<phoxal::model::identity::SourceDigest, String> {
        use sha2::{Digest, Sha256};
        let root = self.resolved.as_ref().ok_or("Source is unresolved")?;
        let mut hash = Sha256::new();
        for (path, source) in &root.definitions {
            let path = path.to_string_lossy();
            hash.update((path.len() as u64).to_le_bytes());
            hash.update(path.as_bytes());
            hash.update(source.document.digest().as_bytes());
        }
        for key in cache_keys {
            hash.update(key);
        }
        Ok(phoxal::model::identity::SourceDigest::capture(
            &hash.finalize(),
        ))
    }
    pub fn editable(&self) -> bool {
        self.active
            .as_deref()
            .is_some_and(|path| self.view_editable(path))
    }

    fn view_editable(&self, path: &std::path::Path) -> bool {
        if self.source_has_parked_draft(path) {
            return false;
        }

        if self.active.as_deref() == Some(path)
            && !self.occurrence.is_empty()
            && self.resolved.as_ref().is_none_or(|root| {
                !root.occurrences.iter().any(|occurrence| {
                    occurrence.source == path
                        && occurrence.path.instances == self.occurrence
                        && occurrence.source_editable
                })
            })
        {
            return false;
        }
        self.session
            .as_ref()
            .and_then(|session| session.files().get(path))
            .is_some_and(|state| state.editable)
            && self.resolved.as_ref().is_none_or(|root| {
                root.definitions
                    .get(path)
                    .is_none_or(|source| source.editable)
            })
    }
    pub fn request(&mut self, intent: Intent) {
        if let Err(error) = crate::workbench::hardware_navigation_allowed(self) {
            self.fail(error);
            return;
        }
        if let Err(error) = self.require_no_design_draft() {
            self.fail(error);
            return;
        }
        let intent = match intent {
            Intent::Open(path) => {
                if self.open_failure.take().is_some() {
                    self.error = None;
                }
                match crate::resolution::entry(&path) {
                    Ok(path) => Intent::Open(path),
                    Err(error) => return self.fail_open(path, error),
                }
            }
            intent => intent,
        };
        if matches!(
            intent,
            Intent::Open(_) | Intent::Untitled(_) | Intent::ScenarioSetup(_)
        ) && !crate::try_system::owns_session(self)
        {
            if self.welcome.busy() {
                self.fail("Finish or cancel the current Home task first.".into());
                return;
            }
            let opening = intent.open_path().cloned();
            if let Err(error) = self.open_in_tab(intent) {
                if let Some(path) = opening {
                    self.fail_open(path, error);
                } else {
                    self.fail(error);
                }
            }
            return;
        }
        if crate::try_system::review_close(self, &intent) {
            self.pending = Some(intent);
            self.error = None;
            return;
        }
        // Closing must remain possible even when an unfinished task cannot be applied.
        if matches!(intent, Intent::Quit | Intent::Close) {
            if matches!(intent, Intent::Close) && !self.has_unapplied_editor_draft() {
                self.cancel_viewport_command();
                if let Err(error) = self.focus_scenario_for_close() {
                    self.fail(error);
                    return;
                }
            }
            if self.dirty() || self.has_unapplied_editor_draft() || self.welcome.busy() {
                self.pending = Some(intent);
                self.error = None;
            } else if let Err(error) = self.execute(intent) {
                self.fail(error);
            }
            return;
        }
        if self.welcome.busy() {
            self.fail("Finish or cancel the welcome task before opening another document or closing Studio.".into());
            return;
        }
        if crate::scenario_ui::visual_active(self) && !matches!(intent, Intent::Quit) {
            self.fail("Return to setup before changing source from a captured test view".into());
            return;
        }

        if crate::construction::has_draft(self)
            || crate::assembly_ui::mount::has_changes(self)
            || crate::mechanism_edit::has_draft(self)
            || crate::integration_ui::has_draft(self)
            || crate::scene_ui::has_draft(self)
            || crate::ui::material::has_draft(self)
        {
            self.fail(
                "Apply or cancel the editor draft before changing source or closing the document"
                    .into(),
            );
            return;
        }
        if matches!(intent, Intent::OpenResourceEditor { .. })
            && crate::try_system::owns_session(self)
            && self.source_dirty()
            && !self.has_editor_draft()
            && let Err(error) = self.save()
        {
            self.fail(error);
            return;
        }
        let creating_project_scenario = matches!(
            intent,
            Intent::New {
                kind: Kind::Scenario,
                ..
            }
        ) && self
            .new_root
            .as_ref()
            .is_some_and(|form| form.scenario_project.is_some());
        let retaining_preview_draft = matches!(intent, Intent::ReturnToScene)
            && self.has_preview_return()
            && self.try_system.as_ref().is_some_and(|preview| {
                preview.origin_draft.is_some()
                    && self
                        .session
                        .as_ref()
                        .is_some_and(|session| session.entry == preview.entry)
            });
        if self.dirty()
            && !creating_project_scenario
            && !retaining_preview_draft
            && !matches!(intent, Intent::ReturnFromTry)
        {
            self.pending = Some(intent);
        } else {
            let opening = intent.open_path().cloned();
            if let Err(error) = self.execute(intent) {
                if let Some(path) = opening {
                    self.fail_open(path, error);
                } else {
                    self.fail(error);
                }
            }
        }
    }
    pub fn execute(&mut self, intent: Intent) -> Result<(), String> {
        crate::workbench::hardware_navigation_allowed(self)?;
        self.require_no_design_draft()?;
        if crate::scenario_ui::visual_active(self)
            && !matches!(intent, Intent::Quit | Intent::Close)
        {
            return Err("Return to setup before navigating authored source".into());
        }
        match intent {
            Intent::Open(path) => self.open(path)?,
            Intent::Untitled(kind) => self.open_untitled(kind)?,
            Intent::ScenarioSetup(origin) => self.open_scenario_setup(origin, false)?,
            Intent::ReturnScenarioOrigin => self.return_from_scenario()?,
            Intent::OpenSimulationPreview => crate::try_system::begin(self)?,
            Intent::FreeSimulation(scene) => {
                crate::try_system::begin_in(self, scene.as_deref(), true)?
            }
            Intent::ReturnFromTry => self.open_try_origin(true)?,
            Intent::ClosePreview => {
                if crate::try_system::owns_session(self) {
                    let free = crate::try_system::free_simulation(self);
                    self.open_try_origin(false)?;
                    if free {
                        crate::workbench::activity::show_test(self);
                    }
                } else if self.has_preview_return() {
                    self.source_return = None;
                    self.run = Default::default();
                    self.try_system = None;
                } else {
                    return Err("No simulation preview is open".into());
                }
            }
            Intent::OpenAuthoredObject { path, object } => {
                self.execute(Intent::OpenSource(path))?;
                if let Some(object) = object {
                    self.select(object);
                }
            }
            Intent::OpenSource(path) => {
                let visit = self
                    .source_return
                    .clone()
                    .or_else(|| {
                        self.document()
                            .filter(|d| d.kind().is_world())
                            .and_then(|doc| self.active.clone().map(|source| (source, doc.kind())))
                            .map(|(source, kind)| Visit {
                                source,
                                kind,
                                occurrence: self.occurrence.clone(),
                                view: self.view.clone(),
                                selection: self.session.as_ref().and_then(|s| s.selection.clone()),
                                additional: self.construction.additional.clone(),
                            })
                    })
                    .or_else(|| self.history.first().cloned())
                    .or_else(|| {
                        self.run.state.prepared.as_ref().map(|capture| Visit {
                            source: capture.root.entry.clone(),
                            kind: capture.root.root().kind(),
                            occurrence: Vec::new(),
                            view: self.view.clone(),
                            selection: None,
                            additional: BTreeSet::new(),
                        })
                    });
                self.open_document(path, true)?;
                self.source_return = visit;
            }
            Intent::ReturnToScene => {
                if let Some(visit) = self.source_return.clone() {
                    let origin = self
                        .try_system
                        .as_ref()
                        .filter(|preview| preview.origin_draft.is_some())
                        .and_then(|_| self.session.clone());
                    let design_visit = origin.as_ref().and_then(|session| {
                        Some(Visit {
                            source: self.active.clone()?,
                            kind: self.document()?.kind(),
                            occurrence: self.occurrence.clone(),
                            view: self.view.clone(),
                            selection: session.selection.clone(),
                            additional: self.construction.additional.clone(),
                        })
                    });
                    let design_history = design_visit.as_ref().map(|_| self.history.clone());
                    self.open_document(visit.source, true)?;
                    if let Some(preview) = &mut self.try_system
                        && preview.origin_draft.is_some()
                        && origin
                            .as_ref()
                            .is_some_and(|session| session.entry == preview.entry)
                    {
                        preview.origin_draft = origin;
                        if let Some(design_visit) = design_visit {
                            preview.visit = design_visit;
                            preview.history = design_history.unwrap_or_default();
                        }
                    }
                    self.view = visit.view;
                    self.preferences.configure_view(&mut self.view);
                    self.occurrence = visit.occurrence;
                    if let Some(session) = &mut self.session {
                        session.selection = visit.selection;
                    }
                    self.construction.additional = visit.additional;
                    self.source_return = None;
                } else {
                    while !self.history.is_empty() {
                        if !self.back() {
                            return Err("Finish the current draft before returning to Scene".into());
                        }
                    }
                }
            }
            Intent::ReturnToScenarioTest => {
                if !self.can_return_to_scenario_test() {
                    return Err("No Scenario test setup to return to".into());
                }
                self.execute(Intent::ReturnToScene)?;
                crate::scenario_ui::resume_test_after_review(self)?;
            }
            Intent::OpenResourceEditor {
                path,
                joint,
                issue,
                cargo,
                timing_context,
            } => {
                self.execute(Intent::OpenSource(path))?;
                if let Some(issue) = issue {
                    crate::integration_ui::open_issue_with_context(self, &issue, timing_context);
                } else {
                    crate::integration_ui::open_current(self, joint.as_ref(), cargo);
                }
            }
            Intent::OpenResourceExposure(open) => {
                crate::integration_ui::open_linked_exposure(self, *open)?;
            }
            Intent::ReturnResourceExposure(back) => {
                crate::integration_ui::return_linked_exposure(self, *back)?;
            }
            Intent::New {
                project,
                kind,
                directory,
                name,
                create_folder,
                git_metadata: with_git,
                edit_now,
            } => {
                if kind == Kind::Scenario
                    && let Some(project) = self
                        .new_root
                        .as_ref()
                        .and_then(|form| form.scenario_project.clone())
                {
                    return self.create_project_scenario(project, &directory, &name);
                }
                if project && !matches!(kind, Kind::System | Kind::Component | Kind::Behavior) {
                    return Err("Choose a System, Component, or Behavior template.".into());
                }
                if project && !create_folder {
                    return Err("Choose a new folder for the Project.".into());
                }
                let primary = if kind == Kind::Scenario {
                    let source = self
                        .new_root
                        .as_ref()
                        .and_then(|form| form.primary.as_ref())
                        .ok_or("Choose the primary Component or System first")?;
                    let source = crate::resolution::entry(source)?;
                    if is_untitled_entry(&source) {
                        return Err("Save the primary definition to a permanent location before creating the Scenario.".into());
                    }
                    let document = crate::resolution::read_source(&source)?;
                    if !document.kind().is_assembly() {
                        return Err(
                            "Choose a Component or System for the Scenario's primary occurrence"
                                .into(),
                        );
                    }
                    Some((source, document))
                } else {
                    None
                };
                if let Some((source, subject)) = &primary
                    && subject.kind() == Kind::System
                {
                    let mut captured = DocumentSession::open(source.clone())?;
                    let actual = captured.resolve()?;
                    let step_ns =
                        initial_scenario_step(scenario_has_execution(subject, Some(&actual)));
                    let uid = || {
                        DefinitionUid::from_bytes(*uuid::Uuid::new_v4().as_bytes())
                            .map_err(|error| error.to_string())
                    };
                    let path = captured
                        .plan_scenario_from_system(
                            &directory,
                            phoxal_project::ScenarioPackage {
                                name: &name,
                                uid: uid()?,
                                scene_uid: uid()?,
                                step_ns,
                            },
                            !create_folder,
                            with_git,
                        )?
                        .commit(&mut captured)?;
                    if edit_now {
                        self.open(path)?;
                    } else {
                        self.preferences.recent(path);
                        if let Err(error) = self.preferences.save() {
                            tracing::warn!(%error, "Cannot persist recent documents");
                        }
                    }
                    return Ok(());
                }
                if kind == Kind::Scenario
                    && phoxal_tooling::project::directory(&directory.join(Kind::Scenario.entry()))
                        .is_some()
                {
                    return Err("Choose a separate folder outside an existing Project, or create the Scenario from that Project's System.".into());
                }
                for other in Kind::ALL {
                    if directory.join(other.entry()).exists() {
                        return Err("That folder already contains a Phoxal definition. Choose another path.".into());
                    }
                }
                if directory
                    .ancestors()
                    .filter_map(|ancestor| ancestor.canonicalize().ok())
                    .next()
                    .is_some_and(|existing| crate::documents::catalog_source(&existing))
                {
                    return Err("Library sources are read-only. Choose a working folder.".into());
                }
                if project {
                    let parent = directory
                        .parent()
                        .ok_or("Choose a Project parent folder.")?;
                    std::fs::create_dir_all(parent)
                        .map_err(|error| format!("Cannot create {}: {error}", parent.display()))?;
                    std::fs::create_dir(&directory).map_err(|error| {
                        format!("Cannot create {}: {error}", directory.display())
                    })?;
                } else if create_folder {
                    if directory.exists() {
                        return Err(
                            "Folder already exists. Turn off Create folder to use it.".into()
                        );
                    }
                    std::fs::create_dir_all(&directory).map_err(|error| {
                        format!("Cannot create {}: {error}", directory.display())
                    })?;
                } else if !directory.is_dir() {
                    return Err("Choose an existing folder or enable Create folder.".into());
                }
                let uid = DefinitionUid::from_bytes(*uuid::Uuid::new_v4().as_bytes())
                    .map_err(|e| e.to_string())?;
                let mut session = match DocumentSession::create(&directory, kind, uid, &name) {
                    Ok(session) => session,
                    Err(error) => {
                        if project {
                            let _ = std::fs::remove_dir(&directory);
                        }
                        return Err(error);
                    }
                };
                let owner = self.claim_write_owner(session.journal_owner())?;
                let mut new_files = Vec::new();
                if let Some((source, subject)) = primary {
                    let owner = crate::try_system::package_entry(self, &source)?;
                    let mut placement = crate::try_system::primary_placement(
                        &session.package,
                        &source,
                        &subject,
                        owner.as_deref(),
                    )?;
                    let source_root = crate::resolution::resolve(&source).ok();
                    let has_execution = scenario_has_execution(&subject, source_root.as_ref());
                    let step_ns = initial_scenario_step(has_execution);
                    if subject.kind() == Kind::Component {
                        let host =
                            source_root
                                .as_ref()
                                .filter(|_| has_execution)
                                .and_then(|root| {
                                    let plan = crate::resources::Plan::resolve(root, step_ns);
                                    let mut supported =
                                        plan.computing.iter().filter(|(_, computing)| {
                                            crate::resources::virtual_profile(&computing.profile)
                                                .is_ok()
                                        });
                                    let (host, _) = supported.next()?;
                                    supported.next().is_none().then(|| host.clone())
                                });
                        let has_primary = matches!(subject.definition(), crate::source::Definition::Assembly(assembly) if assembly.primary.is_some());
                        new_files.push(crate::try_system::stage_component_system(
                            &session.package,
                            &mut placement,
                            &subject.header().name,
                            host.as_ref()
                                .map(|origin| (origin.scope.as_slice(), &origin.capability)),
                            has_primary,
                        )?);
                    }
                    new_files.push(crate::scenario_ui::scaffold_scene(
                        &mut session,
                        placement,
                        step_ns,
                    )?);
                }
                let metadata = if with_git {
                    match git_metadata(&directory) {
                        Ok(metadata) => metadata,
                        Err(error) => {
                            if project {
                                let _ = std::fs::remove_dir(&directory);
                            }
                            return Err(error);
                        }
                    }
                } else {
                    Vec::new()
                };
                let saved = if project {
                    crate::project_seed::save(&mut session, kind, name.trim())
                } else {
                    let new_files = new_files
                        .into_iter()
                        .map(|(path, text)| (path, text.into_bytes()))
                        .collect();
                    session.save_with_new_files(new_files)
                };
                if let Err(error) = saved {
                    if !project || !session.has_pending_save() {
                        for path in metadata {
                            let _ = std::fs::remove_file(path);
                        }
                        if project {
                            let _ = std::fs::remove_dir(&directory);
                        }
                    }
                    return Err(error);
                }
                if edit_now {
                    self.open_with_owner(session.entry, Some(&owner))?;
                    if project && kind == Kind::Behavior {
                        crate::workbench::select_develop_activity(self);
                    }
                } else {
                    self.preferences.recent(session.entry);
                    if let Err(error) = self.preferences.save() {
                        tracing::warn!(%error, "Cannot persist recent documents");
                    }
                }
            }
            Intent::Close => {
                let closed = self.session.as_ref().map(|session| session.entry.clone());
                self.reuse.close_root();
                self.project_settings = None;
                self.release = None;
                self.welcome = Default::default();
                self.run = Default::default();
                self.construction = Default::default();
                self.materials = None;
                self.object_editor = Default::default();
                self.assembly = Default::default();
                self.mechanism = Default::default();
                self.spatial = Default::default();
                self.scene = Default::default();
                self.scenarios = Default::default();
                self.integration = Default::default();
                self.assets = Default::default();
                self.graph = None;
                self.session = None;
                self.write_owner = None;
                self.resolved = None;
                self.active = None;
                self.history.clear();
                self.source_return = None;
                self.try_system = None;
                self.scenario_return = None;
                self.properties = false;
                self.scenario_save_parent = None;
                self.revision += 1;
                if let Some(entry) = closed {
                    self.after_tab_closed(&entry);
                }
            }
            Intent::Quit => {
                if !self.review_parked_tabs_before_quit()? {
                    self.quit = true;
                }
            }
        }
        Ok(())
    }

    fn open_try_origin(&mut self, keep_preview: bool) -> Result<(), String> {
        let temporary = self
            .try_system
            .as_ref()
            .ok_or("No simulation preview is open")?;
        let entry = temporary.entry.clone();
        let visit = temporary.visit.clone();
        let history = temporary.history.clone();
        let draft = temporary
            .origin_draft
            .clone()
            .zip(temporary.origin_owner.clone());
        if keep_preview {
            if !crate::try_system::active(self) || self.has_editor_draft() {
                return Err(
                    "Finish the current draft in the preview before returning to source.".into(),
                );
            }
            if self.source_dirty() {
                self.save()?;
            }
        }
        if let Some((mut authored, owner)) = draft {
            owner.verify_current()?;
            let resolved = authored.resolve()?;
            let preview = self.session.as_ref().and_then(|session| {
                Some(Visit {
                    source: self.active.clone()?,
                    kind: session.root().kind(),
                    occurrence: self.occurrence.clone(),
                    view: self.view.clone(),
                    selection: session.selection.clone(),
                    additional: self.construction.additional.clone(),
                })
            });
            self.adopt_open(
                OpenDocument {
                    session: authored,
                    resolved,
                    recovery: None,
                    owner: Some(owner),
                },
                keep_preview,
            );
            if keep_preview {
                self.source_return = preview;
            }
        } else if keep_preview {
            self.execute(Intent::OpenSource(entry))?;
        } else {
            self.open_document(entry, false)?;
        }
        // Return to the original occurrence when it is still present in the owning source.
        if self.resolved.as_ref().is_some_and(|root| {
            root.occurrences.iter().any(|occurrence| {
                occurrence.path.instances == visit.occurrence && occurrence.source == visit.source
            })
        }) {
            self.active = Some(visit.source);
            self.occurrence = visit.occurrence;
            self.view = visit.view;
            self.preferences.configure_view(&mut self.view);
            self.session.as_mut().unwrap().selection = visit.selection;
            self.construction.additional = visit.additional;
            self.history = history;
            self.revision = self.revision.wrapping_add(1);
        }
        Ok(())
    }

    fn open(&mut self, path: PathBuf) -> Result<(), String> {
        self.open_with_owner(path, None)
    }

    fn open_with_owner(
        &mut self,
        path: PathBuf,
        owner: Option<&AuthoringLease>,
    ) -> Result<(), String> {
        let document = self.prepare_open(&path, owner)?;
        let target = document.session.root().kind();
        if target == Kind::Scenario
            && !crate::try_system::owns_session(self)
            && self
                .session
                .as_ref()
                .is_some_and(|session| session.root().kind() == Kind::Scene)
        {
            crate::run_ui::release_viewport(self)?;
            let visit = Visit {
                source: self.session.as_ref().unwrap().entry.clone(),
                kind: Kind::Scene,
                occurrence: self.occurrence.clone(),
                view: self.view.clone(),
                selection: self
                    .session
                    .as_ref()
                    .and_then(|session| session.selection.clone()),
                additional: self.construction.additional.clone(),
            };
            let run = std::mem::take(&mut self.run);
            self.adopt_open(document, false);
            self.scenario_return = Some((visit, run));
        } else {
            self.adopt_open(document, false);
            if target != Kind::Scenario {
                self.scenario_return = None;
            }
        }
        Ok(())
    }

    pub(crate) fn can_return_from_scenario(&self) -> bool {
        self.scenario_return.is_some()
    }

    fn return_from_scenario(&mut self) -> Result<(), String> {
        let source = self
            .scenario_return
            .as_ref()
            .ok_or("No originating Scene")?
            .0
            .source
            .clone();
        self.open_document(source, false)?;
        let (visit, run) = self.scenario_return.take().unwrap();
        self.run = run;
        self.view = visit.view;
        self.occurrence = visit.occurrence;
        self.session.as_mut().unwrap().selection = visit.selection;
        self.construction.additional = visit.additional;
        Ok(())
    }
    pub(crate) fn open_document(&mut self, path: PathBuf, retain_run: bool) -> Result<(), String> {
        let document = self.prepare_open(&path, None)?;
        self.adopt_open(document, retain_run);
        Ok(())
    }

    fn existing_write_owner(&self, owner: &Path) -> Option<&AuthoringLease> {
        self.write_owner
            .as_ref()
            .into_iter()
            .chain(
                self.try_system
                    .as_ref()
                    .and_then(|try_system| try_system.origin_owner.as_ref()),
            )
            .chain(self.tab_leases())
            .find(|lease| lease.owner() == owner)
    }

    pub(crate) fn authoring_lease(&self, owner: &Path) -> Result<AuthoringLease, String> {
        let lease = self
            .write_owner
            .as_ref()
            .filter(|lease| lease.owner() == owner)
            .ok_or("Open this Project or package for editing before writing to it.")?;
        lease.verify_current()?;
        Ok(lease.clone())
    }

    pub(crate) fn verify_write_owner(&self) -> Result<(), String> {
        let session = self.session.as_ref().ok_or("No open document.")?;
        if has_writable_sources(session) {
            self.authoring_lease(session.journal_owner())?;
        }
        Ok(())
    }

    pub(crate) fn suspend_write_owner(&self) -> Result<Option<AuthoringLease>, String> {
        self.verify_write_owner()?;
        Ok(self.write_owner.clone())
    }

    fn claim_write_owner(&self, owner: &Path) -> Result<AuthoringLease, String> {
        if let Some(lease) = self.existing_write_owner(owner) {
            lease.verify_current()?;
            return Ok(lease.clone());
        }
        WriteLease::acquire(owner).map(Arc::new)
    }

    fn prepare_open(
        &self,
        path: &Path,
        preclaimed: Option<&AuthoringLease>,
    ) -> Result<OpenDocument, String> {
        self.prepare_definition(path, preclaimed, false)
    }

    fn prepare_definition(
        &self,
        path: &std::path::Path,
        preclaimed: Option<&AuthoringLease>,
        independent: bool,
    ) -> Result<OpenDocument, String> {
        self.require_no_design_draft()?;
        OpenDocument::prepare(path, independent, |owner| {
            preclaimed
                .filter(|lease| lease.owner() == owner)
                .or_else(|| self.existing_write_owner(owner))
                .cloned()
        })
    }

    fn adopt_open(&mut self, document: OpenDocument, retain_run: bool) {
        self.adopt_definition(document, retain_run, true);
    }

    fn adopt_definition(&mut self, document: OpenDocument, retain_run: bool, record_recent: bool) {
        let OpenDocument {
            session,
            resolved,
            recovery,
            owner,
        } = document;
        self.reuse.close_root();
        self.project_settings = None;
        self.release = None;
        let preview_transition = self.try_system.as_ref().is_some_and(|preview| {
            self.session.as_ref().is_some_and(|previous| {
                (previous.entry == preview.entry
                    && session.entry.starts_with(preview.directory.path()))
                    || (previous.entry.starts_with(preview.directory.path())
                        && session.entry == preview.entry)
            })
        });
        if !retain_run
            && self
                .try_system
                .as_ref()
                .is_some_and(|t| !session.entry.starts_with(t.directory.path()))
        {
            self.try_system = None;
        }
        self.active = Some(session.entry.clone());
        let track_open = !self
            .try_system
            .as_ref()
            .is_some_and(|t| session.entry.starts_with(t.directory.path()));
        if !retain_run {
            self.run = Default::default();
            self.scenarios = Default::default();
            self.source_return = None;
            self.project_presentation = None;
        }
        self.construction = Default::default();
        self.materials = None;
        self.object_editor = Default::default();
        self.assembly = Default::default();
        self.scene = Default::default();
        self.mechanism = Default::default();
        self.spatial = Default::default();
        self.integration = Default::default();
        if !preview_transition {
            self.assets = Default::default();
        }
        self.session = Some(session);
        self.write_owner = owner;
        let mut activity = crate::workbench::activity::State::for_source(resolved.root().kind());
        if preview_transition {
            activity.keep_project_navigation(&mut self.activity);
        }
        self.activity = activity;
        self.recovery = recovery;
        self.history.clear();
        self.occurrence.clear();
        self.view = self.preferences.view();
        self.properties = false;
        self.adopt_resolution(resolved);
        crate::viewport::fit(self);
        if track_open && record_recent {
            self.preferences
                .opened(self.session.as_ref().unwrap().entry.clone());
            if let Err(error) = self.preferences.save() {
                tracing::warn!(%error, "Cannot persist recent roots");
            }
        }
    }
    pub(crate) fn sync_project_presentation(&mut self) {
        let Some(session) = &self.session else {
            self.project_presentation = None;
            return;
        };
        let entry = self
            .try_system
            .as_ref()
            .map_or(session.entry.as_path(), |preview| preview.origin.as_path());
        // A temporary source review retains its originating Project.
        if self.project_presentation.as_ref().is_some_and(|current| {
            current.entry == entry || self.has_scene_return() && current.project.is_some()
        }) {
            return;
        }
        let project = phoxal_tooling::project::directory(entry)
            .and_then(|directory| Project::open(directory).ok())
            .as_ref()
            .map(ProjectIdentity::from);
        self.project_presentation = Some(ProjectPresentation {
            entry: entry.into(),
            project,
        });
    }

    pub(crate) fn update_project_presentation(&mut self, project: &Project) {
        if let Some(current) = self
            .project_presentation
            .as_mut()
            .and_then(|presentation| presentation.project.as_mut())
            .filter(|current| current.manifest == project.manifest)
        {
            *current = ProjectIdentity::from(project);
        }
    }

    pub(crate) fn length_unit(&self) -> &'static str {
        self.length_display_unit().as_str()
    }

    pub(crate) fn project_length_display_unit(&self) -> Option<LengthDisplayUnit> {
        self.project_presentation
            .as_ref()?
            .project
            .as_ref()?
            .length_unit
    }

    pub(crate) fn length_display_unit(&self) -> LengthDisplayUnit {
        self.project_length_display_unit().unwrap_or_else(|| {
            if self.preferences.length_unit == "mm" {
                LengthDisplayUnit::Millimetres
            } else {
                LengthDisplayUnit::Metres
            }
        })
    }

    pub fn refresh(&mut self) -> Result<(), String> {
        if let Some(session) = &mut self.session {
            let current = session.resolve()?;
            if let Some(previous) = &self.resolved
                && previous.entry == current.entry
                && previous.project_manifests != current.project_manifests
                && let Ok(cache) = phoxal_tooling::library::cache_directory().canonicalize()
            {
                if let Some(source) = &mut self.active
                    && let Some(definition) = updated_library_occurrence(
                        previous,
                        &current,
                        &cache,
                        source,
                        &self.occurrence,
                    )
                {
                    rebind_library_selection(
                        source,
                        definition,
                        &mut session.selection,
                        &mut self.construction.additional,
                    );
                    source.clone_from(&definition.path);
                }
                for visit in &mut self.history {
                    if let Some(definition) = updated_library_occurrence(
                        previous,
                        &current,
                        &cache,
                        &visit.source,
                        &visit.occurrence,
                    ) {
                        rebind_library_selection(
                            &visit.source,
                            definition,
                            &mut visit.selection,
                            &mut visit.additional,
                        );
                        visit.source.clone_from(&definition.path);
                    }
                }
            }
            self.adopt_resolution(current);
        }
        Ok(())
    }

    pub(crate) fn adopt_resolution(&mut self, current: ResolvedRoot) {
        self.assets.refresh(&current);
        let graph =
            crate::assembly::Graph::build_with_mount_frames(&current, &self.assets.mount_frames);
        let frame_first_geometry = crate::workbench::activity::design_active(self)
            && self.occurrence.is_empty()
            && self.active.as_ref() == Some(&current.entry)
            && matches!(current.root().kind(), Kind::Component | Kind::System)
            && self
                .resolved
                .as_ref()
                .is_some_and(|previous| previous.entry == current.entry)
            && self
                .graph
                .as_ref()
                .is_some_and(|previous| previous.bodies.is_empty())
            && !graph.bodies.is_empty();
        self.graph = Some(graph);
        self.resolved = Some(current);
        self.revision = self.revision.wrapping_add(1);
        if frame_first_geometry {
            crate::viewport::fit_all(self);
        }
    }

    pub(crate) fn select_design_target(&mut self, path: &std::path::Path) -> Result<(), String> {
        self.select_project_workspace_target(path, crate::workbench::activity::DESIGN_KINDS)
    }

    pub(crate) fn select_project_workspace_target(
        &mut self,
        path: &Path,
        kinds: &[Kind],
    ) -> Result<(), String> {
        self.select_project_workspace_target_checked(path, kinds, |_| Ok(()))
    }

    pub(crate) fn select_project_workspace_target_checked(
        &mut self,
        path: &Path,
        kinds: &[Kind],
        check: impl FnOnce(&ResolvedRoot) -> Result<(), String>,
    ) -> Result<(), String> {
        self.require_no_design_draft()?;
        if self.edit_in_progress_except_occurrence_inspection()
            || crate::scenario_ui::has_draft(self)
        {
            return Err("Apply or cancel the current edit first.".into());
        }
        if crate::try_system::owns_session(self)
            || self.has_scene_return()
            || crate::scenario_ui::visual_active(self)
            || self.recovery.is_some()
        {
            return Err("Return to the Project before switching workspace targets.".into());
        }
        self.verify_write_owner()?;
        let mut candidate = self.session.clone().ok_or("Open a Project first.")?;
        let current = candidate.select_project_root(path, kinds)?;
        check(&current)?;
        if self.active.as_deref() == Some(path) && self.occurrence.is_empty() {
            return Ok(());
        }
        crate::run_ui::release_viewport(self)?;
        candidate.selection = None;
        self.session = Some(candidate);
        self.active = Some(current.entry.clone());
        self.history.clear();
        self.occurrence.clear();
        self.reuse.close_root();
        self.construction = Default::default();
        self.materials = None;
        self.object_editor = Default::default();
        self.assembly = Default::default();
        self.scene = Default::default();
        self.mechanism = Default::default();
        self.spatial = Default::default();
        self.integration = Default::default();
        self.properties = false;
        self.view = self.preferences.view();
        self.adopt_resolution(current);
        crate::viewport::fit(self);
        Ok(())
    }

    pub(crate) fn restore_recovery(&mut self) -> Result<(), String> {
        self.require_no_design_draft()?;
        self.verify_write_owner()?;
        let recovery = self.recovery.as_ref().ok_or("No recovery available.")?;
        let session = self.session.as_ref().ok_or("No Project open.")?;
        let mut candidate = recovery.restore(session)?;
        let current = candidate.resolve()?;
        self.session = Some(candidate);
        self.adopt_resolution(current);
        self.recovery = None;
        crate::viewport::fit_all(self);
        Ok(())
    }
    pub fn apply(&mut self, edits: &[Edit]) -> Result<(), String> {
        let path = self.active.as_ref().ok_or("no active definition")?.clone();
        self.apply_to_checked(&path, edits, |_| Ok(()))?
            .map_or(Ok(()), Err)
    }

    /// An optional warning reports a refresh or recovery failure after the edit was committed.
    pub(crate) fn apply_to_checked(
        &mut self,
        path: &std::path::Path,
        edits: &[Edit],
        validate: impl FnOnce(&SourceDocument) -> Result<(), String>,
    ) -> Result<Option<String>, String> {
        if self.design_draft.is_some() && self.active.as_deref() != Some(path) {
            return Err(DESIGN_DRAFT_FINISH.into());
        }
        if crate::scenario_ui::visual_active(self) {
            return Err("Return to setup before editing authored source".into());
        }
        if !self.view_editable(path) {
            return Err("Open the editable owning definition before changing this source.".into());
        }
        self.verify_write_owner()?;

        if crate::construction::has_draft(self)
            || crate::assembly_ui::mount::has_changes(self)
            || crate::mechanism_edit::has_draft(self)
            || crate::integration_ui::has_draft(self)
            || crate::scene_ui::has_draft(self)
            || crate::ui::material::has_draft(self)
        {
            return Err(
                "Apply or cancel the editor draft before changing source independently".into(),
            );
        }
        self.session
            .as_mut()
            .ok_or("no root")?
            .apply_checked(path, edits, validate)?;
        Ok(self.refresh().and_then(|_| self.persist_recovery()).err())
    }
    pub(crate) fn has_scene_return(&self) -> bool {
        self.source_return.is_some()
    }

    pub(crate) fn source_return_kind(&self) -> Option<Kind> {
        self.source_return.as_ref().map(|visit| visit.kind)
    }

    pub(crate) fn can_return_to_scenario_test(&self) -> bool {
        let Some(origin) = crate::scenario_ui::setup_review_origin(self) else {
            return false;
        };
        self.active.as_deref() != Some(origin)
            && self
                .source_return
                .as_ref()
                .or_else(|| self.history.first())
                .is_some_and(|visit| visit.source == origin)
    }

    pub(crate) fn return_to_scenario_test(&mut self) {
        if self.has_scene_return() {
            // External source edits go through the usual save review before changing documents.
            self.request(Intent::ReturnToScenarioTest);
        } else if let Err(error) = self.execute(Intent::ReturnToScenarioTest) {
            self.fail(error);
        }
    }
    pub(crate) fn has_preview_return(&self) -> bool {
        self.source_return.as_ref().is_some_and(|visit| {
            self.try_system
                .as_ref()
                .is_some_and(|preview| visit.source.starts_with(preview.directory.path()))
        })
    }
    pub(crate) fn clear_preview_return(&mut self) {
        if self.has_preview_return() {
            self.source_return = None;
        }
    }
    pub(crate) fn can_save_work(&self) -> bool {
        self.design_draft.is_none()
            && self.editable()
            && !self.quick_simulation()
            && !crate::scenario_ui::visual_active(self)
            && (!crate::try_system::active(self) || !self.has_editor_draft())
    }

    pub(crate) fn untitled(&self) -> bool {
        self.session
            .as_ref()
            .is_some_and(|session| is_untitled_entry(&session.entry))
    }

    pub(crate) fn new_document(&mut self, kind: Kind) {
        if kind == Kind::Scenario {
            self.request(Intent::ScenarioSetup(None));
        } else {
            self.request(Intent::Untitled(kind));
        }
    }

    pub(crate) fn scenario_directory(&self) -> Option<PathBuf> {
        if let Some(parent) = self.simulation_parent() {
            return Some(parent.with_file_name("scenarios"));
        }
        let kind = self.document()?.kind();
        let source = self.active.as_ref()?;
        (kind.is_assembly() && !self.untitled() && !crate::try_system::active(self))
            .then(|| source.with_file_name("scenarios"))
    }

    pub(crate) fn new_scenario_from_active(&mut self) {
        if self.untitled() {
            self.begin_first_save(Some(FirstSaveAction::CreateScenario));
            return;
        }
        if self.source_dirty() {
            self.scenario_save_prompt = true;
            return;
        }
        let origin = (|| {
            let source = self.active.clone().ok_or("Open a definition first.")?;
            let document = self.document().ok_or("Open a definition first.")?;
            let kind = document.kind();
            if !kind.is_assembly() && kind != Kind::Scene {
                return Err("Open a Component, System or Scene first.".into());
            }
            let uid = document
                .header()
                .uid
                .clone()
                .ok_or("The definition needs a UID.")?;
            let save_parent = self.scenario_directory().filter(|_| self.editable());
            Ok(ScenarioOrigin {
                package: crate::try_system::package_entry(self, &source)?,
                source,
                kind,
                name: document.header().name.clone(),
                uid,
                save_parent,
            })
        })();
        match origin {
            Ok(origin) => self.request(Intent::ScenarioSetup(Some(origin))),
            Err(error) => self.fail(error),
        }
    }

    fn open_scenario_setup(
        &mut self,
        origin: Option<ScenarioOrigin>,
        quick: bool,
    ) -> Result<(), String> {
        use crate::source::{SceneReference, SourceLink};

        let id = uuid::Uuid::new_v4();
        let directory = crate::state::state_directory()
            .join("untitled")
            .join(id.to_string());
        std::fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
        let uid = DefinitionUid::from_bytes(*id.as_bytes()).map_err(|error| error.to_string())?;
        let name = origin.as_ref().map_or_else(
            || "Untitled Scenario".to_owned(),
            |origin| format!("{} simulation", origin.name),
        );
        let mut session = DocumentSession::create(&directory, Kind::Scenario, uid, &name)?;
        let owner = self.claim_write_owner(session.journal_owner())?;
        let mut new_files = Vec::new();
        if let Some(origin) = &origin {
            let edit = if origin.kind == Kind::Scene {
                Edit::SetTemplate(SourceLink {
                    reference: SceneReference::Local(crate::assembly_ui::local_reference(
                        &session.package,
                        &origin.source,
                    )?),
                    uid: origin.uid.clone(),
                    step_ns: None,
                })
            } else {
                let document = crate::resolution::read_source(&origin.source)?;
                let crate::try_system::ScenarioSubject { placement, files } =
                    crate::try_system::scenario_subject(
                        &session.package,
                        &origin.source,
                        &document,
                        origin.package.as_deref(),
                    )?;
                new_files = files;
                Edit::AddInclude(placement)
            };
            session.apply(&session.entry.clone(), &[edit])?;
        }
        session.save_with_new_files(new_files)?;
        if quick {
            let document = self.prepare_open(&session.entry, Some(&owner))?;
            self.adopt_definition(document, false, false);
        } else {
            self.open_with_owner(session.entry, Some(&owner))?;
        }
        self.scenario_save_parent = origin.and_then(|origin| origin.save_parent);
        crate::workbench::activity::show_design(self);
        Ok(())
    }

    fn open_untitled(&mut self, kind: Kind) -> Result<(), String> {
        let id = uuid::Uuid::new_v4();
        let directory = crate::state::state_directory()
            .join("untitled")
            .join(id.to_string());
        std::fs::create_dir_all(&directory)
            .map_err(|error| format!("Cannot open an untitled draft: {error}"))?;
        let uid = DefinitionUid::from_bytes(*id.as_bytes()).map_err(|error| error.to_string())?;
        let name = format!("Untitled {}", kind.label());
        let mut session = DocumentSession::create(&directory, kind, uid.clone(), &name)?;
        let owner = self.claim_write_owner(session.journal_owner())?;
        if kind == Kind::Behavior {
            crate::behavior_package::seed(&mut session, &uid, &name, Vec::new())?;
        } else {
            session.save()?;
        }
        self.open_with_owner(session.entry, Some(&owner))?;
        if kind.is_world() {
            crate::workbench::activity::show_design(self);
        }
        Ok(())
    }

    pub(crate) fn first_save(
        &mut self,
        directory: &std::path::Path,
        name: String,
        create_folder: bool,
        git_metadata: bool,
    ) -> Result<(), String> {
        self.require_no_design_draft()?;
        if !self.untitled() || self.has_editor_draft() {
            return Err(
                "Apply or cancel the open editor before saving the untitled package.".into(),
            );
        }
        self.verify_write_owner()?;
        if directory.ancestors().any(|ancestor| {
            ancestor.canonicalize().ok().is_some_and(|path| {
                crate::state::state_directory()
                    .join("untitled")
                    .canonicalize()
                    .ok()
                    .as_ref()
                    == Some(&path)
            })
        }) {
            return Err("Choose a folder outside Studio’s local draft storage.".into());
        }
        let session = self
            .session
            .as_mut()
            .ok_or("The untitled document is closed.")?;
        Self::prepare_session_save(session)?;
        let scratch = session.entry.clone();
        let selection = session.selection.clone();
        let previous_scope = self.occurrence.clone();
        let old_package = session.package.clone();
        let active = self.active.clone();
        let view = self.view.clone();
        let resume = self
            .new_root
            .as_ref()
            .and_then(|form| form.after_save.clone());
        if create_folder {
            let parent = directory
                .parent()
                .ok_or("Choose a parent folder for the document.")?;
            std::fs::create_dir_all(parent)
                .map_err(|error| format!("Cannot create {}: {error}", parent.display()))?;
        }
        let plan = session.plan_first_save(directory, name, !create_folder, git_metadata)?;
        let destination_owner = if create_folder {
            None
        } else {
            Some(Arc::new(WriteLease::acquire(plan.destination())?))
        };
        let entry = plan.commit(session)?;
        let new_package = entry
            .parent()
            .expect("saved package directory")
            .to_path_buf();
        let scratch_metadata = self.preferences.work_metadata.get(&scratch).cloned();
        self.open_with_owner(entry.clone(), destination_owner.as_ref())?;
        self.replace_tab_entry(&scratch, entry);
        if self.document().is_some_and(|doc| doc.kind().is_world()) {
            crate::workbench::activity::show_design(self);
        }
        self.scenario_save_parent = None;
        self.preferences.recents.retain(|path| path != &scratch);
        self.preferences.work_metadata.remove(&scratch);
        if let Some(metadata) = scratch_metadata {
            let entry = self.session.as_ref().unwrap().entry.clone();
            let destination = self.preferences.work_metadata.entry(entry).or_default();
            destination.favorite |= metadata.favorite;
            for tag in metadata.tags {
                if !destination.tags.contains(&tag) {
                    destination.tags.push(tag);
                }
            }
        }
        if let Err(error) = self.preferences.save() {
            tracing::warn!(%error, "Cannot update recent documents after first save");
        }
        self.view = view;
        let relocated = |path: &std::path::Path| {
            path.strip_prefix(&old_package)
                .map_or_else(|_| path.to_path_buf(), |path| new_package.join(path))
        };
        if let Some(active) = active.map(|path| relocated(&path))
            && self.resolved.as_ref().is_some_and(|root| {
                root.occurrences.iter().any(|occurrence| {
                    occurrence.path.instances == previous_scope && occurrence.source == active
                })
            })
        {
            self.active = Some(active);
            self.occurrence = previous_scope;
            if let Some(mut selection) = selection {
                selection.source = relocated(&selection.source);
                self.session.as_mut().unwrap().selection = Some(selection);
            }
        }
        if self.native_modal.as_deref() == Some("new-root") {
            self.native_modal = None;
        }
        if let Some(FirstSaveAction::OpenCode { owner, manifest }) = resume
            && let Err(error) =
                crate::code_editor::open(self, &relocated(&owner), &relocated(&manifest))
        {
            self.fail(error);
        }
        Ok(())
    }

    pub(crate) fn save_work(&mut self) -> Result<(), String> {
        self.require_no_design_draft()?;
        if self.untitled() {
            if self.has_editor_draft() {
                return Err("Apply or cancel the open editor before choosing a location.".into());
            }
            self.begin_first_save(None);
            return Ok(());
        }
        let trying = crate::try_system::active(self);
        if trying && self.has_editor_draft() {
            return Err("Apply or cancel the draft before saving the Scenario".into());
        }
        self.save()?;
        if trying {
            crate::reuse_ui::save_scenario(self);
        }
        Ok(())
    }

    pub fn save(&mut self) -> Result<(), String> {
        self.save_checked(|| Ok(()))?.map_or(Ok(()), Err)
    }

    /// A warning after the journal has committed does not change the save outcome.
    pub(crate) fn save_checked(
        &mut self,
        check: impl FnOnce() -> Result<(), String>,
    ) -> Result<Option<String>, String> {
        if crate::scenario_ui::visual_active(self) {
            return Err("Return to setup before saving authored source".into());
        }
        self.save_applied_source(check)
    }

    pub(crate) fn save_for_scenario_rerun(&mut self, owner: &Path) -> Result<(), String> {
        if !crate::scenario_ui::visual_active(self) || self.active.as_deref() != Some(owner) {
            return Err("Open the originating Scenario before saving and running its test".into());
        }
        if self.has_unapplied_editor_draft() {
            return Err("Return to setup and apply or cancel open drafts before saving and running the test".into());
        }
        let session = self.session.as_ref().ok_or("No open document.")?;
        let lease = self.authoring_lease(session.journal_owner())?;
        self.save_applied_source(|| lease.verify_current())?
            .map_or(Ok(()), |warning| {
                Err(format!("Project source was saved. {warning}"))
            })
    }

    fn save_applied_source(
        &mut self,
        check: impl FnOnce() -> Result<(), String>,
    ) -> Result<Option<String>, String> {
        self.require_no_design_draft()?;

        // Save applied source without silently applying or discarding an editor task.
        // Invalid field text stays available for correction, Undo or the close confirmation.
        if self.recovery.is_some() {
            return Err("Resolve the recovery prompt before saving".into());
        }
        self.verify_write_owner()?;
        let session = self.session.as_mut().ok_or("no open root")?;
        Self::prepare_session_save(session)?;
        session.save_with_new_files_checked(Vec::new(), check)?;
        Ok(self.refresh().and_then(|_| self.persist_recovery()).err())
    }

    pub(crate) fn prepare_session_save(session: &mut DocumentSession) -> Result<(), String> {
        for state in session.files().values() {
            if !state.editable && (state.is_dirty() || !state.drafts.is_empty()) {
                return Err("A linked source retains an unsaved draft; open that source or explicitly use its disk revision".into());
            }
        }
        let names = session
            .files()
            .iter()
            .filter(|(_, s)| s.editable)
            .flat_map(|(path, s)| {
                s.drafts
                    .iter()
                    .filter(|(k, _)| k.object.is_none() && k.field == "name")
                    .map(move |(k, v)| (path.clone(), k.clone(), v.clone()))
            })
            .collect::<Vec<_>>();
        for (path, key, value) in names {
            session.apply(&path, &[Edit::RenameRoot(value)])?;
            session.clear_draft(&path, &key)?;
        }
        Ok(())
    }
    pub fn persist_recovery(&self) -> Result<(), String> {
        if self.quit || self.recovery.is_some() || self.design_draft.is_some() {
            return Ok(());
        }
        if let Some(session) = &self.session {
            Recovery::persist(session)?;
        }
        Ok(())
    }
    pub fn enter(&mut self, child: &InstanceId) -> Result<(), String> {
        self.require_no_design_draft()?;
        if crate::scenario_ui::visual_active(self) {
            return Err("Return to setup before entering an authored definition".into());
        }
        if crate::construction::has_draft(self)
            || crate::mechanism_edit::has_draft(self)
            || crate::integration_ui::has_draft(self)
            || crate::scene_ui::has_draft(self)
            || crate::ui::material::has_draft(self)
        {
            return Err(
                "Apply or cancel the editor draft before entering another definition".into(),
            );
        }
        let current = self.active.clone().ok_or("no active source")?;
        let session = self.session.as_ref().ok_or("no root")?;
        let root = self.resolved.as_ref().ok_or("source is unresolved")?;
        let mut scope = self.occurrence.clone();
        scope.push(child.clone());
        let occurrence =
            root.occurrences
                .iter()
                .find(|o| {
                    o.path.instances == scope
                        && o.declaration.as_ref().is_some_and(|(source, id)| {
                            id == child
                                && (source == &current
                                    || current == session.entry
                                        && session.root().kind() == Kind::Scenario
                                        && root.world.as_ref().is_some_and(|world| {
                                            source == &world.environment_source
                                        }))
                        })
                })
                .ok_or("child source is unresolved; inspect its diagnostic")?;
        let mut visit = Visit {
            kind: self.document().ok_or("No active definition")?.kind(),
            source: current,
            occurrence: self.occurrence.clone(),
            view: self.view.clone(),
            selection: session.selection.clone(),
            additional: self.construction.additional.clone(),
        };
        let source = occurrence.source.clone();
        self.materials = None;
        crate::construction::cancel(self);
        crate::mechanism_edit::cancel(self);
        crate::integration_ui::cancel(self);
        crate::assembly_ui::cancel(self);
        crate::scene_ui::cancel(self);
        crate::workbench::spatial::cancel(self);
        self.construction.clear_selection();
        visit.view = self.view.clone();
        self.history.push(visit);
        self.active = Some(source);
        self.occurrence.push(child.clone());
        if let Some(document) = self.document() {
            self.activity.opened_definition(document.kind());
        }
        self.view = self.preferences.view();
        self.properties = false;
        self.session.as_mut().unwrap().selection = None;
        self.revision += 1;
        crate::viewport::fit(self);
        Ok(())
    }
    pub fn back(&mut self) -> bool {
        if let Err(error) = crate::workbench::hardware_navigation_allowed(self) {
            self.fail(error);
            return false;
        }
        if let Err(error) = self.require_no_design_draft() {
            self.fail(error);
            return false;
        }
        if crate::scenario_ui::visual_active(self) {
            self.fail("Return to setup before navigating authored definitions".into());
            return false;
        }
        if crate::construction::has_draft(self)
            || crate::mechanism_edit::has_draft(self)
            || crate::integration_ui::has_draft(self)
            || crate::scene_ui::has_draft(self)
            || crate::ui::material::has_draft(self)
        {
            self.fail("Apply or cancel the editor draft before leaving this definition".into());
            return false;
        }
        self.return_to_parent_visit()
    }

    pub(crate) fn return_to_parent_visit(&mut self) -> bool {
        if let Some(visit) = self.history.pop() {
            self.object_editor = Default::default();
            self.materials = None;
            crate::construction::cancel(self);
            crate::mechanism_edit::cancel(self);
            crate::integration_ui::cancel(self);
            crate::assembly_ui::cancel(self);
            crate::scene_ui::cancel(self);
            crate::workbench::spatial::cancel(self);
            self.construction.additional = visit.additional;
            self.activity.opened_definition(visit.kind);
            self.active = Some(visit.source);
            self.occurrence = visit.occurrence;
            self.view = visit.view;
            self.preferences.configure_view(&mut self.view);
            if let Some(session) = &mut self.session {
                session.selection = visit.selection;
            }
            self.properties = false;
            self.revision += 1;
            true
        } else {
            false
        }
    }
    pub fn select(&mut self, id: ObjectId) {
        self.construction.clear_selection();
        self.select_primary(id);
    }
    pub(crate) fn select_primary(&mut self, id: ObjectId) {
        self.construction.sketch_profile = None;
        if let (Some(path), Some(session)) = (&self.active, &mut self.session) {
            session.selection = Some(Selection {
                source: path.clone(),
                object: id,
            });
            self.revision += 1;
        }
    }
    pub fn selected(&self) -> Option<&ObjectId> {
        self.session
            .as_ref()?
            .selection
            .as_ref()
            .filter(|s| Some(&s.source) == self.active.as_ref())
            .map(|s| &s.object)
    }
    pub(crate) fn begin_first_save(&mut self, after_save: Option<FirstSaveAction>) {
        if let Err(error) = self.require_no_design_draft() {
            self.fail(error);
            return;
        }
        if self.new_root.is_some() {
            return;
        }
        let Some(kind) = self.session.as_ref().map(|session| session.root().kind()) else {
            return;
        };
        self.begin_create(kind);
        if let Some(form) = &mut self.new_root {
            if kind == Kind::Scenario {
                if let Some(session) = &self.session {
                    form.name = session.root().header().name.clone();
                }
                form.parent_location = self.scenario_save_parent.as_ref().map_or_else(
                    || "~/phoxal/scenarios".into(),
                    |parent| parent.to_string_lossy().into_owned(),
                );
                form.update_location();
            }
            form.first_save = true;
            form.after_save = after_save;
        }
    }

    pub(crate) fn begin_new_project(&mut self) {
        if self.new_root.is_some() {
            return;
        }
        self.begin_create(Kind::System);
        if let Some(form) = &mut self.new_root {
            form.project = true;
        }
    }

    pub fn begin_create(&mut self, kind: Kind) {
        if let Err(error) = self.require_no_design_draft() {
            self.fail(error);
            return;
        }
        if crate::scenario_ui::visual_active(self) {
            self.fail("Return to setup before creating another source".into());
            return;
        }
        if self.picker.is_some() || self.new_root.is_some() || self.welcome.busy() {
            return;
        }
        let primary_document = self
            .document()
            .filter(|document| kind == Kind::Scenario && document.kind().is_assembly());
        if primary_document.is_some() && self.untitled() {
            self.begin_first_save(Some(FirstSaveAction::CreateScenario));
            return;
        }
        let scenario_project = if primary_document
            .as_ref()
            .is_some_and(|document| document.kind() == Kind::System)
        {
            match self.scenario_project() {
                Ok(project) => project,
                Err(error) => return self.fail(error),
            }
        } else {
            None
        };
        let parent_location = scenario_project.as_ref().map_or_else(
            || self.preferences.new_work_location.clone(),
            |project| {
                project
                    .manifest
                    .with_file_name("scenarios")
                    .to_string_lossy()
                    .into_owned()
            },
        );
        let primary = primary_document.as_ref().and(self.active.clone());
        let primary_name = primary_document.map(|document| document.header().name.clone());
        self.new_root = Some(NewRoot {
            project: false,
            kind,
            name: String::new(),
            location: parent_location.clone(),
            error: None,
            focus_name: true,
            create_folder: true,
            git_metadata: false,
            edit_now: true,
            parent_location,
            custom_location: false,
            primary,
            primary_name,
            scenario_project,
            first_save: false,
            after_save: None,
        });
    }

    pub(crate) fn begin_project_scenario(&mut self, manifest: &Path) {
        if self.new_root.is_some() {
            return;
        }
        let source = (|| {
            let project = Project::open(manifest)?;
            let path = project.require_system()?.to_owned();
            let document = crate::resolution::read_source(&path)?;
            Ok::<_, String>((project, path, document.header().name.clone()))
        })();
        let (project, path, name) = match source {
            Ok(source) => source,
            Err(error) => return self.fail(error),
        };
        self.begin_create(Kind::Scenario);
        if let Some(form) = &mut self.new_root {
            form.parent_location = manifest
                .with_file_name("scenarios")
                .to_string_lossy()
                .into_owned();
            form.location.clone_from(&form.parent_location);
            form.primary = Some(path);
            form.primary_name = Some(name);
            form.scenario_project = Some(project);
        }
    }

    fn scenario_project(&self) -> Result<Option<Project>, String> {
        if !self.editable() || crate::try_system::owns_session(self) {
            return Ok(None);
        }
        let Some(source) = self.active.as_deref() else {
            return Ok(None);
        };
        let Some(directory) = phoxal_tooling::project::directory(source) else {
            return Ok(None);
        };
        if source != directory.join(Kind::System.entry()) {
            return Ok(None);
        }
        let project = Project::open(directory)?;
        Ok((project.system.as_deref() == Some(source)).then_some(project))
    }

    fn create_project_scenario(
        &mut self,
        mut project: Project,
        destination: &std::path::Path,
        name: &str,
    ) -> Result<(), String> {
        let system = project.require_system()?;
        if self
            .session
            .as_ref()
            .is_none_or(|session| session.recovery_key() != project.manifest)
            || !self.editable()
            || self.edit_in_progress_except_occurrence_inspection()
            || crate::try_system::owns_session(self)
        {
            return Err("Reopen the editable Project before creating its Scenario.".into());
        }
        self.verify_write_owner()?;
        let folder = folder_name(name);
        if folder.is_empty()
            || destination != project.manifest.with_file_name("scenarios").join(&folder)
        {
            return Err("Use a Scenario name that creates a folder inside this Project.".into());
        }
        let system_document = crate::resolution::read_source(system)?;
        let system_root = crate::resolution::resolve(system).ok();
        let step_ns = initial_scenario_step(scenario_has_execution(
            &system_document,
            system_root.as_ref(),
        ));
        let uid = || {
            DefinitionUid::from_bytes(*uuid::Uuid::new_v4().as_bytes())
                .map_err(|error| error.to_string())
        };
        let entry = phoxal_project::create_owned_scenario(
            &mut project,
            &folder,
            uid()?,
            uid()?,
            name,
            step_ns,
            None,
        )?;
        crate::workbench::open_project_entity(self, &entry, Kind::Scenario)
            .map_err(|error| format!("Scenario saved. Could not open it. {error}"))
    }
    pub(crate) fn pick_behavior(&mut self) {
        if let Some(document) = self.document()
            && let Some(owner) = self.active.clone()
            && document.kind() == Kind::System
            && self.editable()
            && !self.edit_in_progress()
        {
            self.picker(PickerPurpose::AddBehavior {
                owner,
                revision: document.digest(),
            });
        }
    }

    pub(crate) fn create_behavior(&mut self, name: String, open_code: bool) -> Result<(), String> {
        if self
            .document()
            .is_none_or(|document| document.kind() != Kind::System)
            || !self.editable()
            || self.edit_in_progress()
            || crate::try_system::active(self)
        {
            return Err("Open an editable System in Develop and finish active edits.".into());
        }
        let name = name.trim();
        if name.is_empty() {
            return Err("Enter a Behavior name.".into());
        }
        if self.untitled() {
            if self.new_root.is_some() || self.picker.is_some() || self.welcome.busy() {
                return Err("Finish the current task before saving the System.".into());
            }
            self.begin_first_save(Some(FirstSaveAction::CreateBehavior {
                name: name.into(),
                open_code,
            }));
            return Ok(());
        }
        crate::behavior_package::create(self, name, open_code)
    }

    pub(crate) fn attach_behavior(
        &mut self,
        owner: PathBuf,
        revision: SourceDigest,
        selected: PathBuf,
    ) -> Result<(), String> {
        let document = self
            .document()
            .filter(|document| {
                self.active.as_ref() == Some(&owner)
                    && self.editable()
                    && !self.edit_in_progress()
                    && document.kind() == Kind::System
                    && document.digest() == revision
            })
            .ok_or("The System changed. Reopen the Behavior picker.")?;
        let behavior = crate::resolution::resolve(&selected)?;
        if !matches!(
            behavior.root().definition(),
            Definition::Behavior { entry: Some(_) }
        ) {
            return Err("Choose a Behavior definition with a Rust entry.".into());
        }
        behavior.require_valid()?;
        let source = match crate::assembly_ui::pinned_catalog_reference(
            &owner,
            &behavior.entry,
            behavior.root(),
        )? {
            Some(alias) => Reference::Library(alias),
            None if crate::documents::catalog_source(&behavior.entry) => {
                return Err(
                    "Choose a local Behavior or an exact installed Library dependency.".into(),
                );
            }
            None => Reference::External(crate::assembly_ui::local_reference(
                owner.parent().ok_or("System has no package directory.")?,
                &behavior.entry,
            )?),
        };
        let header = behavior.root().header();
        if let Some(existing) = self.resolved.as_ref().and_then(|root| {
            root.definitions.values().find(|source| {
                let current = source.document.header();
                source.path != behavior.entry
                    && current.uid == header.uid
                    && current.version == header.version
            })
        }) {
            return Err(format!(
                "This Behavior identity already resolves to {}.",
                existing.path.display()
            ));
        }
        let manifest = behavior.entry.with_file_name("Cargo.toml");
        if crate::powered::build::read_manifest(&manifest)?
            .get("package")
            .is_none()
        {
            return Err("The Behavior needs a Cargo.toml with a [package] table.".into());
        }
        let name = folder_name(&header.name);
        let short_name = &name[..name.floor_char_boundary(96)];
        let base = ObjectId::new(short_name).unwrap_or_else(|_| ObjectId::new("behavior").unwrap());
        let id = if document.object_element(base.as_str()).is_none() {
            base
        } else {
            (2..)
                .map(|suffix| ObjectId::new(format!("{base}-{suffix}")).unwrap())
                .find(|id| document.object_element(id.as_str()).is_none())
                .expect("finite authored objects leave a free Behavior ID")
        };
        self.apply(&[Edit::AddBehavior { id, source }])
    }

    pub fn picker(&mut self, purpose: PickerPurpose) {
        if let Err(error) = self.require_no_design_draft() {
            self.fail(error);
            return;
        }
        if self.welcome.busy() {
            self.fail("Finish or cancel the welcome task before opening another document.".into());
            return;
        }
        if crate::scenario_ui::visual_active(self) {
            self.fail("Return to setup before opening another source".into());
            return;
        }

        if self.picker.is_some() {
            return;
        }
        let job = match &purpose {
            PickerPurpose::Open => {
                let directory = self
                    .open_failure
                    .as_deref()
                    .filter(|_| self.error.is_some())
                    .and_then(|path| {
                        if path.is_dir() {
                            Some(path)
                        } else {
                            path.parent().filter(|parent| parent.is_dir())
                        }
                    });
                crate::dialogs::pick_source(directory)
            }
            PickerPurpose::ScenarioSystem => crate::dialogs::pick_file(
                "Choose the primary Component or System",
                "Phoxal System",
                &["xml"],
            ),
            PickerPurpose::SceneTemplate => {
                crate::dialogs::pick_file("Choose a Scene template", "Phoxal Scene", &["xml"])
            }
            PickerPurpose::FreeSimulationScene { .. } => crate::dialogs::pick_file(
                "Choose a Scene for free simulation",
                "Phoxal Scene",
                &["xml"],
            ),
            PickerPurpose::NewLocation => {
                crate::dialogs::pick_folder("Choose a location for the new document")
            }
            PickerPurpose::AddBehavior { .. } => crate::dialogs::pick_file(
                "Choose an existing Behavior",
                "Phoxal Behavior",
                &["xml"],
            ),
        };
        self.picker = Some((purpose, job));
    }
    pub fn poll(&mut self) {
        crate::cache_ui::poll(self);
        crate::scenario_ui::poll(self);
        crate::code_editor::poll(self);
        crate::driver_check::poll(self);
        crate::software_check::poll(self);
        let run_changed = self.run.poll();
        if let Some(prepared) = &self.run.state.prepared
            && self.metadata_capture.as_ref() != Some(&prepared.configuration)
        {
            for slot in prepared.powered.driver_slots() {
                self.software_metadata
                    .insert(slot.driver.source.clone(), slot.metadata.clone());
            }
            self.metadata_capture = Some(prepared.configuration);
        }
        for update in self.run.metadata_updates() {
            self.software_metadata
                .insert(update.source, update.metadata);
        }
        while self.software_metadata.len() > 128 {
            // Keep descriptions for the current bounded source closure; trim old roots first.
            let obsolete = self
                .software_metadata
                .keys()
                .find(|path| {
                    self.resolved
                        .as_ref()
                        .is_none_or(|root| !root.definitions.contains_key(*path))
                })
                .cloned();
            if let Some(path) = obsolete {
                self.software_metadata.remove(&path);
            } else {
                break;
            }
        }
        let meshes_changed = self.assets.poll();
        let mounts_changed = self.assets.poll_mounts();
        if mounts_changed && let Some(root) = &self.resolved {
            self.graph = Some(crate::assembly::Graph::build_with_mount_frames(
                root,
                &self.assets.mount_frames,
            ));
        }
        if run_changed || meshes_changed || mounts_changed {
            let previous_revision = self.revision;
            self.revision = self.revision.wrapping_add(1);
            crate::viewport::resume_pending_frame(self, previous_revision);
        }
        crate::construction::poll(self);
        crate::viewport::modeling_context::poll_temporary(self);
        crate::viewport::measurement::poll(self);
        crate::viewport::section::poll(self);
        crate::assembly_ui::poll(self);
        crate::reuse_ui::poll(self);
        if let Some(result) = self.picker.as_mut().and_then(|(_, job)| job.poll())
            && let Some((purpose, _)) = self.picker.take()
        {
            match result {
                Ok(Some(path)) => match purpose {
                    PickerPurpose::Open => self.request(Intent::Open(path)),
                    PickerPurpose::ScenarioSystem => {
                        let result = crate::resolution::read_source(&path).and_then(|document| {
                            (document.kind().is_assembly())
                                .then_some((path, document.header().name.clone()))
                                .ok_or("Choose a Component or System XML file".into())
                        });
                        if let Some(form) = self.new_root.as_mut() {
                            match result {
                                Ok((path, name)) => {
                                    form.primary = Some(path);
                                    form.primary_name = Some(name);
                                    form.error = None;
                                }
                                Err(error) => form.error = Some(error),
                            }
                        }
                    }
                    PickerPurpose::SceneTemplate => {
                        if let Err(error) = crate::scenario_ui::link_template(self, &path) {
                            self.fail(error);
                        }
                    }
                    PickerPurpose::FreeSimulationScene { owner } => {
                        if let Err(error) =
                            crate::workbench::select_simulation_scene(self, &owner, path)
                        {
                            self.fail(error);
                        }
                    }
                    PickerPurpose::NewLocation => {
                        if let Some(form) = &mut self.new_root {
                            form.parent_location = path.display().to_string();
                            form.custom_location = false;
                            form.update_location();
                            form.error = None;
                        }
                    }
                    PickerPurpose::AddBehavior { owner, revision } => {
                        if let Err(error) = self.attach_behavior(owner, revision, path) {
                            self.fail(error);
                        }
                    }
                },
                Ok(None) => {}
                Err(error) => self.fail(error),
            }
        }
        if self.last_watch.elapsed() > Duration::from_secs(1) {
            self.last_watch = Instant::now();
            if let Some(root) = &self.resolved
                && (self.assets.refresh(root)
                    || root.project_manifests.iter().any(|(path, revision)| {
                        phoxal_tooling::project::revision(path).ok().as_ref() != Some(revision)
                    }))
                && let Err(e) = self.refresh()
            {
                self.fail(e);
            }
            if let Some(session) = &mut self.session {
                let before = session
                    .files()
                    .iter()
                    .map(|(p, s)| (p.clone(), s.document.digest(), s.conflict.clone()))
                    .collect::<Vec<_>>();
                session.refresh();
                let after = session
                    .files()
                    .iter()
                    .map(|(p, s)| (p.clone(), s.document.digest(), s.conflict.clone()))
                    .collect::<Vec<_>>();
                if before != after
                    && let Err(e) = self.refresh()
                {
                    self.fail(e);
                }
            }
        }
        if self.last_recovery.elapsed() > Duration::from_secs(2) {
            self.last_recovery = Instant::now();
            if let Err(e) = self.persist_recovery() {
                tracing::error!(%e,"Cannot save draft recovery");
            }
        }
    }
    pub fn title(&self) -> String {
        let Some(document) = self.document() else {
            return "Phoxal Studio".into();
        };
        let name = self
            .project_presentation
            .as_ref()
            .and_then(|identity| identity.project.as_ref())
            .map_or(document.header().name.as_str(), |project| {
                project.name.as_str()
            });
        let dirty = if self.source_dirty() { " *" } else { "" };
        let draft = if self.design_draft.is_some() {
            " · Component draft"
        } else if self.has_unapplied_editor_draft() {
            " · Draft edits"
        } else if crate::try_system::active(self) {
            " · Simulation preview"
        } else if self.untitled() {
            " · Local draft"
        } else {
            ""
        };
        format!("{name}{dirty}{draft} · Phoxal Studio")
    }
}
pub(crate) fn is_untitled_entry(entry: &std::path::Path) -> bool {
    let folder = crate::state::state_directory().join("untitled");
    folder
        .canonicalize()
        .is_ok_and(|folder| entry.starts_with(folder))
}

pub fn run(path: Option<PathBuf>) -> AppExit {
    #[cfg(target_os = "macos")]
    if let Some(marker) = objc2::MainThreadMarker::new() {
        // Studio owns one document window and separate tool and task windows.
        objc2_app_kit::NSWindow::setAllowsAutomaticWindowTabbing(false, marker);
    }
    let mut app = App::new();
    let preferences = Preferences::load();
    let path = path.or_else(|| {
        preferences
            .recents
            .first()
            .filter(|p| preferences.reopen_last && p.is_file())
            .cloned()
    });
    app.insert_resource(Editor::empty(preferences))
        .insert_resource(StartupScreen(Some(StartupLaunch {
            path,
            visible_since: None,
            job: None,
        })))
        .insert_resource(ClearColor(Color::srgb(0.055, 0.065, 0.08)))
        .insert_resource(bevy_egui::EguiGlobalSettings {
            auto_create_primary_context: false,
            ..default()
        })
        .add_plugins(
            DefaultPlugins
                .build()
                .disable::<bevy::log::LogPlugin>()
                .set(WindowPlugin {
                    primary_window: Some(Window {
                        title: "Phoxal Studio".into(),
                        resolution: (1440, 900).into(),
                        resize_constraints: bevy::window::WindowResizeConstraints {
                            min_width: 1024.,
                            min_height: 640.,
                            ..default()
                        },
                        ..default()
                    }),
                    close_when_requested: false,
                    exit_condition: ExitCondition::DontExit,
                    ..default()
                }),
        )
        .add_plugins(EguiPlugin {
            bindless_mode_array_size: if cfg!(target_os = "macos") {
                None
            } else {
                EguiPlugin::default().bindless_mode_array_size
            },
        })
        .insert_resource(WinitSettings::desktop_app())
        .add_systems(Update, configure_console_history)
        .add_systems(Startup, background_wake)
        .add_systems(
            PostUpdate,
            redraw_policy
                .after(bevy_egui::EguiPostUpdateSet::EndPass)
                .before(bevy_egui::EguiPostUpdateSet::ProcessOutput),
        )
        .add_systems(
            PreUpdate,
            (
                crate::native_input::ordered_pointer,
                crate::native_input::accessibility_actions,
            )
                .after(bevy_egui::EguiInputSet::WriteEguiEvents)
                .before(bevy_egui::EguiPreUpdateSet::BeginPass),
        )
        .add_systems(
            PreUpdate,
            crate::ui::theme::apply_appearance
                .after(bevy_egui::EguiInputSet::WriteEguiEvents)
                .before(bevy_egui::EguiPreUpdateSet::BeginPass),
        )
        .add_systems(
            PreUpdate,
            install
                .after(bevy_egui::EguiPreUpdateSet::InitContexts)
                .before(bevy_egui::EguiPreUpdateSet::BeginPass),
        )
        .add_plugins((
            crate::ui::modal::Plugin,
            crate::ui::frosted::Plugin,
            crate::viewport::MountMarkerOverlayPlugin,
            crate::viewport::CadSelectionOverlayPlugin,
        ))
        .init_resource::<crate::viewport::ProjectionCache>()
        .add_systems(
            Startup,
            (
                crate::viewport::setup_scene,
                crate::viewport::setup_workbench,
            ),
        )
        .add_systems(EguiPrimaryContextPass, show)
        .add_systems(
            Update,
            (
                close_requested,
                title,
                crate::viewport::project,
                crate::viewport::selection::update,
                crate::viewport::lighting::update_world,
                crate::viewport::lighting::update_emitters,
                crate::viewport::update_camera,
            )
                .chain(),
        );
    #[cfg(unix)]
    crate::studio_session::install(&mut app);
    #[cfg(target_os = "macos")]
    {
        app.add_systems(Startup, crate::native_menu::setup)
            .add_systems(Update, crate::native_menu::events);
    }
    app.run()
}

fn configure_console_history(editor: Res<Editor>, mut capacity: Local<Option<usize>>) {
    let count = editor.preferences.console_capacity;
    if *capacity != Some(count) {
        crate::diagnostics::application_log().set_capacity(count);
        *capacity = Some(count);
    }
}

fn background_wake(proxy: Res<EventLoopProxyWrapper>) {
    let proxy = (**proxy).clone();
    crate::preparation::set_wake(move || {
        let _ = proxy.send_event(WinitUserEvent::WakeUp);
    });
}

fn redraw_policy(
    editor: Res<Editor>,
    outputs: Query<&bevy_egui::EguiFullOutput>,
    mut settings: ResMut<WinitSettings>,
    #[cfg(unix)] capture: Option<Res<crate::studio_session::viewport_capture::State>>,
) {
    let moving = crate::viewport::runtime(&editor)
        && editor.displayed_run().mode == crate::run::Mode::Running;
    #[cfg(unix)]
    let moving = moving || capture.is_some_and(|capture| capture.pending());
    // Egui's integration only wakes its event proxy for immediate repaints.
    // Honour delayed repaints too, including secondary windows and cursor blink.
    let repaint = outputs
        .iter()
        .filter_map(|output| output.0.as_ref())
        .flat_map(|output| output.viewport_output.values())
        .map(|viewport| viewport.repaint_delay)
        .min()
        .unwrap_or(Duration::MAX);
    settings.focused_mode = UpdateMode::reactive_low_power(repaint.min(if moving {
        Duration::from_secs_f64(1. / 60.)
    } else {
        Duration::from_secs(1)
    }));
    settings.unfocused_mode = UpdateMode::reactive_low_power(repaint.min(if moving {
        Duration::from_secs_f64(1. / 30.)
    } else {
        Duration::from_secs(1)
    }));
}
fn install(mut contexts: Query<&mut bevy_egui::EguiContext>) {
    for mut context in &mut contexts {
        crate::ui::install(context.get_mut());
    }
}

#[derive(Resource)]
struct StartupScreen(Option<StartupLaunch>);

struct StartupLaunch {
    path: Option<PathBuf>,
    visible_since: Option<Instant>,
    job: Option<Job<OpenDocument>>,
}

impl StartupScreen {
    fn show(&mut self, ctx: &egui::Context, editor: &mut Editor) -> bool {
        let Some(mut startup) = self.0.take() else {
            return false;
        };
        // A native Open action during launch takes precedence over the startup path.
        if editor.session.is_some() || editor.picker.is_some() || editor.pending.is_some() {
            return false;
        }
        if startup.visible_since.is_none() {
            if let Some(path) = startup.path.clone() {
                startup.job = Some(Job::spawn(move |_| {
                    OpenDocument::prepare(&path, false, |_| None)
                }));
            }
            startup.visible_since = Some(Instant::now());
        }
        // Hold the initial frame briefly when the workbench is already ready.
        const MINIMUM: Duration = Duration::from_millis(450);
        if let Some(elapsed) = startup.visible_since.map(|since| since.elapsed())
            && elapsed >= MINIMUM
        {
            if let Some(job) = &mut startup.job {
                if let Some(result) = job.poll() {
                    match result {
                        Ok(document) => editor.adopt_open(document, false),
                        Err(error) => {
                            if let Some(path) = startup.path {
                                editor.fail_open(path, error);
                            }
                        }
                    }
                    return false;
                }
            } else {
                return false;
            }
        }
        crate::ui::startup(ctx);
        self.0 = Some(startup);
        true
    }
}

fn show(
    // Native panels and responder-menu routing are main-thread AppKit operations.
    // Egui's schedule may otherwise run this callback on a compute task thread,
    // deadlocking when a panel synchronously dispatches back to the waiting main thread.
    _main_thread: bevy::ecs::system::NonSendMarker,
    mut contexts: EguiContexts,
    mut editor: ResMut<Editor>,
    mut startup: ResMut<StartupScreen>,
    mut clipboard: ResMut<bevy_egui::EguiClipboard>,
) -> bevy::prelude::Result {
    // Quit is committed by the native lifecycle host after window destruction
    // acknowledgements. The primary Egui context can already be retired here.
    if editor.quit {
        return Ok(());
    }
    let ctx = contexts.ctx_mut()?;
    if startup.show(ctx, &mut editor) {
        return Ok(());
    }
    editor.poll();
    crate::diagnostics::application_log().watch(ctx);
    crate::ui::modal::begin(ctx);
    crate::workbench::show(ctx, &mut editor, &mut clipboard);
    Ok(())
}
fn close_requested(
    mut events: MessageReader<WindowCloseRequested>,
    mut editor: ResMut<Editor>,
    primary: Query<Entity, With<bevy::window::PrimaryWindow>>,
) {
    if events.read().any(|e| primary.contains(e.window)) {
        editor.request(Intent::Quit);
    }
}
fn title(editor: Res<Editor>, mut windows: Query<&mut Window, With<bevy::window::PrimaryWindow>>) {
    for mut window in &mut windows {
        let title = editor.title();
        if window.title != title {
            window.title = title;
        }
    }
}

#[cfg(test)]
mod lifecycle_qualification {
    #[test]
    fn startup_draws_the_loading_mark_before_the_workbench() {
        use super::*;

        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        ctx.enable_accesskit();
        let mut editor = Editor::empty(Preferences::default());
        let mut startup = StartupScreen(Some(StartupLaunch {
            path: None,
            visible_since: None,
            job: None,
        }));
        let frame = |startup: &mut StartupScreen, editor: &mut Editor, loading| {
            ctx.run_ui(egui::RawInput::default(), |ui| {
                assert_eq!(startup.show(ui.ctx(), editor), loading);
            })
        };
        let output = frame(&mut startup, &mut editor, true);
        let mut names = output
            .platform_output
            .accesskit_update
            .as_ref()
            .unwrap()
            .nodes
            .iter()
            .filter_map(|(_, node)| node.label());
        assert!(names.any(|label| label == "Phoxal"));
        output.drop_without_applying_deltas();
        startup.0.as_mut().unwrap().visible_since = Some(Instant::now() - Duration::from_secs(1));
        frame(&mut startup, &mut editor, false).drop_without_applying_deltas();
        assert!(startup.0.is_none());
    }

    #[test]
    fn closing_a_secondary_task_window_does_not_quit_the_application() {
        let directory = tempfile::tempdir().unwrap();
        let mut session = DocumentSession::create(
            directory.path(),
            Kind::System,
            DefinitionUid::from_bytes([9; 16]).unwrap(),
            "Part",
        )
        .unwrap();
        session.save().unwrap();
        let mut app = App::new();
        app.insert_resource(Editor::testing(session))
            .add_message::<WindowCloseRequested>()
            .add_systems(Update, close_requested);
        let primary = app.world_mut().spawn(bevy::window::PrimaryWindow).id();
        let task = app.world_mut().spawn_empty().id();
        app.world_mut()
            .write_message(WindowCloseRequested { window: task });
        app.update();
        assert!(!app.world().resource::<Editor>().quit);
        app.world_mut()
            .write_message(WindowCloseRequested { window: primary });
        app.update();
        assert!(app.world().resource::<Editor>().quit);
    }

    use super::*;
    #[test]
    fn opening_imported_geometry_frames_after_preparation_without_overriding_new_camera_or_selection()
     {
        let fixture =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../tests/fixtures/workbench/imported");
        for interaction in ["none", "camera", "selection"] {
            let package = tempfile::tempdir().unwrap();
            let root = package.path();
            std::fs::create_dir(root.join("assets")).unwrap();
            for file in ["component.xml", "assets/cube.glb"] {
                std::fs::copy(fixture.join(file), root.join(file)).unwrap();
            }
            let mut editor = Editor::new(None);
            editor.canvas =
                egui::Rect::from_min_size(egui::pos2(220., 96.), egui::vec2(1060., 600.));
            let initial = editor.preferences.view();
            editor.open(root.to_path_buf()).unwrap();
            assert_eq!(
                editor.view.distance, initial.distance,
                "opening must not frame an unprepared GLB as zero-size geometry"
            );
            if interaction == "camera" {
                editor.view.distance = 9.;
                editor.view.yaw += 0.2;
            }
            if interaction == "selection" {
                editor.select(ObjectId::new("body").unwrap());
            }
            let distance = editor.view.distance;
            let yaw = editor.view.yaw;
            let deadline = Instant::now() + Duration::from_secs(10);
            while editor.assets.ready.is_empty() {
                editor.poll();
                assert!(
                    editor.assets.errors.is_empty(),
                    "{:?}",
                    editor.assets.errors
                );
                assert!(
                    Instant::now() < deadline,
                    "asset preparation did not finish"
                );
                std::thread::sleep(Duration::from_millis(2));
            }
            if interaction == "none" {
                let body = crate::viewport::bodies(&editor).pop().unwrap();
                let bounds = crate::viewport::projected_bounds(&editor, &body).unwrap();
                assert!(
                    editor.canvas.shrink(12.).contains_rect(bounds),
                    "opening must frame the decoded geometry inside the actual viewport: {bounds:?}"
                );
                let occupancy = (bounds.width() / editor.canvas.width())
                    .max(bounds.height() / editor.canvas.height());
                assert!(
                    (0.60..=0.85).contains(&occupancy),
                    "opening must make decoded geometry readable: occupancy={occupancy}"
                );
            } else {
                assert_eq!(
                    editor.view.distance, distance,
                    "asset completion must not override a newer {interaction} action"
                );
                assert_eq!(editor.view.yaw, yaw);
            }
        }
    }
    #[test]
    fn opening_linked_source_and_returning_preserves_paused_capture_and_parent_camera() {
        let directory = tempfile::tempdir().unwrap();
        let scene = directory.path().join("scene");
        let linked = directory.path().join("linked");
        std::fs::create_dir_all(&scene).unwrap();
        std::fs::create_dir_all(&linked).unwrap();
        std::fs::write(linked.join("component.xml"),r#"<component schema="1" uid="uid://mmjljon26etxb7l5y4yhc2n7um" name="Shared module"><solid id="body" geometry="box" size="0.1 0.1 0.1"/><primary body="body"/></component>"#).unwrap();
        std::fs::write(scene.join("scene.xml"),r#"<scene schema="1" uid="uid://fivcukrkfivcukrkfivcukrkfi"><environment ground="false" gravity="0 0 0"/><include id="left" ownership="external" path="../linked/component.xml"/><include id="right" ownership="external" path="../linked/component.xml" position="1 0 0"/></scene>"#).unwrap();
        let mut editor = Editor::testing(DocumentSession::open(scene.join("scene.xml")).unwrap());
        editor.run.prepare(
            editor.session.as_ref().unwrap().entry.clone(),
            crate::powered::HostMode::LinuxVm,
        );
        let deadline = Instant::now() + Duration::from_secs(10);
        while editor.run.state.observation.is_none() {
            editor.run.poll();
            assert!(Instant::now() < deadline, "{:?}", editor.run.error);
            std::thread::sleep(Duration::from_millis(2));
        }
        editor.run.action(PlaybackAction::Pause).unwrap();
        while editor.run.state.mode != crate::run::Mode::Paused {
            editor.run.poll();
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(2));
        }
        let captured = editor.run.state.prepared.clone().unwrap();
        let identity = editor
            .run
            .state
            .observation
            .as_ref()
            .unwrap()
            .identity
            .clone();
        let time = editor.run.state.observation.as_ref().unwrap().time_ns;
        let view = editor.view.clone();
        crate::construction::select(&mut editor, ObjectId::new("right").unwrap(), false);
        crate::construction::select(&mut editor, ObjectId::new("left").unwrap(), true);
        editor.enter(&InstanceId::new("left").unwrap()).unwrap();
        assert!(!editor.editable());
        editor
            .execute(Intent::OpenSource(linked.join("component.xml")))
            .unwrap();
        assert!(editor.editable());
        let crate::source::Definition::Assembly(mut component) =
            editor.document().unwrap().definition().clone()
        else {
            panic!()
        };
        component.solids[0].geometry = crate::source::Geometry::Box([0.2; 3]);
        editor
            .apply(&[crate::source::Edit::ReplaceSolid(
                component.solids[0].clone(),
            )])
            .unwrap();
        editor.save().unwrap();
        editor.execute(Intent::ReturnToScene).unwrap();
        editor.run.poll();
        assert_eq!(editor.run.state.mode, crate::run::Mode::Paused);
        assert!(Arc::ptr_eq(
            &captured,
            editor.run.state.prepared.as_ref().unwrap()
        ));
        let observation = editor.run.state.observation.as_ref().unwrap();
        assert_eq!(observation.identity, identity);
        assert_eq!(observation.time_ns, time);
        assert_eq!(
            editor.session.as_ref().unwrap().entry,
            scene.join("scene.xml").canonicalize().unwrap()
        );
        assert!(editor.view == view);
        assert_eq!(editor.selected().unwrap().as_str(), "left");
        assert_eq!(
            editor.construction.additional,
            BTreeSet::from([ObjectId::new("right").unwrap()])
        );
        assert!(
            captured
                .graph
                .bodies
                .values()
                .all(|b| b.solid.geometry == crate::source::Geometry::Box([0.1; 3])),
            "source editing cannot replace captured geometry"
        );
    }

    #[test]
    fn project_workspace_target_switching_keeps_unified_undo_save_and_lease() {
        let folder = crate::scenario::qualification::fixture();
        let directory = folder.path().canonicalize().unwrap();
        let system = directory.join("system.xml");
        let scenario = directory.join("scenario.xml");
        let manifest = directory.join("project.xml");
        let manifest_bytes = std::fs::read(&manifest).unwrap();
        let saved_system = std::fs::read_to_string(&system).unwrap();
        let saved_scenario = std::fs::read_to_string(&scenario).unwrap();
        let foreign = tempfile::tempdir().unwrap();
        let external = foreign.path().canonicalize().unwrap().join("scenario.xml");
        std::fs::write(&external, &saved_scenario).unwrap();
        let mut editor = Editor::testing(DocumentSession::open(&system).unwrap());
        let lease = editor.authoring_lease(&directory).unwrap();
        let tests = &[Kind::Scenario, Kind::Scene];

        editor
            .apply(&[crate::source::Edit::RenameRoot("Changed System".into())])
            .unwrap();
        assert!(
            editor
                .select_project_workspace_target(&system, tests)
                .is_err()
        );
        assert!(
            editor
                .select_project_workspace_target(&external, tests)
                .is_err()
        );
        assert_eq!(editor.active.as_deref(), Some(system.as_path()));
        assert_eq!(editor.document().unwrap().header().name, "Changed System");
        assert!(editor.source_dirty());

        let child = ObjectId::new("geometry").unwrap();
        crate::assembly_ui::occurrence_properties(&mut editor, &child);
        assert!(crate::assembly_ui::inspecting_occurrence(&editor));
        assert!(!crate::assembly_ui::has_changes(&editor));

        editor
            .select_project_workspace_target(&scenario, tests)
            .unwrap();
        assert!(!crate::assembly_ui::inspecting_occurrence(&editor));
        assert_eq!(editor.document().unwrap().kind(), Kind::Scenario);
        assert_eq!(editor.session.as_ref().unwrap().recovery_key(), manifest);
        assert!(Arc::ptr_eq(
            &lease,
            &editor.authoring_lease(&directory).unwrap()
        ));
        editor
            .apply(&[crate::source::Edit::RenameRoot("Changed Scenario".into())])
            .unwrap();
        editor.select_design_target(&system).unwrap();
        assert_eq!(editor.document().unwrap().header().name, "Changed System");

        let session = editor.session.as_mut().unwrap();
        assert_eq!(
            session.files()[&scenario].document.header().name,
            "Changed Scenario"
        );
        assert!(session.undo().unwrap());
        assert_eq!(session.files()[&scenario].document.source(), saved_scenario);
        assert_eq!(session.root().header().name, "Changed System");
        assert!(session.redo().unwrap());
        editor.refresh().unwrap();
        assert_eq!(std::fs::read_to_string(&system).unwrap(), saved_system);
        assert_eq!(std::fs::read_to_string(&scenario).unwrap(), saved_scenario);
        editor.save().unwrap();
        assert!(!editor.source_dirty());
        assert_eq!(editor.active.as_deref(), Some(system.as_path()));
        assert!(Arc::ptr_eq(
            &lease,
            &editor.authoring_lease(&directory).unwrap()
        ));
        assert_eq!(std::fs::read(&manifest).unwrap(), manifest_bytes);
        assert!(
            std::fs::read_to_string(system)
                .unwrap()
                .contains("Changed System")
        );
        assert!(
            std::fs::read_to_string(scenario)
                .unwrap()
                .contains("Changed Scenario")
        );
        assert_eq!(std::fs::read_to_string(external).unwrap(), saved_scenario);
    }

    #[test]
    fn nested_navigation_refuses_unapplied_drafts_and_restores_parent_selection_and_camera() {
        let directory = tempfile::tempdir().unwrap();
        std::fs::write(directory.path().join("child.xml"),r#"<component schema="1" uid="uid://mmjljon26etxb7l5y4yhc2n7um"><solid id="body" geometry="box" size="0.1 0.1 0.1"/><primary body="body"/></component>"#).unwrap();
        std::fs::write(directory.path().join("system.xml"),r#"<system schema="1" uid="uid://fivcukrkfivcukrkfivcukrkfi"><include id="base" ownership="owned" path="child.xml"/><include id="child" ownership="owned" path="child.xml" position="0.2 0 0"/><primary child="base"/></system>"#).unwrap();
        let mut editor =
            Editor::testing(DocumentSession::open(directory.path().join("system.xml")).unwrap());
        let parent = editor.active.clone();
        let original = editor.document().unwrap().digest();
        let child = InstanceId::new("child").unwrap();
        let id = |s: &str| ObjectId::new(s).unwrap();
        fn recover_draft(editor: &mut Editor, id: ObjectId) {
            let path = editor.active.clone().unwrap();
            editor
                .session
                .as_mut()
                .unwrap()
                .set_draft(
                    &path,
                    crate::documents::DraftKey {
                        object: Some(id.clone()),
                        field: "construction.position0@m".into(),
                    },
                    "1 +".into(),
                )
                .unwrap();
            let crate::source::Definition::Assembly(c) =
                editor.document().unwrap().definition().clone()
            else {
                panic!()
            };
            crate::construction::open_solid(
                editor,
                c.solids.iter().find(|s| s.id == id).unwrap().clone(),
            );
        }
        editor.select(id("base"));
        crate::workbench::spatial::open_exact(&mut editor);
        assert!(editor.enter(&child).unwrap_err().contains("draft"));
        assert!(
            editor
                .apply(&[Edit::RenameRoot("Independent change".into())])
                .unwrap_err()
                .contains("draft")
        );
        assert_eq!(editor.document().unwrap().digest(), original);
        assert_eq!(editor.active, parent);
        crate::workbench::spatial::cancel(&mut editor);
        crate::construction::select(&mut editor, id("base"), false);
        crate::construction::select(&mut editor, id("child"), true);
        editor.view.yaw = 0.27;
        let view = editor.view.clone();
        editor.enter(&child).unwrap();
        assert!(editor.construction.additional.is_empty());
        recover_draft(&mut editor, id("body"));
        editor.request(Intent::Quit);
        assert!(
            !editor.quit && matches!(editor.pending, Some(Intent::Quit)),
            "an unapplied editor must offer an explicit close choice without discarding it"
        );
        editor.pending = None;
        editor.error = None;
        let inside = editor.active.clone();
        assert!(!editor.back());
        assert_eq!(editor.active, inside);
        assert_eq!(editor.history.len(), 1);
        editor.error = None;
        crate::construction::cancel(&mut editor);
        assert!(editor.back());
        assert_eq!(editor.active, parent);
        assert!(editor.view == view);
        assert_eq!(editor.selected(), Some(&id("child")));
        assert_eq!(editor.construction.additional, BTreeSet::from([id("base")]));
        assert_eq!(editor.document().unwrap().digest(), original);
    }

    #[test]
    fn closing_a_root_retires_its_real_run_and_clears_authoring_surfaces() {
        let directory = tempfile::tempdir().unwrap();
        let mut session = DocumentSession::create(
            directory.path(),
            Kind::Scene,
            DefinitionUid::from_bytes([94; 16]).unwrap(),
            "Room",
        )
        .unwrap();
        session.save().unwrap();
        let mut editor = Editor::testing(session);
        editor.run.prepare(
            editor.session.as_ref().unwrap().entry.clone(),
            crate::powered::HostMode::LinuxVm,
        );
        let deadline = Instant::now() + std::time::Duration::from_secs(10);
        while editor.run.state.observation.is_none() {
            editor.run.poll();
            assert!(
                Instant::now() < deadline,
                "Run admission did not finish: {:?}",
                editor.run.error
            );
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        editor.properties = true;
        editor.construction.placing = Some(crate::construction::new_solid(
            crate::source::Geometry::Box([0.1; 3]),
        ));
        editor.execute(Intent::Close).unwrap();
        editor.run.poll();
        assert!(
            editor.run.state.observation.is_none(),
            "A closed root retained observations from its previous Scene"
        );
        assert!(editor.run.state.prepared.is_none());
        assert!(editor.session.is_none() && editor.active.is_none() && editor.graph.is_none());
        assert!(!editor.properties && editor.construction.placing.is_none());
    }
    #[test]
    fn opening_file_or_folder_is_inert_and_ambiguous_folder_preserves_the_document() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("scene.xml");
        let source = r#"<scene schema="1" uid="uid://borkpyxqfjc3jlsgajq6vn3744" name="Open review"><environment gravity="0 0 -9.80665" step_ns="2000000" seed="17" ground="true"/></scene>"#;
        std::fs::write(&path, source).unwrap();
        let entry = path.canonicalize().unwrap();
        let mut editor = Editor::new(None);
        for candidate in [&path, &directory.path().to_path_buf()] {
            editor.execute(Intent::Open(candidate.clone())).unwrap();
            assert_eq!(editor.active, Some(path.canonicalize().unwrap()));
            assert_eq!(editor.document().unwrap().kind(), Kind::Scene);
            assert_eq!(editor.document().unwrap().source(), source);
            assert!(editor.run.state.prepared.is_none());
            assert_eq!(editor.run.state.mode, crate::run::Mode::Stopped);
        }
        // No ordering heuristic may silently choose one independently openable document.
        std::fs::write(
            directory.path().join("system.xml"),
            r#"<system schema="1" uid="uid://uc2jh4zbhbdghg26zinn6ct5by" name="Part"/>"#,
        )
        .unwrap();
        let error = editor
            .execute(Intent::Open(directory.path().into()))
            .unwrap_err();
        assert!(error.contains("Choose the file you want to open (system.xml, scene.xml)"));
        assert_eq!(editor.active, Some(path.canonicalize().unwrap()));
        assert_eq!(editor.document().unwrap().source(), source);
        assert!(editor.run.state.prepared.is_none());
        assert!(!directory.path().join(".phoxal").exists());
        editor
            .apply(&[Edit::RenameRoot("Unsaved Scene name".into())])
            .unwrap();
        editor.request(Intent::Open(directory.path().into()));
        assert_eq!(editor.open_failure.as_deref(), Some(directory.path()));
        assert!(editor.pending.is_none());
        assert_eq!(
            editor.document().unwrap().header().name,
            "Unsaved Scene name"
        );
        assert!(Recovery::load(&entry).unwrap().is_some());
        let replacement = directory.path().join("system.xml");
        editor.request(Intent::Open(replacement.clone()));
        assert!(editor.open_failure.is_none() && editor.error.is_none());
        assert!(editor.pending.is_none());
        assert_eq!(editor.active, Some(replacement.canonicalize().unwrap()));
        assert!(Recovery::load(&entry).unwrap().is_some());
        editor.request(Intent::Open(entry.clone()));
        assert_eq!(
            editor.document().unwrap().header().name,
            "Unsaved Scene name"
        );
        assert_eq!(std::fs::read_to_string(path).unwrap(), source);
    }
    #[test]
    fn creation_folder_names_are_lowercase_hyphenated_and_keep_display_names_separate() {
        for (name, expected) in [
            ("Component NameName", "component-name-name"),
            ("Safety Button", "safety-button"),
            ("IMUSensor", "imu-sensor"),
            ("  Drive__Assembly - Test  ", "drive-assembly-test"),
        ] {
            assert_eq!(folder_name(name), expected);
        }
    }
    #[test]
    fn creation_options_preserve_the_active_document_and_existing_git_settings() {
        let directory = tempfile::tempdir().unwrap();
        let original = directory.path().join("original");
        std::fs::create_dir(&original).unwrap();
        let mut session = DocumentSession::create(
            &original,
            Kind::System,
            DefinitionUid::from_bytes([190; 16]).unwrap(),
            "Original",
        )
        .unwrap();
        session.save().unwrap();
        let mut editor = Editor::testing(session);
        let before = editor.active.clone();
        let destination = directory.path().join("component-name-name");
        editor
            .execute(Intent::New {
                project: false,
                kind: Kind::System,
                directory: destination.clone(),
                name: "Component NameName".into(),
                create_folder: true,
                git_metadata: true,
                edit_now: false,
            })
            .unwrap();
        assert_eq!(editor.active, before);
        let document = SourceDocument::parse(
            &std::fs::read_to_string(destination.join("system.xml")).unwrap(),
        )
        .unwrap();
        assert_eq!(document.header().name, "Component NameName");
        assert!(destination.join(".gitignore").is_file());
        assert!(destination.join(".gitattributes").is_file());
        assert!(
            !destination.join(".git").exists(),
            "metadata does not create a repository or a commit"
        );
        let existing = directory.path().join("existing");
        std::fs::create_dir(&existing).unwrap();
        std::fs::write(existing.join(".gitignore"), "keep my rules\n").unwrap();
        editor
            .execute(Intent::New {
                project: false,
                kind: Kind::System,
                directory: existing.clone(),
                name: "Robot".into(),
                create_folder: false,
                git_metadata: true,
                edit_now: true,
            })
            .unwrap();
        assert_eq!(editor.document().unwrap().kind(), Kind::System);
        assert_eq!(
            std::fs::read_to_string(existing.join(".gitignore")).unwrap(),
            "keep my rules\n"
        );
        assert!(existing.join(".gitattributes").is_file());
        let missing = directory.path().join("do-not-create");
        assert!(
            editor
                .execute(Intent::New {
                    project: false,
                    kind: Kind::Scene,
                    directory: missing.clone(),
                    name: "World".into(),
                    create_folder: false,
                    git_metadata: false,
                    edit_now: false
                })
                .is_err()
        );
        assert!(!missing.exists());
        assert_eq!(editor.document().unwrap().kind(), Kind::System);
    }
    #[test]
    fn creation_git_metadata_failure_keeps_existing_data_and_does_not_admit_new_source() {
        let directory = tempfile::tempdir().unwrap();
        let target = directory.path().join("attributes-directory");
        std::fs::create_dir(&target).unwrap();
        std::fs::create_dir(target.join(".gitattributes")).unwrap();
        std::fs::write(target.join(".gitattributes/keep"), "preserve").unwrap();
        let mut editor = Editor::new(None);
        let result = editor.execute(Intent::New {
            project: false,
            kind: Kind::System,
            directory: target.clone(),
            name: "Keep existing".into(),
            create_folder: false,
            git_metadata: true,
            edit_now: true,
        });
        assert!(result.is_err());
        assert!(editor.session.is_none());
        assert!(!target.join("system.xml").exists());
        assert!(!target.join(".gitignore").exists());
        assert_eq!(
            std::fs::read_to_string(target.join(".gitattributes/keep")).unwrap(),
            "preserve"
        );
    }
}
