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
    from_explorer: bool,
    library_update: Option<LibraryUpdateForm>,
}

struct GeneralForm {
    name: String,
    length_unit: Option<LengthDisplayUnit>,
    error: Option<String>,
    saving: Option<Job<Project>>,
}

impl GeneralForm {
    fn changed(&self, project: &Project) -> bool {
        self.name.trim() != project.name || self.length_unit != project.length_unit
    }

    fn can_save(&self, project: &Project, units_locked: bool) -> bool {
        !self.name.trim().is_empty()
            && self.changed(project)
            && (!units_locked || self.length_unit == project.length_unit)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum NewResourceKind {
    System,
    Component,
    Scene,
}

impl NewResourceKind {
    fn kind(self) -> Kind {
        match self {
            Self::System => Kind::System,
            Self::Component => Kind::Component,
            Self::Scene => Kind::Scene,
        }
    }
    fn label(self) -> &'static str {
        self.kind().label()
    }
}

struct NewResourceForm {
    kind: NewResourceKind,
    name: String,
    focus_name: bool,
    error: Option<String>,
    saving: Option<Job<SavedResource>>,
}

impl NewResourceForm {
    fn new(kind: NewResourceKind, project_name: &str) -> Self {
        Self {
            kind,
            name: if kind == NewResourceKind::System {
                project_name.into()
            } else {
                String::new()
            },
            focus_name: true,
            error: None,
            saving: None,
        }
    }

    fn can_create(&self, creation_available: bool) -> bool {
        !self.name.trim().is_empty()
            && (self.kind == NewResourceKind::System
                || creation_available && !folder_name(&self.name).is_empty())
    }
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

/// These tasks can write additional files outside the room’s undo history.
/// Resolve their owner after first save, never from a temporary package.
#[derive(Clone, Copy)]
pub(crate) enum Action {
    Settings,
    Create(Kind),
}

impl Action {
    pub(crate) fn reason(self) -> &'static str {
        match self {
            Self::Settings => "Save before changing project settings.",
            Self::Create(Kind::System) => "Save before adding a System to this project.",
            Self::Create(Kind::Component) => "Save before adding a Component to this project.",
            Self::Create(Kind::Scene) => "Save before adding a Scene to this project.",
            Self::Create(_) => "Save before adding a Scenario to this project.",
        }
    }

    pub(crate) fn open(self, editor: &mut Editor, manifest: &Path) {
        if editor.untitled() {
            editor.begin_first_save(Some(crate::app::FirstSaveAction::EditProject(self)));
            return;
        }
        let kind = match self {
            Self::Settings => return open_section(editor, manifest.to_owned(), Section::General),
            Self::Create(Kind::Scenario) => return editor.begin_project_scenario(manifest),
            Self::Create(Kind::System) => NewResourceKind::System,
            Self::Create(Kind::Component) => NewResourceKind::Component,
            Self::Create(Kind::Scene) => NewResourceKind::Scene,
            Self::Create(Kind::Behavior) => return,
        };
        open_section(editor, manifest.to_owned(), Section::Resources);
        if let Some(state) = &mut editor.project_settings {
            state.from_explorer = true;
            let name = editor
                .project_presentation
                .as_ref()
                .and_then(|identity| identity.project.as_ref())
                .map_or("", |project| project.name.as_str());
            state.new_resource = Some(NewResourceForm::new(kind, name));
        }
    }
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
        from_explorer: false,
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

    fn footer(
        &self,
        writer: Option<&AuthoringLease>,
        active_project: Option<&Path>,
        units_locked: bool,
    ) -> widgets::dialog::Footer<'static> {
        let mut footer = widgets::dialog::Footer {
            accept: "",
            enabled: false,
            dismiss: "Close",
            remove: None,
        };
        let Contents::Ready(snapshot) = &self.contents else {
            return footer;
        };
        let writable = snapshot.editable && project_writer(writer, &snapshot.project).is_some();
        if matches!(self.library_update, Some(LibraryUpdateForm::Review(_))) {
            footer.accept = "Update Library";
            footer.enabled = writable;
        } else if let Some(form) = &self.new_resource {
            footer.accept = match form.kind {
                NewResourceKind::System => "Create System",
                _ => "Create and Open",
            };
            footer.enabled = writable
                && form.can_create(active_project == Some(snapshot.project.manifest.as_path()))
                && (form.kind != NewResourceKind::System || snapshot.project.system.is_none());
        } else if self.section == Section::General && writable {
            footer.accept = "Save changes";
            footer.enabled = self
                .general
                .as_ref()
                .is_some_and(|form| form.can_save(&snapshot.project, units_locked));
        }
        if self.new_resource.is_some() || self.library_update.is_some() {
            footer.dismiss = "Cancel";
        } else if self
            .general
            .as_ref()
            .is_some_and(|form| form.changed(&snapshot.project))
        {
            footer.dismiss = "Discard changes";
        }
        footer
    }

    fn submit(&mut self, writer: Option<&AuthoringLease>) {
        let Contents::Ready(snapshot) = &self.contents else {
            return;
        };
        let Some(owner) = project_writer(writer, &snapshot.project).cloned() else {
            return;
        };
        let mut project = snapshot.project.clone();
        match self.section {
            Section::General => {
                let Some(form) = &mut self.general else {
                    return;
                };
                let name = form.name.trim().to_owned();
                let unit = form.length_unit;
                form.saving = Some(Job::spawn(move |_| {
                    owner.verify_current()?;
                    phoxal_project::save_project_general(&mut project, &name, unit)?;
                    Ok(project)
                }));
            }
            Section::Resources => {
                let Some(form) = &mut self.new_resource else {
                    return;
                };
                let name = form.name.trim().to_owned();
                let kind = form.kind;
                form.saving = Some(Job::spawn(move |_| {
                    owner.verify_current()?;
                    let uid = DefinitionUid::from_bytes(*uuid::Uuid::new_v4().as_bytes())
                        .map_err(|error| error.to_string())?;
                    let entry = match kind {
                        NewResourceKind::System => {
                            phoxal_project::create_owned_system(&mut project, uid, &name)?
                        }
                        NewResourceKind::Component => phoxal_project::create_owned_component(
                            &mut project,
                            &folder_name(&name),
                            uid,
                            &name,
                        )?,
                        NewResourceKind::Scene => phoxal_project::create_owned_scene(
                            &mut project,
                            &folder_name(&name),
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
            Section::Dependencies => {
                let Some(LibraryUpdateForm::Review(plan)) = self.library_update.take() else {
                    return;
                };
                self.library_update = Some(LibraryUpdateForm::Saving(Job::spawn(move |_| {
                    owner.verify_current()?;
                    plan.apply(
                        &mut project,
                        crate::powered::build::settings::validate_source,
                    )?;
                    Ok(project.manifest)
                })));
            }
        }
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

    fn poll_new_resource(&mut self) -> Option<(PathBuf, Kind)> {
        let Contents::Ready(snapshot) = &mut self.contents else {
            return None;
        };
        let form = self.new_resource.as_mut()?;
        let result = form.saving.as_mut()?.poll()?;
        match result {
            Ok(saved) => {
                let open = (self.from_explorer || form.kind != NewResourceKind::System)
                    .then(|| (saved.entry.clone(), form.kind.kind()));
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
    if let Some((path, kind)) = editor
        .project_settings
        .as_mut()
        .and_then(State::poll_new_resource)
    {
        match crate::workbench::open_project_entity(editor, &path, kind) {
            Ok(()) => {
                editor.project_settings = None;
                widgets::dialog::close(ctx, ROUTE);
                return;
            }
            Err(error) => editor.fail(format!(
                "{} saved. Could not open it. {error}",
                kind.label()
            )),
        }
    }
    let units_locked = editor.has_editor_draft();
    let active_project = editor
        .session
        .as_ref()
        .filter(|_| {
            !editor.edit_in_progress()
                && !crate::scenario_ui::visual_active(editor)
                && editor.recovery.is_none()
        })
        .and_then(|session| session.project_manifest());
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
    let task = settings
        .new_resource
        .as_ref()
        .filter(|_| settings.from_explorer);
    let dialog_title = task.map(|form| format!("New {}", form.kind.label()));
    let title = dialog_title.as_deref().unwrap_or("Project Settings");
    let icon = task.map_or(Icon::Settings, |form| Icon::definition(form.kind.kind()));
    let response = widgets::dialog::show(ctx, ROUTE, title, |ui| {
        let name = match &settings.contents {
            Contents::Ready(snapshot) => &snapshot.project.name,
            _ => "Saved Project",
        };
        widgets::dialog::header(ui, icon, title, name);
        if !settings.from_explorer {
            ui.add_enabled_ui(
                !saving && settings.library_update.is_none() && settings.new_resource.is_none(),
                |ui| {
                    ui.horizontal_wrapped(|ui| {
                        for (section, title) in [
                            (Section::General, "General"),
                            (Section::Resources, "Resources"),
                            (Section::Dependencies, "Dependencies"),
                        ] {
                            ui.selectable_value(&mut settings.section, section, title);
                        }
                    });
                },
            );
        }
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
                    project_writer(writer.as_ref(), &snapshot.project).is_some(),
                ),
                Section::Resources => {
                    if let Some(form) = &mut settings.new_resource {
                        render_resource_form(ui, form);
                    } else {
                        let writable = project_writer(writer.as_ref(), &snapshot.project).is_some();
                        if writable && snapshot.editable {
                            settings.new_resource = resource_actions(
                                ui,
                                &snapshot.project,
                                active_project == Some(snapshot.project.manifest.as_path()),
                            );
                            ui.add_space(theme::GAP);
                        }
                        open_resource = resources(ui, snapshot, active_entry);
                    }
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
        footer = ui
            .add_enabled_ui(!saving, |ui| {
                settings
                    .footer(writer.as_ref(), active_project, units_locked)
                    .show(ui)
            })
            .inner;
    });
    if footer.accept {
        settings.submit(writer.as_ref());
    } else if !settings.saving()
        && (footer.dismiss || response.should_close() || open_resource.is_some())
        && (settings.from_explorer || settings.new_resource.take().is_none())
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
    writable: bool,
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
    let can_edit = snapshot.editable && writable;
    if !can_edit {
        widgets::dialog::notice(
            ui,
            widgets::dialog::Tone::Info,
            "Read-only",
            if snapshot.editable {
                "Open the Project for editing to change its settings."
            } else {
                "Create a Project copy to change these Library settings."
            },
        );
        ui.strong("Project name");
        ui.label(&project.name);
    }
    let mut form = can_edit.then(|| {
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
    let label = ui.strong("Length display unit");
    if let Some(form) = form {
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
        if form.name.trim().is_empty() {
            ui.colored_label(theme::ERROR.color(), "Enter a Project name.");
        }
    } else {
        ui.label(unit_label(project.length_unit));
    }
    ui.add_space(theme::GAP);
    let folder = project.manifest.parent().unwrap_or(&project.manifest);
    egui::Grid::new("project-settings-location")
        .num_columns(2)
        .spacing(egui::vec2(12., 6.))
        .show(ui, |ui| {
            for (label, value) in [
                ("Location", folder.display().to_string()),
                ("Startup definition", relative(&project.entry, folder)),
            ] {
                ui.weak(label);
                ui.add(egui::Label::new(&value).truncate())
                    .on_hover_text(&value);
                ui.end_row();
            }
        });
}

fn resource_actions(
    ui: &mut egui::Ui,
    project: &Project,
    creation_available: bool,
) -> Option<NewResourceForm> {
    ui.horizontal_wrapped(|ui| {
        for kind in [
            NewResourceKind::System,
            NewResourceKind::Component,
            NewResourceKind::Scene,
        ] {
            if kind == NewResourceKind::System && project.system.is_some() {
                continue;
            }
            let label = kind.label();
            if widgets::button::icon_action(
                ui,
                Icon::definition(kind.kind()),
                &format!("Create Project {label}…"),
                widgets::Action::Ordinary,
                kind == NewResourceKind::System || creation_available,
            )
            .on_disabled_hover_text(format!(
                "Return to the Project and finish the active task to create a {label}."
            ))
            .clicked()
            {
                return Some(NewResourceForm::new(kind, &project.name));
            }
        }
        None
    })
    .inner
}

fn render_resource_form(ui: &mut egui::Ui, draft: &mut NewResourceForm) {
    let label = draft.kind.label();
    if draft.saving.is_some() {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(format!("Saving the new {label}…"));
        });
        return;
    }
    let named_folder = draft.kind != NewResourceKind::System;
    ui.add_space(theme::GAP);
    let name = widgets::text_field::labeled(ui, "Name", &mut draft.name);
    if std::mem::take(&mut draft.focus_name) {
        widgets::tree::select_name(&name, &draft.name);
    }
    if name.changed() {
        draft.error = None;
    }
    let folder = folder_name(&draft.name);
    if named_folder && !folder.is_empty() {
        ui.weak(match draft.kind {
            NewResourceKind::Scene => format!("scenes/{folder}/scene.xml"),
            _ => format!("components/{folder}/component.xml"),
        });
    }
    if let Some(error) = &draft.error {
        widgets::dialog::notice(
            ui,
            widgets::dialog::Tone::Error,
            &format!("Could not create {label}"),
            error,
        );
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
        widgets::surface::Surface::Card
            .frame()
            .inner_margin(8.)
            .show(ui, |ui| match resource {
                Ok(resource) => {
                    let mut details = path.display().to_string();
                    if let Some(uid) = &resource.uid {
                        details.push_str(&format!("\nDefinition ID {uid}"));
                    }
                    if let Some(origin) = &resource.origin {
                        details.push_str(&format!("\nSource {} · {}", origin.uid, origin.version));
                    }
                    ui.allocate_ui_with_layout(
                        egui::vec2(ui.available_width(), 34.),
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| {
                            if active_entry == Some(path.as_path()) {
                                ui.weak("Currently open");
                            } else if widgets::button::action(
                                ui,
                                "Open",
                                widgets::Action::Ordinary,
                                true,
                            )
                            .on_hover_text(format!("Open {}", resource.name))
                            .clicked()
                            {
                                open = Some(path.clone());
                            }
                            ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                                ui.set_width(ui.available_width());
                                ui.add(
                                    egui::Label::new(egui::RichText::new(&resource.name).strong())
                                        .truncate(),
                                )
                                .on_hover_text(&resource.name);
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(format!(
                                            "{} · {} · {}",
                                            resource.kind.label(),
                                            resource.version,
                                            relative(path, folder),
                                        ))
                                        .color(theme::document(resource.kind).color()),
                                    )
                                    .truncate(),
                                )
                                .on_hover_text(&details);
                            });
                        },
                    );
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
                    phoxal_project::plan_library_update(&project, &release, |source| {
                        check_cancelled(&cancelled)?;
                        crate::powered::build::settings::validated_graph_with_cancel(
                            source, &cancelled,
                        )
                        .map(drop)
                    })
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        documents::DocumentSession,
        ui_qualification::{click, context, frame, frame_size},
    };

    #[test]
    fn new_component_opens_in_design_and_leaves_the_system_untouched() {
        let directory = tempfile::tempdir().unwrap();
        let uid = DefinitionUid::from_bytes(*uuid::Uuid::new_v4().as_bytes()).unwrap();
        let mut session =
            DocumentSession::create(directory.path(), Kind::System, uid, "Bench").unwrap();
        crate::project_seed::save(&mut session, Kind::System, "Bench").unwrap();
        let manifest = directory.path().join("project.xml").canonicalize().unwrap();
        let system = std::fs::read(&session.entry).unwrap();
        let mut editor = Editor::testing(DocumentSession::open(manifest.clone()).unwrap());
        let ctx = context();
        frame(&ctx, &mut editor, vec![]);
        if frame(&ctx, &mut editor, vec![]).contains_key("Show Project") {
            click(&ctx, &mut editor, "Show Project");
        }
        let wait = |editor: &mut Editor, label: &str| {
            let start = std::time::Instant::now();
            loop {
                let controls = frame(&ctx, editor, vec![]);
                if controls.contains_key(label) {
                    break;
                }
                assert!(
                    start.elapsed().as_secs() < 5,
                    "Missing {label}: {:?}",
                    controls.keys()
                );
                std::thread::yield_now();
            }
        };
        wait(&mut editor, "Add Component to Project");
        assert!(!frame(&ctx, &mut editor, vec![]).contains_key("Add Behavior to Project"));
        click(&ctx, &mut editor, "Add Component to Project");
        wait(&mut editor, "Create and Open");
        frame(&ctx, &mut editor, vec![egui::Event::Text("Blink".into())]);
        click(&ctx, &mut editor, "Create and Open");
        wait(&mut editor, "Component · Blink");
        assert_eq!(editor.document().unwrap().kind(), Kind::Component);
        assert_eq!(std::fs::read(&session.entry).unwrap(), system);
        let project = Project::open(manifest).unwrap();
        assert_eq!(project.definitions.len(), 2);
        assert!(
            !editor
                .active
                .as_ref()
                .unwrap()
                .parent()
                .unwrap()
                .join("Cargo.toml")
                .exists()
        );
    }

    #[test]
    fn project_settings_keeps_primary_actions_with_cancel_or_close() {
        let directory = tempfile::tempdir().unwrap();
        let uid = DefinitionUid::from_bytes(*uuid::Uuid::new_v4().as_bytes()).unwrap();
        let mut session =
            DocumentSession::create(directory.path(), Kind::System, uid, "Fixture Bench").unwrap();
        crate::project_seed::save(&mut session, Kind::System, "Fixture Bench").unwrap();
        let manifest = directory.path().join("project.xml").canonicalize().unwrap();
        let mut editor = Editor::testing(DocumentSession::open(manifest.clone()).unwrap());
        let ctx = context();
        Action::Settings.open(&mut editor, &manifest);
        editor.project_settings.as_mut().unwrap().contents = Contents::Ready(Box::new(
            Snapshot::read(&manifest, &AtomicBool::new(false)).unwrap(),
        ));

        let compact = egui::vec2(1024., 640.);
        frame_size(&ctx, &mut editor, vec![], compact);
        let general = frame_size(&ctx, &mut editor, vec![], compact);
        assert_eq!(general["Save changes"].y, general["Close"].y);
        assert!(general["Save changes"].y > general["Length display unit"].y);

        click(&ctx, &mut editor, "Resources");
        assert!(frame(&ctx, &mut editor, vec![]).contains_key("Currently open"));
        click(&ctx, &mut editor, "Create Project Component…");
        let resource = frame(&ctx, &mut editor, vec![]);
        assert_eq!(resource["Create and Open"].y, resource["Cancel"].y);
        assert!(!resource.contains_key("Currently open"));
        click(&ctx, &mut editor, "Cancel");
        assert!(frame(&ctx, &mut editor, vec![]).contains_key("Currently open"));
        assert_eq!(Project::open(manifest).unwrap().definitions.len(), 1);
    }

    #[test]
    fn cancelling_library_preparation_returns_to_the_current_snapshot() {
        use std::{sync::mpsc, time::Duration};

        let directory = tempfile::tempdir().unwrap();
        let uid = DefinitionUid::from_bytes(*uuid::Uuid::new_v4().as_bytes()).unwrap();
        let mut session =
            DocumentSession::create(directory.path(), Kind::System, uid, "Library review").unwrap();
        crate::project_seed::save(&mut session, Kind::System, "Library review").unwrap();
        let manifest = directory.path().join("project.xml").canonicalize().unwrap();
        let original = std::fs::read(&manifest).unwrap();
        let mut editor = Editor::testing(DocumentSession::open(manifest.clone()).unwrap());
        let ctx = context();
        Action::Settings.open(&mut editor, &manifest);
        let mut snapshot = Snapshot::read(&manifest, &AtomicBool::new(false)).unwrap();
        snapshot.library = Some(LibrarySnapshot {
            release: Release::new("v1.0.0", &"01".repeat(20)).unwrap(),
            bundled: false,
            dependencies: Vec::new(),
            error: None,
            candidate: Ok(Some(Release::new("v1.1.0", &"02".repeat(20)).unwrap())),
        });
        let (resume, worker) = mpsc::channel();
        let (result, observed) = mpsc::channel();
        let settings = editor.project_settings.as_mut().unwrap();
        settings.section = Section::Dependencies;
        settings.contents = Contents::Ready(Box::new(snapshot));
        settings.library_update = Some(LibraryUpdateForm::Checking(Job::spawn(move |cancel| {
            worker.recv_timeout(Duration::from_secs(2)).unwrap();
            let check = check_cancelled(&cancel);
            result.send(check.clone()).unwrap();
            check?;
            unreachable!("cancelled review must stop before producing an update")
        })));

        let compact = egui::vec2(1024., 640.);
        let controls = frame_size(&ctx, &mut editor, vec![], compact);
        assert!(controls.contains_key("Checking the installed snapshot and pinned dependencies…"));
        assert!(controls.contains_key("Cancel"));
        click(&ctx, &mut editor, "Cancel");
        resume.send(()).unwrap();
        assert!(
            observed
                .recv_timeout(Duration::from_secs(2))
                .unwrap()
                .is_err()
        );
        let controls = frame_size(&ctx, &mut editor, vec![], compact);
        assert!(controls.contains_key("Library v1.0.0"));
        assert!(controls.contains_key("Review Library Update…"));
        assert_eq!(std::fs::read(manifest).unwrap(), original);
    }
}
