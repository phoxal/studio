//! Explicit Component occurrence edits in a Project batch.
pub(super) mod contact;
pub(super) mod joint;
pub(super) mod motion;
pub(super) mod mount;
pub(super) mod rigid;

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use phoxal::model::identity::{InstanceId, SourceDigest};
use phoxal_tooling::resolution::ResolvedRoot;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::cad_proof::stock;
use crate::source::{
    Edit, Include, Kind, Placement as SourcePlacement, Pose, Reference, SourceDocument,
};
use crate::{assembly::Graph, component_replacement};

pub(super) fn authoring_graph(
    root: &ResolvedRoot,
    mounts: &stock::Prepared,
) -> Result<Graph, String> {
    let graph = graph_with_frames(root, mounts)?;
    if let Some(issue) = graph.issues.first() {
        return Err(format!("{}: {issue}", root.entry.display()));
    }
    Ok(graph)
}

fn graph_with_frames(root: &ResolvedRoot, mounts: &stock::Prepared) -> Result<Graph, String> {
    root.require_valid()?;
    Ok(match mounts.frames(root)? {
        Some(frames) => Graph::build_for_exchange_with_mount_frames(root, frames),
        None => Graph::build_for_exchange(root),
    })
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Placement {
    /// Stable occurrence ID in the containing definition.
    id: String,
    /// Existing owned Component definition, relative to the Project directory.
    component: PathBuf,
    /// Position in the containing definition, in metres.
    position_m: [f64; 3],
    /// Orientation as a unit quaternion in XYZW order.
    rotation_xyzw: [f64; 4],
}

impl Placement {
    pub(super) fn into_edits(
        self,
        owner_entry: &Path,
        owner: &SourceDocument,
        target: impl FnOnce(&Path) -> Result<(PathBuf, Arc<SourceDocument>), String>,
    ) -> Result<Vec<Edit>, String> {
        let (entry, document) = target(&self.component)?;
        if document.kind() != Kind::Component || entry == owner_entry {
            return Err("Choose a different owned Component definition.".into());
        }
        let owner_directory = owner_entry
            .parent()
            .ok_or("The owner has no source directory.")?;
        let path = crate::assembly_ui::local_reference(owner_directory, &entry)?;
        place(
            owner,
            &self.id,
            Reference::Owned(path),
            Pose {
                position: self.position_m,
                rotation: self.rotation_xyzw,
            },
        )
    }
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct LibraryPlacement {
    /// Stable occurrence ID in the containing definition.
    id: String,
    /// Existing alias in the Project's exact installed Library snapshot.
    alias: String,
    /// Position in the containing definition, in metres.
    position_m: [f64; 3],
    /// Orientation as a unit quaternion in XYZW order.
    rotation_xyzw: [f64; 4],
}

impl LibraryPlacement {
    pub(super) fn into_edits(
        self,
        owner: &SourceDocument,
        target: impl FnOnce(&InstanceId) -> Result<(PathBuf, Arc<SourceDocument>), String>,
    ) -> Result<Vec<Edit>, String> {
        let alias = InstanceId::new(self.alias).map_err(|error| error.to_string())?;
        let (_, document) = target(&alias)?;
        if document.kind() != Kind::Component {
            return Err(format!(
                "The Library alias {alias} must identify a Component."
            ));
        }
        place(
            owner,
            &self.id,
            Reference::Library(alias),
            Pose {
                position: self.position_m,
                rotation: self.rotation_xyzw,
            },
        )
    }
}

fn place(
    owner: &SourceDocument,
    id: &str,
    reference: Reference,
    pose: Pose,
) -> Result<Vec<Edit>, String> {
    if !owner.can_include_components() {
        return Err("This definition cannot compose Component occurrences.".into());
    }
    let id = InstanceId::new(id).map_err(|error| error.to_string())?;
    if owner.object_element(id.as_str()).is_some() {
        return Err(format!("ID '{id}' already exists in this definition."));
    }
    Ok(crate::assembly_ui::reference_edits(
        owner,
        Include {
            id,
            reference,
            expected_uid: None,
            package_entry: None,
            label: None,
            pose,
            placement: SourcePlacement::Free,
            parameters: Default::default(),
        },
    ))
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Replacement {
    /// Stable ID of the occurrence to retain in the System.
    pub(super) id: String,
    /// Existing Component definition, relative to the Project directory.
    pub(super) component: PathBuf,
    /// Revision reviewed by the caller for the replacement source.
    #[schemars(length(min = 64, max = 64))]
    pub(super) component_if_revision: String,
}

impl Replacement {
    pub(super) fn into_edit(
        self,
        owner_entry: &Path,
        owner: &SourceDocument,
        target: impl FnOnce(&Path) -> Result<(PathBuf, Arc<SourceDocument>), String>,
    ) -> Result<(Edit, component_replacement::Target), String> {
        let revision = super::project_batch::parse_revision(&self.component_if_revision)?;
        let (entry, document) = target(&self.component)?;
        require_replacement(&document, revision)?;
        let owner_directory = owner_entry
            .parent()
            .ok_or("The owner has no source directory.")?;
        let path = crate::assembly_ui::local_reference(owner_directory, &entry)?;
        let id = InstanceId::new(self.id).map_err(|error| error.to_string())?;
        let edit = component_replacement::edit(owner, &id, Reference::Owned(path))?;
        Ok((
            edit,
            component_replacement::Target {
                path: entry,
                revision,
            },
        ))
    }
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct LibraryReplacement {
    /// Stable ID of the occurrence to retain in the System.
    pub(super) id: String,
    /// Existing Component alias in the exact installed Project snapshot.
    pub(super) alias: String,
    /// Revision reviewed by the caller for the replacement source.
    #[schemars(length(min = 64, max = 64))]
    pub(super) component_if_revision: String,
}

impl LibraryReplacement {
    pub(super) fn into_edit(
        self,
        owner: &SourceDocument,
        target: impl FnOnce(&InstanceId) -> Result<(PathBuf, Arc<SourceDocument>), String>,
    ) -> Result<(Edit, component_replacement::Target), String> {
        let revision = super::project_batch::parse_revision(&self.component_if_revision)?;
        let alias = InstanceId::new(self.alias).map_err(|error| error.to_string())?;
        let (path, document) = target(&alias)?;
        require_replacement(&document, revision)?;
        let id = InstanceId::new(self.id).map_err(|error| error.to_string())?;
        let edit = component_replacement::edit(owner, &id, Reference::Library(alias))?;
        Ok((edit, component_replacement::Target { path, revision }))
    }
}

fn require_replacement(document: &SourceDocument, revision: SourceDigest) -> Result<(), String> {
    if document.kind() != Kind::Component {
        return Err("Choose a Component definition as the replacement.".into());
    }
    if document.digest() != revision {
        return Err(format!(
            "revision_conflict: Replacement Component changed. Current document revision is {}.",
            super::revision(document)
        ));
    }
    Ok(())
}
