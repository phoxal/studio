//! Project-owned dependency selection for generated execution and check packages.
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

use phoxal::model::identity::DefinitionUid;
use phoxal_tooling::project;

use super::{
    CargoOutput, acquire_lease, cargo_metadata_on,
    cargo_resolution::{MAX_FILE, persist},
    resolved_sdk,
};

pub(super) enum Graph {
    Simulation,
    Scenario,
    Hardware,
    HardwareCheck,
}

impl Graph {
    fn directory(&self) -> &'static str {
        match self {
            Self::Simulation => "simulation",
            Self::Scenario => "scenario",
            Self::Hardware => "hardware",
            Self::HardwareCheck => "hardware-check",
        }
    }
}

pub(super) fn simulation_context<'a>(world: &'a Path, system: &'a Path) -> &'a Path {
    if project::directory(world).is_some() {
        world
    } else {
        // A temporary simulation has a disposable Scene but an authored System.
        system
    }
}

pub(super) fn metadata(
    source: &Path,
    definition: &DefinitionUid,
    graph: Graph,
    target: &str,
    wrapper: &Path,
    cancel: &AtomicBool,
) -> Result<(CargoOutput, u32), String> {
    let filter = match graph {
        Graph::Simulation | Graph::Scenario => None,
        Graph::Hardware | Graph::HardwareCheck => Some(target),
    };
    let Some(project) =
        project::directory(source).filter(|_| !crate::documents::catalog_source(source))
    else {
        return cargo_metadata_on(wrapper, filter, cancel);
    };
    if cancel.load(Ordering::Acquire) {
        return Err("Preparation cancelled".into());
    }
    let directory = lock_directory(project, definition, graph, target)?;
    let saved = directory.join("Cargo.lock");
    // Lock the directory so cooperating processes can atomically replace Cargo.lock.
    let file = fs::File::open(&directory)
        .map_err(|error| format!("Cannot open {}: {error}", directory.display()))?;
    let _lease = acquire_lease(file, &directory, cancel)?;
    let previous = read_lock(&saved)?;
    let staged = wrapper.join("Cargo.lock");
    if let Some(lock) = &previous
        && read_lock(&staged)?.as_ref() != Some(lock)
    {
        write_lock(&staged, lock)?;
    }
    let (output, commands) = cargo_metadata_on(wrapper, filter, cancel)?;
    if output.success && !output.truncated {
        let metadata = serde_json::from_slice(&output.stdout)
            .map_err(|error| format!("Cannot read the resolved Cargo metadata: {error}"))?;
        resolved_sdk(&metadata)?;
        let effective =
            read_lock(&staged)?.ok_or("Cargo did not produce an effective lockfile.")?;
        if cancel.load(Ordering::Acquire) {
            return Err("Preparation cancelled".into());
        }
        if read_lock(&saved)? != previous {
            return Err(format!(
                "{} changed during Cargo resolution. Build or check again.",
                saved.display()
            ));
        }
        if previous.as_deref() != Some(&effective) {
            write_lock(&saved, &effective)?;
        }
    }
    Ok((output, commands))
}

fn lock_directory(
    project: &Path,
    definition: &DefinitionUid,
    graph: Graph,
    target: &str,
) -> Result<PathBuf, String> {
    if target.is_empty()
        || !target
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    {
        return Err(format!(
            "Invalid Rust target {target:?} for the Project dependency lock."
        ));
    }
    let mut path = project.to_path_buf();
    for segment in [
        project::DEPENDENCY_LOCKS,
        definition.token(),
        graph.directory(),
        target,
    ] {
        path.push(segment);
        match fs::create_dir(&path) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(format!("Cannot create {}: {error}", path.display())),
        }
        if !path.is_dir() || path.canonicalize().ok().as_deref() != Some(path.as_path()) {
            return Err(format!(
                "{} must be an ordinary directory inside the Project.",
                path.display()
            ));
        }
    }
    Ok(path)
}

fn read_lock(path: &Path) -> Result<Option<Vec<u8>>, String> {
    match crate::file_io::read(path, MAX_FILE) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("Cannot read {}: {error}", path.display())),
    }
}

fn write_lock(path: &Path, bytes: &[u8]) -> Result<(), String> {
    persist(path, bytes).map_err(|error| format!("Cannot save {}: {error}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn temporary_scene_uses_the_system_project_and_saved_scene_uses_its_own_project() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        for name in ["system-project", "scene-project"] {
            let project = root.join(name);
            fs::create_dir(&project).unwrap();
            fs::write(project.join(project::MANIFEST), "").unwrap();
        }
        let system = root.join("system-project/system.xml");
        let saved = root.join("scene-project/scene.xml");
        let temporary = root.join("preview/scene.xml");
        assert_eq!(simulation_context(&saved, &system), saved);
        assert_eq!(simulation_context(&temporary, &system), system);
    }

    #[test]
    fn effective_locks_keep_targets_and_execution_graphs_independent() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        let uid = DefinitionUid::from_bytes([7; 16]).unwrap();
        let arm = "armv7-unknown-linux-gnueabihf";
        let arm64 = "aarch64-unknown-linux-gnu";
        let simulation = lock_directory(&root, &uid, Graph::Simulation, arm).unwrap();
        let hardware = lock_directory(&root, &uid, Graph::Hardware, arm).unwrap();
        let other_target = lock_directory(&root, &uid, Graph::Simulation, arm64).unwrap();
        write_lock(&simulation.join("Cargo.lock"), b"simulation selection").unwrap();
        write_lock(&hardware.join("Cargo.lock"), b"hardware selection").unwrap();
        assert!(
            read_lock(&other_target.join("Cargo.lock"))
                .unwrap()
                .is_none()
        );
        assert_eq!(
            read_lock(&simulation.join("Cargo.lock")).unwrap().unwrap(),
            b"simulation selection",
        );
        assert_eq!(
            read_lock(&hardware.join("Cargo.lock")).unwrap().unwrap(),
            b"hardware selection",
        );
    }
}
