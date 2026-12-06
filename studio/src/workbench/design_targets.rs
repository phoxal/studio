//! The Project's declared editable mechanical definition targets.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

use super::*;
use crate::preparation::Job;
use phoxal::model::identity::SourceDigest;

pub(super) struct Targets {
    manifest: PathBuf,
    revision: Option<SourceDigest>,
    job: Option<Job<Vec<Target>>>,
    result: Option<Result<Vec<Target>, String>>,
}

struct Target {
    name: String,
    kind: Kind,
    path: PathBuf,
}

pub(super) fn manifest(editor: &Editor) -> Option<PathBuf> {
    if editor.design_draft.is_some()
        || crate::try_system::owns_session(editor)
        || editor.has_scene_return()
        || crate::scenario_ui::visual_active(editor)
    {
        return None;
    }
    let path = editor.session.as_ref()?.recovery_key();
    let project = editor.project_presentation.as_ref()?.project.as_ref()?;
    (path == project.manifest && !phoxal_project::catalog_source(path)).then(|| path.to_owned())
}

pub(super) enum Choice {
    Loading,
    None,
    Open(PathBuf),
}

pub(super) fn choices(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    manifest: &Path,
    enabled: bool,
) -> Choice {
    filtered_choices(ui, editor, manifest, enabled, None)
}

pub(super) fn entities(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    manifest: &Path,
    kind: Kind,
) -> Choice {
    filtered_choices(ui, editor, manifest, true, Some(kind))
}

fn filtered_choices(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    manifest: &Path,
    enabled: bool,
    kind: Option<Kind>,
) -> Choice {
    let revision = editor
        .resolved
        .as_ref()
        .and_then(|root| root.project_manifests.get(manifest).copied());
    if editor
        .activity
        .design_targets
        .as_ref()
        .is_some_and(|targets| targets.manifest != manifest || targets.revision != revision)
    {
        editor.activity.design_targets = None;
    }
    let returning = !editor.edit_in_progress();
    let parent = editor
        .history
        .last()
        .filter(|visit| kind.is_none() && returning && visit.occurrence.is_empty());
    let mut choice = Choice::None;
    let targets = editor
        .activity
        .design_targets
        .get_or_insert_with(|| Targets::begin(manifest, revision));
    if let Some(result) = targets.job.as_mut().and_then(Job::poll) {
        targets.job = None;
        targets.result = Some(result);
    }
    match &targets.result {
        None => {
            widgets::submenu::section(ui, "Project definitions");
            ui.spinner();
            ui.ctx().request_repaint_after(Duration::from_millis(50));
            return Choice::Loading;
        }
        Some(Err(error)) => {
            ui.colored_label(theme::ERROR.color(), error);
        }
        Some(Ok(items)) if items.is_empty() => {
            ui.weak("No definitions in this Project.");
        }
        Some(Ok(items)) => {
            let items = items
                .iter()
                .filter(|target| kind.is_none_or(|kind| target.kind == kind))
                .filter(|target| parent.is_none_or(|parent| parent.source != target.path))
                .map(|target| {
                    let name = editor
                        .session
                        .as_ref()
                        .and_then(|session| session.files().get(&target.path))
                        .map_or(target.name.as_str(), |state| {
                            state.document.header().name.as_str()
                        });
                    (target, name)
                })
                .collect::<Vec<_>>();
            if items.is_empty() {
                if let Some(kind) = kind {
                    ui.weak(format!("No {} definitions in this Project.", kind.label()));
                }
                return Choice::None;
            }
            if kind.is_none() {
                widgets::submenu::section(ui, "Project definitions");
            }
            let mut names = BTreeMap::new();
            for (target, name) in &items {
                *names.entry((target.kind.label(), *name)).or_insert(0) += 1;
            }
            let project = manifest.parent().unwrap_or(manifest);
            egui::ScrollArea::vertical()
                .max_height(300.)
                .show(ui, |ui| {
                    for (target, name) in items {
                        let relative = target.path.strip_prefix(project).unwrap_or(&target.path);
                        let title = if names[&(target.kind.label(), name)] > 1 {
                            format!("{} · {name} · {}", target.kind.label(), relative.display())
                        } else {
                            format!("{} · {name}", target.kind.label())
                        };
                        let current = editor.active.as_ref() == Some(&target.path)
                            && editor.occurrence.is_empty();
                        let clicked = ui
                            .add_enabled_ui(enabled && !current, |ui| {
                                widgets::submenu::choice(
                                    ui,
                                    Icon::definition(target.kind),
                                    &title,
                                    current,
                                    if current {
                                        "Currently open."
                                    } else if enabled {
                                        "Open this Project definition."
                                    } else {
                                        "Finish or cancel the current edit before switching."
                                    },
                                )
                            })
                            .inner;
                        if clicked {
                            choice = Choice::Open(target.path.clone());
                            ui.close();
                        }
                    }
                });
        }
    }
    if kind.is_none() {
        widgets::submenu::separator(ui);
    }
    choice
}

impl Targets {
    fn begin(manifest: &Path, revision: Option<SourceDigest>) -> Self {
        let owner = manifest.to_owned();
        Self {
            manifest: manifest.to_owned(),
            revision,
            job: Some(Job::spawn(move |cancel| read_targets(&owner, &cancel))),
            result: None,
        }
    }
}

fn read_targets(manifest: &Path, cancel: &AtomicBool) -> Result<Vec<Target>, String> {
    let project = phoxal_tooling::project::Project::open(manifest)?;
    let mut result = Vec::new();
    for path in &project.definitions {
        if cancel.load(Ordering::Acquire) {
            return Err("Design target loading cancelled.".into());
        }
        if let Ok(document) = crate::resolution::read_source(path)
            && super::activity::DESIGN_KINDS.contains(&document.kind())
        {
            result.push(Target {
                name: document.header().name.clone(),
                kind: document.kind(),
                path: path.clone(),
            });
        }
    }
    result.sort_by(|a, b| {
        (a.kind != Kind::System, &a.name, &a.path).cmp(&(b.kind != Kind::System, &b.name, &b.path))
    });
    Ok(result)
}
