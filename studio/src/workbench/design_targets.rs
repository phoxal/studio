//! The Project's declared definitions for the Explorer.

use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use super::*;
use crate::preparation::Job;
use phoxal::model::identity::SourceDigest;

pub(super) struct Targets {
    manifest: PathBuf,
    revision: Option<SourceDigest>,
    job: Option<Job<Arc<[Target]>>>,
    result: Option<Result<Arc<[Target]>, String>>,
}

pub(super) struct Target {
    pub name: String,
    pub kind: Kind,
    pub path: PathBuf,
}

pub(super) fn poll<'a>(
    editor: &'a mut Editor,
    manifest: &Path,
    ctx: &egui::Context,
) -> Option<&'a Result<Arc<[Target]>, String>> {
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
    let targets = editor
        .activity
        .design_targets
        .get_or_insert_with(|| Targets::begin(manifest, revision));
    if let Some(result) = targets.job.as_mut().and_then(Job::poll) {
        targets.job = None;
        targets.result = Some(result);
    }
    if targets.result.is_none() {
        ctx.request_repaint_after(Duration::from_millis(50));
    }
    targets.result.as_ref()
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

fn read_targets(manifest: &Path, cancel: &AtomicBool) -> Result<Arc<[Target]>, String> {
    let project = phoxal_tooling::project::Project::open(manifest)?;
    let mut result = Vec::new();
    for path in &project.definitions {
        if cancel.load(Ordering::Acquire) {
            return Err("Project Explorer loading cancelled.".into());
        }
        if let Ok(document) = crate::resolution::read_source(path) {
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
    Ok(result.into())
}
