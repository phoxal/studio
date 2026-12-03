//! The Project's declared editable mechanical definition targets.

use std::{
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

use super::*;
use crate::preparation::Job;

pub(super) struct Targets {
    manifest: PathBuf,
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
    if editor
        .activity
        .design_targets
        .as_ref()
        .is_some_and(|targets| targets.manifest != manifest)
    {
        editor.activity.design_targets = None;
    }
    let returning = !editor.edit_in_progress();
    let parent = editor
        .history
        .last()
        .filter(|visit| returning && visit.occurrence.is_empty());
    let mut choice = Choice::None;
    let targets = editor
        .activity
        .design_targets
        .get_or_insert_with(|| Targets::begin(manifest));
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
            ui.weak("No System or Components in this Project.");
        }
        Some(Ok(items)) => {
            let mut items = items
                .iter()
                .filter(|target| parent.is_none_or(|parent| parent.source != target.path))
                .peekable();
            if items.peek().is_none() {
                return Choice::None;
            }
            widgets::submenu::section(ui, "Project definitions");
            egui::ScrollArea::vertical()
                .max_height(300.)
                .show(ui, |ui| {
                    for target in items {
                        let name = editor
                            .session
                            .as_ref()
                            .and_then(|session| session.files().get(&target.path))
                            .map_or(target.name.as_str(), |state| {
                                state.document.header().name.as_str()
                            });
                        let title = format!(
                            "{} · {name}",
                            if target.kind == Kind::System {
                                "System"
                            } else {
                                "Component"
                            }
                        );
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
    widgets::submenu::separator(ui);
    choice
}

impl Targets {
    fn begin(manifest: &Path) -> Self {
        let owner = manifest.to_owned();
        Self {
            manifest: manifest.to_owned(),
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
            && document.kind().is_assembly()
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
