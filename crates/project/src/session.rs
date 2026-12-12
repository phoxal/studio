//! One mutable document owner over immutable source revisions. No world, Cargo or renderer.
mod component_draft;
mod controller;
mod project_edits;
mod rust_source;
pub use rust_source::{
    MAX_SOURCE_BYTES, RustBuffer, rust_library_file, rust_manifest, starter_rust_manifest,
};

pub use component_draft::ComponentDraft;
pub use project_edits::{ProjectEditPreview, ProjectEditRevision, ProjectEdits};

use crate::catalog;
use crate::save;
use phoxal_tooling::format;
use phoxal_tooling::model::identity::{DefinitionUid, ObjectId};
use phoxal_tooling::project::{self, Project};
use phoxal_tooling::resolution::{self, DefinitionSource, Overlay, ResolvedRoot};
use phoxal_tooling::source::{
    self, Controller, Definition, Edit, Kind, RelativeOccurrencePath, ResourceTarget,
    SourceDocument,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Selection {
    pub source: PathBuf,
    pub object: ObjectId,
}
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct DraftKey {
    pub object: Option<ObjectId>,
    pub field: String,
}
#[derive(Clone, Debug)]
pub struct DocumentState {
    pub document: Arc<SourceDocument>,
    pub drafts: BTreeMap<DraftKey, String>,
    pub conflict: Option<String>,
    pub editable: bool,
    baseline: Option<String>,
}
impl DocumentState {
    pub fn is_dirty(&self) -> bool {
        self.baseline.as_deref() != Some(self.document.source())
    }
    pub fn baseline_source(&self) -> Option<&str> {
        self.baseline.as_deref()
    }
}
#[derive(Clone)]
struct Change {
    documents: Vec<SourceChange>,
    added_component: Option<component_draft::AddedComponent>,
    before_selection: Option<Selection>,
    after_selection: Option<Selection>,
    project_transaction: bool,
}
#[derive(Clone)]
struct SourceChange {
    path: PathBuf,
    before: Arc<SourceDocument>,
    after: Arc<SourceDocument>,
}
#[derive(Clone)]
struct ProjectSession {
    independent: bool,
    manifest: PathBuf,
    uid: DefinitionUid,
    roots: BTreeSet<PathBuf>,
}
impl ProjectSession {
    fn open(root: &ResolvedRoot) -> Option<Self> {
        let path = &root.entry;
        let directory = project::directory(path)?;
        let manifest = directory.join(project::MANIFEST);
        if !root.definitions.get(path)?.editable || !editable_manifest(&manifest) {
            return None;
        }
        let project = Project::open(&manifest).ok()?;
        project.definitions.contains(path).then(|| Self {
            independent: false,
            manifest,
            uid: project.uid,
            roots: BTreeSet::from([path.clone()]),
        })
    }

    fn current(&self) -> Result<Project, String> {
        if !editable_manifest(&self.manifest) {
            return Err("The open Project must have an ordinary editable project.xml.".into());
        }
        let project = Project::open(&self.manifest)?;
        if project.uid != self.uid {
            return Err("The open Project's UID changed. Resolve the Project before saving or switching workspace targets.".into());
        }
        Ok(project)
    }
}

fn editable_manifest(manifest: &Path) -> bool {
    manifest.symlink_metadata().is_ok_and(|file| file.is_file())
        && manifest.canonicalize().ok().as_deref() == Some(manifest)
        && !catalog::catalog_source(manifest)
}

#[derive(Clone)]
pub struct DocumentSession {
    pub entry: PathBuf,
    pub package: PathBuf,
    project: Option<ProjectSession>,
    files: BTreeMap<PathBuf, DocumentState>,
    rust_buffers: BTreeMap<PathBuf, RustBuffer>,
    created_components: BTreeMap<PathBuf, Option<String>>,
    component_draft: Option<PathBuf>,
    pub selection: Option<Selection>,
    undo: Vec<Change>,
    redo: Vec<Change>,
}
#[derive(Clone, Copy)]
pub enum ConflictChoice {
    KeepDraft,
    UseDisk,
}
const OWNERSHIP_CONFLICT: &str =
    "source became linked while retaining unsaved edits; open its root or explicitly use disk";
fn update_scope(state: &mut DocumentState, editable: bool) {
    if !editable && state.editable && (state.is_dirty() || !state.drafts.is_empty()) {
        state.conflict = Some(OWNERSHIP_CONFLICT.into());
    }
    if editable && state.conflict.as_deref() == Some(OWNERSHIP_CONFLICT) {
        state.conflict = None;
    }
    state.editable = editable;
}
impl DocumentSession {
    /// Restore an explicitly accepted recovery draft; disk remains unchanged until Save.
    pub fn restore_draft(
        &mut self,
        path: &Path,
        source: &str,
        baseline: Option<String>,
        drafts: BTreeMap<DraftKey, String>,
    ) -> Result<(), String> {
        if baseline.is_none() && !self.files.contains_key(path) {
            return self.restore_new_component(path, source, drafts);
        }
        if self.files.get(path).is_some_and(|state| !state.editable) {
            let document = Arc::new(SourceDocument::parse(source).map_err(|e| e.to_string())?);
            let state = self.files.get_mut(path).unwrap();
            state.document = document;
            state.baseline = baseline;
            state.drafts = drafts;
            state.conflict = Some(OWNERSHIP_CONFLICT.into());
            return Ok(());
        }
        self.writable(path)?;
        self.replace_source(path, source)?;
        let state = self.files.get_mut(path).unwrap();
        state.baseline = baseline;
        state.drafts = drafts;
        self.refresh();
        Ok(())
    }
    pub fn clear_draft(&mut self, path: &Path, key: &DraftKey) -> Result<(), String> {
        self.writable(path)?;
        self.files.get_mut(path).unwrap().drafts.remove(key);
        Ok(())
    }
    pub fn open(path: impl AsRef<Path>) -> Result<Self, String> {
        Self::open_resolved(resolution::resolve(path)?, true)
    }

    /// Edit one definition and its owned sources using a document recovery key.
    pub fn open_independent(path: impl AsRef<Path>) -> Result<Self, String> {
        Self::open_resolved(resolution::resolve(path)?, false)
    }

    fn open_resolved(root: ResolvedRoot, project_editing: bool) -> Result<Self, String> {
        let mut project = ProjectSession::open(&root);
        if let Some(session) = &mut project {
            session.independent = !project_editing;
        }
        let mut files = BTreeMap::new();
        for (path, source) in root.definitions {
            let editable = source.editable
                && !catalog::catalog_source(&path)
                && project
                    .as_ref()
                    .is_none_or(|project| project::directory(&path) == project.manifest.parent());
            files.insert(
                path,
                DocumentState {
                    baseline: Some(source.document.write()),
                    document: source.document,
                    drafts: BTreeMap::new(),
                    conflict: None,
                    editable,
                },
            );
        }
        Ok(Self {
            entry: root.entry,
            package: root.package,
            project,
            files,
            rust_buffers: BTreeMap::new(),
            created_components: BTreeMap::new(),
            component_draft: None,
            selection: None,
            undo: Vec::new(),
            redo: Vec::new(),
        })
    }
    /// Destination is chosen by the caller; creation stays in memory until Save.
    pub fn create(
        directory: impl AsRef<Path>,
        kind: Kind,
        uid: DefinitionUid,
        name: &str,
    ) -> Result<Self, String> {
        let package = directory
            .as_ref()
            .canonicalize()
            .map_err(|e| e.to_string())?;
        if catalog::catalog_source(&package) {
            return Err("Library sources are read-only. Choose a working folder.".into());
        }
        let entry = package.join(kind.entry());
        if entry.exists() {
            return Err("root already exists; Open it instead".into());
        }
        let document = new_document(kind, uid, name)?;
        let mut files = BTreeMap::new();
        files.insert(
            entry.clone(),
            DocumentState {
                document,
                drafts: BTreeMap::new(),
                conflict: None,
                editable: true,
                baseline: None,
            },
        );
        Ok(Self {
            entry,
            package,
            project: None,
            files,
            rust_buffers: BTreeMap::new(),
            created_components: BTreeMap::new(),
            component_draft: None,
            selection: None,
            undo: Vec::new(),
            redo: Vec::new(),
        })
    }
    pub fn files(&self) -> &BTreeMap<PathBuf, DocumentState> {
        &self.files
    }
    pub fn root(&self) -> &SourceDocument {
        &self.files[&self.entry].document
    }

    /// Project membership is independent of which document owns draft recovery.
    pub fn project_manifest(&self) -> Option<&Path> {
        self.project.as_ref().map(|p| p.manifest.as_path())
    }

    pub fn workspace_owner(&self) -> &Path {
        self.project_manifest().unwrap_or(&self.entry)
    }

    /// Independent tabs have their own drafts but share the Project save journal.
    pub fn recovery_key(&self) -> &Path {
        self.project
            .as_ref()
            .filter(|project| !project.independent)
            .map_or(&self.entry, |project| project.manifest.as_path())
    }

    /// The scope of a save transaction, which can include more than the active package.
    pub fn journal_owner(&self) -> &Path {
        self.project.as_ref().map_or(&self.package, |project| {
            project.manifest.parent().expect("Project directory")
        })
    }

    /// Declared roots admitted by this Project session, including its initial definition.
    pub fn project_roots(&self) -> impl Iterator<Item = &Path> {
        self.project
            .iter()
            .flat_map(|project| project.roots.iter().map(PathBuf::as_path))
    }

    /// Switch to an eligible declared local definition while keeping the Project's edit history.
    pub fn select_project_root(
        &mut self,
        path: &Path,
        kinds: &[Kind],
    ) -> Result<ResolvedRoot, String> {
        if self.component_draft.is_some() {
            return Err(
                "Finish or cancel the in-context Component before switching targets.".into(),
            );
        }
        if self.has_pending_save() {
            return Err(
                "Finish or recover the existing Project save before switching targets.".into(),
            );
        }
        let project = self.require_project_root(path)?;
        let saved = resolution::read_source(path)?;
        let draft = self
            .files
            .get(path)
            .filter(|state| state.editable && state.is_dirty());
        let ineligible = "Choose a Project definition available in this workspace.";
        if !kinds.contains(&saved.kind())
            || draft.is_some_and(|state| !kinds.contains(&state.document.kind()))
        {
            return Err(ineligible.into());
        }
        self.refresh();
        let mut view = self.resolve_project(&project, path, Some(path))?;
        if view.entry != path || !view.definitions[&view.entry].editable {
            return Err("Choose a local definition declared by this Project.".into());
        }
        if !kinds.contains(&view.root().kind()) {
            return Err(ineligible.into());
        }
        self.project
            .as_mut()
            .expect("Admitted Project")
            .roots
            .insert(path.into());
        self.entry.clone_from(&view.entry);
        self.package.clone_from(&view.package);
        self.add_conflicts(&mut view);
        Ok(view)
    }

    /// Reestablish a declared root's write ownership before restoring its recovered drafts.
    pub fn admit_project_recovery_root(&mut self, path: &Path) -> Result<(), String> {
        let project = self.require_project_root(path)?;
        self.resolve_project(&project, &self.entry.clone(), Some(path))?;
        self.project
            .as_mut()
            .expect("Admitted Project")
            .roots
            .insert(path.into());
        Ok(())
    }

    fn require_project_root(&self, path: &Path) -> Result<Project, String> {
        if self.created_components.contains_key(path) && !self.files.contains_key(path) {
            return Err("Redo the Component creation before reopening this Component.".into());
        }
        let project = self.current_project()?;
        check_project_root(&project, path)?;
        Ok(project)
    }

    fn current_project(&self) -> Result<Project, String> {
        self.project
            .as_ref()
            .ok_or("Open an editable Project to choose one of its definitions.")?
            .current()
    }

    pub(crate) fn writable(&self, path: &Path) -> Result<(), String> {
        if self
            .component_draft
            .as_ref()
            .is_some_and(|child| child != path)
        {
            return Err("Only the new Component is editable while designing it in context.".into());
        }
        let state = self
            .files
            .get(path)
            .ok_or("source is not open in this session")?;
        if !state.editable {
            return Err(
                "linked source is read-only here; explicitly open its root to edit it".into(),
            );
        }
        if self.created_components.contains_key(path)
            && state.baseline.is_none()
            && self.is_owned_new_path(path)
        {
            return Ok(());
        }
        if !path
            .parent()
            .ok_or("missing parent")?
            .canonicalize()
            .map_err(|e| e.to_string())?
            .starts_with(self.journal_owner())
            || self
                .project
                .as_ref()
                .is_some_and(|project| project::directory(path) != project.manifest.parent())
        {
            return Err("source parent escaped its owned package".into());
        }
        if path.exists() && path.canonicalize().map_err(|e| e.to_string())? != path {
            return Err("source was replaced by a symlink; reopen ownership explicitly".into());
        }
        Ok(())
    }
    pub fn apply(&mut self, path: &Path, edits: &[Edit]) -> Result<(), String> {
        self.apply_checked(path, edits, |_| Ok(()))
    }

    /// Check a complete batch before adding it to the session's undo history.
    pub fn apply_checked(
        &mut self,
        path: &Path,
        edits: &[Edit],
        validate: impl FnOnce(&SourceDocument) -> Result<(), String>,
    ) -> Result<(), String> {
        let document = self.preview_checked(path, edits, validate)?;
        self.commit(path, Arc::new(document));
        self.sync_ownership();
        Ok(())
    }

    /// Validate a complete batch against the current in-memory source.
    pub fn preview_checked(
        &self,
        path: &Path,
        edits: &[Edit],
        validate: impl FnOnce(&SourceDocument) -> Result<(), String>,
    ) -> Result<SourceDocument, String> {
        self.writable(path)?;
        let document = apply_edits(&self.files[path].document, edits)?;
        self.check_containing_removal_references(path, &document, None)?;
        validate(&document)?;
        Ok(document)
    }
    // Protect containing relationships even when a Component is being edited independently.
    fn check_containing_removal_references(
        &self,
        path: &Path,
        next: &SourceDocument,
        candidate_overlay: Option<&Overlay>,
    ) -> Result<(), String> {
        let before = self.files[path].document.definition();
        let after = next.definition();
        let removed = before
            .integration()
            .into_iter()
            .flat_map(|integration| {
                integration
                    .requirements
                    .iter()
                    .chain(&integration.providers)
            })
            .filter(|old| {
                !after
                    .integration()
                    .into_iter()
                    .flat_map(|integration| {
                        integration
                            .requirements
                            .iter()
                            .chain(&integration.providers)
                    })
                    .any(|new| new.id == old.id)
            })
            .map(|boundary| boundary.id.clone())
            .collect::<BTreeSet<_>>();
        let removed_driver = before.integration().is_some_and(|i| i.driver.is_some())
            && !after.integration().is_some_and(|i| i.driver.is_some());
        let mut removed_computing = BTreeSet::new();
        if let (Definition::Assembly(before), Definition::Assembly(after)) = (before, after) {
            removed_computing.extend(
                before
                    .computing
                    .iter()
                    .filter(|old| !after.computing.iter().any(|new| new.id == old.id))
                    .map(|old| old.id.clone()),
            );
        }
        let removed_children = before
            .children()
            .iter()
            .filter(|old| !after.children().iter().any(|new| new.id == old.id))
            .map(|child| child.id.clone())
            .collect::<BTreeSet<_>>();
        if removed.is_empty()
            && removed_children.is_empty()
            && !removed_driver
            && removed_computing.is_empty()
        {
            return Ok(());
        }
        let single;
        let overlay = if let Some(overlay) = candidate_overlay {
            overlay
        } else {
            let mut overlay = self.draft_overlay(self.project.is_none());
            overlay.insert(path.to_path_buf(), Arc::new(next.clone()));
            single = overlay;
            &single
        };
        let mut roots = BTreeSet::from([self.entry.clone()]);
        if let Some(session) = &self.project {
            let project = session.current()?;
            roots.extend(
                session
                    .roots
                    .iter()
                    .filter(|path| project.definitions.contains(*path))
                    .cloned(),
            );
            roots.extend(project.system);
        }
        let views = roots
            .iter()
            .map(|entry| resolution::resolve_with(entry, overlay))
            .collect::<Result<Vec<_>, _>>()?;
        let mut relationships = BTreeSet::new();
        for (root, occurrence) in views.iter().flat_map(|view| {
            view.occurrences
                .iter()
                .filter(|occurrence| occurrence.source == path)
                .map(move |occurrence| (view, occurrence))
        }) {
            let scope = &occurrence.path.instances;
            for owner in root
                .occurrences
                .iter()
                .filter(|owner| scope.starts_with(&owner.path.instances))
            {
                let document = &root.definitions[&owner.source].document;
                let Definition::Assembly(assembly) = document.definition() else {
                    continue;
                };
                let integration = &assembly.integration;
                let relative = &scope[owner.path.instances.len()..];
                let refers = |target: &RelativeOccurrencePath, endpoint_removed| {
                    let mut instances = target.instances();
                    if !relative
                        .iter()
                        .all(|instance| instances.next() == Some(instance))
                    {
                        return false;
                    }
                    match instances.next() {
                        Some(child) => removed_children.contains(child),
                        None => endpoint_removed,
                    }
                };
                if let Some(host) = &integration.system_host
                    && refers(&host.component, removed_computing.contains(&host.computing))
                {
                    relationships.insert(format!(
                        "{}: System Host {}.{}",
                        owner.source.display(),
                        host.component,
                        host.computing
                    ));
                }
                for connection in &integration.connections {
                    if refers(&connection.from.owner, removed_driver)
                        || refers(&connection.to.owner, removed_driver)
                    {
                        relationships.insert(format!(
                            "{}: Connection {}",
                            owner.source.display(),
                            connection.id
                        ));
                    }
                }
                if let Some(Controller::Exports(exports)) = &integration.controller {
                    for export in exports
                        .iter()
                        .filter(|export| refers(&export.target.owner, removed_driver))
                    {
                        relationships.insert(format!(
                            "{}: Controller port {}",
                            owner.source.display(),
                            export.port
                        ));
                    }
                }
                for component in integration
                    .driver_configurations
                    .keys()
                    .filter(|component| refers(component, removed_driver))
                {
                    relationships.insert(format!(
                        "{}: Driver configuration for {component}",
                        owner.source.display()
                    ));
                }
                let refers_resource = |target: &ResourceTarget| {
                    matches!(target, ResourceTarget::Child { child, member }
                            if refers(child, removed.contains(member)))
                };
                for (kind, boundaries) in [
                    ("requirement", &integration.requirements),
                    ("provider", &integration.providers),
                ] {
                    for boundary in boundaries {
                        if refers_resource(&boundary.target) {
                            relationships.insert(format!(
                                "{}: {kind} {}",
                                owner.source.display(),
                                boundary.id
                            ));
                        }
                    }
                }
                for assignment in &integration.assignments {
                    if refers_resource(&assignment.requirement)
                        || refers_resource(&assignment.provider)
                    {
                        relationships.insert(format!(
                            "{}: assignment {} to {}",
                            owner.source.display(),
                            source::resource_target(&assignment.requirement),
                            source::resource_target(&assignment.provider)
                        ));
                    }
                }
            }
        }
        if relationships.is_empty() {
            return Ok(());
        }
        Err(format!(
            "Cannot remove an object used by a containing definition. Remove or retarget these relationships first: {}",
            relationships.into_iter().collect::<Vec<_>>().join("; ")
        ))
    }
    pub fn replace_source(&mut self, path: &Path, text: &str) -> Result<(), String> {
        self.writable(path)?;
        let document = Arc::new(SourceDocument::parse(text).map_err(|e| e.to_string())?);
        self.commit(path, document);
        self.sync_ownership();
        Ok(())
    }
    pub(crate) fn commit(&mut self, path: &Path, document: Arc<SourceDocument>) {
        self.commit_documents([(path.to_path_buf(), document)], false);
    }

    fn commit_documents(
        &mut self,
        documents: impl IntoIterator<Item = (PathBuf, Arc<SourceDocument>)>,
        project_transaction: bool,
    ) {
        let before_selection = self.selection.clone();
        let mut changes = Vec::new();
        for (path, document) in documents {
            let state = self.files.get_mut(&path).expect("Admitted document");
            if document.source() == state.document.source() {
                continue;
            }
            if self.selection.as_ref().is_some_and(|selection| {
                selection.source == path
                    && document.object_element(selection.object.as_str()).is_none()
            }) {
                self.selection = None;
            }
            let before = std::mem::replace(&mut state.document, document.clone());
            changes.push(SourceChange {
                path,
                before,
                after: document,
            });
        }
        if !changes.is_empty() {
            self.undo.push(Change {
                documents: changes,
                added_component: None,
                before_selection,
                after_selection: self.selection.clone(),
                project_transaction,
            });
            self.redo.clear();
        }
    }
    pub(crate) fn sync_ownership(&mut self) {
        if !self.entry.exists() {
            return;
        }
        if let Some(session) = &self.project {
            if let Ok(project) = session.current() {
                let _ = self.resolve_project(&project, &self.entry.clone(), None);
            }
        } else if let Ok(root) = resolution::resolve_with(&self.entry, &self.draft_overlay(true)) {
            self.merge_view(&root);
        }
    }
    pub fn set_draft(&mut self, path: &Path, key: DraftKey, text: String) -> Result<(), String> {
        self.writable(path)?;
        self.files.get_mut(path).unwrap().drafts.insert(key, text);
        Ok(())
    }
    /// Source history exists; applying it still checks the current source revision.
    pub fn has_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    /// Source history exists; applying it still checks the current source revision.
    pub fn has_redo(&self) -> bool {
        !self.redo.is_empty()
    }
    pub fn undo(&mut self) -> Result<bool, String> {
        let Some(change) = self.undo.last() else {
            return Ok(false);
        };
        self.check_history(change, false)?;
        let change = self.undo.pop().unwrap();
        if let Some(added) = &change.added_component {
            self.files.remove(&added.path);
            if let Some(project) = &mut self.project {
                project.roots.remove(&added.path);
            }
            if self.entry == added.path {
                self.entry = change.documents[0].path.clone();
                self.package = self
                    .entry
                    .parent()
                    .expect("Containing assembly directory")
                    .to_path_buf();
            }
        }
        for source in &change.documents {
            self.files.get_mut(&source.path).unwrap().document = source.before.clone();
        }
        self.selection = change.before_selection.clone();
        self.redo.push(change);
        self.sync_ownership();
        Ok(true)
    }
    pub fn redo(&mut self) -> Result<bool, String> {
        let Some(change) = self.redo.last() else {
            return Ok(false);
        };
        self.check_history(change, true)?;
        let change = self.redo.pop().unwrap();
        if let Some(added) = &change.added_component {
            let baseline = self.created_components[&added.path].clone();
            self.files.insert(
                added.path.clone(),
                component_draft::component_state(added.document.clone(), baseline),
            );
        }
        for source in &change.documents {
            self.files.get_mut(&source.path).unwrap().document = source.after.clone();
        }
        self.selection = change.after_selection.clone();
        self.undo.push(change);
        self.sync_ownership();
        Ok(true)
    }

    fn check_history(&self, change: &Change, redo: bool) -> Result<(), String> {
        if let Some(added) = &change.added_component {
            self.check_added_component_history(added, redo)?;
        }
        if change.project_transaction {
            self.check_project_history(&change.documents)?;
        }
        for source in &change.documents {
            let expected = if redo { &source.before } else { &source.after };
            if self
                .files
                .get(&source.path)
                .is_none_or(|state| state.document.source() != expected.source())
            {
                let action = if redo { "redo" } else { "undo" };
                return Err(format!("{action} conflicts with a newer source revision"));
            }
        }
        Ok(())
    }
    pub fn refresh(&mut self) {
        for (path, state) in &mut self.files {
            let disk = resolution::read_text(path, format::MAX_BYTES);
            if state.baseline.is_none() && !path.exists() {
                continue;
            }
            match disk {
                Ok(text) if state.baseline.as_deref() == Some(text.as_str()) => {}
                Ok(text) if !state.is_dirty() && state.drafts.is_empty() => {
                    match SourceDocument::parse(&text) {
                        Ok(doc) => {
                            state.document = Arc::new(doc);
                            state.baseline = Some(text);
                            state.conflict = None;
                        }
                        Err(e) => {
                            state.conflict = Some(format!(
                                "external source is malformed; last good document retained: {e}"
                            ))
                        }
                    }
                }
                Ok(_) => {
                    state.conflict = Some(
                        "disk changed while this document has unsaved source or field drafts"
                            .into(),
                    )
                }
                Err(e) => state.conflict = Some(e),
            }
        }
    }
    pub fn resolve_conflict(&mut self, path: &Path, choice: ConflictChoice) -> Result<(), String> {
        let text = if path.exists() {
            Some(resolution::read_text(path, format::MAX_BYTES)?)
        } else {
            None
        };
        let state = self.files.get_mut(path).ok_or("source is not open")?;
        match choice {
            ConflictChoice::KeepDraft => {
                if !state.editable {
                    return Err("linked source requires explicit Open Source".into());
                }
            }
            ConflictChoice::UseDisk => {
                state.document = Arc::new(
                    SourceDocument::parse(
                        text.as_deref()
                            .ok_or("source was deleted; Keep Draft explicitly restores it")?,
                    )
                    .map_err(|e| e.to_string())?,
                );
                state.drafts.clear();
            }
        }
        state.baseline = text;
        state.conflict = None;
        self.sync_ownership();
        Ok(())
    }
    /// Refresh first so cached clean dependencies cannot silently hide external edits.
    pub fn resolve(&mut self) -> Result<ResolvedRoot, String> {
        self.refresh();
        let mut result = if let Some(session) = &self.project {
            let project = session.current()?;
            self.resolve_project(&project, &self.entry.clone(), None)?
        } else {
            let result = resolution::resolve_with(&self.entry, &self.draft_overlay(false))?;
            self.merge_view(&result);
            result
        };
        self.add_conflicts(&mut result);
        Ok(result)
    }

    fn draft_overlay(&self, include_read_only: bool) -> Overlay {
        self.files
            .iter()
            .filter(|(_, state)| (include_read_only || state.editable) && state.is_dirty())
            .map(|(path, state)| (path.clone(), state.document.clone()))
            .collect()
    }

    fn add_conflicts(&self, view: &mut ResolvedRoot) {
        for (path, state) in &self.files {
            if let Some(message) = &state.conflict
                && (self.project.is_none() || view.definitions.contains_key(path))
            {
                view.diagnostics.push(resolution::Diagnostic {
                    path: path.clone(),
                    issue: state.document.issue(0, None, message),
                });
            }
        }
    }

    fn merge_source(&mut self, path: &Path, source: &DefinitionSource, editable: bool) {
        if self.created_components.contains_key(path) && !self.files.contains_key(path) {
            return;
        }
        self.files
            .entry(path.to_path_buf())
            .and_modify(|state| update_scope(state, editable))
            .or_insert_with(|| DocumentState {
                baseline: Some(source.document.write()),
                document: source.document.clone(),
                drafts: BTreeMap::new(),
                conflict: None,
                editable,
            });
    }

    fn merge_view(&mut self, root: &ResolvedRoot) {
        for (path, source) in &root.definitions {
            self.merge_source(
                path,
                source,
                source.editable && !catalog::catalog_source(path),
            );
        }
    }

    fn resolve_project(
        &mut self,
        project: &Project,
        entry: &Path,
        additional: Option<&Path>,
    ) -> Result<ResolvedRoot, String> {
        let owner = project.manifest.parent().expect("Project directory");
        // Previously revoked drafts may be reachable again after Undo restores an owned reference.
        let mut overlay = self.draft_overlay(true);
        let mut active = resolution::resolve_with(entry, &overlay)?;
        let mut sources = BTreeMap::new();
        let mut owned = BTreeSet::new();
        let mut collect = |view: &ResolvedRoot| {
            let declared = project.definitions.contains(&view.entry);
            for (path, source) in &view.definitions {
                if declared
                    && source.editable
                    && project::directory(path) == Some(owner)
                    && !catalog::catalog_source(path)
                {
                    owned.insert(path.clone());
                }
                sources
                    .entry(path.clone())
                    .or_insert_with(|| source.clone());
            }
        };
        collect(&active);
        let other_roots: BTreeSet<_> = self
            .project_roots()
            .chain(additional)
            .filter(|path| {
                *path != entry
                    && project
                        .definitions
                        .iter()
                        .any(|definition| definition == *path)
            })
            .collect();
        for path in other_roots {
            collect(&resolution::resolve_with(path, &overlay)?);
        }
        // Dirtiness remains in the shared file map after a root loses write ownership.
        let mut revoked_in_view = false;
        overlay.retain(|path, _| {
            let retained = owned.contains(path);
            revoked_in_view |= !retained && active.definitions.contains_key(path);
            retained
        });
        if revoked_in_view {
            active = resolution::resolve_with(entry, &overlay)?;
        }
        if project::revision(&project.manifest)? != project.revision {
            return Err("The Project changed while resolving its definitions. Try again.".into());
        }
        active
            .project_manifests
            .insert(project.manifest.clone(), project.revision);
        let active_declared = project.definitions.contains(&active.entry);
        for (path, source) in &mut active.definitions {
            source.editable &= active_declared && owned.contains(path);
            sources
                .entry(path.clone())
                .or_insert_with(|| source.clone());
        }
        if active.package != owner && save::pending(owner) {
            active.diagnostics.push(resolution::Diagnostic {
                path: active.entry.clone(),
                issue: active.root().issue(
                    0,
                    None,
                    "unfinished Project save; recover the save journal before admission",
                ),
            });
        }
        for (path, source) in sources {
            self.merge_source(&path, &source, owned.contains(&path));
        }
        for (path, state) in &mut self.files {
            if state.editable && !owned.contains(path) {
                update_scope(state, false);
            }
        }
        Ok(active)
    }

    /// Semantic drafts are saveable. Dependency/admission failures do not overwrite them.
    pub fn save(&mut self) -> Result<(), String> {
        self.save_with_new_files(Vec::new())
    }

    pub fn has_pending_save(&self) -> bool {
        save::pending(self.journal_owner())
    }

    /// Save authored XML and new files in the same recovery journal.
    /// The caller owns destination directories and must supply each new path once.
    pub fn save_with_new_files(
        &mut self,
        new_files: Vec<(PathBuf, Vec<u8>)>,
    ) -> Result<(), String> {
        self.save_with_new_files_checked(new_files, || Ok(()))
    }

    /// Publish an attached Behavior, its Rust package, the System edit and
    /// any Project declaration in a single save. Undo only detaches the instance.
    pub fn save_with_new_behavior(
        &mut self,
        package: &Path,
        uid: &DefinitionUid,
        name: &str,
    ) -> Result<(), String> {
        let path = package.join(Kind::Behavior.entry());
        let definition = crate::starter_behavior_definition(uid, name)?;
        let mut files = vec![(path.clone(), definition.write().into_bytes())];
        files.extend(crate::starter_behavior_rust_files(package, uid));
        self.save_with_additions(files, Some((&path, &definition)), || Ok(()))
    }

    /// Check current write ownership inside the save journal before publishing files.
    pub fn save_with_new_files_checked(
        &mut self,
        new_files: Vec<(PathBuf, Vec<u8>)>,
        check: impl FnOnce() -> Result<(), String>,
    ) -> Result<(), String> {
        self.save_with_additions(new_files, None, check)
    }

    fn save_with_additions(
        &mut self,
        new_files: Vec<(PathBuf, Vec<u8>)>,
        behavior: Option<(&Path, &SourceDocument)>,
        check: impl FnOnce() -> Result<(), String>,
    ) -> Result<(), String> {
        if self.component_draft.is_some() {
            return Err("Finish or cancel the in-context Component before saving.".into());
        }
        let mut reserved = Vec::new();
        let result = (|| {
            self.reserve_component_directories(&mut reserved)?;
            self.save_admitted(new_files, behavior, check)
        })();
        if result.is_err() && !self.has_pending_save() {
            for directory in reserved.iter().rev() {
                if directory.canonicalize().ok().as_deref() == Some(directory) {
                    let _ = std::fs::remove_dir(directory);
                }
            }
        }
        result
    }

    fn save_admitted(
        &mut self,
        new_files: Vec<(PathBuf, Vec<u8>)>,
        behavior: Option<(&Path, &SourceDocument)>,
        check: impl FnOnce() -> Result<(), String>,
    ) -> Result<(), String> {
        let removals = self
            .pending_component_removals()
            .map(|(path, baseline)| (path.to_path_buf(), baseline.to_owned()))
            .collect::<Vec<_>>();
        self.refresh();
        let project = self
            .project
            .as_ref()
            .map(ProjectSession::current)
            .transpose()?;
        if let Some(project) = &project {
            self.resolve_project(project, &self.entry.clone(), None)?;
        }
        self.require_unreferenced_removals(project.as_ref(), &removals)?;
        let mut changed = Vec::new();
        for (path, state) in &self.files {
            if state.is_dirty() {
                self.writable(path)?;
                if state.conflict.is_some() {
                    return Err(format!(
                        "{} has an unresolved external edit",
                        path.display()
                    ));
                }
                changed.push(save::FileChange {
                    path: path.clone(),
                    before: state.baseline.clone(),
                    after: state.document.write().into_bytes(),
                });
            }
        }
        let mut paths: BTreeSet<_> = changed.iter().map(|change| change.path.clone()).collect();
        let authored_count = changed.len();
        for (path, after) in new_files {
            if !paths.insert(path.clone()) || self.files.contains_key(&path) {
                return Err(format!(
                    "Repeated or authored save path: {}",
                    path.display()
                ));
            }
            if path.symlink_metadata().is_ok() {
                return Err(format!("New save path already exists: {}", path.display()));
            }
            if let Some(project) = &project
                && (project::directory(&path) != project.manifest.parent()
                    || !path
                        .parent()
                        .and_then(|parent| parent.canonicalize().ok())
                        .is_some_and(|parent| parent.starts_with(&self.package)))
            {
                return Err(format!(
                    "New save path escapes the active package: {}",
                    path.display()
                ));
            }
            changed.push(save::FileChange {
                path,
                before: None,
                after,
            });
        }
        let new_count = changed.len() - authored_count;
        changed.rotate_left(authored_count);
        for (path, file) in self.rust_buffers.iter().filter(|(_, file)| file.dirty()) {
            self.writable(&file.owner)?;
            self.validate_rust_path(&file.owner, path)?;
            if !paths.insert(path.clone()) {
                return Err(format!("Repeated source path: {}", path.display()));
            }
            changed.push(save::FileChange {
                path: path.clone(),
                before: Some(file.baseline.clone()),
                after: file.text.as_bytes().to_vec(),
            });
        }

        if let Some(project) = &project {
            let additions = self
                .created_components
                .iter()
                .filter_map(|(path, baseline)| {
                    if baseline.is_some() {
                        return None;
                    }
                    self.files
                        .get(path)
                        .map(|state| (path.as_path(), state.document.as_ref()))
                })
                .chain(behavior)
                .collect::<Vec<_>>();
            if !additions.is_empty() || !removals.is_empty() {
                let before = resolution::read_text(&project.manifest, format::MAX_BYTES)?;
                let removed = removals.iter().map(|(path, _)| path.clone()).collect();
                let after = project.with_assembly_changes(&before, &additions, &removed)?;
                changed.push(save::FileChange {
                    path: project.manifest.clone(),
                    before: Some(before),
                    after: after.into_bytes(),
                });
            }
        }
        save::transaction_with_removals(self.journal_owner(), &changed, &removals, || {
            check()?;
            if let Some(project) = &project
                && (!editable_manifest(&project.manifest)
                    || project::revision(&project.manifest)? != project.revision)
            {
                return Err(
                    "The Project changed before saving. Review its ownership and try again.".into(),
                );
            }
            if let Some(project) = &project {
                for change in &changed {
                    if change.path == project.manifest {
                        continue;
                    }
                    if project::directory(&change.path) != project.manifest.parent() {
                        return Err(format!(
                            "Source ownership changed before saving {}.",
                            change.path.display()
                        ));
                    }
                }
            }
            self.require_unreferenced_removals(project.as_ref(), &removals)?;
            Ok(())
        })?;
        for file in self.rust_buffers.values_mut().filter(|f| f.dirty()) {
            file.baseline.clone_from(&file.text);
        }
        for change in changed.into_iter().skip(new_count).take(authored_count) {
            let state = self.files.get_mut(&change.path).unwrap();
            state.baseline = Some(state.document.write());
            state.conflict = None;
        }
        for (path, baseline) in &mut self.created_components {
            *baseline = self
                .files
                .get(path)
                .and_then(|state| state.baseline.clone());
        }
        for (path, _) in removals {
            if let Some(directory) = path.parent()
                && directory.canonicalize().ok().as_deref() == Some(directory)
            {
                let _ = std::fs::remove_dir(directory);
            }
        }
        Ok(())
    }
}

fn new_document(kind: Kind, uid: DefinitionUid, name: &str) -> Result<Arc<SourceDocument>, String> {
    let text = format!(
        "<{} schema=\"{}\" uid=\"{}\" version=\"{}\" name=\"{}\"/>\n",
        kind.name(),
        source::SCHEMA_VERSION,
        uid,
        source::INITIAL_VERSION,
        format::xml::escape(name)
    );
    SourceDocument::parse(&text)
        .map(Arc::new)
        .map_err(|error| error.to_string())
}

fn check_project_root(project: &Project, path: &Path) -> Result<(), String> {
    if !project
        .definitions
        .iter()
        .any(|definition| definition == path)
        || path.canonicalize().ok().as_deref() != Some(path)
        || !path
            .symlink_metadata()
            .is_ok_and(|metadata| metadata.is_file())
        || project::directory(path) != project.manifest.parent()
        || catalog::catalog_source(path)
    {
        return Err("Choose a local definition declared by this Project.".into());
    }
    Ok(())
}

fn apply_edits(document: &SourceDocument, edits: &[Edit]) -> Result<SourceDocument, String> {
    let mut document = document.clone();
    for edit in edits {
        document = document.apply(edit).map_err(|error| error.to_string())?;
    }
    Ok(document)
}
