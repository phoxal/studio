//! Resolve Cargo graphs from a manifest and target-path snapshot in managed Linux.
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Write as _,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

use sha2::{Digest as _, Sha256};
use toml_edit::{Item, TableLike};

use super::{
    CargoOutput, command,
    fingerprint::{absolute_path, workspace_manifest},
    linux_builder::{self, Product},
    linux_environment::{hex, image_stamp, virtual_builder},
};

pub(super) const MAX_FILE: usize = 1024 * 1024;
const MAX_SNAPSHOT: usize = 64 * 1024 * 1024;
const MAX_PACKAGES: usize = 512;
const MAX_PATHS: usize = 16384;
const MAX_RESULT: usize = 3 * MAX_FILE + 8192;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Request {
    Resolve,
    Locked,
    Layout,
}

impl Request {
    fn label(self) -> &'static str {
        match self {
            Self::Resolve => "metadata",
            Self::Locked => "metadata-locked",
            Self::Layout => "metadata-layout",
        }
    }
}

pub(super) fn metadata(
    directory: &Path,
    target: Option<&str>,
    request: Request,
    cancel: &AtomicBool,
) -> Result<(CargoOutput, u32), String> {
    let seed = virtual_builder()?;
    let stamp = image_stamp(seed.image_directory()).map_err(|error| error.to_string())?;
    let directory = directory
        .canonicalize()
        .map_err(|error| error.to_string())?;
    let workspace = directory
        .to_str()
        .filter(|value| !value.contains(['\r', '\n']))
        .ok_or("Cargo resolution requires a UTF-8 package path")?;
    let snapshot = Snapshot::capture(&directory, cancel)?;
    let lockfile = directory.join("Cargo.lock");
    let lock = read_lock(&lockfile, request)?;
    let job = format!(
        "{workspace}\n{}\n{}",
        request.label(),
        target.unwrap_or_default()
    );
    let hash = snapshot.hash(&job, stamp);
    let key = |lock: Option<&[u8]>| {
        let result = hash
            .clone()
            .chain_update([u8::from(lock.is_some())])
            .chain_update(lock.unwrap_or_default())
            .finalize();
        hex(&result.into())
    };
    let root = crate::bindings::artifact_directory()?;
    fs::create_dir_all(&root).map_err(|error| error.to_string())?;
    let cache = root.join("cargo-resolution");
    super::ensure_driver_cache(&cache)?;
    let cached = cache.join(key(lock.as_deref()));
    let decode =
        |wire: &[u8]| linux_builder::decode(wire, Product::Metadata, |_, _| unreachable!());
    if let Ok(wire) = crate::file_io::read(&cached, MAX_RESULT)
        && let Ok(result) = decode(&wire)
        && result.output.success
        && (request != Request::Resolve || lock.as_deref() == Some(&result.artifact))
    {
        return Ok((result.output, 0));
    }

    let stage = tempfile::Builder::new()
        .prefix("resolving-")
        .tempdir_in(&cache)
        .map_err(|error| error.to_string())?;
    let input = stage.path().join("input");
    snapshot.stage(&input, &lockfile, lock.as_deref())?;
    fs::write(input.join("job"), &job).map_err(|error| error.to_string())?;
    fs::write(input.join("resolution"), []).map_err(|error| error.to_string())?;
    let ((wire, artifact), output, commands) = acquire(cancel, || {
        let guest = tempfile::tempdir_in(stage.path()).map_err(|error| error.to_string())?;
        let launch = seed
            .acquire_dependencies(guest.path(), &input)
            .map_err(|error| format!("Cannot start managed Cargo resolution: {error}"))?;
        let status = command(launch, cancel)?;
        if !status.success {
            return Err(format!(
                "Managed Cargo resolution failed.\n{}",
                status.diagnostics()
            ));
        }
        let wire = crate::file_io::read(&guest.path().join("result"), MAX_RESULT)
            .map_err(|error| error.to_string())?;
        let result = decode(&wire)?;
        Ok(((wire, result.artifact), result.output))
    })?;
    if output.success {
        if image_stamp(seed.image_directory()).map_err(|error| error.to_string())? != stamp {
            return Err("The build environment changed during Cargo resolution.".into());
        }
        let current = Snapshot::capture(&directory, cancel)?.hash(&job, stamp);
        if current.finalize() != hash.clone().finalize() || read_lock(&lockfile, request)? != lock {
            return Err(
                "Cargo inputs changed during dependency resolution. Build or check again.".into(),
            );
        }
        if request == Request::Resolve {
            if artifact.is_empty() {
                return Err("Managed Cargo resolution did not return a lockfile.".into());
            }
            if lock.as_deref() != Some(&artifact) {
                persist(&lockfile, &artifact)?;
            }
            persist(&cache.join(key(Some(&artifact))), &wire)?;
        } else {
            persist(&cached, &wire)?;
        }
    }
    Ok((output, commands))
}

pub(super) fn acquire<T>(
    cancel: &AtomicBool,
    attempt: impl Fn() -> Result<(T, CargoOutput), String>,
) -> Result<(T, CargoOutput, u32), String> {
    if cancel.load(Ordering::Acquire) {
        return Err("Preparation cancelled".into());
    }
    let mut commands = 0;
    loop {
        commands += 1;
        let (value, output) = attempt()?;
        if cancel.load(Ordering::Acquire) {
            return Err("Preparation cancelled".into());
        }
        if commands == 2
            || output.success
            || !super::registry_lookup_failed(&String::from_utf8_lossy(&output.stderr))
        {
            return Ok((value, output, commands));
        }
        // A fresh guest gets a new network attachment. Drop any partial dependency
        // disk before retrying once with the same inputs.
    }
}

pub(super) fn vendor_input(
    input: &Path,
    directory: &Path,
    lock: &[u8],
    cancel: &AtomicBool,
) -> Result<(), String> {
    let workspace = directory
        .to_str()
        .filter(|value| !value.contains(['\r', '\n']))
        .ok_or("Cargo vendoring requires a UTF-8 package path")?;
    Snapshot::capture(directory, cancel)?.stage(
        input,
        &directory.join("Cargo.lock"),
        Some(lock),
    )?;
    fs::write(input.join("job"), workspace).map_err(|error| error.to_string())
}

fn read_lock(path: &Path, request: Request) -> Result<Option<Vec<u8>>, String> {
    if request == Request::Layout {
        return Ok(None);
    }
    match crate::file_io::read(path, MAX_FILE) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error)
            if error.kind() == std::io::ErrorKind::NotFound && request == Request::Resolve =>
        {
            Ok(None)
        }
        Err(error) => Err(format!("Cannot capture {}: {error}", path.display())),
    }
}

pub(super) fn persist(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let directory = path
        .parent()
        .ok_or("Missing Cargo resolution output directory")?;
    let mut staged =
        tempfile::NamedTempFile::new_in(directory).map_err(|error| error.to_string())?;
    staged.write_all(bytes).map_err(|error| error.to_string())?;
    staged.persist(path).map_err(|error| error.to_string())?;
    Ok(())
}

fn stage_file(tree: &Path, path: &Path, bytes: &[u8]) -> Result<(), String> {
    let file = tree.join(path.strip_prefix("/").map_err(|error| error.to_string())?);
    fs::create_dir_all(
        file.parent()
            .ok_or("Missing Cargo resolution input directory")?,
    )
    .map_err(|error| error.to_string())?;
    fs::write(file, bytes).map_err(|error| error.to_string())
}

#[derive(Default)]
struct Snapshot {
    packages: BTreeSet<PathBuf>,
    files: BTreeMap<PathBuf, Vec<u8>>,
    bytes: usize,
}

impl Snapshot {
    fn capture(directory: &Path, cancel: &AtomicBool) -> Result<Self, String> {
        let mut snapshot = Self::default();
        snapshot.package(&directory.join("Cargo.toml"), cancel)?;
        Ok(snapshot)
    }

    fn stage(self, input: &Path, lockfile: &Path, lock: Option<&[u8]>) -> Result<(), String> {
        let tree = input.join("tree");
        for (path, bytes) in self.files {
            stage_file(&tree, &path, &bytes)?;
        }
        if let Some(lock) = lock {
            stage_file(&tree, lockfile, lock)?;
        }
        Ok(())
    }

    fn hash(&self, job: &str, stamp: [u8; 32]) -> Sha256 {
        let mut hash = Sha256::new()
            .chain_update(b"phoxal-linux-resolution-v1\0")
            .chain_update(stamp)
            .chain_update(job.as_bytes());
        for (path, bytes) in &self.files {
            let path = path.as_os_str().as_encoded_bytes();
            hash.update((path.len() as u64).to_le_bytes());
            hash.update(path);
            hash.update((bytes.len() as u64).to_le_bytes());
            hash.update(bytes);
        }
        hash
    }

    fn package(&mut self, manifest: &Path, cancel: &AtomicBool) -> Result<(), String> {
        if cancel.load(Ordering::Acquire) {
            return Err("Preparation cancelled".into());
        }
        let manifest = absolute_path(manifest)?;
        if !self.packages.insert(manifest.clone()) {
            return Ok(());
        }
        if self.packages.len() > MAX_PACKAGES {
            return Err(format!(
                "Cargo resolution exceeds {MAX_PACKAGES} local packages."
            ));
        }
        let directory = manifest.parent().ok_or("Missing Cargo package directory")?;
        let bytes = crate::file_io::read(&manifest, MAX_FILE)
            .map_err(|error| format!("Cannot capture {}: {error}", manifest.display()))?;
        let text = std::str::from_utf8(&bytes).map_err(|error| error.to_string())?;
        let document = text
            .parse::<toml_edit::DocumentMut>()
            .map_err(|error| format!("Cannot parse {}: {error}", manifest.display()))?;
        self.add(manifest.clone(), bytes)?;
        self.targets(directory, &document)?;
        self.package_dependencies(document.as_table(), directory, cancel)?;
        if let Some(targets) = document.get("target").and_then(Item::as_table_like) {
            for (_, target) in targets.iter() {
                if let Some(target) = target.as_table_like() {
                    self.package_dependencies(target, directory, cancel)?;
                }
            }
        }
        if let Some(patches) = document.get("patch").and_then(Item::as_table_like) {
            for (_, entry) in patches.iter() {
                self.dependencies(Some(entry), directory, cancel)?;
            }
        }
        self.dependencies(document.get("replace"), directory, cancel)?;
        if let Some(workspace) = document.get("workspace").and_then(Item::as_table_like) {
            self.dependencies(workspace.get("dependencies"), directory, cancel)?;
            self.workspace_members(workspace, directory, cancel)?;
            self.package_files(directory, workspace.get("package"))?;
        }
        if let Some(workspace) = workspace_manifest(directory)? {
            self.package(&workspace, cancel)?;
        }
        Ok(())
    }

    fn package_dependencies(
        &mut self,
        table: &dyn TableLike,
        directory: &Path,
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        for name in [
            "dependencies",
            "dev-dependencies",
            "build-dependencies",
            "dev_dependencies",
            "build_dependencies",
        ] {
            self.dependencies(table.get(name), directory, cancel)?;
        }
        Ok(())
    }

    fn workspace_members(
        &mut self,
        workspace: &dyn TableLike,
        directory: &Path,
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        let Some(members) = workspace.get("members").and_then(Item::as_array) else {
            return Ok(());
        };
        let prefix =
            glob::Pattern::escape(directory.to_str().ok_or("Invalid Cargo workspace path")?);
        let excluded = workspace
            .get("exclude")
            .and_then(Item::as_array)
            .into_iter()
            .flat_map(|entries| entries.iter().filter_map(|item| item.as_str()))
            .map(|path| absolute_path(&directory.join(path)))
            .collect::<Result<Vec<_>, _>>()?;
        for member in members.iter().filter_map(|item| item.as_str()) {
            let pattern = format!("{prefix}/{member}");
            for path in glob::glob(&pattern).map_err(|error| error.to_string())? {
                let path = absolute_path(&path.map_err(|error| error.to_string())?)?;
                if excluded.iter().any(|excluded| path.starts_with(excluded)) {
                    continue;
                }
                let candidate = path.join("Cargo.toml");
                if candidate.is_file() {
                    self.package(&candidate, cancel)?;
                }
            }
        }
        Ok(())
    }

    fn dependencies(
        &mut self,
        table: Option<&Item>,
        directory: &Path,
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        if let Some(table) = table.and_then(Item::as_table_like) {
            for (_, dependency) in table.iter() {
                if let Some(path) = dependency.get("path").and_then(Item::as_str) {
                    let manifest = directory.join(path).join("Cargo.toml");
                    if manifest.is_file() {
                        self.package(&manifest, cancel)?;
                    }
                }
            }
        }
        Ok(())
    }

    fn targets(
        &mut self,
        directory: &Path,
        document: &toml_edit::DocumentMut,
    ) -> Result<(), String> {
        if document.get("package").is_none() {
            return Ok(());
        }
        for name in [
            "src/lib.rs",
            "src/main.rs",
            "build.rs",
            "README.md",
            "README.txt",
            "README",
        ] {
            self.target(directory.join(name))?;
        }
        for name in ["src/bin", "examples", "tests", "benches"] {
            let entries = match fs::read_dir(directory.join(name)) {
                Ok(entries) => entries,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(error) => return Err(error.to_string()),
            };
            for entry in entries {
                let path = entry.map_err(|error| error.to_string())?.path();
                if path.extension().is_some_and(|ext| ext == "rs") {
                    self.target(path)?;
                } else {
                    self.target(path.join("main.rs"))?;
                }
            }
        }
        self.package_files(directory, document.get("package"))?;
        if let Some(path) = document["package"].get("build").and_then(Item::as_str) {
            self.target(directory.join(path))?;
        }
        if let Some(path) = document
            .get("lib")
            .and_then(|item| item.get("path"))
            .and_then(Item::as_str)
        {
            self.target(directory.join(path))?;
        }
        for group in ["bin", "test", "example", "bench"] {
            if let Some(items) = document.get(group).and_then(Item::as_array_of_tables) {
                for item in items {
                    if let Some(path) = item.get("path").and_then(Item::as_str) {
                        self.target(directory.join(path))?;
                    }
                }
            }
        }
        Ok(())
    }

    fn package_files(&mut self, directory: &Path, package: Option<&Item>) -> Result<(), String> {
        for entry in ["readme", "license-file"] {
            if let Some(path) = package
                .and_then(|table| table.get(entry))
                .and_then(Item::as_str)
            {
                self.target(directory.join(path))?;
            }
        }
        Ok(())
    }

    fn target(&mut self, path: PathBuf) -> Result<(), String> {
        if path.is_file() {
            let path = absolute_path(&path)?;
            if !self.files.contains_key(&path) {
                self.add(path, Vec::new())?;
            }
        }
        Ok(())
    }

    fn add(&mut self, path: PathBuf, bytes: Vec<u8>) -> Result<(), String> {
        self.bytes += bytes.len();
        if self.bytes > MAX_SNAPSHOT || self.files.len() >= MAX_PATHS {
            return Err("Cargo resolution snapshot exceeds its source limits.".into());
        }
        self.files.insert(path, bytes);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_failed_registry_lookup_uses_one_fresh_guest() {
        use std::cell::Cell;

        for (error, recover, stop, attempts) in [
            ("Could not resolve host: index.crates.io", true, false, 2),
            ("Could not resolve host: index.crates.io", false, false, 2),
            ("Could not resolve host: index.crates.io", true, true, 1),
            ("failed to select a version", false, false, 1),
            ("", false, false, 1),
        ] {
            let calls = Cell::new(0);
            let cancel = AtomicBool::new(false);
            let result = acquire(&cancel, || {
                let current = calls.get() + 1;
                calls.set(current);
                cancel.store(stop, Ordering::Release);
                Ok((
                    current,
                    CargoOutput {
                        stdout: vec![],
                        stderr: error.as_bytes().to_vec(),
                        success: error.is_empty() || (recover && current > 1),
                        truncated: false,
                    },
                ))
            });
            assert_eq!(calls.get(), attempts);
            if stop {
                assert!(matches!(result, Err(error) if error == "Preparation cancelled"));
            } else {
                let (guest, output, commands) = result.unwrap();
                assert_eq!((guest, commands), (attempts, attempts));
                assert_eq!(output.success, recover || error.is_empty());
            }
        }
    }

    #[test]
    fn resolution_captures_manifests_and_target_paths_without_source_or_cargo_config() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let write = |path: &str, content: &str| {
            let path = root.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, content).unwrap();
        };
        write(
            "workspace/Cargo.toml",
            r#"[workspace]
members = ["members/*"]
exclude = ["members/ignored"]
[workspace.dependencies]
shared = { path = "../shared" }
"#,
        );
        write(
            "workspace/members/driver/Cargo.toml",
            r#"[package]
name = "driver"
version = "1.0.0"
edition = "2024"
[lib]
path = "../../../driver-lib.rs"
[dependencies]
shared.workspace = true
"#,
        );
        write("driver-lib.rs", "contents belong only to the compiler");
        write("workspace/.cargo/config.toml", "workstation configuration");
        write(
            "workspace/.cargo/credentials.toml",
            "workstation credential",
        );
        write("workspace/members/ignored/Cargo.toml", "ignored manifest");
        write(
            "shared/Cargo.toml",
            "[package]\nname = 'shared'\nversion = '1.0.0'\n",
        );
        write("shared/src/lib.rs", "dependency contents");

        let snapshot = Snapshot::capture(&root.join("workspace"), &AtomicBool::new(false)).unwrap();
        let files = snapshot
            .files
            .keys()
            .map(|path| path.strip_prefix(&root).unwrap().to_str().unwrap())
            .collect::<Vec<_>>();
        assert_eq!(
            files,
            [
                "driver-lib.rs",
                "shared/Cargo.toml",
                "shared/src/lib.rs",
                "workspace/Cargo.toml",
                "workspace/members/driver/Cargo.toml",
            ]
        );
        assert!(snapshot.files[&root.join("driver-lib.rs")].is_empty());
        assert!(snapshot.files[&root.join("shared/src/lib.rs")].is_empty());
    }
}
