//! Exact linked Mount evidence for the source overlay used by a grouped edit.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::atomic::AtomicBool,
};

use phoxal::model::identity::{ObjectId, SourceDigest};

use super::edited_cad_solids;
pub(in crate::studio_session::document_edit) use super::needs_shared_cad_baseline;
use crate::{
    assembly::{Graph, MountFrames},
    assets::mount_frames,
    resolution::ResolvedRoot,
    source::{Definition, Edit, MountPlacement, ProgramSetting, SourceDocument},
};

#[derive(Default)]
pub(in crate::studio_session::document_edit) struct Inputs {
    roots: BTreeMap<PathBuf, ResolvedRoot>,
}

#[derive(Default)]
pub(in crate::studio_session::document_edit) struct Prepared {
    roots: BTreeMap<PathBuf, Capture>,
}

struct Capture {
    revisions: BTreeMap<PathBuf, SourceDigest>,
    frames: MountFrames,
}

impl Inputs {
    pub(in crate::studio_session::document_edit) fn capture(&mut self, root: ResolvedRoot) {
        if !stock_revisions(&root).is_empty() {
            self.roots.insert(root.entry.clone(), root);
        }
    }

    pub(in crate::studio_session::document_edit) fn is_empty(&self) -> bool {
        self.roots.is_empty()
    }

    pub(in crate::studio_session::document_edit) fn prepare(
        self,
        cancel: &AtomicBool,
    ) -> Result<Prepared, String> {
        let roots = self
            .roots
            .into_iter()
            .map(|(entry, root)| {
                let frames = mount_frames::prepare(&root, cancel)?;
                Ok((
                    entry,
                    Capture {
                        revisions: stock_revisions(&root),
                        frames,
                    },
                ))
            })
            .collect::<Result<_, String>>()?;
        Ok(Prepared { roots })
    }
}

impl Prepared {
    pub(in crate::studio_session::document_edit) fn frames(
        &self,
        root: &ResolvedRoot,
    ) -> Result<Option<&MountFrames>, String> {
        let revisions = stock_revisions(root);
        match self.roots.get(&root.entry) {
            Some(capture) if capture.revisions == revisions => Ok(Some(&capture.frames)),
            None if revisions.is_empty() => Ok(None),
            _ => Err(format!(
                "{}: CAD Mount source changed. Preview the batch again.",
                root.entry.display()
            )),
        }
    }

    /// Admit each named source edit and the current graph for placement and measured settings.
    pub(in crate::studio_session::document_edit) fn validate(
        &self,
        root: &ResolvedRoot,
        edits: &[Edit],
        previous: Option<&SourceDocument>,
    ) -> Result<bool, String> {
        let Some(frames) = self.frames(root)? else {
            return Ok(false);
        };
        let Definition::Assembly(assembly) = root.root().definition() else {
            return Ok(false);
        };
        let mut names = BTreeSet::<&ObjectId>::new();
        let solids = edited_cad_solids(&root.entry, previous, root.root(), edits)?;
        names.extend(
            assembly
                .mounts
                .iter()
                .filter(|mount| solids.contains(&mount.body))
                .map(|mount| &mount.id),
        );
        for edit in edits {
            match edit {
                Edit::SetMount(mount) => {
                    names.insert(&mount.id);
                }
                Edit::SetMountExport(export) => {
                    names.insert(&export.id);
                }
                _ => {}
            }
        }
        for id in names {
            let mount = root.mount(&[], id)?;
            frames
                .pose(&mount)
                .map_err(|error| format!("{}: Mount {id}: {error}", root.entry.display()))?;
        }
        if edits.iter().any(graph_edit) {
            Graph::build_for_exchange_with_mount_frames(root, frames).require_valid()?;
        }
        Ok(true)
    }
}

pub(in crate::studio_session::document_edit) fn interested(edits: &[Edit]) -> bool {
    needs_shared_cad_baseline(edits)
        || edits.iter().any(|edit| {
            matches!(
                edit,
                Edit::SetMount(_)
                    | Edit::SetMountExport(_)
                    | Edit::AddJoint(_)
                    | Edit::SetCadParameter { .. }
                    | Edit::AddCadHole { .. }
                    | Edit::AddCadRepetition { .. }
                    | Edit::SetCadRepetition { .. }
                    | Edit::AddCadEdgeTreatment { .. }
                    | Edit::AddCadShell { .. }
                    | Edit::AddCadBooleanSweep { .. }
                    | Edit::SetCadSweepOperation { .. }
                    | Edit::SetCadSweepProfile { .. }
                    | Edit::SetCadFeatureSuppressed { .. }
                    | Edit::RemoveCadFeature { .. }
                    | Edit::SetCadFeatureLengths { .. }
            ) || graph_edit(edit)
        })
}

fn graph_edit(edit: &Edit) -> bool {
    matches!(
        edit,
        Edit::AddInclude(_)
            | Edit::ReplaceInclude(_)
            | Edit::SetProgramSetting {
                value: Some(ProgramSetting::Design(_)),
                ..
            }
    )
}

fn stock_revisions(root: &ResolvedRoot) -> BTreeMap<PathBuf, SourceDigest> {
    root.definitions
        .iter()
        .filter_map(|(path, source)| {
            let Definition::Assembly(assembly) = source.document.definition() else {
                return None;
            };
            assembly
                .mounts
                .iter()
                .any(|mount| matches!(mount.placement, MountPlacement::StockFace { .. }))
                .then(|| (path.clone(), source.document.digest()))
        })
        .collect()
}
