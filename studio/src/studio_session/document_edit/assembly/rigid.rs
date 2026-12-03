//! Revision-checked creation and placement of rigid attachments.
use std::{collections::BTreeMap, path::PathBuf, sync::Arc};

use phoxal::model::identity::ObjectId;
use phoxal_tooling::resolution::{self, Overlay};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{
    assembly::Graph,
    assets,
    source::{Attachment, AttachmentMethod, Edit, Endpoint, Kind, Pose, SourceDocument},
};

use super::super::cad_proof::{Plan, Proof, stock};
use super::authoring_graph;

pub(in crate::studio_session::document_edit) enum Change {
    Attach(RigidAttachment),
    SetOffsets(Offsets),
}

impl Change {
    fn id(&self) -> &str {
        match self {
            Self::Attach(request) => &request.id,
            Self::SetOffsets(request) => &request.id,
        }
    }

    fn resolve(&self, owner: &SourceDocument, graph: &Graph) -> Result<Attachment, String> {
        match self {
            Self::Attach(request) => request.resolve(owner, graph),
            Self::SetOffsets(request) => request.resolve(owner),
        }
    }
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(in crate::studio_session::document_edit) struct Offsets {
    /// Existing attachment ID local to the definition being edited.
    id: String,
    /// New offset from the parent Solid or Mount. Omit to keep its offset.
    parent_offset: Option<Offset>,
    /// New offset from the attached Solid or Mount. Omit to keep its offset.
    attached_offset: Option<Offset>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Offset {
    /// Position relative to the endpoint, in metres.
    position_m: [f64; 3],
    /// Orientation relative to the endpoint as a unit quaternion in XYZW order.
    rotation_xyzw: [f64; 4],
}

impl Offset {
    fn pose(&self) -> Result<Pose, String> {
        let norm = self
            .rotation_xyzw
            .iter()
            .map(|value| value * value)
            .sum::<f64>();
        if !self.position_m.iter().all(|value| value.is_finite())
            || !norm.is_finite()
            || (norm - 1.).abs() > 1e-9
        {
            return Err("Use a finite offset and a unit quaternion in XYZW order.".into());
        }
        Ok(Pose {
            position: self.position_m,
            rotation: self.rotation_xyzw.map(|value| value / norm.sqrt()),
        })
    }
}

impl Offsets {
    fn resolve(&self, owner: &SourceDocument) -> Result<Attachment, String> {
        let id = ObjectId::new(&self.id).map_err(|error| error.to_string())?;
        let mut attachment = owner
            .definition()
            .integration()
            .and_then(|integration| {
                integration
                    .attachments
                    .iter()
                    .find(|attachment| attachment.id == id)
            })
            .cloned()
            .ok_or_else(|| format!("No attachment named {id} exists in this definition."))?;
        if self.parent_offset.is_none() && self.attached_offset.is_none() {
            return Err("Supply a parent_offset, an attached_offset, or both.".into());
        }
        if let Some(parent) = &self.parent_offset {
            attachment.frame_a = parent.pose()?;
        }
        if let Some(attached) = &self.attached_offset {
            attachment.frame_b = attached.pose()?;
        }
        Ok(attachment)
    }
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(in crate::studio_session::document_edit) struct RigidAttachment {
    /// Stable attachment ID in the containing assembly.
    id: String,
    /// Parent included Solid or direct-child Mount, such as chassis.solid:base or chassis.mount:socket.
    parent: String,
    /// Attached endpoint of the same kind, such as motor.solid:housing or motor.mount:flange.
    attached: String,
    /// Keep contact between the attached Solids.
    #[serde(default)]
    collide: bool,
}

impl RigidAttachment {
    pub(in crate::studio_session::document_edit) fn resolve(
        &self,
        owner: &SourceDocument,
        graph: &Graph,
    ) -> Result<Attachment, String> {
        if owner.kind() != Kind::System && !owner.is_composite_component() {
            return Err("Attaching occurrences requires a composite Component or System.".into());
        }
        let id = ObjectId::new(&self.id).map_err(|error| error.to_string())?;
        if owner.object_element(id.as_str()).is_some() {
            return Err(format!("ID '{id}' already exists in this definition."));
        }
        let included_endpoint = |value: &str, field: &str| match Endpoint::parse(value) {
            Some(endpoint @ (Endpoint::Body { .. } | Endpoint::Mount { .. })) => Ok(endpoint),
            _ => Err(format!(
                "Use an included Solid or direct-child Mount for {field}, such as motor.solid:housing or motor.mount:flange."
            )),
        };
        let a = included_endpoint(&self.parent, "parent")?;
        let b = included_endpoint(&self.attached, "attached")?;
        if matches!(a, Endpoint::Mount { .. }) != matches!(b, Endpoint::Mount { .. }) {
            return Err("Use two Mount endpoints or two Solid endpoints.".into());
        }
        let (frame_a, frame_b) =
            crate::assembly_ui::rigid_frames_at_current_pose(graph, &[], &a, &b)?;
        Ok(Attachment {
            id,
            a,
            b,
            frame_a,
            frame_b,
            collide: self.collide,
            method: AttachmentMethod::Explicit,
            geometry_a: None,
            geometry_b: None,
        })
    }
}

/// Derive each connection from the staged assembly, including its preceding edits.
pub(in crate::studio_session::document_edit) fn stage(
    overlay: &mut Overlay,
    attachments: &BTreeMap<PathBuf, Vec<Change>>,
    plan: &mut Plan,
    mounts: &stock::Prepared,
    proof: Option<&Proof>,
) -> Result<(), String> {
    for (entry, requests) in attachments {
        for request in requests {
            let mut attach = || -> Result<SourceDocument, String> {
                let root = resolution::resolve_with(entry, overlay)?;
                let graph = authoring_graph(&root, mounts)?;
                let mut attachment = request.resolve(root.root(), &graph)?;
                plan.include_attachment(&root, &graph, &attachment)?;
                if let Some(proof) = proof {
                    assets::acknowledge_attachment(&graph, proof.prepared(), &[], &mut attachment)?;
                }
                let edits = match request {
                    Change::Attach(_) => vec![Edit::AddAttachment(attachment)],
                    Change::SetOffsets(_) => crate::mechanism_edit::attachment_edits(
                        &graph,
                        root.root().definition(),
                        &[],
                        attachment,
                    )?,
                };
                let mut candidate = root.root().clone();
                for edit in edits {
                    candidate = candidate.apply(&edit).map_err(|error| error.to_string())?;
                }
                Ok(candidate)
            };
            let source = attach().map_err(|error| {
                format!("{} attachment {}: {error}", entry.display(), request.id())
            })?;
            overlay.insert(entry.clone(), Arc::new(source));
        }
    }
    for entry in attachments.keys() {
        let root = resolution::resolve_with(entry, overlay)?;
        authoring_graph(&root, mounts)?;
    }
    Ok(())
}
