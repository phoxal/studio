//! Managed compilation for the Scenario executable, independent of any subject Host.
use super::*;
use crate::runtime::native::linux_vm;
use serde_json::Value;

pub(crate) struct Compiled {
    pub bytes: Vec<u8>,
    pub image: linux_vm::Image,
    pub rust_target: String,
    pub rust_toolchain: String,
    pub environment_revision: [u8; 32],
    pub compiler_inputs: dep_witness::Witness,
}

pub(crate) fn metadata(
    root: &ResolvedRoot,
    directory: &Path,
    cancel: &AtomicBool,
) -> Result<(CargoOutput, u32), String> {
    let uid = root
        .root()
        .header()
        .uid
        .as_ref()
        .ok_or("The Scenario has no definition UID.")?;
    effective_locks::metadata(
        &root.entry,
        uid,
        effective_locks::Graph::Scenario,
        linux_environment::Profile::Virtual.cargo_target(),
        directory,
        cancel,
    )
}

pub(crate) fn compile(
    directory: &Path,
    executable: &str,
    inputs: &CheckedInputs,
    builds: &mut CargoBuilds,
    cancel: &AtomicBool,
) -> Result<Compiled, String> {
    let base = crate::bindings::artifact_directory()?.join("scenarios");
    ensure_driver_cache(&base)?;
    let backend = linux_environment::Backend::open(linux_environment::Profile::Virtual)
        .map_err(|error| format!("Cannot open the managed Scenario environment: {error}"))?;
    let target = backend.cargo_target();
    let (output, commands) = cargo_resolution::metadata(
        directory,
        Some(target),
        cargo_resolution::Request::Locked,
        cancel,
    )?;
    builds.metadata_commands += commands;
    require_success(&output)?;
    let metadata: Value =
        serde_json::from_slice(&output.stdout).map_err(|error| error.to_string())?;
    let prepared = backend.prepare(&metadata, &base, None, cancel)?;
    let builder = &prepared.builder;
    let build = builder.compile(directory, executable, inputs, &base, cancel)?;
    builds.rustc_commands += u32::from(build.invoked);
    builds.artifacts(&build.output);
    require_success(&build.output)?;
    require_inputs(inputs, cancel)?;
    let runtime = prepared.environment.image_directory().to_owned();
    let stamp = linux_environment::image_stamp(&runtime)
        .map_err(|error| format!("Cannot identify the Scenario runtime image: {error}"))?;
    let revision = Sha256::new()
        .chain_update(prepared.revision)
        .chain_update(builder.revision)
        .finalize()
        .into();
    let image = linux_vm::Image::capture(prepared.environment, &build.artifact)
        .map_err(|error| format!("Cannot capture the managed Scenario executable: {error}"))?;
    if linux_environment::image_stamp(&runtime).map_err(|error| error.to_string())? != stamp {
        return Err("The Scenario runtime image changed during preparation.".into());
    }
    Ok(Compiled {
        bytes: build.artifact,
        image,
        rust_target: target.to_owned(),
        rust_toolchain: String::from_utf8(build.toolchain).map_err(|error| error.to_string())?,
        environment_revision: revision,
        compiler_inputs: build.compiler_inputs,
    })
}

fn require_success(output: &CargoOutput) -> Result<(), String> {
    if output.success {
        Ok(())
    } else {
        Err(output.diagnostics())
    }
}

fn require_inputs(inputs: &CheckedInputs, cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Acquire) {
        return Err("Scenario preparation cancelled".into());
    }
    if inputs.changed() {
        return Err("Scenario source or dependency changed during preparation; retry".into());
    }
    Ok(())
}
