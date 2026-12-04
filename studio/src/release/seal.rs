//! Bind a passing Scenario and its captured inputs to one portable saved Project.
use std::{
    path::{Component, Path},
    sync::atomic::AtomicBool,
};

use phoxal_tooling::project::{self, Project};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use crate::{
    powered::{build::standalone::ExportCapture, raspbian_packages::Selection},
    scenario::{BatchReport, ExecutedCapture},
    source::SourceDocument,
};

use super::{evidence, source::Snapshot};

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SourceSeal {
    pub(crate) schema: u16,
    pub(crate) project_uid: String,
    pub(crate) system_uid: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) scenario_path: Option<String>,
    pub(crate) source_sha256: String,
}

impl SourceSeal {
    pub(super) fn from_snapshot(
        project: &Project,
        scenario: Option<&Path>,
        snapshot: &Snapshot,
    ) -> Result<Self, String> {
        if scenario.is_some_and(|scenario| !project.definitions.iter().any(|path| path == scenario))
        {
            return Err(
                "Declare the tested Scenario in its saved Project before sealing it.".into(),
            );
        }
        let owner = project
            .manifest
            .parent()
            .ok_or("The Project has no directory.")?;
        let scenario_path = scenario
            .map(|scenario| {
                let relative = scenario
                    .strip_prefix(owner)
                    .map_err(|_| "The Scenario is outside its saved Project.")?;
                portable_path(relative)
            })
            .transpose()?;
        let system = snapshot
            .bytes_for(project.require_system()?)
            .ok_or("The snapshot lacks the System.")?;
        let text = std::str::from_utf8(system).map_err(|error| error.to_string())?;
        let system = SourceDocument::parse(text).map_err(|error| error.to_string())?;
        let system_uid = system
            .header()
            .uid
            .as_ref()
            .ok_or("The saved System has no UID.")?;

        let mut files = snapshot
            .files
            .iter()
            .map(|(path, file)| Ok((portable_path(path)?, file)))
            .collect::<Result<Vec<_>, String>>()?;
        files.sort_unstable_by(|(left, _), (right, _)| left.cmp(right));
        let mut hash = Sha256::new();
        hash.update(b"phoxal.release.source-seal.v1\0");
        hash.update((files.len() as u64).to_le_bytes());
        for (path, file) in files {
            hash.update((path.len() as u64).to_le_bytes());
            hash.update(path.as_bytes());
            hash.update([u8::from(file.executable)]);
            hash.update((file.bytes.len() as u64).to_le_bytes());
            hash.update(Sha256::digest(&file.bytes));
        }
        Ok(Self {
            schema: 1,
            project_uid: project.uid.to_string(),
            system_uid: system_uid.to_string(),
            scenario_path,
            source_sha256: format!("{:x}", hash.finalize()),
        })
    }

    pub(super) fn require_matches(
        &self,
        project: &Project,
        snapshot: &Snapshot,
    ) -> Result<(), String> {
        let owner = project
            .manifest
            .parent()
            .ok_or("The Project has no directory.")?;
        let scenario = self.scenario_path.as_ref().map(|path| owner.join(path));
        if *self != Self::from_snapshot(project, scenario.as_deref(), snapshot)? {
            return Err(if self.scenario_path.is_some() {
                "The saved Project differs from the sealed Scenario inputs. Run the Scenario again with --release-ready.".into()
            } else {
                "The saved Project differs from the sealed Build inputs. Build the saved System again with --release-ready.".into()
            });
        }
        Ok(())
    }
}

fn portable_path(path: &Path) -> Result<String, String> {
    let parts = path
        .components()
        .map(|part| match part {
            Component::Normal(part) => part.to_str(),
            _ => None,
        })
        .collect::<Option<Vec<_>>>()
        .filter(|parts| !parts.is_empty())
        .ok_or_else(|| format!("{} is not a portable Project path.", path.display()))?;
    Ok(parts.join("/"))
}

pub(crate) struct SealedScenario {
    source: SourceSeal,
    snapshot: Snapshot,
    packages: Option<Selection>,
}

impl SealedScenario {
    pub(crate) fn capture(
        capture: &ExecutedCapture,
        report: &BatchReport,
        cancel: &AtomicBool,
    ) -> Result<Self, String> {
        let scenario = &capture.scene.root.entry;
        let owner = project::directory(scenario)
            .ok_or("Choose a Scenario declared in a saved Project to seal it for a release.")?;
        let project = Project::open(owner)?;
        let snapshot = Snapshot::capture(&project, cancel)?;
        evidence::validate(capture, report, &project, &snapshot)?;
        let source = SourceSeal::from_snapshot(&project, Some(scenario), &snapshot)?;
        let (_, _, artifact) = capture.subject_artifact()?;
        let packages = artifact.raspbian_packages.clone();
        if let Some(selection) = &packages {
            selection.require_saved(owner)?;
        }
        Ok(Self {
            source,
            snapshot,
            packages,
        })
    }

    pub(crate) fn source(&self) -> &SourceSeal {
        &self.source
    }

    pub(crate) fn tracks_output(&self, output: &Path) -> bool {
        self.snapshot.tracks_output(output)
    }

    pub(crate) fn require_current(&self, cancel: &AtomicBool) -> Result<(), String> {
        if let Some(selection) = &self.packages {
            selection.require_saved(self.snapshot.project_directory()?)?;
        }
        self.snapshot.require_current(cancel)
    }
}

pub(crate) struct SealedBuild {
    source: SourceSeal,
    snapshot: Snapshot,
    packages: Option<Selection>,
}

impl SealedBuild {
    pub(crate) fn capture(capture: &ExportCapture, cancel: &AtomicBool) -> Result<Self, String> {
        let entry = &capture.root.entry;
        let owner = project::directory(entry)
            .ok_or("Choose the System declared in a saved Project to seal its Build.")?;
        let project = Project::open(owner)?;
        if project.require_system()? != entry {
            return Err("Choose the System declared in this saved Project.".into());
        }
        let snapshot = Snapshot::capture(&project, cancel)?;
        let current = crate::resolution::resolve(entry)?;
        if !capture.source_matches(&current) || capture.inputs.changed() {
            return Err("The saved System or Rust source changed during Build.".into());
        }
        capture.compiler_inputs.clone()?;
        super::require_built_source(
            &capture.root,
            capture.asset_revisions.as_ref().map_err(Clone::clone)?,
            &capture.inputs,
            &snapshot,
        )?;
        let source = SourceSeal::from_snapshot(&project, None, &snapshot)?;
        let packages = capture.raspbian_packages.clone();
        if let Some(selection) = &packages {
            selection.require_saved(owner)?;
        }
        Ok(Self {
            source,
            snapshot,
            packages,
        })
    }

    pub(crate) fn source(&self) -> &SourceSeal {
        &self.source
    }

    pub(crate) fn tracks_output(&self, output: &Path) -> bool {
        self.snapshot.tracks_output(output)
    }

    pub(crate) fn require_current(&self, cancel: &AtomicBool) -> Result<(), String> {
        if let Some(selection) = &self.packages {
            selection.require_saved(self.snapshot.project_directory()?)?;
        }
        self.snapshot.require_current(cancel)
    }
}
