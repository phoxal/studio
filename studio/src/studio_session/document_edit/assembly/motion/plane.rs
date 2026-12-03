//! Resolve Solid-local rays against the exact geometry of the staged authoring snapshot.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};

use phoxal::model::identity::ObjectId;
use phoxal_tooling::resolution::{self, Overlay, ResolvedRoot};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{Motion, Plan, stock};
use crate::{
    assembly::{Address, Body, Graph},
    assets::{Key, Request, measurement::SurfaceRay},
    imported::Asset,
    mechanics,
    source::{Edit, Pose, SourceDocument},
    studio_session::document_edit::{MAX_EDITS, cad_proof, project_batch},
    workbench::spatial::{SurfaceWitness, align_surface_points},
};

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(in crate::studio_session::document_edit) struct AlignPlane {
    /// Solid-local ray into the interior of the fixed planar face.
    fixed: Reference,
    /// One Solid-local ray per distinct part to move.
    #[schemars(length(min = 1, max = MAX_EDITS))]
    moving: Vec<Reference>,
    /// Signed offset in metres along the fixed face's outward normal.
    #[serde(default)]
    offset_m: f64,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Reference {
    ray: SurfaceRay,
    /// Optional owning definition revision from CAD inspection or measurement.
    #[schemars(length(min = 64, max = 64))]
    owner_if_revision: Option<String>,
    /// Optional SHA-256 of the referenced STEP input from CAD measurement.
    #[schemars(length(min = 64, max = 64))]
    asset_input_sha256: Option<String>,
}

struct Selected<'a> {
    reference: &'a Reference,
    id: ObjectId,
    body: Body,
    key: Option<Key>,
}

struct Query<'a> {
    fixed: Selected<'a>,
    moving: Vec<Selected<'a>>,
}

struct Alignment {
    fixed: SurfaceWitness<Pose>,
    moving: Vec<SurfaceWitness<[f64; 3]>>,
}

type Alignments<T> = BTreeMap<(PathBuf, usize), T>;

pub(in crate::studio_session::document_edit) struct Inputs<'a> {
    plan: Plan,
    queries: Alignments<Query<'a>>,
}

pub(in crate::studio_session::document_edit) struct Prepared {
    proof: cad_proof::Proof,
    alignments: Alignments<Alignment>,
}

impl<'a> Inputs<'a> {
    pub(in crate::studio_session::document_edit) fn capture(
        overlay: &Overlay,
        motions: &'a BTreeMap<PathBuf, Vec<Motion>>,
        mounts: &stock::Prepared,
    ) -> Result<Self, String> {
        let mut plan = Plan::default();
        let mut queries = BTreeMap::new();
        for (entry, operations) in motions {
            if !operations.iter().any(Motion::uses_plane) {
                continue;
            }
            let root = resolution::resolve_with(entry, overlay)?;
            let graph = super::super::authoring_graph(&root, mounts)?;
            if !root.root().kind().is_assembly() {
                return Err("Align to Plane requires a System or Component assembly.".into());
            }
            plan.include_motion(&root)?;
            let mut available = None;
            for (index, operation) in operations.iter().enumerate() {
                if let Motion::Plane(request) = operation {
                    let query = request
                        .capture(&root, &graph, &mut plan, &mut available)
                        .map_err(|error| format!("{}: Align to Plane: {error}", entry.display()))?;
                    queries.insert((entry.clone(), index), query);
                }
            }
        }
        Ok(Self { plan, queries })
    }

    pub(in crate::studio_session::document_edit) fn prepare(
        self,
        cancel: &AtomicBool,
    ) -> Result<Prepared, String> {
        let mut proof = self.plan.prepare(stock::Prepared::default(), cancel)?;
        let alignments = self
            .queries
            .into_iter()
            .map(|(key, query)| {
                let alignment = query
                    .pick(&proof, cancel)
                    .map_err(|error| format!("{}: Align to Plane: {error}", key.0.display()))?;
                Ok((key, alignment))
            })
            .collect::<Result<_, String>>()?;
        proof.verify_captured_inputs()?;
        proof.release_prepared_assets();
        Ok(Prepared { proof, alignments })
    }
}

impl Prepared {
    pub(in crate::studio_session::document_edit) fn verify(
        &self,
        current: &Inputs<'_>,
    ) -> Result<(), String> {
        self.proof.verify_current(&current.plan)
    }

    pub(in crate::studio_session::document_edit) fn verify_inputs(
        &self,
        saved: bool,
    ) -> Result<(), String> {
        if saved {
            self.proof.verify_saved_inputs()
        } else {
            self.proof.verify_captured_inputs()
        }
    }

    pub(super) fn edits(
        &self,
        entry: &Path,
        index: usize,
        request: &AlignPlane,
        owner: &SourceDocument,
        graph: &Graph,
    ) -> Result<Vec<Edit>, String> {
        let alignment = self
            .alignments
            .get(&(entry.to_path_buf(), index))
            .ok_or("The exact alignment references were not prepared.")?;
        let pose = |address: &Address| {
            graph
                .bodies
                .get(address)
                .map(|body| body.pose)
                .ok_or_else(|| format!("The alignment reference {address} is no longer available."))
        };
        // Local witnesses stay on their original faces when an earlier operation moves a part.
        let fixed = &alignment.fixed;
        let fixed = SurfaceWitness {
            value: mechanics::compose(pose(&fixed.body)?, fixed.value),
            body: fixed.body.clone(),
            id: fixed.id.clone(),
        };
        let moving = alignment
            .moving
            .iter()
            .map(|point| {
                Ok::<_, String>(SurfaceWitness {
                    body: point.body.clone(),
                    id: point.id.clone(),
                    value: mechanics::point(pose(&point.body)?, point.value),
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        align_surface_points(graph, owner, &fixed, &moving, request.offset_m)
    }
}

impl AlignPlane {
    fn capture<'a>(
        &'a self,
        root: &ResolvedRoot,
        graph: &Graph,
        plan: &mut Plan,
        available: &mut Option<BTreeMap<Key, Request>>,
    ) -> Result<Query<'a>, String> {
        if !(1..=MAX_EDITS).contains(&self.moving.len()) {
            return Err(format!("Choose 1 to {MAX_EDITS} moving parts."));
        }
        if !self.offset_m.is_finite() {
            return Err("Use a finite offset in metres.".into());
        }
        let fixed = self.fixed.capture(root, graph, plan, available)?;
        let mut parts = BTreeSet::from([fixed.id.clone()]);
        let mut moving = Vec::with_capacity(self.moving.len());
        for reference in &self.moving {
            let selected = reference.capture(root, graph, plan, available)?;
            if !parts.insert(selected.id.clone()) {
                return Err(format!(
                    "{} requires one reference per distinct moving part and a different fixed part.",
                    selected.body.address
                ));
            }
            moving.push(selected);
        }
        Ok(Query { fixed, moving })
    }
}

impl Reference {
    fn capture<'a>(
        &'a self,
        root: &ResolvedRoot,
        graph: &Graph,
        plan: &mut Plan,
        available: &mut Option<BTreeMap<Key, Request>>,
    ) -> Result<Selected<'a>, String> {
        let body = self.ray.body(graph)?;
        let owner = &root.definitions[&body.source].document;
        if let Some(expected) = &self.owner_if_revision
            && owner.digest() != project_batch::parse_revision(expected)?
        {
            return Err(format!(
                "revision_conflict: The definition of {} changed. Inspect the Solid again.",
                body.address
            ));
        }
        let id = match body.address.scope.first() {
            Some(child) => ObjectId::new(child.as_str()).map_err(|error| error.to_string())?,
            None => body.address.object.clone(),
        };
        Ok(Selected {
            reference: self,
            id,
            body: body.clone(),
            key: plan.include_motion_surface(root, body, available)?,
        })
    }
}

impl Query<'_> {
    fn pick(self, proof: &cad_proof::Proof, cancel: &AtomicBool) -> Result<Alignment, String> {
        let fixed = self.fixed.pick(proof, cancel, SurfaceRay::plane)?;
        let moving = self
            .moving
            .into_iter()
            .map(|selected| selected.pick(proof, cancel, SurfaceRay::point))
            .collect::<Result<_, _>>()?;
        Ok(Alignment { fixed, moving })
    }
}

impl Selected<'_> {
    fn pick<T>(
        self,
        proof: &cad_proof::Proof,
        cancel: &AtomicBool,
        pick: impl FnOnce(&SurfaceRay, &Body, Option<&Asset>, &AtomicBool) -> Result<T, String>,
    ) -> Result<SurfaceWitness<T>, String> {
        let asset = self
            .key
            .as_ref()
            .and_then(|key| proof.prepared().get(key))
            .map(AsRef::as_ref);
        if let Some(expected) = &self.reference.asset_input_sha256 {
            let matches = self
                .key
                .as_ref()
                .and_then(Key::input_path)
                .zip(asset)
                .is_some_and(|(_, asset)| {
                    super::super::super::hex(&asset.input_digest()).eq_ignore_ascii_case(expected)
                });
            if !matches {
                return Err(format!(
                    "revision_conflict: The STEP input for {} changed or is unavailable. Measure the Solid again.",
                    self.body.address
                ));
            }
        }
        let value = pick(&self.reference.ray, &self.body, asset, cancel)?;
        Ok(SurfaceWitness {
            body: self.body.address,
            id: self.id,
            value,
        })
    }
}
