//! Detached in-context Component authoring and its one live history step.
mod scene_assembly;
use super::{
    Change, DocumentSession, DocumentState, DraftKey, Selection, SourceChange, new_document,
};
use crate::catalog;
use phoxal_tooling::{
    format,
    model::identity::{DefinitionUid, InstanceId, ObjectId, SourceDigest},
    project,
    resolution::{self, ResolvedRoot},
    source::{
        Definition, Edit, Include, Kind, Placement, Pose, Primary, Reference, SourceDocument,
    },
};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
};

pub struct ComponentDraft {
    pub path: PathBuf,
    pub occurrence: InstanceId,
    owner: PathBuf,
    project_revision: Option<SourceDigest>,
    recovery_key: PathBuf,
    original: Arc<SourceDocument>,
    uid: DefinitionUid,
}

#[derive(Clone)]
pub(super) struct AddedComponent {
    pub(super) path: PathBuf,
    pub(super) document: Arc<SourceDocument>,
}

pub(super) fn component_state(
    document: Arc<SourceDocument>,
    baseline: Option<String>,
) -> DocumentState {
    DocumentState {
        document,
        baseline,
        drafts: BTreeMap::new(),
        conflict: None,
        editable: true,
    }
}

impl DocumentSession {
    /// Whether an ordinary unused name can identify the new Component occurrence and folder.
    pub fn can_start_component_at(&self, owner: &Path, id: &InstanceId) -> bool {
        let Some(folder) = owner.parent() else {
            return false;
        };
        let path = folder.join(component_relative(id));
        self.files.get(owner).is_some_and(|state| {
            state.editable
                && state.document.can_include_components()
                && state.document.object_element(id.as_str()).is_none()
                && !state
                    .document
                    .definition()
                    .children()
                    .iter()
                    .any(|child| &child.id == id)
        }) && self.is_owned_new_path(&path)
            && !self.files.contains_key(&path)
            && !self.created_components.contains_key(&path)
            && path.parent().is_some_and(|parent| {
                parent
                    .symlink_metadata()
                    .is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound)
            })
    }

    /// Open a detached, writable preview of a new local definition and its occurrence.
    /// No directories, definition, or manifest changes are published by this operation.
    pub fn begin_component_draft(
        &self,
        owner: &Path,
        name: &str,
        uid: DefinitionUid,
        occurrence: InstanceId,
    ) -> Result<(DocumentSession, ComponentDraft), String> {
        self.begin_component_draft_at(owner, name, uid, occurrence, Pose::default())
    }

    /// Keep a placed object's initial pose and its new definition in a single undo step.
    pub fn begin_component_draft_at(
        &self,
        owner: &Path,
        name: &str,
        uid: DefinitionUid,
        occurrence: InstanceId,
        pose: Pose,
    ) -> Result<(DocumentSession, ComponentDraft), String> {
        if self.component_draft.is_some() {
            return Err("Finish or cancel the Component currently being created.".into());
        }
        if self.has_pending_save() {
            return Err("Recover the unfinished save before creating a Component.".into());
        }
        self.writable(owner)?;
        let state = &self.files[owner];
        if !state.document.can_include_components()
            || !state.drafts.is_empty()
            || state.conflict.is_some()
        {
            return Err(
                "Choose an editable assembly and resolve its drafts before creating a Component."
                    .into(),
            );
        }
        let name = name.trim();
        if name.is_empty() || name.chars().any(char::is_control) {
            return Err("Enter a Component name without control characters.".into());
        }
        check_disk(owner, state.baseline_source(), state.document.kind())?;
        let project = self
            .project
            .as_ref()
            .map(super::ProjectSession::current)
            .transpose()?;
        if self
            .files
            .values()
            .any(|file| file.document.header().uid.as_ref() == Some(&uid))
        {
            return Err("The Component needs a fresh definition UID.".into());
        }
        if let Some(project) = &project {
            if project.uid == uid
                || project.library.as_ref().is_some_and(|library| {
                    library.definitions.values().any(|pinned| pinned == &uid)
                })
            {
                return Err("The Component needs a fresh definition UID.".into());
            }
            for path in &project.definitions {
                if resolution::read_source(path)?.header().uid.as_ref() == Some(&uid) {
                    return Err("The Component UID already belongs to a Project definition.".into());
                }
            }
        }
        let relative = component_relative(&occurrence);
        let path = owner.parent().ok_or("No assembly folder.")?.join(&relative);
        if !self.can_start_component_at(owner, &occurrence) {
            return Err(format!(
                "Choose an unused local Component path. {} is unavailable.",
                path.display()
            ));
        }
        let definition = new_document(Kind::Component, uid.clone(), name)?;
        let original = state.document.clone();
        let label = unique_label(&original, name);
        let include = Include {
            id: occurrence.clone(),
            reference: Reference::Owned(relative),
            expected_uid: None,
            package_entry: None,
            label: Some(label),
            pose,
            placement: Placement::Free,
            parameters: BTreeMap::new(),
        };
        let mut updated = super::apply_edits(&original, &[Edit::AddInclude(include)])?;
        if matches!(original.definition(), Definition::Assembly(assembly)
            if assembly.primary.is_none() && assembly.solids.is_empty() && assembly.integration.children.is_empty())
        {
            updated = super::apply_edits(
                &updated,
                &[Edit::SetPrimary(Primary::Child(occurrence.clone()))],
            )?;
        }
        let draft = ComponentDraft {
            path: path.clone(),
            occurrence,
            owner: owner.to_path_buf(),
            project_revision: project.map(|project| project.revision),
            recovery_key: self.recovery_key().to_path_buf(),
            original,
            uid,
        };
        let mut candidate = self.clone();
        candidate.undo.clear();
        candidate.redo.clear();
        candidate.component_draft = Some(path.clone());
        candidate.created_components.insert(path.clone(), None);
        candidate
            .files
            .insert(path, component_state(definition, None));
        candidate
            .files
            .get_mut(owner)
            .expect("entered assembly")
            .document = Arc::new(updated);
        let view = candidate.resolve()?;
        draft.require_occurrence(&view)?;
        Ok((candidate, draft))
    }

    /// Admit the completed candidate as one source-history step in the original session.
    pub fn finish_component_draft(
        &mut self,
        draft: &ComponentDraft,
        candidate: &DocumentSession,
        placement: Option<phoxal_tooling::source::Attachment>,
    ) -> Result<ResolvedRoot, String> {
        if self.component_draft.is_some()
            || candidate.component_draft.as_deref() != Some(&draft.path)
            || self.recovery_key() != draft.recovery_key
            || self.entry != candidate.entry
            || self.has_pending_save()
        {
            return Err("The Component's original editing session is no longer available.".into());
        }
        let project = self
            .project
            .as_ref()
            .map(super::ProjectSession::current)
            .transpose()?;
        if project.map(|project| project.revision) != draft.project_revision {
            return Err(
                "The Project changed. Reopen the Component creation from the current assembly."
                    .into(),
            );
        }
        self.writable(&draft.owner)?;
        let parent = &self.files[&draft.owner];
        if parent.document.digest() != draft.original.digest()
            || !parent.drafts.is_empty()
            || parent.conflict.is_some()
            || !self.is_owned_new_path(&draft.path)
            || self.files.contains_key(&draft.path)
        {
            return Err("The assembly or new Component path changed while editing. Review the current source and try again.".into());
        }
        check_disk(
            &draft.owner,
            parent.baseline_source(),
            parent.document.kind(),
        )?;
        let authored = candidate
            .files
            .get(&draft.path)
            .ok_or("The draft Component is unavailable.")?;
        let edited_parent = candidate
            .files
            .get(&draft.owner)
            .ok_or("The draft assembly is unavailable.")?;
        if authored.document.kind() != Kind::Component
            || authored.document.header().uid.as_ref() != Some(&draft.uid)
            || !authored.document.issues().is_empty()
            || !authored.drafts.is_empty()
            || authored.conflict.is_some()
            || !edited_parent.drafts.is_empty()
            || edited_parent.conflict.is_some()
        {
            return Err(
                "Complete the Component's valid source and apply any field drafts first.".into(),
            );
        }
        let document = authored.document.clone();
        let object = ObjectId::new(draft.occurrence.as_str()).map_err(|error| error.to_string())?;
        let label = unique_label(&parent.document, &document.header().name);
        let mut edits = Vec::new();
        if edited_parent.document.object_name(&object) != label {
            edits.push(Edit::Rename {
                id: object.clone(),
                label,
            });
        }
        if let Some(offset) = placement {
            if offset.b.child() != Some(&draft.occurrence) {
                return Err("The placement no longer matches this Component.".into());
            }
            edits.push(Edit::AddAttachment(offset));
        }
        let assembly = if edits.is_empty() {
            edited_parent.document.clone()
        } else {
            Arc::new(super::apply_edits(&edited_parent.document, &edits)?)
        };
        let mut next = self.clone();
        next.created_components.insert(draft.path.clone(), None);
        next.files
            .insert(draft.path.clone(), component_state(document.clone(), None));
        next.files
            .get_mut(&draft.owner)
            .expect("owned assembly")
            .document = assembly.clone();
        let view = next.resolve()?;
        draft.require_occurrence(&view)?;
        next.check_containing_removal_references(&draft.owner, &assembly, None)?;
        check_disk(
            &draft.owner,
            parent.baseline_source(),
            parent.document.kind(),
        )?;
        if !next.is_owned_new_path(&draft.path) {
            return Err(
                "The new Component path changed while finishing. Inspect it and try again.".into(),
            );
        }
        let selection = Some(Selection {
            source: draft.owner.clone(),
            object,
        });
        next.undo.push(Change {
            documents: vec![SourceChange {
                path: draft.owner.clone(),
                before: draft.original.clone(),
                after: assembly,
            }],
            added_components: vec![AddedComponent {
                path: draft.path.clone(),
                document,
            }],
            before_selection: self.selection.clone(),
            after_selection: selection.clone(),
            project_transaction: false,
        });
        next.selection = selection;
        next.redo.clear();
        *self = next;
        Ok(view)
    }

    /// Place an editable assembly and its first physical part together.
    /// Both definitions use normal creation, ownership and disk conflict checks.
    /// Publish only the final graph so a failed placement leaves no empty assembly.
    pub fn finish_assembly_with_body(
        &mut self,
        draft: &ComponentDraft,
        candidate: &DocumentSession,
        name: &str,
        uid: DefinitionUid,
        populate: impl FnOnce(&mut DocumentSession, &ComponentDraft) -> Result<(), String>,
    ) -> Result<ResolvedRoot, String> {
        let mut next = self.clone();
        next.finish_component_draft(draft, candidate, None)?;
        let (mut body, part) =
            next.begin_component_draft(&draft.path, name, uid, InstanceId::new("body").unwrap())?;
        // The body now owns a destination. Its author can stage geometry before
        // the first resolution, without duplicating the component path rules.
        populate(&mut body, &part)?;
        let view = next.finish_component_draft(&part, &body, None)?;
        // The intermediate change edited only the newly added assembly.
        // Its final contents belong in the parent's original insertion.
        let body_change = next.undo.pop().expect("finished physical part");
        let placement = next.undo.last_mut().expect("finished assembly");
        placement.added_components[0].document = next.files[&draft.path].document.clone();
        placement
            .added_components
            .extend(body_change.added_components);
        next.selection = placement.after_selection.clone();
        *self = next;
        Ok(view)
    }

    pub(super) fn is_owned_new_path(&self, path: &Path) -> bool {
        resolution::absent_component_path(path)
            && path.starts_with(self.journal_owner())
            && !catalog::catalog_source(path)
            && self
                .project
                .as_ref()
                .is_none_or(|project| project::directory(path) == project.manifest.parent())
    }

    pub(super) fn check_added_component_history(
        &self,
        added: &AddedComponent,
        redo: bool,
    ) -> Result<(), String> {
        let baseline = self
            .created_components
            .get(&added.path)
            .ok_or("The created Component's history is unavailable.")?;
        match (redo, self.files.get(&added.path)) {
            (true, None) => {}
            (false, Some(state))
                if state.document.digest() == added.document.digest()
                    && state.drafts.is_empty() => {}
            _ => {
                return Err(
                    "The created Component changed. Resolve it before Undo or Redo.".into(),
                );
            }
        }
        if baseline.is_none() && !self.is_owned_new_path(&added.path) {
            return Err("The created Component path is no longer available.".into());
        }
        if self.has_pending_save() {
            return Err("Recover the unfinished save before changing Component history.".into());
        }
        check_disk(&added.path, baseline.as_deref(), Kind::Component)
    }

    pub(super) fn restore_new_component(
        &mut self,
        path: &Path,
        source: &str,
        drafts: BTreeMap<DraftKey, String>,
    ) -> Result<(), String> {
        let document = Arc::new(SourceDocument::parse(source).map_err(|error| error.to_string())?);
        if document.kind() != Kind::Component || !self.can_restore_new_component(path) {
            return Err("Recovery cannot admit an unowned new Component.".into());
        }
        self.created_components.insert(path.to_path_buf(), None);
        let mut state = component_state(document, None);
        state.drafts = drafts;
        self.files.insert(path.to_path_buf(), state);
        self.sync_ownership();
        Ok(())
    }

    pub fn can_restore_new_component(&self, path: &Path) -> bool {
        self.is_owned_new_path(path)
            && self.files.iter().any(|(owner, state)| {
                state.editable && owned_creation_reference(owner, &state.document, path)
            })
    }

    /// Saved Components removed from the active history and awaiting the next Save.
    pub fn pending_component_removals(&self) -> impl Iterator<Item = (&Path, &str)> {
        self.created_components
            .iter()
            .filter_map(|(path, baseline)| {
                if self.files.contains_key(path) {
                    return None;
                }
                Some((path.as_path(), baseline.as_deref()?))
            })
    }

    /// Restore a pending removal only when the disk Component was the exact
    /// canonical child of a restored owning assembly and that reference is gone.
    pub fn restore_component_removal(&mut self, path: &Path, baseline: &str) -> Result<(), String> {
        if !path.starts_with(self.journal_owner())
            || self
                .project
                .as_ref()
                .is_some_and(|project| project::directory(path) != project.manifest.parent())
            || catalog::catalog_source(path)
        {
            return Err("Recovery cannot remove a Component outside this package.".into());
        }
        check_disk(path, Some(baseline), Kind::Component)?;
        if SourceDocument::parse(baseline)
            .map_err(|error| error.to_string())?
            .kind()
            != Kind::Component
            || !self.files.iter().any(|(owner, state)| {
                state.editable
                    && !owned_creation_reference(owner, &state.document, path)
                    && state
                        .baseline_source()
                        .and_then(|source| SourceDocument::parse(source).ok())
                        .is_some_and(|source| owned_creation_reference(owner, &source, path))
            })
        {
            return Err(
                "Recovery cannot retract a Component without its matching restored assembly."
                    .into(),
            );
        }
        if self
            .files
            .get(path)
            .is_some_and(|file| file.is_dirty() || !file.drafts.is_empty())
        {
            return Err(
                "The Component has conflicting edits and cannot be removed by recovery.".into(),
            );
        }
        self.files.remove(path);
        self.created_components
            .insert(path.to_path_buf(), Some(baseline.to_owned()));
        Ok(())
    }

    pub(super) fn reserve_component_directories(
        &self,
        created: &mut Vec<PathBuf>,
    ) -> Result<(), String> {
        let owner = self.journal_owner();
        for (path, _) in self
            .created_components
            .iter()
            .filter(|(path, baseline)| baseline.is_none() && self.files.contains_key(*path))
        {
            if !self.is_owned_new_path(path) {
                return Err(format!(
                    "New Component path is no longer available: {}.",
                    path.display()
                ));
            }
            let mut missing = Vec::new();
            for directory in path
                .ancestors()
                .skip(1)
                .take_while(|directory| *directory != owner)
            {
                match directory.symlink_metadata() {
                    Ok(metadata)
                        if metadata.is_dir()
                            && directory.canonicalize().ok().as_deref() == Some(directory) =>
                    {
                        break;
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                        missing.push(directory)
                    }
                    _ => {
                        return Err(format!(
                            "Use an ordinary Component directory at {}.",
                            directory.display()
                        ));
                    }
                }
            }
            for directory in missing.into_iter().rev() {
                crate::save::reserve_directory(directory, created)?;
            }
        }
        Ok(())
    }

    pub(super) fn require_unreferenced_removals(
        &self,
        project: Option<&project::Project>,
        removals: &[(PathBuf, String)],
    ) -> Result<(), String> {
        if removals.is_empty() {
            return Ok(());
        }
        let removed = removals
            .iter()
            .map(|(path, _)| path)
            .collect::<std::collections::BTreeSet<_>>();
        for (path, baseline) in removals {
            check_disk(path, Some(baseline), Kind::Component)?;
            if !path.starts_with(self.journal_owner())
                || project
                    .is_some_and(|project| project::directory(path) != project.manifest.parent())
                || catalog::catalog_source(path)
            {
                return Err(format!(
                    "Component removal escaped the owning package at {}.",
                    path.display()
                ));
            }
        }
        let overlay = self.draft_overlay(false);
        let roots = project.map_or(std::slice::from_ref(&self.entry), |project| {
            project.definitions.as_slice()
        });
        for path in roots.iter().filter(|path| !removed.contains(path)) {
            let resolved = resolution::resolve_with(path, &overlay)?;
            if let Some(used) = resolved
                .definitions
                .keys()
                .find(|path| removed.contains(path))
            {
                return Err(format!(
                    "{} still uses {}. Restore that Component or remove its references first.",
                    path.display(),
                    used.display()
                ));
            }
        }
        Ok(())
    }
}

impl ComponentDraft {
    fn require_occurrence(&self, view: &ResolvedRoot) -> Result<(), String> {
        if view
            .definitions
            .get(&self.path)
            .is_some_and(|source| source.editable)
            && view.occurrences.iter().any(|occurrence| {
                occurrence.source == self.path
                    && occurrence
                        .declaration
                        .as_ref()
                        .is_some_and(|(owner, id)| owner == &self.owner && id == &self.occurrence)
            })
        {
            Ok(())
        } else {
            Err("The new Component did not resolve as an owned occurrence in the assembly.".into())
        }
    }
}

fn component_relative(id: &InstanceId) -> String {
    format!("components/{}/{}", id.as_str(), Kind::Component.entry())
}

fn owned_creation_reference(owner: &Path, document: &SourceDocument, component: &Path) -> bool {
    document.definition().children().iter().any(|child| {
        matches!(&child.reference, Reference::Owned(relative)
            if component.ends_with(component_relative(&child.id))
                && resolution::relative_reference_candidate(owner, relative).as_deref() == Some(component))
    })
}

fn unique_label(document: &SourceDocument, name: &str) -> String {
    let mut label = name.to_owned();
    let mut number = 2;
    while document
        .definition()
        .children()
        .iter()
        .any(|child| child.label.as_deref() == Some(&label))
    {
        label = format!("{name} {number}");
        number += 1;
    }
    label
}

fn check_disk(path: &Path, baseline: Option<&str>, kind: Kind) -> Result<(), String> {
    let matches = match baseline {
        Some(bytes)
            if path.canonicalize().ok().as_deref() == Some(path)
                && path
                    .symlink_metadata()
                    .is_ok_and(|metadata| metadata.is_file()) =>
        {
            resolution::read_text(path, format::MAX_BYTES)? == bytes
        }
        None => resolution::absent_definition_path(path, kind),
        _ => false,
    };
    if matches {
        Ok(())
    } else {
        Err(format!(
            "{} changed on disk. Inspect it before retrying.",
            path.display()
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn uid(bytes: u8) -> DefinitionUid {
        DefinitionUid::from_bytes([bytes; 16]).unwrap()
    }

    fn fixture(kind: Kind, registered: bool) -> (tempfile::TempDir, DocumentSession, PathBuf) {
        let directory = tempfile::tempdir().unwrap();
        let mut session =
            DocumentSession::create(directory.path(), kind, uid(101), "Assembly").unwrap();
        session.save().unwrap();
        let entry = session.entry.clone();
        if registered {
            fs::write(
                session.package.join(project::MANIFEST),
                format!(
                    "<project schema=\"1\" uid=\"{}\" name=\"Robot\" entry=\"{}\"><definition path=\"{}\"/></project>\n",
                    uid(102),
                    kind.entry(),
                    kind.entry(),
                ),
            )
            .unwrap();
            session = DocumentSession::open(&entry).unwrap();
        }
        (directory, session, entry)
    }

    #[test]
    fn component_draft_stays_detached_and_undo_redo_publish_one_owned_change() {
        let (_directory, mut live, owner) = fixture(Kind::System, true);
        let disk_before = fs::read(&owner).unwrap();
        let manifest_path = live.package.join(project::MANIFEST);
        let prior_manifest = fs::read(&manifest_path).unwrap();
        live.apply(&owner, &[Edit::RenameRoot("Working robot".into())])
            .unwrap();
        let before = live.root().digest();
        let occurrence = InstanceId::new("bracket").unwrap();

        let (discarded, draft) = live
            .begin_component_draft(&owner, "Canceled", uid(103), occurrence.clone())
            .unwrap();
        assert!(!draft.path.parent().unwrap().exists());
        assert!(live.files().get(&draft.path).is_none());
        assert!(!discarded.has_undo() && !discarded.has_redo());
        drop(discarded);
        assert_eq!(live.root().digest(), before);
        assert_eq!(fs::read(&owner).unwrap(), disk_before);

        let (mut candidate, draft) = live
            .begin_component_draft(&owner, "Bracket", uid(103), occurrence)
            .unwrap();
        assert!(
            candidate
                .apply(&owner, &[Edit::RenameRoot("Blocked".into())])
                .is_err()
        );
        for name in ["Bracket first edit", "Finished bracket"] {
            candidate
                .apply(&draft.path, &[Edit::RenameRoot(name.into())])
                .unwrap();
        }
        assert!(candidate.undo().unwrap());
        assert_eq!(
            candidate.files()[&draft.path].document.header().name,
            "Bracket first edit"
        );
        assert!(candidate.redo().unwrap());
        assert!(candidate.save().is_err());

        let view = live
            .finish_component_draft(&draft, &candidate, None)
            .unwrap();
        assert!(view.definitions.contains_key(&draft.path));
        assert_eq!(
            live.files()[&draft.path].document.header().name,
            "Finished bracket"
        );
        assert_eq!(
            live.root().definition().children()[0].label.as_deref(),
            Some("Finished bracket")
        );
        assert_eq!(fs::read(&manifest_path).unwrap(), prior_manifest);
        assert!(!draft.path.exists());

        assert!(live.undo().unwrap());
        assert_eq!(live.root().digest(), before);
        assert!(!live.files().contains_key(&draft.path));
        assert!(
            live.has_undo(),
            "The original Rename remains independently undoable."
        );
        assert!(live.redo().unwrap());
        live.save().unwrap();
        let saved_component = fs::read(&draft.path).unwrap();
        let registered_manifest = fs::read(&manifest_path).unwrap();
        assert!(
            project::Project::open(&manifest_path)
                .unwrap()
                .definitions
                .contains(&draft.path)
        );

        let targets = &[Kind::Component, Kind::System];
        live.select_project_root(&draft.path, targets).unwrap();
        live.select_project_root(&owner, targets).unwrap();

        assert!(live.undo().unwrap());
        assert_eq!(live.pending_component_removals().count(), 1);
        assert!(live.select_project_root(&draft.path, targets).is_err());
        assert_eq!(fs::read(&draft.path).unwrap(), saved_component);
        live.save().unwrap();
        assert!(!draft.path.exists());
        assert_eq!(fs::read(&manifest_path).unwrap(), prior_manifest);
        assert!(
            !project::Project::open(&manifest_path)
                .unwrap()
                .definitions
                .contains(&draft.path)
        );

        assert!(live.redo().unwrap());
        assert_eq!(
            live.files()[&draft.path].document.header().name,
            "Finished bracket"
        );
        assert_eq!(
            live.root().definition().children()[0].label.as_deref(),
            Some("Finished bracket")
        );
        live.save().unwrap();
        assert_eq!(fs::read(&draft.path).unwrap(), saved_component);
        assert_eq!(fs::read(&manifest_path).unwrap(), registered_manifest);
        assert!(
            project::Project::open(&manifest_path)
                .unwrap()
                .definitions
                .contains(&draft.path)
        );
    }

    #[test]
    fn scene_component_draft_accepts_an_ordinary_asset_folder_and_preserves_conflicts() {
        let (_directory, mut live, owner) = fixture(Kind::Scene, false);
        let (candidate, draft) = live
            .begin_component_draft(
                &owner,
                "Fixture",
                uid(104),
                InstanceId::new("fixture").unwrap(),
            )
            .unwrap();
        let folder = draft.path.parent().unwrap();
        fs::create_dir_all(folder).unwrap();
        let asset = folder.join("mesh.glb");
        fs::write(&asset, b"immutable asset").unwrap();
        fs::write(&draft.path, "intervening draft file").unwrap();
        assert!(
            live.finish_component_draft(&draft, &candidate, None)
                .is_err()
        );
        assert!(live.root().definition().children().is_empty());
        assert_eq!(
            fs::read_to_string(&draft.path).unwrap(),
            "intervening draft file"
        );
        fs::remove_file(&draft.path).unwrap();
        live.finish_component_draft(&draft, &candidate, None)
            .unwrap();
        let exported = tempfile::tempdir().unwrap();
        let destination = exported.path().join("first-save");
        let plan = live
            .plan_first_save(&destination, "Saved Scene".into(), false, false)
            .unwrap();
        let first_save = plan.commit(&mut live).unwrap();
        let copied = resolution::resolve(first_save).unwrap();
        assert!(copied.occurrences.iter().any(|occurrence| {
            occurrence.path.instances == [draft.occurrence.clone()] && occurrence.source.is_file()
        }));
        assert!(!draft.path.exists());
        let before = fs::read(&owner).unwrap();
        fs::write(&draft.path, "intervening file").unwrap();
        assert!(live.save().is_err());
        assert_eq!(fs::read(&owner).unwrap(), before);
        assert_eq!(fs::read_to_string(&draft.path).unwrap(), "intervening file");

        fs::remove_file(&draft.path).unwrap();
        live.save().unwrap();
        assert!(live.undo().unwrap());
        live.save().unwrap();
        assert!(!draft.path.exists());
        assert_eq!(fs::read(&asset).unwrap(), b"immutable asset");
    }
}
