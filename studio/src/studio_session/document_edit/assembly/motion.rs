//! Revision-checked assembly placement and alignment.

pub(in crate::studio_session::document_edit) mod plane;

use std::{path::Path, sync::Arc};

use phoxal::model::identity::InstanceId;
use phoxal_tooling::resolution::{self, Overlay};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{
    assembly::Graph,
    source::{Edit, Kind, Pose, SourceDocument},
};

use super::super::cad_proof::{Plan, stock};

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(in crate::studio_session::document_edit) struct Move {
    /// Direct Component occurrence ID in the System.
    id: String,
    /// Absolute position in the System, in metres.
    position_m: [f64; 3],
    /// Absolute orientation as a unit quaternion in XYZW order.
    rotation_xyzw: [f64; 4],
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(in crate::studio_session::document_edit) struct Align {
    /// Direct occurrence whose origin stays fixed.
    fixed: String,
    /// Distinct direct occurrences whose origins move along the selected axis.
    #[schemars(length(min = 1))]
    moving: Vec<String>,
    /// Axis of the containing System.
    axis: Axis,
    /// Signed offset from the reference origin along this axis in metres.
    #[serde(default)]
    offset_m: f64,
}

#[derive(Clone, Copy, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
enum Axis {
    X,
    Y,
    Z,
}

impl Axis {
    fn index(self) -> usize {
        match self {
            Self::X => 0,
            Self::Y => 1,
            Self::Z => 2,
        }
    }
}

pub(in crate::studio_session::document_edit) enum Motion {
    Move(Move),
    Align(Align),
    Plane(plane::AlignPlane),
}

impl Motion {
    pub(in crate::studio_session::document_edit) fn uses_plane(&self) -> bool {
        matches!(self, Self::Plane(_))
    }

    fn edits(
        &self,
        owner: &SourceDocument,
        graph: &Graph,
        entry: &Path,
        index: usize,
        planes: Option<&plane::Prepared>,
    ) -> Result<Vec<Edit>, String> {
        match self {
            Self::Move(request) => {
                let id = InstanceId::new(&request.id).map_err(|error| error.to_string())?;
                let requested = Pose {
                    position: request.position_m,
                    rotation: request.rotation_xyzw,
                };
                crate::workbench::spatial::move_component_edits(
                    graph,
                    owner.definition(),
                    &[],
                    &id,
                    requested,
                )
            }
            Self::Align(request) => {
                let fixed = InstanceId::new(&request.fixed).map_err(|error| error.to_string())?;
                let moving = request
                    .moving
                    .iter()
                    .map(InstanceId::new)
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(|error| error.to_string())?;
                crate::workbench::spatial::align_component_origins(
                    graph,
                    owner,
                    &[],
                    &fixed,
                    &moving,
                    request.axis.index(),
                    request.offset_m,
                )
            }
            Self::Plane(request) => planes
                .ok_or("The exact alignment references were not prepared.")?
                .edits(entry, index, request, owner, graph),
        }
    }
}

pub(in crate::studio_session::document_edit) fn stage(
    overlay: &mut Overlay,
    entry: &Path,
    operations: &[Motion],
    plan: &mut Plan,
    mounts: &stock::Prepared,
    planes: Option<&plane::Prepared>,
) -> Result<(), String> {
    for (index, operation) in operations.iter().enumerate() {
        let root = resolution::resolve_with(entry, overlay)?;
        if !operation.uses_plane() && root.root().kind() != Kind::System {
            return Err("Move and align Component occurrences in the Project's System.".into());
        }
        let graph = super::authoring_graph(&root, mounts)?;
        let edits = operation.edits(root.root(), &graph, entry, index, planes)?;
        if edits.is_empty() {
            continue;
        }
        let mut candidate = root.root().clone();
        for edit in edits {
            candidate = candidate.apply(&edit).map_err(|error| error.to_string())?;
        }
        overlay.insert(entry.to_path_buf(), Arc::new(candidate));
    }
    let final_root = resolution::resolve_with(entry, overlay)?;
    super::authoring_graph(&final_root, mounts)?;
    plan.include_motion(&final_root)
}
