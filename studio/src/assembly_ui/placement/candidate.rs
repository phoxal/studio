//! Prepare a tentative occurrence without editing the active document.

use std::{
    collections::BTreeMap,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

use phoxal::model::identity::InstanceId;
use sha2::{Digest, Sha256};

use crate::{
    assembly::{Graph, child_scope},
    assets::{self, Prepared},
    resolution::ResolvedRoot,
    source::{Kind, Pose},
};

#[derive(Clone)]
pub(super) struct Candidate {
    pub(super) graph: Graph,
    pub(super) assets: Prepared,
    child: Vec<InstanceId>,
}

impl Candidate {
    pub(super) fn prepare(
        root: &ResolvedRoot,
        scope: &[InstanceId],
        child: &InstanceId,
        mut ready: Prepared,
        cancel: &AtomicBool,
    ) -> Result<Self, String> {
        check_cancelled(cancel)?;
        root.require_valid()?;
        let owner = root
            .occurrences
            .iter()
            .find(|owner| owner.path.instances == scope)
            .filter(|owner| {
                let kind = root.definitions[&owner.source].document.kind();
                kind.is_assembly() || kind.is_world()
            })
            .ok_or("The placement has no resolved destination.")?;
        let scene = root.definitions[&owner.source].document.kind().is_world();
        let graph = Graph::build_for_exchange(root);
        graph.require_attachment_frames()?;
        let child_scope = child_scope(scope, child);
        if graph.constraints.iter().any(|constraint| {
            constraint.a.scope.starts_with(&child_scope)
                != constraint.b.scope.starts_with(&child_scope)
        }) {
            return Err("The staged occurrence already has an external connection.".into());
        }
        let has_child = root.occurrences.iter().any(|occurrence| {
            occurrence.path.instances == child_scope
                && occurrence
                    .declaration
                    .as_ref()
                    .is_some_and(|(source, id)| source == &owner.source && id == child)
                && (scene
                    || root.definitions[&occurrence.source].document.kind() == Kind::Component)
        });
        if !has_child {
            return Err("The staged occurrence is missing from its destination.".into());
        }

        let mut requests = assets::requests(root);
        for body in graph.bodies.values() {
            if body.solid.geometry.requires_preparation()
                && assets::key(&body.source, &body.solid.geometry)
                    .is_none_or(|key| !requests.contains_key(&key))
            {
                return Err(format!(
                    "The geometry of Solid {} is unavailable.",
                    body.address
                ));
            }
        }
        ready.retain(|key, _| requests.remove(key).is_some());
        let (prepared, errors) = assets::prepare(requests, cancel)?;
        if !errors.is_empty() {
            return Err(errors.join("\n"));
        }
        ready.extend(prepared);
        let bytes = ready.values().fold(0usize, |total, asset| {
            total.saturating_add(asset.retained_bytes())
        });
        if bytes > assets::MAX_PREPARED_BYTES {
            return Err("Placement geometry exceeds the 256 MiB prepared bound.".into());
        }
        verify_files(&ready, cancel)?;
        Ok(Self {
            graph,
            assets: ready,
            child: child_scope,
        })
    }

    /// Rebuild the candidate at a temporary pose for visual review.
    pub(super) fn preview_at(&self, root: &ResolvedRoot, pose: Pose) -> Result<Graph, String> {
        let mut root = root.clone();
        let declaration = root
            .occurrences
            .iter()
            .find(|child| child.path.instances == self.child)
            .and_then(|child| child.declaration.clone())
            .ok_or("The staged occurrence is no longer in the destination.")?;
        let pose = check_pose(pose)?;
        // The Include belongs to its definition, so every use shows the same local draft pose.
        for occurrence in &mut root.occurrences {
            if occurrence.declaration.as_ref() == Some(&declaration) {
                occurrence.pose = pose;
            }
        }
        self.preview_graph(&root)
    }

    pub(super) fn preview_graph(&self, root: &ResolvedRoot) -> Result<Graph, String> {
        root.require_valid()?;
        let graph = Graph::build_for_exchange(root);
        if !graph.placements.contains_key(&self.child) {
            return Err("The staged occurrence is no longer in the destination.".into());
        }
        graph.require_attachment_frames()?;
        Ok(graph)
    }

    /// Verify that the staged references still point at the admitted geometry bytes.
    pub(super) fn verify_inputs(
        &self,
        root: &ResolvedRoot,
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        check_cancelled(cancel)?;
        if self.assets.keys().ne(assets::requests(root).keys()) {
            return Err(
                "Placement geometry references changed. Review the placement again.".into(),
            );
        }
        verify_files(&self.assets, cancel)
    }
}

fn check_pose(pose: Pose) -> Result<Pose, String> {
    let length = pose.rotation.iter().map(|value| value * value).sum::<f64>();
    if pose.position.into_iter().all(f64::is_finite) && (length - 1.).abs() <= 1e-9 {
        Ok(pose)
    } else {
        Err("Choose a finite placement and a unit orientation.".into())
    }
}

fn verify_files(assets: &Prepared, cancel: &AtomicBool) -> Result<(), String> {
    let mut paths = BTreeMap::<&Path, [u8; 32]>::new();
    for (key, asset) in assets {
        if let Some(path) = key.input_path() {
            let digest = asset.input_digest();
            if paths.insert(path, digest).is_some_and(|old| old != digest) {
                return Err(changed_file(path));
            }
        }
    }
    let mut remaining = assets::MAX_PREPARED_BYTES;
    for (path, digest) in paths {
        check_cancelled(cancel)?;
        if path.canonicalize().ok().as_deref() != Some(path) {
            return Err(changed_file(path));
        }
        let bytes = crate::file_io::read(path, remaining.min(crate::imported::MAX_SOURCE_BYTES))
            .map_err(|error| {
                format!(
                    "Could not verify placement geometry {}: {error}",
                    path.display()
                )
            })?;
        remaining -= bytes.len();
        if <[u8; 32]>::from(Sha256::digest(&bytes)) != digest {
            return Err(changed_file(path));
        }
    }
    check_cancelled(cancel)
}

fn changed_file(path: &Path) -> String {
    format!(
        "Placement geometry {} changed. Review the placement again.",
        path.display()
    )
}

fn check_cancelled(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Acquire) {
        return Err("Placement preparation cancelled.".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use phoxal::model::identity::DefinitionUid;

    #[test]
    fn a_local_pose_previews_in_every_occurrence_of_a_rotated_shared_owner() {
        let directory = tempfile::tempdir().unwrap();
        let put = |path: &str, kind: &str, identity, contents: &str| {
            let path = directory.path().join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            let uid = DefinitionUid::from_bytes([identity; 16]).unwrap();
            std::fs::write(
                &path,
                format!("<{kind} schema=\"1\" uid=\"{uid}\">{contents}</{kind}>"),
            )
            .unwrap();
            path
        };
        put(
            "carrier/plate/component.xml",
            "component",
            191,
            r#"<solid id="plate" geometry="box" size="0.2 0.1 0.03" position="0.02 0.01 0.04"/>"#,
        );
        put(
            "carrier/component.xml",
            "component",
            192,
            r#"<include id="fixed" ownership="owned" path="plate/component.xml" position="0.2 0.1 0.3"
                       rotation="0 0 0.7071067811865475 0.7071067811865476"/>
               <include id="draft" ownership="owned" path="plate/component.xml" position="0.1 0 0"
                       rotation="0.7071067811865475 0 0 0.7071067811865476"/>"#,
        );
        let path = put(
            "system.xml",
            "system",
            193,
            r#"<include id="other" ownership="owned" path="carrier/component.xml"/>
               <include id="owner" ownership="owned" path="carrier/component.xml" position="1 2 3"
                       rotation="0 0 1 0"/>"#,
        );
        let root = crate::resolution::resolve(path).unwrap();
        let instance = |name: &str| InstanceId::new(name).unwrap();
        let scope = [instance("owner")];
        let draft = instance("draft");
        let cancel = AtomicBool::new(false);
        let candidate =
            Candidate::prepare(&root, &scope, &draft, Prepared::new(), &cancel).unwrap();
        candidate.verify_inputs(&root, &cancel).unwrap();
        let fixed = &crate::source::Endpoint::parse("fixed.solid:plate").unwrap();
        let moving = &crate::source::Endpoint::parse("draft.solid:plate").unwrap();
        let pose =
            candidate.graph.placements[&child_scope(&[instance("other")], &instance("fixed"))];
        let graph = candidate.preview_at(&root, pose).unwrap();
        assert!(graph.constraints.is_empty());
        for name in ["owner", "other"] {
            let owner = [instance(name)];
            let a = graph
                .world(&graph.endpoint(&owner, fixed).unwrap())
                .unwrap();
            let b = graph
                .world(&graph.endpoint(&owner, moving).unwrap())
                .unwrap();
            assert!(phoxal_geometry::assembly::coincident(a, b));
            let fixed = child_scope(&owner, &instance("fixed"));
            assert_eq!(graph.placements[&fixed], candidate.graph.placements[&fixed]);
        }
    }
}
