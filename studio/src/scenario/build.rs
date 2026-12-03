//! Compile a Scenario executable from the exact saved source and SDK inputs.
use super::*;
use crate::powered::build::{
    CargoBuilds, composition::scenario_application, generated_application, lease, resolved_sdk,
};

const CARGO_LOCK_LIMIT: usize = 1024 * 1024;

pub(super) fn compile(
    scene: Arc<Scene>,
    authored: &crate::source::TestProgram,
    cancel: &AtomicBool,
    builds: &mut CargoBuilds,
    interrupt: &RunInterrupt,
) -> Result<Prepared, String> {
    if cancel.load(Ordering::Acquire) {
        return Err("Scenario preparation cancelled".into());
    }
    let entry = manifest(&scene.root, authored)?;
    let _lease = lease(cancel)?;
    let mode = HostMode::LinuxVm;
    let (manifest, code) = scenario_application(&scene.root, &entry)?;
    let (directory, executable) = generated_application("scenario", manifest, &code)?;
    let (output, commands) =
        crate::powered::build::scenario::metadata(&scene.root, &directory, cancel)?;
    builds.metadata_commands += commands;
    if !output.success {
        return Err(format!(
            "Scenario Cargo metadata failed: {}",
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    let metadata: serde_json::Value =
        serde_json::from_slice(&output.stdout).map_err(|e| e.to_string())?;
    let sdk_version = resolved_sdk(&metadata)?.to_string();
    let inputs = CheckedInputs::capture(&metadata)?;
    let compiled =
        crate::powered::build::scenario::compile(&directory, &executable, &inputs, builds, cancel)
            .map_err(|error| format!("Scenario {} preparation failed.\n{error}", authored.id))?;
    let cargo_lock = crate::file_io::read(&directory.join("Cargo.lock"), CARGO_LOCK_LIMIT)
        .map_err(|error| format!("Cannot read the Scenario Cargo lockfile: {error}"))?;
    if cancel.load(Ordering::Acquire) {
        return Err("Scenario preparation cancelled".into());
    }
    let mut hash = Sha256::new();
    hash.update(inputs.revision());
    hash.update(compiled.rust_toolchain.as_bytes());
    hash.update(&cargo_lock);
    hash.update(mode.transport().as_bytes());
    hash.update(compiled.rust_target.as_bytes());
    hash.update(compiled.environment_revision);
    let prepared = Prepared {
        scene,
        id: authored.id.to_string(),
        timeout_ns: authored.timeout_ns,
        rust_toolchain: compiled.rust_toolchain,
        sdk_version,
        source_revision: hash.finalize().into(),
        bytes: Arc::new(compiled.bytes),
        image: program::Image::new(compiled.image),
        rust_target: compiled.rust_target,
        program_inputs: Arc::new(ProgramInputs {
            rust: inputs,
            cargo_lock,
            compiler_inputs: compiled.compiler_inputs,
        }),
    };
    // Describe does not construct the authored Program or admit a physics world.
    let mut vm = prepared.image.start(interrupt)?;
    describe(
        &mut vm,
        &prepared,
        "prepare",
        super::RunGeneration::INITIAL,
        0,
    )?;
    Ok(prepared)
}

pub(crate) fn manifest(
    root: &crate::resolution::ResolvedRoot,
    authored: &crate::source::TestProgram,
) -> Result<PathBuf, String> {
    let entry = root
        .entry
        .parent()
        .ok_or("Scenario has no package directory")?
        .join(&authored.manifest)
        .canonicalize()
        .map_err(|error| {
            let path = &authored.manifest;
            if error.kind() == std::io::ErrorKind::NotFound {
                format!("Scenario manifest unavailable at {path}.")
            } else {
                format!("Scenario manifest unavailable at {path}. {error}")
            }
        })?;
    if !entry.starts_with(&root.package) || entry == root.entry {
        return Err("Scenario manifest must remain inside its captured Scenario package".into());
    }
    if !entry.is_file() {
        return Err("Scenario requires an ordinary Cargo manifest file".into());
    }
    Ok(entry)
}
