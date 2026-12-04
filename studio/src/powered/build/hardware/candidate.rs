//! Build the authored hardware application without deploying or starting it.

use std::{
    borrow::Cow,
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

use phoxal::model::identity::SourceDigest;
use phoxal_host::candidate::{Bundle, Manifest};
use sha2::{Digest as _, Sha256};

use crate::{
    file_io::FileStamp,
    linux_setup::Stage,
    powered::raspbian_packages::Selection,
    resolution::{self, ResolvedRoot},
    resources::physical,
    source::Kind,
};

use super::super::{CheckedInputs, ensure_driver_cache, lease, linux_environment, standalone};
use super::{
    Preparation, gpio::project_gpio, locked_metadata, prepare_systems, serial::project_serial,
    usb::project_usb,
};

pub(crate) struct Candidate {
    pub(crate) root: ResolvedRoot,
    pub(crate) inputs: CheckedInputs,
    stamps: BTreeMap<PathBuf, FileStamp>,
    pub(crate) assets: BTreeMap<PathBuf, SourceDigest>,
    pub(crate) generated_application: PathBuf,
    pub(crate) bundle: Bundle,
    pub(crate) raspbian_packages: Option<Selection>,
}

#[derive(Clone, Copy)]
pub(crate) enum CandidateStage {
    Source,
    Environment(Stage),
    Dependencies,
    Compile,
    Verify,
}

impl CandidateStage {
    pub(crate) fn label(self) -> Cow<'static, str> {
        match self {
            Self::Source => "Checking the saved System and its Host target…",
            Self::Environment(stage) => return stage.label(),
            Self::Dependencies => "Resolving hardware application dependencies…",
            Self::Compile => "Preparing target libraries and compiling…",
            Self::Verify => "Verifying the application and its captured inputs…",
        }
        .into()
    }
}

pub(crate) fn build_candidate(
    root: ResolvedRoot,
    output: &Path,
    cancel: &AtomicBool,
    progress: impl Fn(CandidateStage),
) -> Result<Candidate, String> {
    progress(CandidateStage::Source);
    if root.root().kind() != Kind::System {
        return Err(
            "Choose a saved System or a Project with its own System for Hardware Build.".into(),
        );
    }
    root.require_valid()?;
    let host = root
        .system_host(&[])
        .ok_or("Choose a physical Computing Host for this System.")?;
    let target = super::host_target(&root, host)?;
    let profile = linux_environment::Profile::select(Some(target))?;
    super::super::settings::check(&root)?;
    let assets = standalone::capture_assets(&root)?;
    let assignments = physical::resolve(&root)?;
    let gpio = project_gpio(&root, false)?;
    let serial = project_serial(&root)?;
    let usb = project_usb(&root)?;
    linux_environment::hardware_check_readiness(profile)?
        .prepare(cancel, |stage| progress(CandidateStage::Environment(stage)))?;
    progress(CandidateStage::Dependencies);
    let _lease = lease(cancel)?;
    let system = prepare_systems(&root, &assignments, Preparation::Candidate, cancel)?
        .into_iter()
        .find(|system| system.requirements.system.is_empty())
        .ok_or("Choose a physical Computing Host for this System.")?;
    let directory = &system.directory;
    let rust_target = system.requirements.target.rust_target.as_str();
    let metadata = locked_metadata(directory, None, cancel)?;
    let inputs = CheckedInputs::capture_hardware(&metadata, directory, cancel)?;
    if inputs.tracks_output(output)? {
        return Err("Choose an output outside the captured Rust sources.".into());
    }
    let reviewed = inputs.reviewed_files()?;
    if locked_metadata(directory, Some(rust_target), cancel)? != system.metadata
        || locked_metadata(directory, None, cancel)? != metadata
        || !stamps_match(&system.preparation_inputs)
    {
        return Err("Hardware Build inputs changed during Cargo preparation. Build again.".into());
    }
    let lock = fs::read(directory.join("Cargo.lock"))
        .map_err(|error| format!("Cannot capture the hardware Cargo.lock: {error}"))?;
    let cache = crate::bindings::artifact_directory()?
        .canonicalize()
        .map_err(|error| format!("Cannot open the Build cache: {error}"))?
        .join("drivers");
    ensure_driver_cache(&cache)?;
    progress(CandidateStage::Compile);
    let builder = linux_environment::physical_builder(
        &system.requirements.target,
        &system.metadata,
        &cache,
        &system.source,
        cancel,
    )?;
    if builder.cargo_target != rust_target {
        return Err("The hardware builder selected a different Rust target.".into());
    }
    reviewed.verify_current()?;
    let built = builder.compile(directory, &system.application, &inputs, &cache, cancel)?;
    if !built.output.success {
        return Err(built.output.diagnostics());
    }
    built.compiler_inputs.map_err(|error| error.to_string())?;
    progress(CandidateStage::Verify);
    reviewed.verify_current()?;
    builder.require_current(Some(&system.source))?;
    if fs::read(directory.join("Cargo.lock")).ok().as_deref() != Some(&lock) {
        return Err("Cargo.lock changed during Hardware Build. Build again.".into());
    }
    let uid = root
        .root()
        .header()
        .uid
        .as_ref()
        .ok_or("The System has no definition UID.")?;
    let mut revision = Sha256::new()
        .chain_update(b"phoxal-hardware-build-source-v1\0")
        .chain_update(builder.revision)
        .chain_update(inputs.revision())
        .chain_update(&built.toolchain)
        .chain_update(Sha256::digest(&lock));
    for (path, definition) in &root.definitions {
        let path = path.as_os_str().as_encoded_bytes();
        revision.update((path.len() as u64).to_le_bytes());
        revision.update(path);
        revision.update(definition.document.digest().as_bytes());
    }
    for (path, digest) in &assets {
        let path = path.as_os_str().as_encoded_bytes();
        revision.update((path.len() as u64).to_le_bytes());
        revision.update(path);
        revision.update(digest.as_bytes());
    }
    let manifest = Manifest::capture(
        uid,
        revision.finalize().into(),
        &system.requirements.host_request()?,
        phoxal_host::candidate::ResourceRequirements { gpio, serial, usb },
        &built.artifact,
        &lock,
    )?;
    Ok(Candidate {
        root,
        inputs,
        stamps: system.preparation_inputs,
        assets,
        generated_application: directory
            .canonicalize()
            .map_err(|error| error.to_string())?,
        bundle: Bundle::new(manifest, built.artifact, lock)?,
        raspbian_packages: builder.raspbian_packages,
    })
}

impl Candidate {
    pub(crate) fn require_current(&self, cancel: &AtomicBool) -> Result<(), String> {
        if cancel.load(Ordering::Acquire) {
            return Err("Hardware Build cancelled.".into());
        }
        let current = resolution::resolve(&self.root.entry)?;
        if !standalone::source_matches(&self.root, &current)
            || standalone::capture_assets(&current)? != self.assets
            || self.inputs.changed()
            || !stamps_match(&self.stamps)
        {
            return Err("The System, model assets, or Rust build inputs changed. Build the current System again.".into());
        }
        if let Some(selection) = &self.raspbian_packages {
            selection.require_current_for_source(&self.root.entry)?;
        }
        Ok(())
    }
}

fn stamps_match(stamps: &BTreeMap<PathBuf, FileStamp>) -> bool {
    stamps
        .iter()
        .all(|(path, stamp)| FileStamp::read(path).as_ref() == Some(stamp))
}
