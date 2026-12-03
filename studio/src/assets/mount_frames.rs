//! Evaluate saved CAD anchors once per exact Solid definition.

use crate::{
    assembly::{Graph, MountFrames},
    resolution::{ResolvedMount, ResolvedRoot},
    source::{CadBase, Definition, Geometry, Mount, MountPlacement, Pose, SourceDocument},
};
use phoxal::model::identity::{ObjectId, SourceDigest};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::atomic::{AtomicBool, Ordering},
};

use super::{
    cad_model,
    step::{MAX_STOCK_ANCHORS, StockAnchor, StockAnchorMiss, stock_anchors},
};

#[derive(Default)]
pub(super) struct Requests {
    initial: MountFrames,
    solids: Vec<SolidRequest>,
}

struct SolidRequest {
    revision: SourceDigest,
    model: String,
    base: ObjectId,
    size: [f64; 3],
    mounts: Vec<AnchorRequest>,
}

struct AnchorRequest {
    id: ObjectId,
    anchor: StockAnchor,
    offset_m: f64,
    rotation: [f64; 4],
}

impl Requests {
    pub(super) fn capture(root: &ResolvedRoot) -> Self {
        let mut requests = Self::default();
        for source in root.definitions.values() {
            if let Definition::Assembly(assembly) = source.document.definition() {
                requests.include(&source.document, &assembly.mounts);
            }
        }
        requests
    }

    fn include(&mut self, document: &SourceDocument, mounts: &[Mount]) {
        let Definition::Assembly(assembly) = document.definition() else {
            return;
        };
        let revision = document.digest();
        let mut solids = BTreeMap::<&ObjectId, SolidRequest>::new();
        for mount in mounts {
            let MountPlacement::StockFace {
                base,
                side,
                anchor_m,
                offset_m,
                rotation,
            } = &mount.placement
            else {
                continue;
            };
            let cad = assembly
                .solids
                .iter()
                .find(|solid| solid.id == mount.body)
                .and_then(|solid| match &solid.geometry {
                    Geometry::Cad(cad) => Some(cad),
                    _ => None,
                });
            let Some((cad, size)) = cad.and_then(|cad| match &cad.base {
                CadBase::Box { id, size } if id == base => Some((cad, *size)),
                _ => None,
            }) else {
                self.initial.record(
                        revision,
                        mount.id.clone(),
                        Err(format!(
                            "CAD Box base {base} is unavailable on Solid {}. Choose a replacement face.",
                            mount.body
                        )),
                    );
                continue;
            };
            let solid = solids.entry(&mount.body).or_insert_with(|| SolidRequest {
                revision,
                model: cad_model(cad),
                base: base.clone(),
                size,
                mounts: Vec::new(),
            });
            solid.mounts.push(AnchorRequest {
                id: mount.id.clone(),
                anchor: StockAnchor {
                    side: *side,
                    tangent_m: *anchor_m,
                },
                offset_m: *offset_m,
                rotation: *rotation,
            });
        }
        self.solids.extend(solids.into_values());
    }

    pub(super) fn prepare(self, cancel: &AtomicBool) -> Result<MountFrames, String> {
        let mut frames = self.initial;
        for solid in self.solids {
            for batch in solid.mounts.chunks(MAX_STOCK_ANCHORS) {
                if cancel.load(Ordering::Acquire) {
                    return Err("CAD Mount preparation cancelled.".into());
                }
                let anchors = batch.iter().map(|mount| mount.anchor).collect::<Vec<_>>();
                match stock_anchors(&solid.model, &solid.base, solid.size, &anchors, cancel) {
                    Ok(results) => {
                        for (mount, result) in batch.iter().zip(results) {
                            let pose = result
                                .map_err(|reason| anchor_error(&solid.base, mount.anchor, reason))
                                .and_then(|point| mount.pose(point));
                            frames.record(solid.revision, mount.id.clone(), pose);
                        }
                    }
                    Err(error) => {
                        for mount in batch {
                            frames.record(solid.revision, mount.id.clone(), Err(error.clone()));
                        }
                    }
                }
            }
        }
        Ok(frames)
    }
}

impl AnchorRequest {
    fn pose(&self, point: [f64; 3]) -> Result<Pose, String> {
        let normal = self.anchor.side.vector();
        let position = core::array::from_fn(|axis| point[axis] + normal[axis] * self.offset_m);
        if !position.into_iter().all(f64::is_finite) {
            return Err("The CAD Mount offset exceeds the finite coordinate range.".into());
        }
        Ok(Pose {
            position,
            rotation: self.rotation,
        })
    }
}

fn anchor_error(base: &ObjectId, anchor: StockAnchor, reason: StockAnchorMiss) -> String {
    let reason = match reason {
        StockAnchorMiss::WrongBase => "is no longer the CAD base",
        StockAnchorMiss::MissingFace => "was removed",
        StockAnchorMiss::SplitFace => "was split",
        StockAnchorMiss::OutsideTrim => "does not contain the anchor",
        StockAnchorMiss::Boundary => "has the anchor on a face boundary",
    };
    format!(
        "CAD face {base}/{} {reason}. Choose a replacement face or anchor.",
        anchor.side.name()
    )
}

pub(crate) fn prepare(root: &ResolvedRoot, cancel: &AtomicBool) -> Result<MountFrames, String> {
    Requests::capture(root).prepare(cancel)
}

pub(super) fn sources(root: &ResolvedRoot) -> BTreeSet<SourceDigest> {
    root.definitions
        .values()
        .filter_map(|source| {
            let Definition::Assembly(assembly) = source.document.definition() else {
                return None;
            };
            assembly
                .mounts
                .iter()
                .any(|mount| matches!(mount.placement, MountPlacement::StockFace { .. }))
                .then(|| source.document.digest())
        })
        .collect()
}

pub(crate) fn validate_document_mount(
    document: &SourceDocument,
    mount: &Mount,
    cancel: &AtomicBool,
) -> Result<Pose, String> {
    let mut requests = Requests::default();
    requests.include(document, std::slice::from_ref(mount));
    requests.prepare(cancel)?.pose(&ResolvedMount {
        scope: Vec::new(),
        body: mount.body.clone(),
        id: mount.id.clone(),
        revision: document.digest(),
        placement: mount.placement.clone(),
    })
}

pub(crate) fn graph(root: &ResolvedRoot, cancel: &AtomicBool) -> Result<Graph, String> {
    Ok(Graph::build_with_mount_frames(
        root,
        &prepare(root, cancel)?,
    ))
}

pub(crate) fn exchange_graph(root: &ResolvedRoot, cancel: &AtomicBool) -> Result<Graph, String> {
    Ok(Graph::build_for_exchange_with_mount_frames(
        root,
        &prepare(root, cancel)?,
    ))
}

/// A placement preview may change unrelated XML within a Component.
/// Carry evidence forward only for an identical Mount and identical Solid geometry.
pub(crate) fn for_preview(
    frames: &MountFrames,
    original: &ResolvedRoot,
    candidate: &ResolvedRoot,
) -> MountFrames {
    let mut prepared = frames.clone();
    for (path, current) in &candidate.definitions {
        let Some(previous) = original.definitions.get(path) else {
            continue;
        };
        let old_revision = previous.document.digest();
        let new_revision = current.document.digest();
        if old_revision == new_revision {
            continue;
        }
        let (Definition::Assembly(old), Definition::Assembly(new)) = (
            previous.document.definition(),
            current.document.definition(),
        ) else {
            continue;
        };
        for mount in &new.mounts {
            if !matches!(mount.placement, MountPlacement::StockFace { .. })
                || !old.mounts.contains(mount)
            {
                continue;
            }
            let before = old.solids.iter().find(|solid| solid.id == mount.body);
            let after = new.solids.iter().find(|solid| solid.id == mount.body);
            if !before
                .zip(after)
                .is_some_and(|(a, b)| a.geometry == b.geometry)
            {
                continue;
            }
            let pose = frames.pose(&ResolvedMount {
                scope: Vec::new(),
                body: mount.body.clone(),
                id: mount.id.clone(),
                revision: old_revision,
                placement: mount.placement.clone(),
            });
            prepared.record(new_revision, mount.id.clone(), pose);
        }
    }
    prepared
}
