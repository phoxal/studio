//! Admit a passing execution only when its inputs match the frozen release source.
use std::{collections::BTreeMap, path::Path, sync::Arc};

use phoxal_tooling::project::Project;

use crate::{
    model::identity::SourceDigest,
    scenario::{BatchReport, ExecutedCapture},
};

use super::source::Snapshot;

#[derive(Clone)]
pub(crate) struct Evidence {
    pub(crate) capture: Arc<ExecutedCapture>,
    pub(crate) report: Arc<BatchReport>,
}

impl Evidence {
    pub(super) fn validate(&self, project: &Project, frozen: &Snapshot) -> Result<(), String> {
        validate(&self.capture, &self.report, project, frozen)
    }
}

pub(super) fn validate(
    capture: &ExecutedCapture,
    report: &BatchReport,
    project: &Project,
    frozen: &Snapshot,
) -> Result<(), String> {
    capture.require_report(report)?;

    let root = &capture.scene.root;
    let (subject, _, _) = capture.subject_artifact()?;
    if subject.source != project.require_system()? {
        return Err("The Scenario did not test this Project's owned System.".into());
    }
    if !project.definitions.contains(&root.entry) {
        return Err(
            "Declare the tested Scenario in this Project before creating a release.".into(),
        );
    }
    if root.project_manifests.get(&project.manifest) != Some(&project.revision) {
        return Err(
            "The Project changed since the Scenario ran. Run the saved Scenario again.".into(),
        );
    }

    let packaged = |path: &Path| frozen.bytes_for(path);
    let mut digests = BTreeMap::new();
    let mut require_digest = |path: &Path, expected: SourceDigest| {
        let actual = digests
            .entry(path.to_path_buf())
            .or_insert_with(|| packaged(path).map(SourceDigest::capture));
        if *actual != Some(expected) {
            return Err(format!(
                "{} differs from the frozen Scenario inputs. Run the saved Scenario again.",
                path.display(),
            ));
        }
        Ok(())
    };
    for (path, expected) in &root.project_manifests {
        require_digest(path, *expected)?;
    }
    for (path, source) in &root.definitions {
        require_digest(path, source.document.digest())?;
    }
    for (key, asset) in &capture.scene.assets {
        // For native CAD, only the authored STEP base is an independent file.
        // The evaluated shape derives from that base and the verified XML.
        if let Some(path) = key.input_path() {
            require_digest(path, SourceDigest::from_bytes(asset.input_digest()))?;
        }
    }

    for (origin, artifact) in &capture.scene.powered.hosts {
        artifact
            .require_compiler_inputs()
            .and_then(|()| artifact.rust_inputs().require_frozen(packaged, None))
            .map_err(|error| {
                format!("Scenario Host {origin}: {error} Run the saved Scenario again.")
            })?;
    }
    capture.require_program_compiler_inputs()?;
    capture
        .program_rust_inputs()
        .require_frozen(packaged, None)
        .map_err(|error| format!("Scenario program: {error} Run the saved Scenario again."))?;
    Ok(())
}
