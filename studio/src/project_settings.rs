//! Edit a saved Project's preferences and manage its resources and Library snapshot.
use crate::{
    app::{AuthoringLease, Editor, Intent, folder_name},
    preparation::Job,
    ui::{icons::Icon, theme, widgets},
};
use bevy_egui::egui;
use phoxal::model::identity::{DefinitionUid, InstanceId};
use phoxal_project::LibraryUpdate;
use phoxal_tooling::{
    library::{self, Index, Release},
    project::{LengthDisplayUnit, Project, ProjectLibrary},
    resolution::read_source,
    source::{DefinitionOrigin, DefinitionVersion, Kind},
};
use std::{
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

pub(crate) const ROUTE: &str = "project-settings";

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Section {
    #[default]
    General,
    Resources,
    Dependencies,
}

pub(crate) struct State {
    section: Section,
    contents: Contents,
    general: Option<GeneralForm>,
    new_resource: Option<NewResourceForm>,
    library_update: Option<LibraryUpdateForm>,
}

struct GeneralForm {
    name: String,
    length_unit: Option<LengthDisplayUnit>,
    error: Option<String>,
    saving: Option<Job<Project>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum NewResourceKind {
    System,
    Component,
}

impl NewResourceKind {
    fn label(self) -> &'static str {
        match self {
            Self::System => Kind::System.label(),
            Self::Component => Kind::Component.label(),
        }
    }
}

struct NewResourceForm {
    kind: NewResourceKind,
    name: String,
    error: Option<String>,
    saving: Option<Job<SavedResource>>,
}

struct SavedResource {
    project: Project,
    entry: PathBuf,
    resource: Result<Resource, String>,
}

enum LibraryUpdateForm {
    Checking(Job<LibraryUpdate>),
    Review(Box<LibraryUpdate>),
    Saving(Job<PathBuf>),
    Failed(String),
}

enum Contents {
    Loading(Job<Snapshot>),
    Ready(Box<Snapshot>),
    Failed(String),
}

struct Snapshot {
    project: Project,
    resources: Vec<(PathBuf, Result<Resource, String>)>,
    library: Option<LibrarySnapshot>,
    editable: bool,
}

struct Resource {
    name: String,
    kind: Kind,
    uid: Option<DefinitionUid>,
    version: DefinitionVersion,
    origin: Option<DefinitionOrigin>,
    issue: Option<String>,
}

impl Resource {
    fn read(path: &Path) -> Result<Self, String> {
        let document = read_source(path)?;
        let header = document.header();
        Ok(Self {
            name: header.name.clone(),
            kind: document.kind(),
            uid: header.uid.clone(),
            version: header.version.clone(),
            origin: header.origin.clone(),
            issue: document
                .issues()
                .first()
                .map(|issue| issue.diagnostic.to_string()),
        })
    }
}

struct LibrarySnapshot {
    release: Release,
    bundled: bool,
    dependencies: Vec<Dependency>,
    error: Option<String>,
    candidate: Result<Option<Release>, String>,
}

struct Dependency {
    alias: InstanceId,
    uid: DefinitionUid,
    resolved: Option<Result<ResolvedDefinition, String>>,
}

struct ResolvedDefinition {
    name: String,
    kind: Kind,
    version: DefinitionVersion,
    path: PathBuf,
}

impl LibrarySnapshot {
    fn read(
        library: &ProjectLibrary,
        owner: &Path,
        editable: bool,
        cancelled: &AtomicBool,
    ) -> Result<Self, String> {
        check_cancelled(cancelled)?;
        let bundled = library
            .release
            .directory(&owner.join(library::BUNDLED_CACHE))
            .symlink_metadata()
            .is_ok();
        let (index, error) = if library.definitions.is_empty() && !bundled {
            (None, None)
        } else {
            let resolved = library.release.project_source(owner).and_then(|root| {
                if library.definitions.is_empty() {
                    Ok(None)
                } else {
                    Index::scan(&root).map(Some)
                }
            });
            match resolved {
                Ok(index) => (index, None),
                Err(error) => (None, Some(error)),
            }
        };
        let mut dependencies = Vec::with_capacity(library.definitions.len());
        for (alias, uid) in &library.definitions {
            check_cancelled(cancelled)?;
            let resolved = index.as_ref().map(|index| {
                let (version, entry) = index.by_uid(uid)?;
                Ok(ResolvedDefinition {
                    name: entry.name.clone(),
                    kind: entry.kind,
                    version: version.clone(),
                    path: entry.path.clone(),
                })
            });
            dependencies.push(Dependency {
                alias: alias.clone(),
                uid: uid.clone(),
                resolved,
            });
        }
        check_cancelled(cancelled)?;
        let candidate = if editable && !bundled {
            installed_update(&library.release)
        } else {
            Ok(None)
        };
        Ok(Self {
            release: library.release.clone(),
            bundled,
            dependencies,
            error,
            candidate,
        })
    }
}

fn installed_update(current: &Release) -> Result<Option<Release>, String> {
    let Some((next, _)) = library::latest_cached()? else {
        return Ok(None);
    };
    let newer = library::tag_version(next.tag())
        .zip(library::tag_version(current.tag()))
        .is_some_and(|(next, current)| next.cmp_precedence(&current).is_gt());
    Ok(newer.then_some(next))
}

impl Snapshot {
    fn read(manifest: &Path, cancelled: &AtomicBool) -> Result<Self, String> {
        let project = Project::open(manifest)?;
        let mut resources = Vec::with_capacity(project.definitions.len());
        for path in &project.definitions {
            check_cancelled(cancelled)?;
            resources.push((path.clone(), Resource::read(path)));
        }

        let editable = !phoxal_project::catalog_source(&project.manifest);
        let owner = project
            .manifest
            .parent()
            .ok_or("Project has no directory.")?;
        let library = project
            .library
            .as_ref()
            .map(|library| LibrarySnapshot::read(library, owner, editable, cancelled))
            .transpose()?;
        Ok(Self {
            project,
            resources,
            library,
            editable,
        })
    }
}

fn check_cancelled(cancelled: &AtomicBool) -> Result<(), String> {
    if cancelled.load(Ordering::Acquire) {
        return Err("Project inspection was cancelled.".into());
    }
    Ok(())
}

pub(crate) fn open(editor: &mut Editor, manifest: &Path) {
    open_section(editor, manifest.to_path_buf(), Section::General);
}

pub(crate) fn open_resources(editor: &mut Editor, manifest: PathBuf) {
    open_section(editor, manifest, Section::Resources);
}

fn open_section(editor: &mut Editor, manifest: PathBuf, section: Section) {
    if let Err(error) = editor.require_no_design_draft() {
        editor.fail(error);
        return;
    }
    editor.project_settings = Some(State {
        section,
        general: None,
        new_resource: None,
        library_update: None,
        contents: load_snapshot(manifest),
    });
}

impl State {
    fn saving(&self) -> bool {
        self.general
            .as_ref()
            .is_some_and(|form| form.saving.is_some())
            || self
                .new_resource
                .as_ref()
                .is_some_and(|form| form.saving.is_some())
            || matches!(self.library_update, Some(LibraryUpdateForm::Saving(_)))
    }

    fn poll_general(&mut self) -> Option<Project> {
        let form = self.general.as_mut()?;
        let result = form.saving.as_mut()?.poll()?;
        form.saving = None;
        match result {
            Ok(project) => {
                if let Contents::Ready(snapshot) = &mut self.contents {
                    snapshot.project = project.clone();
                }
                self.general = None;
                Some(project)
            }
            Err(error) => {
                form.error = Some(error);
                None
            }
        }
    }

    fn poll_new_resource(&mut self) -> Option<PathBuf> {
        let Contents::Ready(snapshot) = &mut self.contents else {
            return None;
        };
        let form = self.new_resource.as_mut()?;
        let result = form.saving.as_mut()?.poll()?;
        match result {
            Ok(saved) => {
                let open = (form.kind == NewResourceKind::Component).then(|| saved.entry.clone());
                snapshot.project = saved.project;
                snapshot.resources.push((saved.entry, saved.resource));
                self.new_resource = None;
                open
            }
            Err(error) => {
                form.saving = None;
                form.error = Some(error);
                None
            }
        }
    }
}

pub(crate) fn cancel(editor: &mut Editor) {
    if editor
        .project_settings
        .as_ref()
        .is_none_or(|state| !state.saving())
    {
        editor.project_settings = None;
    }
}

fn load_snapshot(manifest: PathBuf) -> Contents {
    Contents::Loading(Job::spawn(move |cancelled| {
        Snapshot::read(&manifest, &cancelled)
    }))
}

fn poll_library_update(settings: &mut State) -> bool {
    match &mut settings.library_update {
        Some(LibraryUpdateForm::Checking(job)) => {
            if let Some(result) = job.poll() {
                settings.library_update = Some(match result {
                    Ok(plan) => LibraryUpdateForm::Review(Box::new(plan)),
                    Err(error) => LibraryUpdateForm::Failed(error),
                });
            }
        }
        Some(LibraryUpdateForm::Saving(job)) => {
            if let Some(result) = job.poll() {
                match result {
                    Ok(manifest) => {
                        settings.library_update = None;
                        settings.contents = load_snapshot(manifest);
                        return true;
                    }
                    Err(error) => settings.library_update = Some(LibraryUpdateForm::Failed(error)),
                }
            }
        }
        _ => {}
    }
    false
}

pub(crate) fn show(ctx: &egui::Context, editor: &mut Editor) {
    if let Some(project) = editor
        .project_settings
        .as_mut()
        .and_then(State::poll_general)
    {
        editor.update_project_presentation(&project);
    }
    if editor
        .project_settings
        .as_mut()
        .is_some_and(poll_library_update)
        && let Err(error) = editor.refresh()
    {
        editor.fail(format!(
            "The Library snapshot was updated. Workbench refresh failed. {error}"
        ));
    }
    if let Some(path) = editor
        .project_settings
        .as_mut()
        .and_then(State::poll_new_resource)
    {
        match editor.select_design_target(&path) {
            Ok(()) => {
                crate::workbench::activity::show_design(editor);
                editor.project_settings = None;
                widgets::dialog::close(ctx, ROUTE);
                return;
            }
            Err(error) => editor.fail(format!(
                "Component saved. Could not open it in Design. {error}"
            )),
        }
    }
    let units_locked = editor.has_editor_draft();
    let active_project = editor
        .session
        .as_ref()
        .filter(|_| {
            !editor.edit_in_progress()
                && !editor.has_scene_return()
                && !crate::try_system::owns_session(editor)
                && !crate::scenario_ui::visual_active(editor)
                && editor.recovery.is_none()
        })
        .map(|session| session.recovery_key());
    let writer = editor
        .project_settings
        .as_ref()
        .and_then(|_| editor.suspend_write_owner().ok().flatten());
    let Some(settings) = editor.project_settings.as_mut() else {
        return;
    };
    if let Contents::Loading(job) = &mut settings.contents
        && let Some(result) = job.poll()
    {
        settings.contents = match result {
            Ok(project) => Contents::Ready(Box::new(project)),
            Err(error) => Contents::Failed(error),
        };
    }
    let saving = settings.saving();
    let display_unit = match editor.preferences.length_unit.as_str() {
        "cm" => "Centimetres",
        "mm" => "Millimetres",
        _ => "Metres",
    };
    let active_entry = editor.active.as_deref().filter(|path| {
        editor
            .session
            .as_ref()
            .is_some_and(|session| session.entry == *path)
    });
    let mut footer = widgets::dialog::FooterResponse::default();
    let mut open_resource = None;
    let response = widgets::dialog::show(ctx, ROUTE, "Project Settings", |ui| {
        let name = match &settings.contents {
            Contents::Ready(snapshot) => &snapshot.project.name,
            _ => "Saved Project",
        };
        widgets::dialog::header(ui, Icon::Settings, "Project Settings", name);
        ui.add_enabled_ui(!saving && settings.library_update.is_none(), |ui| {
            ui.horizontal_wrapped(|ui| {
                for (section, title) in [
                    (Section::General, "General"),
                    (Section::Resources, "Resources"),
                    (Section::Dependencies, "Dependencies"),
                ] {
                    ui.selectable_value(&mut settings.section, section, title);
                }
            });
        });
        ui.add_space(theme::GAP);
        let body = match settings.section {
            Section::General => "project-general",
            Section::Resources => "project-resources",
            Section::Dependencies => "project-dependencies",
        };
        widgets::dialog::body(ui, body, |ui| match &mut settings.contents {
            Contents::Loading(_) => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Reading saved Project and Library dependencies…");
                });
            }
            Contents::Failed(error) => widgets::dialog::notice(
                ui,
                widgets::dialog::Tone::Error,
                "Could not read the Project",
                error,
            ),
            Contents::Ready(snapshot) => match settings.section {
                Section::General => general(
                    ui,
                    snapshot,
                    &mut settings.general,
                    display_unit,
                    units_locked,
                    project_writer(writer.as_ref(), &snapshot.project),
                ),
                Section::Resources => {
                    render_new_resource(
                        ui,
                        snapshot,
                        &mut settings.new_resource,
                        active_project == Some(snapshot.project.manifest.as_path()),
                        project_writer(writer.as_ref(), &snapshot.project),
                    );
                    open_resource = ui
                        .add_enabled_ui(!saving, |ui| resources(ui, snapshot, active_entry))
                        .inner;
                }
                Section::Dependencies => {
                    if let Some(form) = &settings.library_update {
                        render_library_update(ui, form);
                    } else {
                        dependencies(ui, snapshot, &mut settings.library_update);
                    }
                }
            },
        });
        let review = matches!(settings.library_update, Some(LibraryUpdateForm::Review(_)));
        let write_available = match &settings.contents {
            Contents::Ready(snapshot) => {
                project_writer(writer.as_ref(), &snapshot.project).is_some()
            }
            _ => false,
        };
        footer = ui
            .add_enabled_ui(!saving, |ui| {
                widgets::dialog::Footer {
                    accept: if review { "Update Library" } else { "" },
                    enabled: review && write_available,
                    dismiss: if settings.library_update.is_some() {
                        "Cancel"
                    } else {
                        "Close"
                    },
                    remove: None,
                }
                .show(ui)
            })
            .inner;
    });
    if footer.accept
        && let Contents::Ready(snapshot) = &settings.contents
        && let Some(owner) = project_writer(writer.as_ref(), &snapshot.project).cloned()
        && let Some(LibraryUpdateForm::Review(plan)) = settings.library_update.take()
    {
        let mut project = snapshot.project.clone();
        settings.library_update = Some(LibraryUpdateForm::Saving(Job::spawn(move |_| {
            owner.verify_current()?;
            plan.apply(
                &mut project,
                crate::powered::build::settings::validate_source,
            )?;
            Ok(project.manifest)
        })));
    } else if !settings.saving()
        && (footer.dismiss || response.should_close() || open_resource.is_some())
    {
        match settings.library_update.take() {
            Some(LibraryUpdateForm::Failed(_)) => {
                if let Contents::Ready(snapshot) = &settings.contents {
                    settings.contents = load_snapshot(snapshot.project.manifest.clone());
                }
            }
            Some(_) => {}
            None => {
                editor.project_settings = None;
                widgets::dialog::close(ctx, ROUTE);
            }
        }
    }
    if let Some(path) = open_resource {
        editor.request(Intent::Open(path));
    }
}

fn project_writer<'a>(
    lease: Option<&'a AuthoringLease>,
    project: &Project,
) -> Option<&'a AuthoringLease> {
    lease.filter(|lease| Some(lease.owner()) == project.manifest.parent())
}

fn general(
    ui: &mut egui::Ui,
    snapshot: &Snapshot,
    form: &mut Option<GeneralForm>,
    display_unit: &str,
    units_locked: bool,
    owner: Option<&AuthoringLease>,
) {
    let project = &snapshot.project;
    let default = format!("Application default ({display_unit})");
    let unit_label = |unit| match unit {
        None => default.as_str(),
        Some(LengthDisplayUnit::Metres) => "Metres",
        Some(LengthDisplayUnit::Millimetres) => "Millimetres",
    };
    if let Some(form) = form.as_ref().filter(|form| form.saving.is_some()) {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label("Saving Project settings…");
        });
        ui.weak(&form.name);
        return;
    }
    if !snapshot.editable || owner.is_none() {
        ui.strong("Project name");
        ui.label(&project.name);
    }
    let mut form = snapshot.editable.then(|| {
        form.get_or_insert_with(|| GeneralForm {
            name: project.name.clone(),
            length_unit: project.length_unit,
            error: None,
            saving: None,
        })
    });
    if let Some(form) = form.as_mut()
        && widgets::text_field::labeled(ui, "Project name", &mut form.name).changed()
    {
        form.error = None;
    }
    ui.add_space(theme::GAP);
    let folder = project.manifest.parent().unwrap_or(&project.manifest);
    for (label, value) in [
        ("Location", folder.display().to_string()),
        ("Startup definition", relative(&project.entry, folder)),
    ] {
        ui.strong(label);
        ui.label(value);
        ui.add_space(theme::GAP);
    }
    let label = ui.strong("Length display unit");
    let Some(form) = form else {
        ui.label(unit_label(project.length_unit));
        return;
    };
    ui.add_enabled_ui(!units_locked, |ui| {
        egui::ComboBox::from_id_salt("project-length-unit")
            .selected_text(unit_label(form.length_unit))
            .show_ui(ui, |ui| {
                for option in [
                    None,
                    Some(LengthDisplayUnit::Metres),
                    Some(LengthDisplayUnit::Millimetres),
                ] {
                    if ui
                        .selectable_value(&mut form.length_unit, option, unit_label(option))
                        .changed()
                    {
                        form.error = None;
                    }
                }
            })
            .response
            .labelled_by(label.id)
            .on_disabled_hover_text(
                "Apply or cancel property edits before changing measurement units.",
            );
    });
    if let Some(error) = &form.error {
        ui.colored_label(theme::ERROR.color(), error);
    }
    ui.add_space(theme::GAP);
    let name = form.name.trim();
    let unit_changed = form.length_unit != project.length_unit;
    let can_save = !name.is_empty()
        && (name != project.name || unit_changed)
        && !(unit_changed && units_locked);
    if widgets::button::action(ui, "Save changes", widgets::Action::Primary, can_save).clicked()
        && let Some(owner) = owner.cloned()
    {
        let mut project = project.clone();
        let name = name.to_owned();
        let unit = form.length_unit;
        form.saving = Some(Job::spawn(move |_| {
            owner.verify_current()?;
            phoxal_project::save_project_general(&mut project, &name, unit)?;
            Ok(project)
        }));
    }
}

fn render_new_resource(
    ui: &mut egui::Ui,
    snapshot: &Snapshot,
    form: &mut Option<NewResourceForm>,
    component_available: bool,
    owner: Option<&AuthoringLease>,
) {
    let Some(owner) = owner.filter(|_| snapshot.editable) else {
        return;
    };
    let Some(draft) = form.as_mut() else {
        ui.horizontal_wrapped(|ui| {
            if snapshot.project.system.is_none() && ui.button("Create System…").clicked() {
                *form = Some(NewResourceForm {
                    kind: NewResourceKind::System,
                    name: snapshot.project.name.clone(),
                    error: None,
                    saving: None,
                });
            }
            if ui
                .add_enabled(component_available, egui::Button::new("Create Component…"))
                .on_disabled_hover_text(
                    "Return to the Project and finish the active task to create a Component.",
                )
                .clicked()
            {
                *form = Some(NewResourceForm {
                    kind: NewResourceKind::Component,
                    name: String::new(),
                    error: None,
                    saving: None,
                });
            }
        });
        return;
    };
    let label = draft.kind.label();
    if draft.saving.is_some() {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(format!("Saving the new {label}…"));
        });
        return;
    }
    let dismiss = ui
        .group(|ui| {
            ui.strong(format!("New {label}"));
            if widgets::text_field::labeled(ui, "Name", &mut draft.name).changed() {
                draft.error = None;
            }
            let component = draft.kind == NewResourceKind::Component;
            let folder = folder_name(&draft.name);
            if component && !folder.is_empty() {
                ui.label(format!("components/{folder}/component.xml"));
            }
            if let Some(error) = &draft.error {
                widgets::dialog::notice(
                    ui,
                    widgets::dialog::Tone::Error,
                    &format!("Could not create {label}"),
                    error,
                );
            }
            let mut dismiss = false;
            ui.horizontal(|ui| {
                let action = if component {
                    "Create and Open"
                } else {
                    "Create and Save"
                };
                let eligible = !draft.name.trim().is_empty()
                    && (!component || component_available && !folder.is_empty());
                if ui
                    .add_enabled(eligible, egui::Button::new(action))
                    .clicked()
                {
                    let mut project = snapshot.project.clone();
                    let name = draft.name.clone();
                    let kind = draft.kind;
                    let owner = owner.clone();
                    draft.saving = Some(Job::spawn(move |_| {
                        owner.verify_current()?;
                        let uid = DefinitionUid::from_bytes(*uuid::Uuid::new_v4().as_bytes())
                            .map_err(|error| error.to_string())?;
                        let entry = match kind {
                            NewResourceKind::System => {
                                phoxal_project::create_owned_system(&mut project, uid, &name)?
                            }
                            NewResourceKind::Component => phoxal_project::create_owned_component(
                                &mut project,
                                &folder,
                                uid,
                                &name,
                            )?,
                        };
                        let resource = Resource::read(&entry);
                        Ok(SavedResource {
                            project,
                            entry,
                            resource,
                        })
                    }));
                }
                dismiss |= ui.button("Cancel").clicked();
            });
            dismiss
        })
        .inner;
    if dismiss {
        *form = None;
    }
}

fn resources(
    ui: &mut egui::Ui,
    snapshot: &Snapshot,
    active_entry: Option<&Path>,
) -> Option<PathBuf> {
    let folder = snapshot
        .project
        .manifest
        .parent()
        .unwrap_or(&snapshot.project.manifest);
    let mut open = None;
    for (path, resource) in &snapshot.resources {
        ui.group(|ui| match resource {
            Ok(resource) => {
                ui.horizontal_wrapped(|ui| {
                    ui.strong(&resource.name);
                    if active_entry != Some(path.as_path()) && ui.button("Open").clicked() {
                        open = Some(path.clone());
                    }
                });
                ui.weak(format!("{} · {}", resource.kind.label(), resource.version));
                ui.label(relative(path, folder))
                    .on_hover_text(path.display().to_string());
                if let Some(uid) = &resource.uid {
                    ui.weak(uid.as_str());
                }
                if let Some(origin) = &resource.origin {
                    ui.weak(format!("Source {} · {}", origin.uid, origin.version));
                }
                if let Some(issue) = &resource.issue {
                    ui.colored_label(theme::WARNING.color(), issue);
                }
            }
            Err(error) => {
                ui.strong(relative(path, folder));
                ui.colored_label(theme::ERROR.color(), error);
            }
        });
    }
    open
}

fn dependencies(ui: &mut egui::Ui, snapshot: &Snapshot, update: &mut Option<LibraryUpdateForm>) {
    let Some(library) = &snapshot.library else {
        ui.weak("This Project has no pinned Library snapshot.");
        return;
    };
    ui.strong(format!("Library {}", library.release.tag()));
    let commit = library.release.commit();
    ui.weak(format!("Commit {}", &commit[..12]))
        .on_hover_text(commit);
    if library.bundled && library.error.is_none() {
        ui.label("Stored with this Project for offline use.");
        ui.weak("The bundled version is fixed to keep the Project’s sources together.");
    }
    match &library.candidate {
        Ok(Some(candidate)) => {
            if ui.button("Review Library Update…").clicked() {
                let project = snapshot.project.clone();
                let release = candidate.clone();
                *update = Some(LibraryUpdateForm::Checking(Job::spawn(move |cancelled| {
                    check_cancelled(&cancelled)?;
                    phoxal_project::plan_library_update(
                        &project,
                        &release,
                        crate::powered::build::settings::validate_source,
                    )
                })));
            }
        }
        Err(error) => widgets::dialog::notice(
            ui,
            widgets::dialog::Tone::Warning,
            "Could not find an installed update",
            error,
        ),
        Ok(None) => {}
    }
    if let Some(error) = &library.error {
        widgets::dialog::notice(
            ui,
            widgets::dialog::Tone::Warning,
            "Release unavailable",
            error,
        );
    }
    if library.dependencies.is_empty() {
        ui.weak("No definitions are pinned from this snapshot.");
    }
    ui.add_space(crate::ui::theme::GAP);
    for dependency in &library.dependencies {
        ui.group(|ui| match &dependency.resolved {
            Some(Ok(definition)) => {
                ui.strong(&definition.name)
                    .on_hover_text(definition.path.display().to_string());
                ui.weak(format!(
                    "{} · {} · {}",
                    definition.kind.label(),
                    definition.version,
                    dependency.alias,
                ))
                .on_hover_text(dependency.uid.as_str());
            }
            Some(Err(error)) => {
                ui.strong(dependency.alias.as_str())
                    .on_hover_text(dependency.uid.as_str());
                ui.colored_label(theme::WARNING.color(), error);
            }
            None => {
                ui.strong(dependency.alias.as_str())
                    .on_hover_text(dependency.uid.as_str());
            }
        });
    }
}

fn render_library_update(ui: &mut egui::Ui, form: &LibraryUpdateForm) {
    match form {
        LibraryUpdateForm::Checking(_) => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Checking the installed snapshot and pinned dependencies…");
            });
        }
        LibraryUpdateForm::Review(plan) => {
            for (label, release) in [
                ("Current snapshot", &plan.previous),
                ("Update to", &plan.next),
            ] {
                ui.strong(format!("{label} · {}", release.tag()));
                ui.weak(release.commit());
                ui.add_space(theme::GAP);
            }
            let mut changes = plan
                .dependencies
                .iter()
                .filter(|dependency| {
                    dependency.previous_version.as_ref() != Some(&dependency.next_version)
                })
                .peekable();
            if changes.peek().is_none() {
                ui.weak("No pinned dependency version changes.");
            } else {
                ui.strong("Dependency version changes");
                for dependency in changes {
                    ui.group(|ui| {
                        ui.strong(&dependency.name);
                        ui.weak(format!("{} · {}", dependency.alias, dependency.uid));
                        let previous = dependency
                            .previous_version
                            .as_ref()
                            .map_or_else(|| "Unavailable".to_owned(), DefinitionVersion::to_string);
                        ui.label(format!("{previous} → {}", dependency.next_version));
                    });
                }
            }
        }
        LibraryUpdateForm::Saving(_) => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Updating the Project's Library snapshot…");
            });
        }
        LibraryUpdateForm::Failed(error) => widgets::dialog::notice(
            ui,
            widgets::dialog::Tone::Error,
            "Could not update the Library snapshot",
            error,
        ),
    }
}

fn relative(path: &Path, owner: &Path) -> String {
    path.strip_prefix(owner)
        .unwrap_or(path)
        .display()
        .to_string()
}
