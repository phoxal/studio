//! Revision-checked travel edits and checks of each affected authoring occurrence.
use std::{collections::BTreeMap, path::PathBuf};

use phoxal::model::identity::ObjectId;
use phoxal_project::DocumentSession;
use phoxal_tooling::resolution::{self, Overlay, ResolvedRoot};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::super::super::cad_proof::{Plan, stock};
use super::{integrated, local_joint};
use crate::{
    mechanism_edit::{require_independent_joint, validate_joint_travel},
    source::{Definition, Edit, JointKind, SourceDocument},
};

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(in crate::studio_session::document_edit) struct SetTravel {
    /// Stable local Joint ID.
    joint: String,
    /// Replace the initial coordinate and travel limits together.
    travel: Travel,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Travel {
    Rotational {
        initial_deg: f64,
        /// Ordered lower and upper angles. Omit for unrestricted travel.
        limits_deg: Option<[f64; 2]>,
    },
    Linear {
        initial_m: f64,
        /// Ordered lower and upper positions. Omit for unrestricted travel.
        limits_m: Option<[f64; 2]>,
    },
}

impl SetTravel {
    pub(in crate::studio_session::document_edit) fn into_edit(
        self,
        document: &SourceDocument,
    ) -> Result<Edit, String> {
        let mut joint = local_joint(document, &self.joint)?;
        let (kind, initial, limits) = match self.travel {
            Travel::Rotational {
                initial_deg,
                limits_deg,
            } => (
                JointKind::Rotational,
                initial_deg.to_radians(),
                limits_deg.map(|limits| limits.map(f64::to_radians)),
            ),
            Travel::Linear {
                initial_m,
                limits_m,
            } => (JointKind::Linear, initial_m, limits_m),
        };
        if joint.kind != kind {
            return Err(format!(
                "Joint '{}' is {:?}. Use travel fields for that Joint type.",
                joint.id, joint.kind
            ));
        }
        validate_joint_travel(kind, initial, limits)?;
        joint.initial = initial;
        joint.limits = limits;
        Ok(Edit::ReplaceJoint(joint))
    }
}

/// True entries also require a check that a change in pose does not close a constraint cycle.
pub(in crate::studio_session::document_edit) type Changes =
    BTreeMap<PathBuf, BTreeMap<ObjectId, bool>>;

pub(in crate::studio_session::document_edit) fn changed(
    before: &SourceDocument,
    after: &SourceDocument,
) -> BTreeMap<ObjectId, bool> {
    let (Ok(before), Ok(after)) = (integrated(before), integrated(after)) else {
        return BTreeMap::new();
    };
    after
        .joints
        .iter()
        .filter_map(|joint| {
            let existing = before.joints.iter().find(|old| old.id == joint.id);
            let initial_changed = joint.initial != existing.map_or(0., |old| old.initial);
            let limits_changed = existing.is_some_and(|old| joint.limits != old.limits);
            (initial_changed || limits_changed).then(|| (joint.id.clone(), initial_changed))
        })
        .collect()
}

pub(in crate::studio_session::document_edit) fn affected_roots(
    session: &DocumentSession,
    overlay: &Overlay,
    changes: &Changes,
) -> Result<Vec<ResolvedRoot>, String> {
    if changes.is_empty() {
        return Ok(Vec::new());
    }
    let mut affected = Vec::new();
    for path in session.project_roots() {
        let root = resolution::resolve_with(path, overlay)?;
        if root
            .occurrences
            .iter()
            .any(|occurrence| changes.contains_key(&occurrence.source))
        {
            affected.push(root);
        }
    }
    Ok(affected)
}

pub(in crate::studio_session::document_edit) fn validate(
    root: &ResolvedRoot,
    changes: &Changes,
    mounts: &stock::Prepared,
    plan: &mut Plan,
) -> Result<(), String> {
    let graph = super::super::graph_with_frames(root, mounts)?;
    for occurrence in &root.occurrences {
        let Some(changed) = changes.get(&occurrence.source) else {
            continue;
        };
        let Definition::Assembly(component) =
            root.definitions[&occurrence.source].document.definition()
        else {
            continue;
        };
        for joint in &component.joints {
            let overrides_initial = component.parameters.iter().any(|parameter| {
                parameter.joint == joint.id && occurrence.parameters.contains_key(&parameter.name)
            });
            if changed.get(&joint.id).copied() == Some(true) && !overrides_initial {
                require_independent_joint(&graph, &occurrence.path.instances, joint).map_err(
                    |error| format!("{} · Joint {}: {error}", root.entry.display(), joint.id),
                )?;
            }
        }
    }
    graph
        .require_valid()
        .map_err(|error| format!("{}: {error}", root.entry.display()))?;
    plan.include_motion(root)
}
