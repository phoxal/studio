//! Export an exact simulation or hardware build for one saved System.

pub(super) mod publish;

use std::{
    io::{self, Write as _},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use publish::Destination;

use phoxal_tooling::project::{self, Project};
use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::{
    powered::{ArtifactProvenance, HostMode, build::standalone},
    release::hardware::{RECEIPT, SealedHardware},
    release::seal::{SealedBuild, SourceSeal},
    resolution,
};

#[derive(Serialize)]
struct Receipt<'a> {
    schema: u16,
    output: &'a Path,
    source: &'a Path,
    system_uid: &'a str,
    document_revision: String,
    source_revision: String,
    host: String,
    transport: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    rust_target: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    profile: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    compile_only: Option<bool>,
    step_ns: u64,
    executable: FileReceipt,
    cargo_lock: FileReceipt,
    #[serde(skip_serializing_if = "Option::is_none")]
    release_source: Option<&'a SourceSeal>,
}

#[derive(Serialize)]
pub(super) struct FileReceipt {
    pub(super) file: &'static str,
    bytes: usize,
    pub(super) sha256: String,
}

impl FileReceipt {
    pub(super) fn new(file: &'static str, bytes: &[u8]) -> Self {
        Self {
            file,
            bytes: bytes.len(),
            sha256: format!("{:x}", Sha256::digest(bytes)),
        }
    }
}

pub(super) fn execute(
    source: &Path,
    output: &Path,
    step_ns: u64,
    release_ready: bool,
) -> Result<(), String> {
    standalone::require_step(step_ns)?;
    let output = Destination::new(output)?;
    let entry = system_entry(source)?;
    let root = resolution::resolve(&entry)?;
    let name = root.root().header().name.clone();
    let cancel = Arc::new(AtomicBool::new(false));
    let signal = cancel.clone();
    ctrlc::set_handler(move || signal.store(true, Ordering::Release))
        .map_err(|error| error.to_string())?;
    let build = standalone::Build::new(root, step_ns, &cancel)?;
    let _ = writeln!(
        io::stderr().lock(),
        "Preparing the simulation build for {name}…"
    );
    build.prepare_environment(&cancel, super::report_build_environment)?;
    let capture = build.prepare_export(&cancel)?;
    let root = &capture.root;
    if capture.inputs.tracks_output(output.path())? {
        return Err(
            "Choose an output outside the captured Rust sources, such as a target directory."
                .into(),
        );
    }
    let seal = if release_ready {
        let seal = SealedBuild::capture(&capture, &cancel)?;
        if seal.tracks_output(output.path()) {
            return Err("Choose an output outside the Project's authored Rust packages.".into());
        }
        Some(seal)
    } else {
        None
    };
    let executable = &capture.executable;
    let lock = &capture.cargo_lock;
    let (file, rust_target, profile) = artifact_details(capture.provenance);
    let root_document = root.root();
    let system_uid = root_document
        .header()
        .uid
        .as_ref()
        .ok_or("The System has no definition UID.")?;
    let receipt = Receipt {
        schema: 1,
        output: output.path(),
        source: &root.entry,
        system_uid: system_uid.as_str(),
        document_revision: hex(root_document.digest().as_bytes()),
        source_revision: hex(&capture.source_revision),
        host: capture.host.to_string(),
        transport: HostMode::LinuxVm.transport(),
        rust_target,
        profile,
        compile_only: capture.compile_only.then_some(true),
        step_ns: capture.step_ns,
        executable: FileReceipt::new(file, executable),
        cargo_lock: FileReceipt::new("Cargo.lock", lock),
        release_source: seal.as_ref().map(SealedBuild::source),
    };
    let mut report = serde_json::to_vec_pretty(&receipt).map_err(|error| error.to_string())?;
    report.push(b'\n');
    let files = [
        (file, executable.as_ref(), 0o700),
        ("Cargo.lock", lock.as_ref(), 0o600),
        // The receipt is the final admission record for this build.
        ("build.json", report.as_slice(), 0o600),
    ];
    output.publish(&files, || {
        if cancel.load(Ordering::Acquire) {
            return Err("Build cancelled.".into());
        }
        let current = resolution::resolve(&root.entry)?;
        current.require_valid()?;
        if !capture.source_matches(&current) {
            return Err(
                "System source or Project dependencies changed before export. Build again.".into(),
            );
        }
        if capture.inputs.changed() {
            return Err("Rust build inputs changed before export. Build again.".into());
        }
        if let Some(seal) = &seal {
            seal.require_current(&cancel)?;
        }
        Ok(())
    })?;
    io::stdout()
        .lock()
        .write_all(&report)
        .map_err(|error| error.to_string())
}

pub(super) fn execute_physical(
    source: &Path,
    output: &Path,
    release_ready: bool,
) -> Result<(), String> {
    let output = Destination::new(output)?;
    let root = resolution::resolve(&system_entry(source)?)?;
    let cancel = Arc::new(AtomicBool::new(false));
    let signal = cancel.clone();
    ctrlc::set_handler(move || signal.store(true, Ordering::Release))
        .map_err(|error| error.to_string())?;
    let _ = writeln!(
        io::stderr().lock(),
        "Building {} for its Development Host…",
        root.root().header().name
    );
    let candidate =
        crate::powered::build::hardware::build_candidate(root, output.path(), &cancel, |stage| {
            let _ = writeln!(io::stderr().lock(), "{}", stage.label());
        })?;
    let [metadata, application, lock] = candidate.bundle.files();
    let seal = release_ready
        .then(|| SealedHardware::capture(&candidate, &cancel))
        .transpose()?;
    let mut files = vec![
        ("application", application, 0o600),
        ("Cargo.lock", lock, 0o600),
    ];
    if let Some(seal) = &seal {
        if seal.tracks_output(output.path()) {
            return Err("Choose an output outside the Project's authored Rust packages.".into());
        }
        files.push((RECEIPT, seal.bytes(), 0o600));
    }
    files.push(("hardware.json", metadata, 0o600));
    output.publish(&files, || {
        candidate.require_current(&cancel)?;
        if let Some(seal) = &seal {
            seal.require_current(&cancel)?;
        }
        Ok(())
    })?;
    let mut stdout = io::stdout().lock();
    stdout
        .write_all(metadata)
        .and_then(|()| stdout.write_all(b"\n"))
        .map_err(|error| error.to_string())
}

pub(super) fn system_entry(source: &Path) -> Result<PathBuf, String> {
    let source = source
        .canonicalize()
        .map_err(|error| format!("{}: {error}", source.display()))?;
    if let Some(project) = project::reference_directory(&source) {
        return Project::open(project)?
            .require_system()
            .map(Path::to_path_buf);
    }
    resolution::entry(source)
}

pub(super) fn artifact_details(
    provenance: ArtifactProvenance,
) -> (&'static str, Option<&'static str>, Option<&'static str>) {
    (
        "application",
        Some(provenance.rust_target),
        Some(provenance.profile),
    )
}

pub(super) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
