//! System-local Behavior occurrences and their authored Rust packages.
use super::*;
use crate::preparation::Job;
use crate::source::{Integration, ProgramCode, Reference};
use phoxal::model::identity::SourceDigest;
use phoxal_tooling::project::{self, Project};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

#[derive(Clone)]
enum Task {
    Create(CreateDraft),
    Project(ProjectDraft),
}

impl Task {
    fn revision(&self) -> SourceDigest {
        match self {
            Self::Create(draft) => draft.revision,
            Self::Project(draft) => draft.revision,
        }
    }
}

#[derive(Clone)]
struct CreateDraft {
    revision: SourceDigest,
    name: String,
    open_code: bool,
    focus: bool,
    error: Option<String>,
}

impl CreateDraft {
    fn new(revision: SourceDigest) -> Self {
        Self {
            revision,
            name: String::new(),
            open_code: false,
            focus: true,
            error: None,
        }
    }
}

#[derive(Clone)]
struct ProjectDraft {
    revision: SourceDigest,
    catalog: Catalog,
    query: String,
    selected: Option<usize>,
    error: Option<String>,
}

#[derive(Clone)]
enum Catalog {
    Loading(Arc<Mutex<Job<ProjectCatalog>>>),
    Ready(Arc<ProjectCatalog>),
    Failed(String),
}

struct ProjectCatalog {
    manifest: PathBuf,
    revision: SourceDigest,
    entries: Vec<BehaviorEntry>,
}

struct BehaviorEntry {
    path: PathBuf,
    relative: String,
    name: String,
    revision: SourceDigest,
}

impl ProjectCatalog {
    fn read(manifest: &Path, owner: &Path, cancel: &AtomicBool) -> Result<Self, String> {
        let project = Project::open(manifest)?;
        if project.manifest != manifest || project.require_system()? != owner {
            return Err("Open the Project's owned System to add a Project Behavior.".into());
        }
        let folder = manifest.parent().expect("a Project manifest has a parent");
        let mut entries = Vec::new();
        for path in project.definitions {
            if cancel.load(Ordering::Relaxed) {
                return Err("Loading Project Behaviors was cancelled.".into());
            }
            let document = crate::resolution::read_source(&path)?;
            if !matches!(
                document.definition(),
                Definition::Behavior { entry: Some(_) }
            ) || !document.issues().is_empty()
            {
                continue;
            }
            entries.push(BehaviorEntry {
                relative: path
                    .strip_prefix(folder)
                    .map_err(|_| "A declared Behavior is outside its Project.")?
                    .display()
                    .to_string(),
                path,
                name: document.header().name.clone(),
                revision: document.digest(),
            });
        }
        entries.sort_by_cached_key(|entry| (entry.name.to_lowercase(), entry.relative.clone()));
        Ok(Self {
            manifest: project.manifest,
            revision: project.revision,
            entries,
        })
    }

    fn attach(
        &self,
        editor: &mut Editor,
        owner: &Path,
        revision: SourceDigest,
        entry: &BehaviorEntry,
    ) -> Result<(), String> {
        if project::directory(owner) != self.manifest.parent()
            || self.manifest.canonicalize().ok().as_ref() != Some(&self.manifest)
            || project::revision(&self.manifest)? != self.revision
            || entry.path.canonicalize().ok().as_ref() != Some(&entry.path)
            || project::revision(&entry.path)? != entry.revision
        {
            return Err(
                "The Project or Behavior changed. Reopen From Project to review it.".into(),
            );
        }
        editor.attach_behavior(owner.to_path_buf(), revision, entry.path.clone())
    }
}

fn task_key(editor: &Editor, owner: &Path) -> egui::Id {
    egui::Id::new(("develop-behavior-task", owner, &editor.occurrence))
}

fn editable(editor: &Editor) -> bool {
    editor.editable()
        && !editor.edit_in_progress()
        && editor.picker.is_none()
        && editor.new_root.is_none()
        && !crate::try_system::active(editor)
}

/// Returns true when the command starts a task in the Behaviors Inspector.
pub(in crate::workbench) fn menu(ui: &mut egui::Ui, editor: &mut Editor) -> bool {
    let Some((owner, document)) = editor.active.clone().zip(editor.document()) else {
        return false;
    };
    let revision = document.digest();
    let editable = editable(editor);
    let manifest = (!editor.untitled())
        .then(|| project::directory(&owner).map(|folder| folder.join(project::MANIFEST)))
        .flatten();
    let response = widgets::button::dropdown_action(
        ui,
        Icon::FileCode,
        "Behavior",
        widgets::Action::Ordinary,
        editable,
    )
    .on_disabled_hover_text("Open an editable System and finish active edits to add a Behavior.");
    let key = task_key(editor, &owner);
    let mut open_inspector = false;
    widgets::submenu::popup(&response, |ui| {
        if let Some(manifest) = manifest.as_ref() {
            if widgets::submenu::command(
                ui,
                Icon::Folder,
                "From Project…",
                "",
                editable,
                "Choose an existing Behavior declared in this Project.",
            ) {
                let manifest = manifest.clone();
                let owner = owner.clone();
                let job =
                    Job::spawn(move |cancel| ProjectCatalog::read(&manifest, &owner, &cancel));
                let task = Task::Project(ProjectDraft {
                    revision,
                    catalog: Catalog::Loading(Arc::new(Mutex::new(job))),
                    query: String::new(),
                    selected: None,
                    error: None,
                });
                ui.data_mut(|data| data.insert_temp(key, Some(task)));
                open_inspector = true;
                ui.close();
            }
        } else if widgets::submenu::command(
            ui,
            Icon::Folder,
            "From File…",
            "",
            editable,
            "Choose a local Behavior definition for this standalone System.",
        ) {
            ui.data_mut(|data| data.remove_temp::<Option<Task>>(key));
            editor.pick_behavior();
            ui.close();
        }
        if widgets::submenu::command(
            ui,
            Icon::Tags,
            "From Library…",
            "",
            editable && manifest.is_some(),
            "Reuse a Library Behavior in a saved Project.",
        ) {
            ui.data_mut(|data| data.remove_temp::<Option<Task>>(key));
            crate::library_ui::open_for_behavior(editor, owner.clone(), revision);
            ui.close();
        }
        if widgets::submenu::command(
            ui,
            Icon::Plus,
            "Create Behavior…",
            "",
            editable,
            "Create a Rust package and add an occurrence to this System.",
        ) {
            ui.data_mut(|data| {
                data.insert_temp(key, Some(Task::Create(CreateDraft::new(revision))))
            });
            open_inspector = true;
            ui.close();
        }
    });
    open_inspector
}

pub(in crate::workbench) fn manage(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    integration: &Integration,
) {
    let Some((owner, document)) = editor.active.clone().zip(editor.document()) else {
        return;
    };
    let key = task_key(editor, &owner);
    let task = ui
        .data_mut(|data| data.remove_temp::<Option<Task>>(key))
        .flatten()
        .filter(|task| task.revision() == document.digest());
    let editable = editable(editor);
    let task = match task {
        Some(Task::Create(draft)) => {
            ui.strong("Create Behavior");
            create_form(ui, editor, draft, editable).map(Task::Create)
        }
        Some(Task::Project(draft)) => {
            ui.strong("Behavior from Project");
            project_form(ui, editor, &owner, draft, editable).map(Task::Project)
        }
        None => {
            ui.strong("Behaviors");
            if integration.behaviors.is_empty() {
                ui.weak("Use the Behavior menu to add an occurrence.");
            }
            None
        }
    };
    if task.is_some() {
        ui.data_mut(|data| data.insert_temp(key, task));
    }
}

fn project_form(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    owner: &Path,
    mut draft: ProjectDraft,
    editable: bool,
) -> Option<ProjectDraft> {
    if let Catalog::Loading(job) = &draft.catalog {
        let result = job.lock().unwrap_or_else(|error| error.into_inner()).poll();
        if let Some(result) = result {
            draft.catalog = match result {
                Ok(catalog) => Catalog::Ready(Arc::new(catalog)),
                Err(error) => Catalog::Failed(error),
            };
        }
    }
    match &draft.catalog {
        Catalog::Loading(_) => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.weak("Loading Project Behaviors…");
            });
        }
        Catalog::Failed(error) => {
            ui.colored_label(theme::ERROR.color(), error);
        }
        Catalog::Ready(catalog) if catalog.entries.is_empty() => {
            ui.weak("This Project has no saved Behavior definitions with a Rust entry.");
        }
        Catalog::Ready(catalog) => {
            let search = widgets::text_field::search(
                ui,
                &mut draft.query,
                "Filter Project Behaviors",
                "Filter Behaviors",
            );
            if search.changed() {
                draft.selected = None;
                draft.error = None;
            }
            let query = draft.query.trim().to_lowercase();
            egui::ScrollArea::vertical()
                .id_salt("project-behavior-choices")
                .max_height(224.)
                .show(ui, |ui| {
                    let mut found = false;
                    for (index, entry) in catalog.entries.iter().enumerate() {
                        if !entry.name.to_lowercase().contains(&query)
                            && !entry.relative.to_lowercase().contains(&query)
                        {
                            continue;
                        }
                        found = true;
                        let row = widgets::choice_card::SelectionRow {
                            title: &entry.name,
                            subtitle: &entry.relative,
                            detail: "",
                            icon: None,
                            enabled: editable,
                        };
                        if row
                            .select_value(ui, &mut draft.selected, Some(index))
                            .changed()
                        {
                            draft.error = None;
                        }
                    }
                    if !found {
                        ui.weak("No matching Behaviors.");
                    }
                });
        }
    }
    if let Some(error) = &draft.error {
        ui.colored_label(theme::ERROR.color(), error);
    }
    ui.horizontal_wrapped(|ui| {
        let can_add = editable && draft.selected.is_some();
        let add = widgets::button::action(ui, "Add Behavior", widgets::Action::Primary, can_add);
        if widgets::button::action(ui, "Cancel", widgets::Action::Ordinary, true).clicked() {
            return None;
        }
        if add.clicked()
            && let Catalog::Ready(catalog) = &draft.catalog
            && let Some(entry) = draft.selected.and_then(|index| catalog.entries.get(index))
        {
            match catalog.attach(editor, owner, draft.revision, entry) {
                Ok(()) => return None,
                Err(error) => draft.error = Some(error),
            }
        }
        Some(draft)
    })
    .inner
}

pub(in crate::workbench) fn inspect(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    program: &crate::source::Program,
) {
    let Some((owner, document)) = editor.active.clone().zip(editor.document()) else {
        return;
    };
    let revision = document.digest();
    let source = editor.resolved.as_ref().and_then(|root| {
        let path = root
            .behavior_sources
            .get(&(owner.clone(), program.id.clone()))?;
        let document = &root.definitions.get(path)?.document;
        matches!(
            document.definition(),
            Definition::Behavior { entry: Some(_) }
        )
        .then(|| path.clone())
    });
    ui.push_id(program.id.as_str(), |ui| {
        if !super::program_settings::editing(ui.ctx(), editor, program, revision) {
            ui.strong("Implementation");
            if let Some(path) = source {
                let library = matches!(&program.code, ProgramCode::Behavior(Reference::Library(_)))
                    || crate::documents::catalog_source(&path);
                let folder = project::directory(&owner);
                let origin = if library {
                    "Library Rust package · Read-only"
                } else if folder.is_some_and(|folder| path.starts_with(folder)) {
                    "Project Rust package"
                } else if folder.is_none()
                    && owner
                        .parent()
                        .is_some_and(|folder| path.starts_with(folder))
                {
                    "Local Rust package"
                } else {
                    "Linked Rust package"
                };
                ui.weak(origin).on_hover_text(path.display().to_string());
                if !library
                    && widgets::button::icon_action(
                        ui,
                        Icon::FileCode,
                        "Open Code…",
                        widgets::Action::Ordinary,
                        !crate::code_editor::launching(editor),
                    )
                    .on_hover_text(path.display().to_string())
                    .clicked()
                    && let Err(error) =
                        crate::code_editor::open(editor, &path, &path.with_file_name("Cargo.toml"))
                {
                    editor.fail(error);
                }
            } else {
                ui.colored_label(theme::WARNING.color(), "Behavior source unavailable.");
            }
        }
        super::program_settings::show(ui, editor, revision, program);
    });
}

fn create_form(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    mut draft: CreateDraft,
    editable: bool,
) -> Option<CreateDraft> {
    ui.group(|ui| {
        ui.add_enabled_ui(editable, |ui| {
            let name = widgets::text_field::labeled(ui, "Behavior name", &mut draft.name);
            if draft.focus {
                name.request_focus();
                draft.focus = false;
            }
            let code = ui.checkbox(&mut draft.open_code, "Open Code after creation");
            if name.changed() || code.changed() {
                draft.error = None;
            }
        });
        ui.weak("Creates an ordinary Cargo package and saves applied source.");
        if let Some(error) = &draft.error {
            ui.colored_label(theme::ERROR.color(), error);
        }
        ui.horizontal_wrapped(|ui| {
            let name = draft.name.trim();
            let create = widgets::button::action(
                ui,
                "Create",
                widgets::Action::Primary,
                editable && !name.is_empty(),
            );
            if widgets::button::action(ui, "Cancel", widgets::Action::Ordinary, true).clicked() {
                return None;
            }
            if create.clicked() {
                let needs_first_save = editor.untitled();
                match editor.create_behavior(name.to_owned(), draft.open_code) {
                    Ok(()) if !needs_first_save => return None,
                    Ok(()) => {}
                    Err(error) => draft.error = Some(error),
                }
            }
            Some(draft)
        })
        .inner
    })
    .inner
}
