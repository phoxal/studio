//! Revision-checked creation, placement, and removal of rigid attachments.
use std::{collections::BTreeMap, path::PathBuf, sync::Arc};

use phoxal::model::identity::ObjectId;
use phoxal_tooling::resolution::{self, Overlay};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{
    assembly::Graph,
    assembly_ui, assets,
    source::{Attachment, AttachmentMethod, Edit, Endpoint, Kind, Pose, SourceDocument},
};

use super::super::cad_proof::{Plan, Proof, stock};
use super::authoring_graph;

pub(in crate::studio_session::document_edit) enum Change {
    Upsert(Upsert),
    Detach(String),
}

pub(in crate::studio_session::document_edit) enum Upsert {
    Attach(RigidAttachment),
    AlignMounts(AlignMounts),
    SetOffsets(Offsets),
}

impl Change {
    fn id(&self) -> &str {
        match self {
            Self::Upsert(Upsert::Attach(request)) => &request.id,
            Self::Upsert(Upsert::AlignMounts(request)) => &request.id,
            Self::Upsert(Upsert::SetOffsets(request)) => &request.id,
            Self::Detach(id) => id,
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
        let mut attachment = existing_attachment(owner, &self.id)?.clone();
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

fn existing_attachment<'a>(owner: &'a SourceDocument, id: &str) -> Result<&'a Attachment, String> {
    let id = ObjectId::new(id).map_err(|error| error.to_string())?;
    owner
        .definition()
        .integration()
        .and_then(|integration| integration.attachments.iter().find(|link| link.id == id))
        .ok_or_else(|| format!("No attachment named {id} exists in this definition."))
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
        let mut attachment =
            new_attachment(owner, &self.id, &self.parent, &self.attached, self.collide)?;
        if matches!(attachment.a, Endpoint::Mount { .. })
            != matches!(attachment.b, Endpoint::Mount { .. })
        {
            return Err("Use two Mount endpoints or two Solid endpoints.".into());
        }
        (attachment.frame_a, attachment.frame_b) =
            assembly_ui::rigid_frames_at_current_pose(graph, &[], &attachment.a, &attachment.b)?;
        Ok(attachment)
    }
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(in crate::studio_session::document_edit) struct AlignMounts {
    /// Stable attachment ID in the containing assembly.
    id: String,
    /// Fixed direct-child Mount, such as motor.mount:shaft-seat.
    parent: String,
    /// Moving direct-child Mount, such as hub.mount:bore.
    attached: String,
    /// Reverse the facing direction about the parent Mount's X axis.
    #[serde(default)]
    flip: bool,
    /// Twist about the parent Mount's Z axis, in degrees.
    #[serde(default)]
    twist_deg: f64,
    /// Keep contact between the attached Solids.
    #[serde(default)]
    collide: bool,
}

impl AlignMounts {
    fn resolve(&self, owner: &SourceDocument) -> Result<Attachment, String> {
        let mut attachment =
            new_attachment(owner, &self.id, &self.parent, &self.attached, self.collide)?;
        if !matches!((&attachment.a, &attachment.b), (Endpoint::Mount { child: a, .. }, Endpoint::Mount { child: b, .. }) if a != b)
        {
            return Err("Choose Mounts on different direct child Components.".into());
        }
        attachment.frame_a = assembly_ui::oriented_attachment_frame(
            Pose::default(),
            [0., 0., 1.],
            self.flip,
            self.twist_deg.to_radians(),
        )?;
        Ok(attachment)
    }
}

fn new_attachment(
    owner: &SourceDocument,
    id: &str,
    parent: &str,
    attached: &str,
    collide: bool,
) -> Result<Attachment, String> {
    if owner.kind() != Kind::System && !owner.is_composite_component() {
        return Err("Attaching occurrences requires a composite Component or System.".into());
    }
    let id = ObjectId::new(id).map_err(|error| error.to_string())?;
    if owner.object_element(id.as_str()).is_some() {
        return Err(format!("ID '{id}' already exists in this definition."));
    }
    let included_endpoint = |value: &str, field: &str| match Endpoint::parse(value) {
        Some(endpoint @ (Endpoint::Body { .. } | Endpoint::Mount { .. })) => Ok(endpoint),
        _ => Err(format!(
            "Use an included Solid or direct-child Mount for {field}, such as motor.solid:housing or motor.mount:flange."
        )),
    };
    Ok(Attachment {
        id,
        a: included_endpoint(parent, "parent")?,
        b: included_endpoint(attached, "attached")?,
        frame_a: Pose::default(),
        frame_b: Pose::default(),
        collide,
        method: AttachmentMethod::Explicit,
        geometry_a: None,
        geometry_b: None,
    })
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
            let mut stage_change = || -> Result<SourceDocument, String> {
                let root = resolution::resolve_with(entry, overlay)?;
                let owner = root.root();
                let request = match request {
                    Change::Upsert(request) => request,
                    Change::Detach(id) => {
                        let attachment = existing_attachment(owner, id)?;
                        return owner
                            .apply(&Edit::Remove(attachment.id.clone()))
                            .map_err(|error| error.to_string());
                    }
                };
                let graph = authoring_graph(&root, mounts)?;
                let mut attachment = match request {
                    Upsert::Attach(request) => request.resolve(owner, &graph),
                    Upsert::AlignMounts(request) => request.resolve(owner),
                    Upsert::SetOffsets(request) => request.resolve(owner),
                }?;
                plan.include_attachment(&root, &graph, &attachment)?;
                if let Some(proof) = proof {
                    assets::acknowledge_attachment(&graph, proof.prepared(), &[], &mut attachment)?;
                }
                let edits = match request {
                    Upsert::Attach(_) => vec![Edit::AddAttachment(attachment)],
                    Upsert::AlignMounts(_) => {
                        let mut edits = assembly_ui::align_attachment_frames(
                            &graph,
                            root.root().definition(),
                            &[],
                            [&attachment.a, &attachment.b],
                            [attachment.frame_a, attachment.frame_b],
                        )?;
                        edits.push(Edit::AddAttachment(attachment));
                        edits
                    }
                    Upsert::SetOffsets(_) => crate::mechanism_edit::attachment_edits(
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
            let source = stage_change().map_err(|error| {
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
