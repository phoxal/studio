//! Review and publish SDK-owned source copies without blocking the Scene worker.
use crate::{
    app::{Editor, Intent},
    preparation::Job,
    ui::{icons::Icon, theme, widgets},
};
use crate::{
    documents::{CopyPlan, PublishedCopy},
    source::Kind,
};
use bevy_egui::egui;
use phoxal::model::identity::{DefinitionUid, InstanceId, ObjectId};
use phoxal_tooling::project::{self, LibraryPin, Project};
use std::path::PathBuf;

pub(crate) const SEPARATE_COPY: &str = "Use Separate Copy…";
pub(crate) const SEPARATE_COPY_HELP: &str =
    "Switch only this instance to a new copy. Other instances keep using the original.";

#[derive(Default)]
pub struct State {
    form: Option<Form>,
    publishing: Option<(Form, Job<PublishedCopy>)>,
    show_progress: bool,
    notice: Option<Notice>,
    pub(crate) saved_scenario: bool,
}
#[derive(Clone)]
struct Notice {
    path: PathBuf,
    message: String,
    kind: NoticeKind,
}
#[derive(Clone, Copy)]
enum NoticeKind {
    Source,
    Scenario,
    Project,
}
impl NoticeKind {
    fn source(scenario: bool) -> Self {
        if scenario {
            Self::Scenario
        } else {
            Self::Source
        }
    }
}
#[derive(Clone)]
struct Request {
    root: Option<PathBuf>,
    source: PathBuf,
    selected: Option<Vec<InstanceId>>,
    name: String,
    kind: Kind,
    save_scenario: bool,
    published: Option<LibraryPin>,
    scenario_project: Option<Project>,
}
struct Form {
    request: Request,
    parent: PathBuf,
    folder: String,
    uid: DefinitionUid,
    picker: Option<Job<Option<PathBuf>>>,
    preparing: Option<Job<CopyPlan>>,
    plan: Option<CopyPlan>,
    error: Option<FormError>,
}
#[derive(Debug, Hash)]
enum FormError {
    InvalidName,
    Destination(String),
}
impl State {
    pub(crate) fn creating_copy(&self) -> bool {
        self.publishing.is_some() || self.form.is_some()
    }

    /// Inert previews belong to the root. Already-started publication finishes safely,
    /// but completion cannot retarget a different root opened in the meantime.
    pub fn close_root(&mut self) {
        self.form = None;
        self.notice = None;
        self.saved_scenario = false;
    }
}
fn request(editor: &Editor, unique: bool) -> Result<Request, String> {
    let session = editor.session.as_ref().ok_or("Open a root first")?;
    let doc = editor.document().ok_or("No active definition")?;
    let child = editor.selected().and_then(|id| {
        doc.definition()
            .children()
            .iter()
            .find(|child| child.id.as_str() == id.as_str())
    });
    let (source, scope, name, kind) = if let Some(child) = child {
        let mut scope = editor.occurrence.clone();
        scope.push(child.id.clone());
        let root = editor
            .resolved
            .as_ref()
            .ok_or("Resolve this source before copying")?;
        let occurrence = root
            .occurrences
            .iter()
            .find(|o| o.path.instances == scope)
            .ok_or("Selected child is unresolved")?;
        let source = &root.definitions[&occurrence.source].document;
        (
            occurrence.source.clone(),
            scope,
            child
                .label
                .clone()
                .unwrap_or_else(|| source.header().name.clone()),
            source.kind(),
        )
    } else {
        if unique {
            return Err("Select the instance that should use a separate copy.".into());
        }
        (
            editor.active.clone().unwrap(),
            editor.occurrence.clone(),
            doc.header().name.clone(),
            doc.kind(),
        )
    };
    Ok(Request {
        root: Some(session.entry.clone()),
        source,
        selected: unique.then_some(scope),
        name,
        kind,
        save_scenario: false,
        published: None,
        scenario_project: None,
    })
}
pub(crate) fn save_scenario(editor: &mut Editor) {
    if editor.try_system.as_ref().is_some_and(|preview| {
        preview.origin_draft.is_some() || crate::app::is_untitled_entry(&preview.origin)
    }) {
        editor.fail(
            "Save the original System or Component before saving a Scenario from this preview."
                .into(),
        );
        return;
    }
    // Copy the whole preview Scene even when its primary System is selected.
    let selection = editor.session.as_mut().and_then(|s| s.selection.take());
    begin_copy(editor, false, true);
    if let Some(session) = &mut editor.session {
        session.selection = selection;
    }
}
fn working_parent() -> PathBuf {
    std::env::var_os("HOME").map_or_else(std::env::temp_dir, PathBuf::from)
}

pub(crate) fn begin_definition(editor: &mut Editor) {
    let selection = editor
        .session
        .as_mut()
        .and_then(|session| session.selection.take());
    begin(editor, false);
    if let Some(session) = &mut editor.session {
        session.selection = selection;
    }
}

pub(crate) fn begin(editor: &mut Editor, unique: bool) {
    begin_copy(editor, unique, false);
}

pub(crate) fn begin_published_system(
    editor: &mut Editor,
    pin: LibraryPin,
    source: PathBuf,
    name: String,
) -> Result<(), String> {
    editor.require_no_design_draft()?;
    if editor.reuse.publishing.is_some() || editor.reuse.form.is_some() {
        return Err("Finish or cancel the current source copy first.".into());
    }
    let folder = crate::app::folder_name(&name);
    let parent = crate::state::resolve_work_location(&editor.preferences.new_work_location)?;
    let uid = DefinitionUid::from_bytes(*uuid::Uuid::new_v4().as_bytes())
        .map_err(|error| error.to_string())?;
    editor.reuse.form = Some(Form {
        request: Request {
            root: None,
            source,
            selected: None,
            name,
            kind: Kind::System,
            save_scenario: false,
            published: Some(pin),
            scenario_project: None,
        },
        parent,
        folder,
        uid,
        picker: None,
        preparing: None,
        plan: None,
        error: None,
    });
    Ok(())
}

fn begin_copy(editor: &mut Editor, unique: bool, save_scenario: bool) {
    if let Err(error) = editor.require_no_design_draft() {
        editor.fail(error);
        return;
    }
    if editor.reuse.publishing.is_some() {
        editor.reuse.show_progress = true;
        return;
    }
    if editor.reuse.form.is_some() {
        editor.fail("Finish or cancel the current source copy first".into());
        return;
    }
    let result = (|| -> Result<Form, String> {
        let mut request = request(editor, unique)?;
        request.save_scenario = save_scenario;
        let (parent, folder) = if save_scenario {
            request.kind = Kind::Scenario;
            request.name = format!("{} Scenario", request.name);
            let parent = if let Some(preview) = &editor.try_system {
                let project = project::directory(&preview.origin);
                if preview.visit.kind == Kind::System
                    && let Some(directory) = project
                    && let Some(lease) = &preview.origin_owner
                    && lease.owner() == directory
                {
                    lease.verify_current()?;
                    let captured = Project::open(directory)?;
                    if captured.system.as_deref() == Some(preview.origin.as_path()) {
                        request.scenario_project = Some(captured);
                    }
                }
                if request.scenario_project.is_some() {
                    project.unwrap().join("scenarios")
                } else {
                    project
                        .map_or_else(|| preview.origin.parent(), std::path::Path::parent)
                        .filter(|origin| !crate::documents::catalog_source(origin))
                        .map(std::path::Path::to_path_buf)
                        .unwrap_or_else(working_parent)
                }
            } else {
                working_parent()
            };
            (parent, crate::app::folder_name(&request.name))
        } else {
            let package = &editor.session.as_ref().unwrap().package;
            let parent = if crate::documents::catalog_source(package) {
                working_parent()
            } else {
                package.clone()
            };
            let base = request
                .name
                .chars()
                .map(|c| {
                    if "/\\:".contains(c) || c.is_control() {
                        '-'
                    } else {
                        c
                    }
                })
                .take(72)
                .collect::<String>();
            let mut folder = format!("{} copy", base.trim_matches([' ', '.']));
            for n in 2..10000 {
                if !parent.join(&folder).exists() {
                    break;
                }
                folder = format!("{} copy {n}", base.trim_matches([' ', '.']));
            }
            (parent, folder)
        };
        let uid = DefinitionUid::from_bytes(*uuid::Uuid::new_v4().as_bytes())
            .map_err(|e| e.to_string())?;
        Ok(Form {
            request,
            parent,
            folder,
            uid,
            picker: None,
            preparing: None,
            plan: None,
            error: None,
        })
    })();
    match result {
        Ok(form) => editor.reuse.form = Some(form),
        Err(error) => editor.fail(error),
    }
}

pub fn poll(editor: &mut Editor) {
    if let Some(form) = &mut editor.reuse.form {
        if let Some(result) = form.picker.as_mut().and_then(Job::poll) {
            form.picker = None;
            match result {
                Ok(Some(parent)) => {
                    form.parent = parent;
                    if matches!(form.error, Some(FormError::Destination(_))) {
                        form.error = None;
                    }
                }
                Ok(None) => {}
                Err(error) => form.error = Some(FormError::Destination(error)),
            }
        }
        if let Some(result) = form.preparing.as_mut().and_then(Job::poll) {
            form.preparing = None;
            match result {
                Ok(plan) => form.plan = Some(plan),
                Err(error) => form.error = Some(FormError::Destination(error)),
            }
        }
    }
    let result = editor
        .reuse
        .publishing
        .as_mut()
        .and_then(|(_, job)| job.poll());
    let Some(result) = result else {
        return;
    };
    let (mut form, _) = editor.reuse.publishing.take().unwrap();
    editor.reuse.show_progress = false;
    if form.request.published.is_some() {
        match result {
            Ok(publication) => {
                let path = publication
                    .entry()
                    .with_file_name(phoxal_tooling::project::MANIFEST);
                editor.reuse.notice = Some(Notice {
                    path,
                    kind: NoticeKind::Project,
                    message: "Your Project is ready to open.".into(),
                });
            }
            Err(error) => {
                form.error = Some(FormError::Destination(error));
                editor.reuse.form = Some(form);
            }
        }
        return;
    }
    let same_root = editor
        .session
        .as_ref()
        .is_some_and(|s| Some(&s.entry) == form.request.root.as_ref());
    let publication = match result {
        Ok(result) => result,
        Err(error) => {
            if same_root {
                form.error = Some(FormError::Destination(error));
                editor.reuse.form = Some(form);
            } else {
                editor.fail(error);
            }
            return;
        }
    };
    let request = form.request;
    let entry = publication.entry().to_path_buf();
    if !same_root {
        editor.reuse.notice = Some(Notice {
            path: entry,
            kind: NoticeKind::source(request.save_scenario),
            message: if request.save_scenario {
                "The Scenario was saved. You can open it when you finish your current work."
            } else {
                "Copy created. Its original root was closed, so no reference was changed."
            }
            .into(),
        });
        return;
    }
    match publication.apply(editor.session.as_mut().unwrap()) {
        Ok(_) => {
            if request.save_scenario {
                let mut message =
                    "The Scenario was saved. You can open it after finishing the current edit."
                        .into();
                // The copy already validated and saved the applied preview edits.
                if crate::try_system::active(editor) && !editor.has_editor_draft() {
                    match editor.execute(Intent::Open(entry.clone())) {
                        Ok(()) => {
                            editor.reuse.saved_scenario = true;
                            return;
                        }
                        Err(error) => {
                            message = format!(
                                "The Scenario was saved, but Studio could not open it. {error}"
                            )
                        }
                    }
                }
                editor.reuse.notice = Some(Notice {
                    path: entry,
                    kind: NoticeKind::Scenario,
                    message,
                });
                return;
            }
            if let Some(scope) = request.selected {
                while !editor.history.is_empty() {
                    if !editor.back() {
                        return;
                    }
                }
                if let Err(error) = editor.refresh() {
                    editor.fail(error);
                    return;
                }
                for child in &scope[..scope.len() - 1] {
                    if let Err(error) = editor.enter(child) {
                        editor.fail(error);
                        return;
                    }
                }
                editor.select(ObjectId::new(scope.last().unwrap().as_str()).unwrap());
                if let Err(error) = editor.persist_recovery() {
                    editor.fail(error);
                }
                editor.reuse.notice=Some(Notice { path: entry, kind: NoticeKind::Source, message: "This instance now uses its own copy. Save the document to keep the change. Undo switches back to the original and keeps the copied files.".into() });
            } else {
                editor.reuse.notice = Some(Notice {
                    path: entry,
                    kind: NoticeKind::Source,
                    message: "Copy created. All existing instances still use the original.".into(),
                });
            }
        }
        Err(error) => {
            editor.reuse.notice = Some(Notice {
                path: entry,
                kind: NoticeKind::source(request.save_scenario),
                message: format!("Copy retained without changing a reference: {error}"),
            });
        }
    }
}
pub(crate) fn progress_available(editor: &Editor) -> bool {
    editor.reuse.publishing.is_some()
}

pub(crate) fn show_progress(editor: &mut Editor) {
    if progress_available(editor) {
        editor.reuse.show_progress = true;
    }
}

pub fn show(ctx: &egui::Context, editor: &mut Editor) {
    if editor.reuse.show_progress
        && let Some((task, _)) = &editor.reuse.publishing
    {
        let scenario = task.request.save_scenario;
        let title = if scenario {
            "Saving Scenario"
        } else {
            "Copying source"
        };
        widgets::dialog::task_window(ctx, title)
            .route("source-progress")
            .show(ctx, |ui| {
                widgets::dialog::header(ui, Icon::Duplicate, title, "Saving reviewed files");
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(if scenario {
                        "Saving the reviewed Scenario…"
                    } else {
                        "Publishing the reviewed source copy…"
                    });
                });
                ui.weak(
                    "Scene execution and the current source remain independent of this operation.",
                );
                widgets::dialog::footer(ui, |ui| {
                    if widgets::action(ui, "Hide progress", widgets::Action::Ordinary, true)
                        .clicked()
                    {
                        editor.reuse.show_progress = false;
                    }
                });
            });
    }
    if let Some(Notice {
        path,
        message,
        kind,
    }) = editor.reuse.notice.clone()
    {
        let mut dismiss = false;
        let mut open = false;
        let (title, context, open_label) = match kind {
            NoticeKind::Project => ("Project created", "Saved to disk", "Open Project"),
            NoticeKind::Scenario => ("Scenario saved", "Saved to disk", "Open Scenario"),
            NoticeKind::Source => ("Source copy ready", "Independent package", "Open copy"),
        };
        widgets::dialog::task_window(ctx, title)
            .route("source-result")
            .show(ctx, |ui| {
                widgets::dialog::header(ui, Icon::Check, title, context);
                widgets::dialog::body(ui, "source-copy-result", |ui| {
                    ui.label(message);
                    widgets::text_field::read_only(ui, "Location", &path.display().to_string());
                });
                widgets::dialog::footer(ui, |ui| {
                    open =
                        widgets::action(ui, open_label, widgets::Action::Primary, true).clicked();
                    dismiss =
                        widgets::action(ui, "Done", widgets::Action::Ordinary, true).clicked();
                });
            });
        if dismiss || open {
            editor.reuse.notice = None;
        }
        if open {
            editor.request(Intent::Open(path));
        }
    }
    let Some(mut form) = editor.reuse.form.take() else {
        return;
    };
    let mut visible = true;
    let mut actions = widgets::dialog::FooterResponse::default();
    let saving_scenario = form.request.save_scenario;
    let creating_project = form.request.published.is_some();
    let reviewed = form.plan.is_some();
    let title = if creating_project {
        "Create Project from System"
    } else if saving_scenario {
        "Save as Scenario"
    } else if form.request.selected.is_some() {
        "Use Separate Copy"
    } else if crate::documents::catalog_source(&form.request.source) {
        "Make Editable Copy"
    } else {
        "Create Independent Copy"
    };
    let accept = match (reviewed, saving_scenario, creating_project) {
        (true, _, true) => "Create Project",
        (true, true, false) => "Save Scenario",
        (true, false, false) if form.request.selected.is_some() => "Create and use copy",
        (true, false, false) => "Create reviewed copy",
        (false, true, _) => "Review destination",
        (false, false, true) => "Review Project",
        (false, false, false) => "Review copy",
    };
    widgets::dialog::task_window(ctx, title)
        .route("source-editor")
        .open(&mut visible)
        .show(ctx, |ui| {
            let context = if let Some(pin) = &form.request.published {
                format!("Library {}", pin.release.tag())
            } else if saving_scenario {
                if crate::try_system::free_simulation(editor) {
                    "From this simulation setup".into()
                } else {
                    "From the simulation preview".into()
                }
            } else if let Some(scope) = &form.request.selected {
                let path = scope
                    .iter()
                    .map(InstanceId::as_str)
                    .collect::<Vec<_>>()
                    .join(" / ");
                format!("{} · {path}", form.request.kind.label())
            } else {
                format!("{} source copy", form.request.kind.name())
            };
            let heading = if (saving_scenario || creating_project) && !reviewed {
                "Name and destination"
            } else {
                &form.request.name
            };
            let icon = if saving_scenario {
                Icon::Experiment
            } else {
                Icon::Duplicate
            };
            widgets::dialog::header(ui, icon, heading, &context);
            let body = if reviewed {
                "source-copy-review"
            } else {
                "source-copy-destination"
            };
            widgets::dialog::body(ui, body, |ui| {
                if let Some(plan) = &form.plan {
                    review_copy(ui, editor, &form.request, plan);
                } else {
                    edit_destination(ui, &mut form);
                }
            });
            actions = widgets::dialog::Footer {
                accept,
                enabled: form.picker.is_none() && form.preparing.is_none(),
                dismiss: "Cancel",
                remove: None,
            }
            .show_with_secondary(
                ui,
                reviewed.then_some(widgets::dialog::Secondary {
                    label: if saving_scenario || creating_project {
                        "Edit name or folder"
                    } else {
                        "Edit destination"
                    },
                    enabled: true,
                }),
            );
        });
    if !visible || actions.dismiss {
        return;
    }
    if actions.secondary {
        form.plan = None;
        form.error = None;
    }
    if actions.accept && !reviewed {
        let path = std::path::Path::new(&form.folder);
        let name = form.request.name.trim();
        if (saving_scenario || creating_project)
            && (name.is_empty() || name.chars().any(char::is_control))
        {
            form.error = Some(FormError::InvalidName);
        } else if path.components().count() != 1
            || !matches!(
                path.components().next(),
                Some(std::path::Component::Normal(_))
            )
            || form.folder.chars().any(char::is_control)
        {
            form.error = Some(FormError::Destination(
                "Enter a new folder name without a path.".into(),
            ));
        } else if let Some(pin) = form.request.published.clone() {
            form.request.name = name.to_owned();
            let name = form.request.name.clone();
            let destination = form.parent.join(&form.folder);
            let uid = form.uid.clone();
            form.error = None;
            form.preparing = Some(Job::spawn(move |_| {
                let project_uid = DefinitionUid::from_bytes(*uuid::Uuid::new_v4().as_bytes())
                    .map_err(|error| error.to_string())?;
                phoxal_project::plan_project_from_system(
                    &pin,
                    &destination,
                    project_uid,
                    uid,
                    &name,
                )
            }));
        } else if let Some(session) = &editor.session {
            let mut captured = session.clone();
            if saving_scenario {
                form.request.name = name.to_owned();
            }
            let request = form.request.clone();
            let destination = form.parent.join(&form.folder);
            let folder = form.folder.clone();
            let uid = form.uid.clone();
            let preview_subject = editor
                .try_system
                .as_ref()
                .map(|setup| setup.subject.clone());
            form.error = None;
            form.preparing = Some(Job::spawn(move |_| {
                if let Some(scope) = request.selected {
                    captured.plan_make_unique(&scope, &destination, uid)
                } else if request.save_scenario {
                    let scene_uid = DefinitionUid::from_bytes(*uuid::Uuid::new_v4().as_bytes())
                        .map_err(|error| error.to_string())?;
                    let subject =
                        preview_subject.ok_or("The simulation setup is no longer open.")?;
                    if let Some(project) = request.scenario_project {
                        captured.plan_project_scenario_from_scene(
                            &project,
                            &folder,
                            uid,
                            scene_uid,
                            request.name,
                            subject,
                        )
                    } else {
                        captured.plan_scenario_from_scene(
                            &destination,
                            uid,
                            scene_uid,
                            request.name,
                            subject,
                        )
                    }
                } else {
                    captured.plan_extract(&request.source, &destination, uid)
                }
            }));
        }
    }
    if actions.accept
        && let Some(plan) = form.plan.take()
    {
        let result = if creating_project {
            Ok(())
        } else {
            editor
                .session
                .as_mut()
                .ok_or_else(|| "The original root is no longer open".into())
                .and_then(|s| plan.check_source(s))
        };
        if let Err(error) = result {
            form.error = Some(FormError::Destination(error));
        } else {
            let lease = plan
                .scenario_project_owner()
                .map(|owner| {
                    editor
                        .try_system
                        .as_ref()
                        .and_then(|preview| preview.origin_owner.as_ref())
                        .filter(|lease| lease.owner() == owner)
                        .cloned()
                        .ok_or("Return to the owning Project and review the Scenario again.")
                })
                .transpose();
            match lease {
                Ok(lease) => {
                    editor.reuse.publishing = Some((
                        form,
                        Job::spawn(move |_| {
                            if let Some(lease) = lease {
                                plan.publish_project_scenario(&lease)
                            } else {
                                plan.publish()
                            }
                        }),
                    ));
                }
                Err(error) => {
                    form.error = Some(FormError::Destination(error.into()));
                    editor.reuse.form = Some(form);
                    return;
                }
            }
            editor.reuse.show_progress = true;
            return;
        }
    }
    editor.reuse.form = Some(form);
}
fn edit_destination(ui: &mut egui::Ui, form: &mut Form) {
    // Reveal a newly reported problem once. A persistent error must not pull the
    // scroll position back while the user is reading or correcting other fields.
    let key = ui.id().with("copy-validation");
    let current = egui::Id::new(&form.error);
    let reveal = ui.data_mut(|d| {
        let changed = d.get_temp::<egui::Id>(key) != Some(current);
        d.insert_temp(key, current);
        changed
    });
    let validation = |ui: &mut egui::Ui, message: &str| {
        let label = ui.colored_label(theme::ERROR.color(), message);
        if reveal {
            label.scroll_to_me(None);
        }
    };
    let can_edit = form.preparing.is_none();
    let project = form.request.published.is_some();
    if form.request.save_scenario || project {
        let label = if project {
            "Project name"
        } else {
            "Scenario name"
        };
        let suggested = crate::app::folder_name(&form.request.name);
        if ui
            .add_enabled_ui(can_edit, |ui| {
                widgets::text_field::labeled(ui, label, &mut form.request.name)
            })
            .inner
            .changed()
        {
            if form.folder == suggested {
                form.folder = crate::app::folder_name(&form.request.name);
            }
            form.error = None;
        }
        if matches!(form.error, Some(FormError::InvalidName)) {
            let error = if project {
                "Enter a Project name."
            } else {
                "Enter a Scenario name."
            };
            validation(ui, error);
        }
        ui.add_space(theme::GAP);
    }
    if let Some(instance) = form.request.selected.as_ref().and_then(|path| path.last()) {
        ui.label(format!(
            "Only “{}” will use this copy. You can edit it without changing the original.",
            instance.as_str()
        ));
        ui.add_space(theme::GAP);
    }
    ui.horizontal(|ui| {
        if form.request.scenario_project.is_some() {
            ui.label("Project Scenarios");
        } else {
            ui.label("Parent folder");
        }
        if form.request.selected.is_none()
            && form.request.scenario_project.is_none()
            && widgets::action(
                ui,
                "Choose parent folder…",
                widgets::Action::Ordinary,
                form.picker.is_none() && form.preparing.is_none(),
            )
            .clicked()
        {
            let prompt = if project {
                "Choose a parent folder for the Project"
            } else if form.request.save_scenario {
                "Choose a parent folder for the Scenario"
            } else {
                "Choose a parent folder for the copy"
            };
            form.picker = Some(crate::dialogs::pick_folder(prompt));
        }
    });
    if let Some(project) = &form.request.scenario_project {
        ui.weak(if project.library.is_some() {
            "The Scenario uses this Project’s System and pinned Library."
        } else {
            "The Scenario uses this Project’s System."
        });
    } else {
        destination_path(ui, &form.parent, None);
    }
    ui.add_space(theme::GAP);
    let label = if project {
        "Project folder"
    } else if form.request.save_scenario {
        "Scenario folder"
    } else {
        "New package folder"
    };
    if ui
        .add_enabled_ui(can_edit, |ui| {
            widgets::text_field::labeled(ui, label, &mut form.folder)
        })
        .inner
        .changed()
        && matches!(form.error, Some(FormError::Destination(_)))
    {
        form.error = None;
    }
    if let Some(FormError::Destination(error)) = &form.error {
        validation(ui, error);
    }
    if let Some(project) = &form.request.scenario_project {
        ui.label("Scenario file");
        destination_path(
            ui,
            &form.parent.join(&form.folder).join(Kind::Scenario.entry()),
            Some(project),
        );
    }
    if form.preparing.is_some() {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label("Reviewing source and files…");
        });
    }
}

fn review_copy(ui: &mut egui::Ui, editor: &Editor, request: &Request, plan: &CopyPlan) {
    if request.save_scenario {
        ui.label(if request.scenario_project.is_some() {
            "Uses the existing Project System and saves its initial placement in this Scenario."
        } else {
            "Creates a local copy of the System and saves its initial placement in this Scenario."
        });
        ui.weak("The environment is saved as a separate Scene.");
        ui.add_space(theme::GAP);
    }
    ui.label("Destination");
    if request.published.is_some() {
        destination_path(ui, plan.destination(), None);
    } else {
        destination_path(ui, plan.entry(), request.scenario_project.as_ref());
    }
    ui.add_space(theme::GAP);
    if request.scenario_project.is_some() {
        return;
    }
    if !request.save_scenario {
        copy_size(ui, plan);
    }
    if let Some(selected) = &request.selected {
        if plan.copied_from().len() < selected.len() {
            let name = editor
                .graph
                .as_ref()
                .map(|g| g.scope_name(plan.copied_from()))
                .unwrap_or("shared owned ancestor");
            ui.colored_label(
                theme::WARNING.color(),
                format!(
                    "Studio will also copy {name} so other instances keep their original files."
                ),
            );
        }
        ui.label("Undo restores the previous source and keeps the copied files.");
    }
    let external_count = plan.external_references().len();
    if request.published.is_some() {
        if !plan.published_scenarios().is_empty() {
            ui.add_space(theme::GAP);
            ui.strong("Saved Scenarios");
            for name in plan.published_scenarios() {
                ui.label(name);
            }
            ui.add_space(theme::GAP);
        }
        if plan.bundles_library() {
            ui.label("The pinned Library is saved with the Project.");
        } else if external_count > 0 {
            ui.label(format!(
                "{external_count} definitions stay in the pinned snapshot."
            ));
        }
    } else if external_count > 0 {
        let label = if external_count == 1 {
            "1 source stays linked".into()
        } else {
            format!("{external_count} sources stay linked")
        };
        widgets::dialog::disclosure(
            ui,
            &label,
            egui::Id::new("source-copy-links"),
            false,
            |ui| {
                for path in plan.external_references() {
                    destination_path(ui, path, None);
                }
            },
        );
    }
    widgets::dialog::disclosure(
        ui,
        "Technical copy details",
        egui::Id::new("source-copy-technical"),
        false,
        |ui| {
            if request.save_scenario {
                copy_size(ui, plan);
            }
            if let Some(pin) = &request.published {
                widgets::inspector::readout(ui, "Library commit", pin.release.commit(), "");
            }
            ui.label("Owned definitions get new identities. Studio copies local Drivers, dependencies and assets, then rebuilds generated bindings from the copy.");
        },
    );
}

fn copy_size(ui: &mut egui::Ui, plan: &CopyPlan) {
    let definition_word = if plan.definitions() == 1 {
        "definition"
    } else {
        "definitions"
    };
    let file_word = if plan.file_count() == 1 {
        "file"
    } else {
        "files"
    };
    ui.label(format!(
        "{} owned {definition_word} · {} {file_word} · {}",
        plan.definitions(),
        plan.file_count(),
        crate::ui::quantity::file_size(plan.byte_count() as u64)
    ));
}

fn destination_path(ui: &mut egui::Ui, path: &std::path::Path, project: Option<&Project>) {
    let display = project
        .and_then(|project| path.strip_prefix(project.manifest.parent()?).ok())
        .unwrap_or(path);
    let label = ui.add(
        egui::Label::new(egui::RichText::new(display.display().to_string()).monospace())
            .wrap()
            .selectable(true),
    );
    if display != path {
        label.on_hover_text(path.display().to_string());
    }
}

pub fn cancel(editor: &mut Editor) -> bool {
    let changed = editor.reuse.form.take().is_some() | editor.reuse.notice.take().is_some();
    if editor.reuse.publishing.is_some() {
        editor.reuse.show_progress = false;
        return true;
    }
    changed
}

#[cfg(test)]
mod qualification {
    use super::*;
    use crate::{
        documents::DocumentSession,
        source::{Edit, Kind, SourceDocument},
    };

    #[test]
    fn source_copy_tasks_keep_review_and_cancel_below_the_document_tools() {
        for size in [
            egui::vec2(1024., 720.),
            egui::vec2(1280., 800.),
            egui::vec2(1440., 900.),
        ] {
            for unique in [false, true] {
                for reviewed in [false, true] {
                    let dir = tempfile::tempdir().unwrap();
                    std::fs::write(dir.path().join("part.xml"), r#"<component schema="1" uid="uid://mmjljon26etxb7l5y4yhc2n7um" name="A named physical Component with a deliberately long source-management title"><solid id="body" geometry="box" size="0.1 0.1 0.1"/><primary body="body"/></component>"#).unwrap();
                    let root = dir.path().join("component.xml");
                    std::fs::write(&root, r#"<system schema="1" uid="uid://fivcukrkfivcukrkfivcukrkfi" name="Containing Component"><include id="part" ownership="owned" path="part.xml"/><primary child="part"/></system>"#).unwrap();
                    let mut editor = Editor::testing(DocumentSession::open(&root).unwrap());
                    editor.select(ObjectId::new("part").unwrap());
                    let digest = editor.document().unwrap().digest();
                    begin(&mut editor, unique);
                    if reviewed {
                        let form = editor.reuse.form.as_mut().unwrap();
                        let destination = form.parent.join(&form.folder);
                        form.plan = Some(if let Some(scope) = &form.request.selected {
                            editor
                                .session
                                .as_mut()
                                .unwrap()
                                .plan_make_unique(scope, &destination, form.uid.clone())
                                .unwrap()
                        } else {
                            editor
                                .session
                                .as_mut()
                                .unwrap()
                                .plan_extract(&form.request.source, &destination, form.uid.clone())
                                .unwrap()
                        });
                    }
                    let ctx = egui::Context::default();
                    crate::ui::install(&ctx);
                    let draw = |editor: &mut Editor| {
                        ctx.run_ui(
                            egui::RawInput {
                                screen_rect: Some(egui::Rect::from_min_size(
                                    egui::Pos2::ZERO,
                                    size,
                                )),
                                ..Default::default()
                            },
                            |ui| show(ui.ctx(), editor),
                        )
                    };
                    draw(&mut editor).drop_without_applying_deltas();
                    let output = draw(&mut editor);
                    for label in [
                        if unique {
                            "Use Separate Copy"
                        } else {
                            "Create Independent Copy"
                        },
                        if reviewed && unique {
                            "Create and use copy"
                        } else if reviewed {
                            "Create reviewed copy"
                        } else {
                            "Review copy"
                        },
                        if reviewed {
                            "Edit destination"
                        } else {
                            "New package folder"
                        },
                        "Cancel",
                    ] {
                        let (rect, clip) = output
                            .shapes
                            .iter()
                            .find_map(|shape| {
                                if let egui::Shape::Text(t) = &shape.shape
                                    && t.galley.job.text == label
                                {
                                    Some((
                                        egui::Rect::from_min_size(t.pos, t.galley.size()),
                                        shape.clip_rect,
                                    ))
                                } else {
                                    None
                                }
                            })
                            .unwrap_or_else(|| panic!("missing {label}"));
                        assert!(
                            rect.top() >= 96.
                                && rect.bottom() <= size.y - 40.
                                && clip.contains_rect(rect),
                            "copy task hides document tools or clips {label} at {size:?}: {rect:?}, clip {clip:?}"
                        );
                        assert!(
                            clip.width() <= 440.,
                            "copy task exceeds focused editor width: {clip:?}"
                        );
                    }
                    assert_eq!(editor.document().unwrap().digest(), digest);
                    output.drop_without_applying_deltas();
                }
            }
        }
    }

    #[test]
    fn short_copy_dialog_reveals_destination_error_without_hiding_actions() {
        let temp = tempfile::tempdir().unwrap();
        let uid = DefinitionUid::from_bytes([125; 16]).unwrap();
        let mut session = DocumentSession::create(temp.path(), Kind::Scene, uid, "Copy").unwrap();
        session.save().unwrap();
        let mut editor = Editor::testing(session);
        begin(&mut editor, false);
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        ctx.style_mut_of(ctx.theme(), |s| {
            s.scroll_animation = egui::style::ScrollAnimation::none()
        });
        ctx.data_mut(|d| {
            d.insert_temp(egui::Id::new("native-tool-window"), true);
            d.insert_temp(
                egui::Id::new("native-modal-id"),
                "source-editor".to_string(),
            );
            d.insert_temp(egui::Id::new("native-modal-measuring"), false);
        });
        let viewport = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(460., 240.));
        let draw = |editor: &mut Editor| {
            ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(viewport),
                    ..Default::default()
                },
                |ui| show(ui.ctx(), editor),
            )
        };
        draw(&mut editor).drop_without_applying_deltas();
        let error = "Choose a different folder.";
        editor.reuse.form.as_mut().unwrap().error = Some(FormError::Destination(error.into()));
        for _ in 0..3 {
            draw(&mut editor).drop_without_applying_deltas();
        }
        let output = draw(&mut editor);
        for label in [error, "Review copy", "Cancel"] {
            assert!(
                output.shapes.iter().any(|entry| {
                    let egui::Shape::Text(t) = &entry.shape else {
                        return false;
                    };
                    t.galley.job.text == label
                        && entry
                            .clip_rect
                            .intersect(viewport)
                            .contains_rect(egui::Rect::from_min_size(t.pos, t.galley.size()))
                }),
                "{label} is clipped"
            );
        }
        output.drop_without_applying_deltas();
    }

    #[test]
    fn late_destination_collision_restores_the_copy_form() {
        let temp = tempfile::tempdir().unwrap();
        let parent = temp.path().canonicalize().unwrap();
        let root = parent.join("source");
        std::fs::create_dir(&root).unwrap();
        let uid = DefinitionUid::from_bytes([125; 16]).unwrap();
        let mut session = DocumentSession::create(root, Kind::Scene, uid, "Copy review").unwrap();
        session.save().unwrap();
        let mut editor = Editor::testing(session);
        begin(&mut editor, false);
        let mut form = editor.reuse.form.take().unwrap();
        form.parent = parent;
        form.folder = "Review with spaces".into();
        let destination = form.parent.join(&form.folder);
        let plan = editor
            .session
            .as_mut()
            .unwrap()
            .plan_extract(&form.request.source, &destination, form.uid.clone())
            .unwrap();
        std::fs::create_dir(&destination).unwrap();
        let marker = destination.join("existing.txt");
        std::fs::write(&marker, "existing files").unwrap();

        editor.reuse.publishing = Some((form, Job::spawn(move |_| plan.publish())));
        editor.reuse.show_progress = true;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while editor.reuse.publishing.is_some() {
            poll(&mut editor);
            assert!(std::time::Instant::now() < deadline, "copy did not finish");
            std::thread::yield_now();
        }

        let form = editor.reuse.form.as_ref().unwrap();
        assert_eq!(form.parent.join(&form.folder), destination);
        assert!(
            form.plan.is_none(),
            "the destination must be reviewed again"
        );
        assert!(matches!(
            &form.error,
            Some(FormError::Destination(error)) if error.contains("already exists")
        ));
        assert!(editor.error.is_none());
        assert!(!editor.reuse.show_progress);
        assert!(!destination.join("scene.xml").exists());
        assert_eq!(std::fs::read_to_string(marker).unwrap(), "existing files");
    }

    #[test]
    fn completed_copy_cannot_retarget_another_root_opened_while_publication_finishes() {
        let temp = tempfile::tempdir().unwrap();
        let parent = temp.path().canonicalize().unwrap();
        let uid = |n| DefinitionUid::from_bytes([n; 16]).unwrap();
        std::fs::create_dir(parent.join("part")).unwrap();
        let mut part =
            DocumentSession::create(parent.join("part"), Kind::Component, uid(121), "Part")
                .unwrap();
        part.apply(
            &part.entry.clone(),
            &[Edit::AddSolid(crate::construction::new_solid(
                crate::source::Geometry::Box([0.1; 3]),
            ))],
        )
        .unwrap();
        part.save().unwrap();
        let mut session =
            DocumentSession::create(&parent, Kind::System, uid(122), "System").unwrap();
        let root = session.entry.clone();
        let source = session.root().source().replace(
            "/>",
            "><include id=\"part\" ownership=\"owned\" path=\"part/component.xml\"/></system>",
        );
        assert!(SourceDocument::parse(&source).is_ok());
        session.replace_source(&root, &source).unwrap();
        session.save().unwrap();
        let mut editor = Editor::testing(session);
        editor.select(ObjectId::new("part").unwrap());
        begin(&mut editor, true);
        let form = editor.reuse.form.take().unwrap();
        let published = editor
            .session
            .as_mut()
            .unwrap()
            .plan_make_unique(
                form.request.selected.as_ref().unwrap(),
                &parent.join("copy"),
                uid(123),
            )
            .unwrap()
            .publish()
            .unwrap();
        let copied = published.entry().to_path_buf();
        editor.reuse.publishing = Some((form, Job::spawn(move |_| Ok(published))));
        begin(&mut editor, false);
        assert!(
            editor.reuse.form.is_none(),
            "a second copy cannot replace an active publication"
        );
        assert!(editor.reuse.show_progress);
        let other = parent.join("other");
        std::fs::create_dir(&other).unwrap();
        let mut other =
            DocumentSession::create(other, Kind::Scene, uid(124), "Other Scene").unwrap();
        other.save().unwrap();
        let other_path = other.entry.clone();
        let other_bytes = other.root().write();
        editor.execute(Intent::Open(other_path.clone())).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while editor.reuse.publishing.is_some() {
            poll(&mut editor);
            assert!(
                std::time::Instant::now() < deadline,
                "copy completion did not arrive"
            );
            std::thread::yield_now();
        }
        assert_eq!(editor.session.as_ref().unwrap().entry, other_path);
        assert_eq!(
            editor.session.as_ref().unwrap().root().source(),
            other_bytes
        );
        assert_eq!(std::fs::read_to_string(root).unwrap(), source);
        assert!(copied.exists());
        assert!(
            editor
                .reuse
                .notice
                .as_ref()
                .unwrap()
                .message
                .contains("no reference was changed")
        );
    }
}
