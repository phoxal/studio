//! A transaction across existing definitions in one editable Project.

use super::{DocumentSession, SourceChange, apply_edits, check_project_root, editable_manifest};
use phoxal_tooling::{
    model::identity::SourceDigest,
    project::{self, Project},
    resolution::{self, Overlay},
    source::{Edit, SourceDocument},
};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
};

pub struct ProjectEdits {
    pub entry: PathBuf,
    pub expected: SourceDigest,
    pub edits: Vec<Edit>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectEditRevision {
    pub entry: PathBuf,
    pub current: SourceDigest,
    pub candidate: SourceDigest,
}

/// A detached candidate with one source-history step for all changed definitions.
pub struct ProjectEditPreview {
    pub session: DocumentSession,
    pub documents: Vec<ProjectEditRevision>,
    capture: Capture,
}

struct Capture {
    project: Project,
    baselines: BTreeMap<PathBuf, SourceDigest>,
    references: BTreeMap<PathBuf, SourceDigest>,
}

impl Capture {
    fn verify(&self) -> Result<(), String> {
        let manifest = &self.project.manifest;
        if !editable_manifest(manifest) || project::revision(manifest)? != self.project.revision {
            return Err("The Project changed during the edit. Inspect it before retrying.".into());
        }
        for (entry, baseline) in self.baselines.iter().chain(&self.references) {
            check_project_root(&self.project, entry)?;
            if project::revision(entry)? != *baseline {
                return Err(disk_conflict(entry));
            }
        }
        Ok(())
    }
}

impl ProjectEditPreview {
    /// Recheck saved bytes before admitting this candidate into a connected session.
    pub fn verify_disk(&self) -> Result<(), String> {
        self.session.require_no_pending_project_save()?;
        self.capture.verify()
    }

    /// Persist a headless candidate using the Project's ordinary atomic save journal.
    /// Callers confirm that Studio and its recovery data do not own the Project.
    pub fn save(
        &mut self,
        ensure_closed: impl FnOnce(&Path) -> Result<(), String>,
    ) -> Result<(), String> {
        let capture = &self.capture;
        capture.verify()?;
        if self
            .documents
            .iter()
            .any(|document| capture.baselines.get(&document.entry) != Some(&document.current))
            || self.session.files.iter().any(|(entry, state)| {
                !state.drafts.is_empty()
                    || state.is_dirty() && !capture.baselines.contains_key(entry)
            })
        {
            return Err("Save this Project's existing drafts through its Studio session.".into());
        }
        if self.documents.iter().any(|document| {
            self.session
                .files
                .get(&document.entry)
                .is_some_and(|state| state.document.digest() != document.candidate)
        }) {
            return Err(
                "The prepared source changed before saving. Preview the batch again.".into(),
            );
        }
        let owner = self.session.journal_owner().to_path_buf();
        let check = || {
            ensure_closed(&owner)?;
            capture.verify()
        };
        if self
            .documents
            .iter()
            .all(|document| document.current == document.candidate)
        {
            return check();
        }
        self.session.save_with_new_files_checked(Vec::new(), check)
    }
}

impl DocumentSession {
    /// Read an existing declared definition without changing the active root or admitting drafts.
    pub fn project_document(&self, entry: &Path) -> Result<Arc<SourceDocument>, String> {
        let project = self.current_project()?;
        self.require_no_pending_project_save()?;
        self.capture_project_document(&project, entry)
            .map(|(document, _)| document)
    }

    /// Resolve a declared definition against applied Project drafts without switching the view.
    pub fn resolve_project_document(
        &self,
        entry: &Path,
    ) -> Result<resolution::ResolvedRoot, String> {
        let document = self.project_document(entry)?;
        let mut overlay = self.draft_overlay(false);
        overlay.insert(entry.to_path_buf(), document);
        resolution::resolve_with(entry, &overlay)
    }

    /// Stage source edits in one combined overlay. Preparation may derive further source edits
    /// for the requested definitions using the complete staged Project context.
    pub fn preview_project_edits(
        &self,
        edits: &[ProjectEdits],
        references: &BTreeMap<PathBuf, SourceDigest>,
        prepare: impl FnOnce(&mut Overlay) -> Result<(), String>,
    ) -> Result<ProjectEditPreview, String> {
        let project = self.current_project()?;
        self.require_no_pending_project_save()?;
        if edits.is_empty() {
            return Err("Choose at least one owned definition to edit.".into());
        }
        let mut baselines = BTreeMap::new();
        let mut candidates = Overlay::new();
        let mut documents = Vec::with_capacity(edits.len());
        for request in edits {
            let entry = &request.entry;
            if baselines.contains_key(entry) {
                return Err(format!("{} requires one edit group.", entry.display()));
            }
            let (source, baseline) = self.capture_project_document(&project, entry)?;
            let current = source.digest();
            if current != request.expected {
                return Err(revision_conflict(entry, current));
            }
            let updated = apply_edits(&source, &request.edits)
                .map_err(|error| format!("{}: {error}", entry.display()))?;
            documents.push(ProjectEditRevision {
                entry: entry.clone(),
                current,
                candidate: updated.digest(),
            });
            baselines.insert(entry.clone(), baseline);
            candidates.insert(entry.clone(), Arc::new(updated));
        }

        let mut reference_baselines = BTreeMap::new();
        for (entry, expected) in references {
            let (document, saved) = self.capture_project_document(&project, entry)?;
            if document.digest() != *expected {
                return Err(revision_conflict(entry, document.digest()));
            }
            if !baselines.contains_key(entry) {
                reference_baselines.insert(entry.clone(), saved);
            }
        }

        let mut staged = self.clone();
        staged
            .project
            .as_mut()
            .expect("Admitted Project")
            .roots
            .extend(baselines.keys().cloned());
        staged.resolve_project(&project, &self.entry, None)?;
        for document in &documents {
            staged.writable(&document.entry)?;
            let current = staged.files[&document.entry].document.digest();
            if current != document.current {
                return Err(revision_conflict(&document.entry, current));
            }
        }

        let mut overlay = staged.draft_overlay(false);
        overlay.extend(
            candidates
                .iter()
                .map(|(entry, source)| (entry.clone(), source.clone())),
        );
        prepare(&mut overlay)?;
        for document in &mut documents {
            let source = overlay
                .get(&document.entry)
                .ok_or("Preparation removed a staged definition.")?;
            document.candidate = source.digest();
            candidates.insert(document.entry.clone(), source.clone());
        }
        for (entry, document) in &candidates {
            staged.check_containing_removal_references(entry, document, Some(&overlay))?;
        }
        if documents
            .iter()
            .any(|document| document.current != document.candidate)
        {
            staged.commit_documents(candidates, true);
            staged.resolve_project(&project, &self.entry, None)?;
        } else {
            staged = self.clone();
        }

        let capture = Capture {
            project,
            baselines,
            references: reference_baselines,
        };
        self.require_no_pending_project_save()?;
        capture.verify()?;
        Ok(ProjectEditPreview {
            session: staged,
            documents,
            capture,
        })
    }

    pub(super) fn check_project_history(&self, documents: &[SourceChange]) -> Result<(), String> {
        let project = self.current_project()?;
        self.require_no_pending_project_save()?;
        for document in documents {
            self.capture_project_document(&project, &document.path)?;
        }
        Ok(())
    }

    fn require_no_pending_project_save(&self) -> Result<(), String> {
        if self.has_pending_save() {
            return Err("Finish or recover the existing Project save before editing.".into());
        }
        Ok(())
    }

    fn capture_project_document(
        &self,
        project: &Project,
        entry: &Path,
    ) -> Result<(Arc<SourceDocument>, SourceDigest), String> {
        if self.created_components.contains_key(entry) && !self.files.contains_key(entry) {
            return Err("Redo the Component creation before editing this Design target.".into());
        }
        check_project_root(project, entry)?;
        let saved = resolution::read_source(entry)?;
        let baseline = saved.digest();
        if let Some(state) = self.files.get(entry) {
            if !state.drafts.is_empty() {
                return Err(format!(
                    "Apply or cancel the unapplied draft for {}.",
                    entry.display()
                ));
            }
            if state.conflict.is_some() || state.baseline_source() != Some(saved.source()) {
                return Err(disk_conflict(entry));
            }
            if state.is_dirty() && !state.editable {
                return Err(format!(
                    "{} retains a read-only source draft.",
                    entry.display()
                ));
            }
            return Ok((state.document.clone(), baseline));
        }
        Ok((saved, baseline))
    }
}

fn disk_conflict(entry: &Path) -> String {
    format!(
        "{} changed on disk. Inspect the current document before retrying.",
        entry.display()
    )
}

fn revision_conflict(entry: &Path, current: SourceDigest) -> String {
    let current: String = current
        .as_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!(
        "{} changed. Inspect the current document before retrying. Current document revision is {current}.",
        entry.display()
    )
}
