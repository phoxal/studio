//! Publish the subject application from an already executed Scenario capture.
use std::{
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

use serde::Serialize;

use super::build::{FileReceipt, artifact_details, hex, publish::Destination};
use crate::{
    release::seal::{SealedScenario, SourceSeal},
    scenario::{BatchReport, ExecutedCapture},
};

#[derive(Serialize)]
struct Receipt<'a> {
    schema: u16,
    scenario_source: &'a Path,
    scenario_uid: &'a str,
    scenario_revision: String,
    scenario_source_revision: String,
    scenario_transport: &'static str,
    scenario_rust_target: &'a str,
    system_uid: &'a str,
    system_revision: String,
    subject: Vec<&'a str>,
    host: String,
    transport: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    rust_target: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    profile: Option<&'static str>,
    step_ns: u64,
    source_revision: String,
    executable: FileReceipt,
    cargo_lock: FileReceipt,
    #[serde(skip_serializing_if = "Option::is_none")]
    raspbian_packages: Option<&'a crate::powered::raspbian_packages::Selection>,
    scenario_program: FileReceipt,
    scenario_cargo_lock: FileReceipt,
    report: FileReceipt,
    #[serde(skip_serializing_if = "Option::is_none")]
    release_source: Option<&'a SourceSeal>,
}

pub(super) fn destination(output: &Path, report: &Path) -> Result<Destination, String> {
    let output = Destination::new(output)?;
    let name = report.file_name().ok_or("Choose a Scenario report file.")?;
    let parent = report
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
        .canonicalize()
        .map_err(|error| format!("{}: {error}", report.display()))?;
    if parent.join(name) == output.path() {
        return Err("Choose a separate Scenario report file and artifact directory.".into());
    }
    Ok(output)
}

pub(super) fn export(
    output: &Destination,
    capture: &ExecutedCapture,
    results: &BatchReport,
    report: &[u8],
    release_ready: bool,
    cancel: &AtomicBool,
) -> Result<(), String> {
    if capture.tracks_output(output.path())? {
        return Err(
            "Choose an artifact directory outside the captured Rust sources, such as a target directory."
                .into(),
        );
    }
    let seal = if release_ready {
        let seal = SealedScenario::capture(capture, results, cancel)?;
        if seal.tracks_output(output.path()) {
            return Err(
                "Choose an artifact directory outside the Project's authored Rust packages.".into(),
            );
        }
        Some(seal)
    } else {
        capture.require_report(results)?;
        None
    };
    let (subject, origin, artifact) = capture.subject_artifact()?;
    let executable = artifact.captured_executable()?;
    let lock = artifact.cargo_lock();
    let (file, rust_target, profile) = artifact_details(artifact.provenance);
    let scene = &capture.scene;
    let root = &scene.root;
    let scenario = root.root();
    let system = &root.definitions[&subject.source].document;
    let scenario_mode = capture.program_transport();
    let receipt = Receipt {
        schema: 1,
        scenario_source: &root.entry,
        scenario_uid: scenario
            .header()
            .uid
            .as_ref()
            .ok_or("The captured Scenario has no definition UID.")?
            .as_str(),
        scenario_revision: hex(scenario.digest().as_bytes()),
        scenario_source_revision: hex(&capture.program_source_revision),
        scenario_transport: scenario_mode.transport(),
        scenario_rust_target: capture.program_rust_target(),
        system_uid: subject.definition.as_str(),
        system_revision: hex(system.digest().as_bytes()),
        subject: subject
            .path
            .instances
            .iter()
            .map(|id| id.as_str())
            .collect(),
        host: origin.to_string(),
        transport: scene.host_mode.transport(),
        rust_target,
        profile,
        step_ns: scene.powered.step_ns,
        source_revision: hex(&artifact.source_revision),
        executable: FileReceipt::new(file, &executable),
        cargo_lock: FileReceipt::new("Cargo.lock", lock),
        raspbian_packages: artifact.raspbian_packages.as_ref(),
        scenario_program: FileReceipt::new(crate::scenario::PROGRAM_FILENAME, &capture.program),
        scenario_cargo_lock: FileReceipt::new("scenario.Cargo.lock", capture.program_cargo_lock()),
        report: FileReceipt::new("report.json", report),
        release_source: seal.as_ref().map(SealedScenario::source),
    };

    let mut receipt_bytes =
        serde_json::to_vec_pretty(&receipt).map_err(|error| error.to_string())?;
    receipt_bytes.push(b'\n');
    let files = [
        (receipt.executable.file, executable.as_ref(), 0o700),
        (receipt.cargo_lock.file, lock, 0o600),
        (
            receipt.scenario_program.file,
            capture.program.as_slice(),
            0o700,
        ),
        (
            receipt.scenario_cargo_lock.file,
            capture.program_cargo_lock(),
            0o600,
        ),
        (receipt.report.file, report, 0o600),
        ("test-artifact.json", &receipt_bytes, 0o600),
    ];
    output.publish(&files, || {
        if let Some(seal) = &seal {
            seal.require_current(cancel)?;
        }
        if cancel.load(Ordering::Acquire) {
            return Err("Scenario artifact export cancelled.".into());
        }
        Ok(())
    })
}
