//! Capture one System's simulation application without creating a Run.
mod pi;

use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{Arc, atomic::AtomicBool, mpsc::SyncSender},
};

use super::{CheckedInputs, linux_environment::Profile};
use crate::{
    assembly::Graph,
    model::identity::{InstanceId, SourceDigest},
    powered::{Artifact, ArtifactProvenance, PreparationUpdate},
    resolution::ResolvedRoot,
    resources::{Origin, Plan},
    source::{Environment, Kind},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum SimulationTarget {
    #[default]
    Virtual,
    Jetson,
    RaspberryPi,
}

impl SimulationTarget {
    pub(crate) fn managed(root: &ResolvedRoot, scope: &[InstanceId]) -> Option<Self> {
        let host = root.system_host(scope)?;
        Self::managed_host(root, host).ok()
    }

    fn managed_host(root: &ResolvedRoot, host: &Origin) -> Result<Self, String> {
        let computer = super::hardware::host_computing(root, host)?;
        let profile = Profile::select(computer.target.as_ref())
            .map_err(|error| format!("Computing Host {host}: {error}"))?;
        Ok(match profile {
            Profile::Virtual => Self::Virtual,
            Profile::JetsonCpu => Self::Jetson,
            Profile::RaspberryPi => Self::RaspberryPi,
        })
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Virtual => "Virtual Host",
            Self::Jetson => "Jetson Orin",
            Self::RaspberryPi => "Raspberry Pi 2B",
        }
    }

    pub(crate) fn readiness(self) -> Result<super::LinuxReadiness, String> {
        let profile = match self {
            Self::Virtual => Profile::Virtual,
            Self::Jetson => Profile::JetsonCpu,
            Self::RaspberryPi => Profile::RaspberryPi,
        };
        super::linux_environment::simulation_readiness(profile)
    }
}

pub(crate) struct Capture {
    pub(crate) root: ResolvedRoot,
    pub(crate) host: Origin,
    pub(crate) artifact: Artifact,
    pub(crate) step_ns: u64,
    pub(crate) asset_revisions: Result<BTreeMap<PathBuf, SourceDigest>, String>,
}

impl Capture {
    pub(crate) fn source_matches(&self, current: &ResolvedRoot) -> bool {
        source_matches(&self.root, current)
    }
}

pub(super) fn source_matches(captured: &ResolvedRoot, current: &ResolvedRoot) -> bool {
    current.is_valid()
        && current.entry == captured.entry
        && current.project_manifests == captured.project_manifests
        && current.behavior_sources == captured.behavior_sources
        && current.definitions.len() == captured.definitions.len()
        && captured.definitions.iter().all(|(path, source)| {
            current
                .definitions
                .get(path)
                .is_some_and(|now| now.document.digest() == source.document.digest())
        })
        && captured
            .occurrences
            .iter()
            .map(|entry| (&entry.path, &entry.source))
            .eq(current
                .occurrences
                .iter()
                .map(|entry| (&entry.path, &entry.source)))
}

/// Exact exportable contents for both runtime-admitted and compile-only targets.
pub(crate) struct ExportCapture {
    pub(crate) root: ResolvedRoot,
    pub(crate) host: Origin,
    pub(crate) provenance: ArtifactProvenance,
    pub(crate) step_ns: u64,
    pub(crate) executable: Arc<[u8]>,
    pub(crate) cargo_lock: Arc<[u8]>,
    pub(crate) raspbian_packages: Option<crate::powered::raspbian_packages::Selection>,
    pub(crate) source_revision: [u8; 32],
    pub(crate) inputs: CheckedInputs,
    pub(crate) asset_revisions: Result<BTreeMap<PathBuf, SourceDigest>, String>,
    pub(crate) compiler_inputs: Result<(), String>,
    pub(crate) compile_only: bool,
}

impl ExportCapture {
    pub(crate) fn source_matches(&self, current: &ResolvedRoot) -> bool {
        source_matches(&self.root, current)
    }
}

pub(crate) fn require_step(step_ns: u64) -> Result<(), String> {
    if Environment::STEP_NS_RANGE.contains(&step_ns) {
        Ok(())
    } else {
        Err("The simulation build step must be 0.1 to 100 ms.".into())
    }
}

pub(crate) struct Build {
    root: ResolvedRoot,
    graph: Graph,
    plan: Plan,
    step_ns: u64,
}

#[derive(Clone, Copy)]
pub(crate) enum BuildStage {
    CaptureInputs,
    BuildApplication,
    VerifyInputs,
}

impl BuildStage {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::CaptureInputs => "Capturing System assets…",
            Self::BuildApplication => "Preparing dependencies and compiling…",
            Self::VerifyInputs => "Checking whether System assets changed during the build…",
        }
    }
}

impl Build {
    pub(crate) fn for_target(
        root: ResolvedRoot,
        step_ns: u64,
        target: SimulationTarget,
        cancel: &AtomicBool,
    ) -> Result<Self, String> {
        let build = Self::new(root, step_ns, cancel)?;
        let host = build
            .root
            .system_host(&[])
            .ok_or("Choose a Computing Host for this executable System.")?;
        if SimulationTarget::managed_host(&build.root, host)? != target {
            return Err(format!(
                "Choose a {} target for Computing Host {host}.",
                target.label()
            ));
        }
        Ok(build)
    }

    pub(crate) fn new(
        root: ResolvedRoot,
        step_ns: u64,
        cancel: &AtomicBool,
    ) -> Result<Self, String> {
        require_step(step_ns)?;
        if root.root().kind() != Kind::System {
            return Err("Choose a saved System or a Project with a declared System.".into());
        }
        root.require_valid()?;
        crate::preparation::check_cancelled(cancel)?;
        let graph = crate::assembly::Graph::build_for_exchange(&root);
        graph.require_valid()?;
        let plan = Plan::resolve(&root, step_ns);
        plan.require_valid()?;
        if plan.execution.is_empty() {
            return Err(
                "The System has no executable software assigned to its logical Host.".into(),
            );
        }
        Ok(Self {
            root,
            graph,
            plan,
            step_ns,
        })
    }

    pub(crate) fn prepare(
        self,
        cancel: &AtomicBool,
        report: Option<&SyncSender<PreparationUpdate>>,
        progress: impl Fn(BuildStage),
    ) -> Result<Capture, String> {
        progress(BuildStage::CaptureInputs);
        let asset_revisions = capture_assets(&self.root);
        progress(BuildStage::BuildApplication);
        let mut hosts = super::prepare(
            &self.root,
            &self.graph,
            self.plan,
            self.step_ns,
            cancel,
            report,
            false,
        )?
        .hosts
        .into_iter();
        let (host, artifact) = hosts
            .next()
            .ok_or("The System produced no executable artifact.")?;
        if hosts.next().is_some() {
            return Err("Build one System with one logical Host per output directory.".into());
        }
        progress(BuildStage::VerifyInputs);
        let asset_revisions = confirm_assets(&self.root, asset_revisions);
        Ok(Capture {
            asset_revisions,
            root: self.root,
            host,
            artifact,
            step_ns: self.step_ns,
        })
    }

    pub(crate) fn prepare_export(
        self,
        cancel: &AtomicBool,
        progress: impl Fn(BuildStage),
    ) -> Result<ExportCapture, String> {
        if pi::selected(&self) {
            return pi::compile(self, cancel, progress);
        }
        let Capture {
            root,
            host,
            artifact,
            step_ns,
            asset_revisions,
        } = self.prepare(cancel, None, progress)?;
        let executable = artifact.captured_executable()?;
        let compiler_inputs = artifact.require_compiler_inputs();
        Ok(ExportCapture {
            root,
            host,
            step_ns,
            executable,
            provenance: artifact.provenance,
            cargo_lock: artifact.cargo_lock,
            raspbian_packages: artifact.raspbian_packages,
            source_revision: artifact.source_revision,
            inputs: artifact.inputs,
            asset_revisions,
            compiler_inputs,
            compile_only: false,
        })
    }

    pub(crate) fn prepare_environment(
        &self,
        cancel: &AtomicBool,
        progress: impl Fn(crate::linux_setup::Stage),
    ) -> Result<(), String> {
        let readiness = if pi::selected(self) {
            super::linux_environment::hardware_check_readiness(Profile::RaspberryPi)?
        } else {
            super::LinuxHosts::from_plan(&self.plan)?.readiness()?
        };
        readiness.prepare(cancel, progress)
    }
}

fn confirm_assets(
    root: &ResolvedRoot,
    before: Result<BTreeMap<PathBuf, SourceDigest>, String>,
) -> Result<BTreeMap<PathBuf, SourceDigest>, String> {
    let before = before?;
    if capture_assets(root)? != before {
        return Err("A System asset changed during Build. Build the System again.".into());
    }
    Ok(before)
}

pub(super) fn capture_assets(
    root: &ResolvedRoot,
) -> Result<BTreeMap<PathBuf, SourceDigest>, String> {
    root.assets
        .iter()
        .map(|path| {
            let bytes = crate::file_io::read(path, crate::imported::MAX_SOURCE_BYTES)
                .map_err(|error| format!("Cannot capture asset {}: {error}", path.display()))?;
            Ok((path.clone(), SourceDigest::capture(&bytes)))
        })
        .collect()
}
