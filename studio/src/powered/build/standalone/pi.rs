//! Compile a Pi simulation application without starting its runtime.
use std::{
    fs,
    sync::atomic::{AtomicBool, Ordering},
};

use sha2::{Digest as _, Sha256};

use super::{Build, BuildStage, ExportCapture, capture_assets, confirm_assets};
use crate::{
    linux_setup::pi_builder,
    powered::{
        ArtifactProvenance,
        build::{
            CheckedInputs, DriverApplication, HostComposition, apt_requirements, cargo_resolution,
            composition, effective_locks, ensure_driver_cache, hardware, lease,
            linux_environment::{
                PI_TARGET, Profile, is_raspberry_pi_2, prepare_pi_builder, raspberry_pi_builder,
            },
            resolved_sdk,
        },
    },
};

pub(super) fn selected(build: &Build) -> bool {
    build
        .root
        .system_host(&[])
        .and_then(|host| hardware::host_target(&build.root, host).ok())
        .is_some_and(is_raspberry_pi_2)
}

pub(super) fn compile(
    build: Build,
    cancel: &AtomicBool,
    progress: impl Fn(BuildStage),
) -> Result<ExportCapture, String> {
    let Build {
        root,
        graph,
        plan,
        step_ns,
    } = build;
    progress(BuildStage::CaptureInputs);
    let asset_revisions = capture_assets(&root);
    progress(BuildStage::BuildApplication);
    let host = root
        .system_host(&[])
        .filter(|host| plan.execution.values().all(|used| used == *host))
        .cloned()
        .ok_or("Choose one Computing Host for the Raspberry Pi System.")?;
    let builder = raspberry_pi_builder()?;
    let seed_revision = builder.revision;
    let routes = composition::runtime_links(&root, &plan)?;
    let empty_routes = composition::Routing::default();
    let drivers = plan
        .drivers
        .iter()
        .filter(|driver| plan.execution.get(&driver.scope) == Some(&host))
        .cloned()
        .collect::<Vec<_>>();
    let _lease = lease(cancel)?;
    let DriverApplication {
        directory,
        executable,
        ..
    } = HostComposition::new(&root, &graph, &plan).application(
        &drivers,
        routes.get(&host).unwrap_or(&empty_routes),
        cancel,
    )?;
    let uid = root
        .root()
        .header()
        .uid
        .as_ref()
        .ok_or("The System has no definition UID.")?;
    let (output, _) = effective_locks::metadata(
        &root.entry,
        uid,
        effective_locks::Graph::Simulation,
        PI_TARGET,
        &directory,
        cancel,
    )?;
    if !output.success {
        return Err(output.diagnostics());
    }
    let metadata = serde_json::from_slice(&output.stdout).map_err(|error| error.to_string())?;
    resolved_sdk(&metadata)?;
    let inputs = CheckedInputs::capture(&metadata)?;
    let (output, _) = cargo_resolution::metadata(
        &directory,
        Some(PI_TARGET),
        cargo_resolution::Request::Locked,
        cancel,
    )?;
    if !output.success {
        return Err(output.diagnostics());
    }
    let selected = serde_json::from_slice(&output.stdout).map_err(|error| error.to_string())?;
    let requirements = apt_requirements::selected_packages(&selected)?.for_simulation_sysroot()?;
    let cache = crate::bindings::artifact_directory()?
        .canonicalize()
        .map_err(|error| format!("Cannot access Driver build cache: {error}"))?
        .join("drivers");
    ensure_driver_cache(&cache)?;
    let builder = prepare_pi_builder(builder, requirements, &cache, Some(&root.entry), cancel)?;
    let built = builder.compile(&directory, &executable, &inputs, &cache, cancel)?;
    if !built.output.success {
        return Err(built.output.diagnostics());
    }
    progress(BuildStage::VerifyInputs);
    if cancel.load(Ordering::Acquire) {
        return Err("Build cancelled.".into());
    }
    if inputs.changed() {
        return Err("Rust build inputs changed during capture. Build again.".into());
    }
    let (_, _, current_revision) = pi_builder::builder()?;
    if current_revision != seed_revision {
        return Err("The Raspberry Pi build environment changed during capture.".into());
    }
    let cargo_lock = fs::read(directory.join("Cargo.lock")).map_err(|error| error.to_string())?;
    let source_revision = Sha256::new()
        .chain_update(b"phoxal-pi-build-source-v1\0")
        .chain_update(builder.revision)
        .chain_update(executable.as_bytes())
        .chain_update(inputs.revision())
        .chain_update(&built.toolchain)
        .chain_update(&cargo_lock)
        .finalize()
        .into();
    let asset_revisions = confirm_assets(&root, asset_revisions);
    Ok(ExportCapture {
        root,
        host,
        provenance: ArtifactProvenance {
            profile: Profile::RaspberryPi.label(),
            rust_target: PI_TARGET,
        },
        step_ns,
        executable: built.artifact.into(),
        cargo_lock: cargo_lock.into(),
        raspbian_packages: builder.raspbian_packages,
        source_revision,
        inputs,
        asset_revisions,
        compiler_inputs: built.compiler_inputs.map_err(|error| error.to_string()),
        compile_only: true,
    })
}
