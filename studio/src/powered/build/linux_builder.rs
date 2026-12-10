//! Materialize the selected Cargo inputs for an offline Linux builder.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    os::unix::fs::PermissionsExt as _,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use sha2::{Digest as _, Sha256};

use super::{
    CargoOutput, CheckedInputs, cargo_resolution, command,
    dep_witness::{self, Scope, Witness},
    fingerprint::{absolute_path, package_files},
    port_inventory_artifact::MAX_OBJECT_BYTES,
    registry_lookup_failed,
};
use crate::runtime::{
    elf::MAX_APPLICATION_BYTES,
    native::linux_vm::{ApplicationTarget, Environment, apt},
};

const GUEST_TARGET: &str = "/run/phoxal-build/target";
const MAX_LOG: usize = 1024 * 1024;

pub(super) struct Builder {
    pub environment: Environment,
    pub revision: [u8; 32],
    pub pi_seed_revision: Option<[u8; 32]>,
    pub cargo_target: &'static str,
    pub target: ApplicationTarget,
    pub sysroot: Option<PathBuf>,
    pub sysroot_apt: Option<String>,
    pub raspbian_packages: Option<crate::powered::raspbian_packages::Selection>,
}

pub(super) struct Build {
    pub output: CargoOutput,
    pub artifact: Vec<u8>,
    pub toolchain: Vec<u8>,
    pub compiler_inputs: Witness,
    pub invoked: bool,
}

#[derive(Clone, Copy)]
enum Job<'a> {
    Build(&'a str),
    Check {
        binary: Option<&'a str>,
        features: &'a str,
    },
    CheckEvidence(&'a serde_json::Value),
    Object {
        library: &'a str,
        features: &'a str,
    },
}

#[derive(Clone, Copy)]
pub(super) enum Product {
    Executable(ApplicationTarget),
    Check,
    CheckEvidence,
    Object,
    Metadata,
}

impl Builder {
    pub(super) fn require_current(&self, source: Option<&Path>) -> Result<(), String> {
        if let Some(seed) = self.pi_seed_revision {
            let (_, _, revision) = crate::linux_setup::pi_builder::builder()?;
            if revision != seed {
                return Err("The Raspberry Pi build environment changed during capture.".into());
            }
        }
        if let (Some(selection), Some(source)) = (&self.raspbian_packages, source) {
            selection.require_current_for_source(source)?;
        }
        Ok(())
    }

    pub fn compile(
        &self,
        package: &Path,
        binary: &str,
        inputs: &CheckedInputs,
        cache: &Path,
        cancel: &AtomicBool,
    ) -> Result<Build, String> {
        self.run(package, Job::Build(binary), inputs, cache, cancel)
    }

    pub fn check(
        &self,
        package: &Path,
        binary: Option<&str>,
        inputs: &CheckedInputs,
        cache: &Path,
        cancel: &AtomicBool,
    ) -> Result<CargoOutput, String> {
        self.run(
            package,
            Job::Check {
                binary,
                features: "",
            },
            inputs,
            cache,
            cancel,
        )
        .map(|checked| checked.output)
    }

    pub(super) fn check_features(
        &self,
        package: &Path,
        features: &str,
        inputs: &CheckedInputs,
        cache: &Path,
        cancel: &AtomicBool,
    ) -> Result<CargoOutput, String> {
        self.run(
            package,
            Job::Check {
                binary: None,
                features,
            },
            inputs,
            cache,
            cancel,
        )
        .map(|result| result.output)
    }

    pub(super) fn check_hardware(
        &self,
        package: &Path,
        metadata: &serde_json::Value,
        inputs: &CheckedInputs,
        cache: &Path,
        cancel: &AtomicBool,
    ) -> Result<Build, String> {
        self.run(package, Job::CheckEvidence(metadata), inputs, cache, cancel)
    }

    pub(super) fn object(
        &self,
        package: &Path,
        library: &str,
        features: &str,
        inputs: &CheckedInputs,
        cache: &Path,
        cancel: &AtomicBool,
    ) -> Result<Build, String> {
        self.run(
            package,
            Job::Object { library, features },
            inputs,
            cache,
            cancel,
        )
    }

    fn run(
        &self,
        package: &Path,
        job: Job<'_>,
        inputs: &CheckedInputs,
        cache: &Path,
        cancel: &AtomicBool,
    ) -> Result<Build, String> {
        let mut key = Sha256::new()
            .chain_update(b"phoxal-linux-cargo-cache-v2\0")
            .chain_update(self.revision)
            .chain_update(self.cargo_target.as_bytes())
            .chain_update(b"\0")
            .chain_update(package.as_os_str().as_encoded_bytes());
        match job {
            Job::Check { binary, features } => {
                key.update(b"\0check\0");
                key.update(binary.unwrap_or_default().as_bytes());
                key.update(b"\0");
                key.update(features.as_bytes());
            }
            Job::Object { library, features } => {
                key.update(b"\0object\0");
                key.update(library.as_bytes());
                key.update(b"\0");
                key.update(features.as_bytes());
            }
            Job::CheckEvidence(_) => key.update(b"\0check-evidence\0"),
            Job::Build(_) => {}
        }
        let key = key.finalize().into();
        let base = cache
            .join("linux-builders")
            .join(super::linux_environment::hex(&key));
        let input = base.join("input");
        fs::create_dir_all(&input).map_err(|error| error.to_string())?;
        let (sources, staged) = snapshot(&input.join("tree"), package, inputs, cancel)?;
        let guest_target = Path::new(GUEST_TARGET);
        let (selector, operation, features, product) = match job {
            Job::Build(binary) => (binary, "", "", Product::Executable(self.target)),
            Job::Check { binary, features } => (
                binary.unwrap_or_default(),
                "check\n",
                features,
                Product::Check,
            ),
            Job::Object { library, features } => (library, "object\n", features, Product::Object),
            Job::CheckEvidence(_) => ("", "check-evidence\n", "", Product::CheckEvidence),
        };
        let admit = |bytes: &[u8], output: &CargoOutput| {
            if let Job::CheckEvidence(metadata) = job {
                return staged.require_check(metadata, guest_target, bytes, output);
            }
            let release = guest_target.join(self.cargo_target).join("release");
            let guest_artifact = if matches!(product, Product::Object) {
                release.join(format!("lib{selector}.rlib"))
            } else {
                release.join(selector)
            };
            staged.require(
                bytes,
                &guest_artifact,
                guest_target,
                &output.stdout,
                absolute_path,
            )
        };
        let relative = package
            .strip_prefix("/")
            .map_err(|error| error.to_string())?;
        let lock = fs::read(input.join("tree").join(relative).join("Cargo.lock"))
            .map_err(|error| format!("Cannot read the captured Cargo.lock: {error}"))?;
        let build_revision: [u8; 32] = Sha256::new()
            .chain_update(sources)
            .chain_update(&lock)
            .finalize()
            .into();
        let cached_result = base.join("last-success");
        if let Ok(wire) = fs::read(&cached_result)
            && let Some(result) = wire.strip_prefix(&build_revision)
            && let Ok(mut build) = decode(result, product, admit)
            && build.output.success
        {
            build.invoked = false;
            if matches!(product, Product::Executable(_)) {
                build.output.stdout.clear();
                build.output.stderr.clear();
                build.output.truncated = false;
            }
            return Ok(build);
        }
        let workspace = package
            .to_str()
            .filter(|value| value.starts_with('/') && !value.contains(['\r', '\n']))
            .ok_or("Linux Cargo preparation needs an absolute UTF-8 package path")?;
        fs::write(
            input.join("job"),
            format!("{workspace}\n{selector}\n{operation}{features}"),
        )
        .map_err(|error| error.to_string())?;
        fs::write(input.join("target"), format!("{}\n", self.cargo_target))
            .map_err(|error| format!("Cannot stage the Linux Cargo target: {error}"))?;
        if let Some(requirements) = &self.sysroot_apt {
            fs::write(input.join(apt::SYSROOT_REQUEST_FILE), requirements)
                .map_err(|error| format!("Cannot stage the sysroot APT requirements: {error}"))?;
        }
        let dependencies = self.acquire_dependencies(package, &lock, cache, cancel)?;

        let target_cache = base.join("cargo-disk");
        let stage = tempfile::Builder::new()
            .prefix("building-")
            .tempdir_in(&base)
            .map_err(|error| error.to_string())?;
        let launch = self
            .environment
            .build(
                stage.path(),
                &input,
                &target_cache,
                &dependencies,
                self.sysroot.as_deref(),
            )
            .map_err(|error| format!("Cannot start the Linux Cargo guest: {error}"))?;
        let status = command(launch, cancel)?;
        if !status.success {
            return Err(format!(
                "Linux Cargo guest failed: {}",
                String::from_utf8_lossy(&status.stderr).trim()
            ));
        }
        let wire = fs::read(stage.path().join("result")).map_err(|error| error.to_string())?;
        let build = decode(&wire, product, admit)?;
        if build.output.success {
            if cancel.load(Ordering::Acquire) {
                return Err("Preparation cancelled".into());
            }
            if !matches!(product, Product::CheckEvidence) {
                fs::rename(stage.path().join("cache"), &target_cache)
                    .map_err(|error| error.to_string())?;
            }
            use std::io::Write as _;
            let candidate = stage.path().join("last-success");
            let mut file = fs::File::create_new(&candidate).map_err(|error| error.to_string())?;
            file.write_all(&build_revision)
                .and_then(|_| file.write_all(&wire))
                .map_err(|error| error.to_string())?;
            fs::rename(candidate, cached_result).map_err(|error| error.to_string())?;
        }
        Ok(build)
    }

    pub(super) fn language_server(
        &self,
        directory: &Path,
        package: &Path,
        inputs: &CheckedInputs,
        cache: &Path,
        cancel: &AtomicBool,
    ) -> Result<std::process::Command, String> {
        let input = directory.join("input");
        snapshot(&input.join("tree"), package, inputs, cancel)?;
        let workspace = package
            .to_str()
            .filter(|s| !s.contains(['\n', '\r']))
            .ok_or("Language analysis needs a UTF-8 package path.")?;
        fs::write(input.join("job"), workspace).map_err(|e| e.to_string())?;
        fs::write(input.join("language-server"), []).map_err(|e| e.to_string())?;
        let lock = fs::read(
            input
                .join("tree")
                .join(package.strip_prefix("/").map_err(|e| e.to_string())?)
                .join("Cargo.lock"),
        )
        .map_err(|e| format!("Cannot read captured Cargo.lock: {e}"))?;
        let dependencies = self.acquire_dependencies(package, &lock, cache, cancel)?;
        self.environment
            .language_server(directory, &input, &dependencies)
            .map_err(|e| e.to_string())
    }

    fn acquire_dependencies(
        &self,
        package: &Path,
        lock: &[u8],
        cache: &Path,
        cancel: &AtomicBool,
    ) -> Result<PathBuf, String> {
        let key = Sha256::new()
            .chain_update(b"phoxal-linux-cargo-dependencies-v1\0")
            .chain_update(self.revision)
            .chain_update(lock)
            .finalize()
            .into();
        let directory = cache.join("linux-dependencies");
        let destination = directory.join(super::linux_environment::hex(&key));
        if destination.is_file() {
            return Ok(destination);
        }
        fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
        let acquire = || -> Result<_, String> {
            let stage = tempfile::Builder::new()
                .prefix("acquiring-")
                .tempdir_in(&directory)
                .map_err(|error| error.to_string())?;
            let input = stage.path().join("input");
            cargo_resolution::vendor_input(&input, package, lock, cancel)?;
            let launch = self
                .environment
                .acquire_dependencies(stage.path(), &input)
                .map_err(|error| {
                    format!("Cannot start the Linux Cargo dependency guest: {error}")
                })?;
            let status = command(launch, cancel)?;
            if !status.success {
                return Err(format!(
                    "Linux Cargo dependency guest failed: {}",
                    String::from_utf8_lossy(&status.stderr).trim()
                ));
            }
            let wire = fs::read(stage.path().join("result")).map_err(|error| error.to_string())?;
            let acquired = decode(&wire, Product::Check, |_, _| unreachable!())?;
            Ok((stage, acquired.output))
        };
        let (mut stage, mut output) = acquire()?;
        if !output.success
            && registry_lookup_failed(&String::from_utf8_lossy(&output.stderr))
            && !cancel.load(Ordering::Acquire)
        {
            // A new guest gets a fresh network attachment. Discard its predecessor's
            // partial disk before retrying the same locked inputs once.
            drop(stage);
            (stage, output) = acquire()?;
        }
        if !output.success {
            return Err(format!(
                "Cannot acquire locked dependencies in Linux: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ));
        }
        if cancel.load(Ordering::Acquire) {
            return Err("Preparation cancelled".into());
        }
        // All writers hold the build cache lease. The guest unmounts the disk before
        // acknowledging success, so no partial acquisition can replace a usable disk.
        fs::rename(stage.path().join("dependencies"), &destination)
            .map_err(|error| error.to_string())?;
        Ok(destination)
    }
}

fn snapshot(
    tree: &Path,
    package: &Path,
    inputs: &CheckedInputs,
    cancel: &AtomicBool,
) -> Result<([u8; 32], Scope), String> {
    fs::create_dir_all(tree).map_err(|error| error.to_string())?;
    let mut files = BTreeMap::new();
    let mut add = |destination: PathBuf, source: PathBuf| -> Result<(), String> {
        if files
            .get(&destination)
            .is_some_and(|captured| captured != &source)
        {
            return Err(format!(
                "Captured Cargo inputs disagree at {}.",
                destination.display()
            ));
        }
        files.insert(destination, source);
        Ok(())
    };
    for (destination, root) in std::iter::once((package, package)).chain(inputs.directories()) {
        for path in package_files(root)? {
            let relative = path.strip_prefix(root).map_err(|error| error.to_string())?;
            add(destination.join(relative), path)?;
        }
    }
    for (destination, source) in inputs.extra_files() {
        add(destination.to_path_buf(), source.to_path_buf())?;
    }
    let mut scope = Scope::default();
    let roots = std::iter::once(package)
        .chain(inputs.directories().map(|(staged, _)| staged))
        .collect::<Vec<_>>();
    let mut staged = BTreeSet::new();
    let mut remaining = 64 * 1024 * 1024;
    let mut hash = Sha256::new();
    for (file, canonical) in files {
        if cancel.load(Ordering::Acquire) {
            return Err("Preparation cancelled".into());
        }
        let relative = file.strip_prefix("/").map_err(|error| error.to_string())?;
        if relative
            .components()
            .any(|part| !matches!(part, std::path::Component::Normal(_)))
        {
            return Err(format!(
                "Linux Cargo input path is not normalized: {}",
                file.display()
            ));
        }
        let output = tree.join(relative);
        let new = crate::file_io::read(&canonical, remaining).map_err(|error| error.to_string())?;
        remaining -= new.len();
        let mode = fs::metadata(&canonical)
            .map_err(|error| error.to_string())?
            .permissions()
            .mode();
        let exported: u32 = if mode & 0o111 == 0 { 0o644 } else { 0o755 };
        let path_bytes = relative.as_os_str().as_encoded_bytes();
        hash.update((path_bytes.len() as u64).to_le_bytes());
        hash.update(path_bytes);
        hash.update(exported.to_le_bytes());
        hash.update((new.len() as u64).to_le_bytes());
        hash.update(&new);
        if fs::read(&output).ok().as_deref() != Some(&new) {
            fs::create_dir_all(output.parent().ok_or("Missing Cargo input parent")?)
                .map_err(|error| error.to_string())?;
            fs::write(&output, new).map_err(|error| error.to_string())?;
        }
        if fs::metadata(&output)
            .map_err(|error| error.to_string())?
            .permissions()
            .mode()
            & 0o777
            != exported
        {
            fs::set_permissions(&output, fs::Permissions::from_mode(exported))
                .map_err(|error| error.to_string())?;
        }
        staged.insert(output);
        scope.source(file, &roots);
    }
    remove_old_inputs(tree, &staged).map_err(|error| error.to_string())?;
    Ok((hash.finalize().into(), scope))
}

fn remove_old_inputs(directory: &Path, staged: &BTreeSet<PathBuf>) -> std::io::Result<()> {
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type()?.is_dir() {
            remove_old_inputs(&path, staged)?;
            if fs::read_dir(&path)?.next().is_none() {
                fs::remove_dir(path)?;
            }
        } else if !staged.contains(&path) {
            fs::remove_file(path)?;
        }
    }
    Ok(())
}

pub(super) fn decode(
    wire: &[u8],
    product: Product,
    admit: impl FnOnce(&[u8], &CargoOutput) -> Witness,
) -> Result<Build, String> {
    let invalid = || "Invalid Linux Cargo result".to_owned();
    let (header, mut wire) = wire.split_at_checked(10).ok_or_else(invalid)?;
    if &header[..8] != b"PXBUILD2" || header[8] > 1 || header[9] > 1 {
        return Err(invalid());
    }
    let mut field = |limit| {
        let (length, body) = wire.split_at_checked(4).ok_or_else(invalid)?;
        let length = u32::from_le_bytes(length.try_into().expect("length field")) as usize;
        if length > limit {
            return Err(invalid());
        }
        let (bytes, remainder) = body.split_at_checked(length).ok_or_else(invalid)?;
        wire = remainder;
        Ok(bytes.to_vec())
    };
    let toolchain = field(4096)?;
    let stdout = field(MAX_LOG)?;
    let stderr = field(MAX_LOG)?;
    let success = header[8] == 1;
    let (artifact_limit, dependency_limit) = match (success, product) {
        (true, Product::Executable(_)) => (MAX_APPLICATION_BYTES, dep_witness::MAX_BYTES),
        (true, Product::Object) => (MAX_OBJECT_BYTES, dep_witness::MAX_BYTES),
        (true, Product::CheckEvidence) => (0, dep_witness::CHECK_EVIDENCE_LIMIT),
        (true, Product::Metadata) => (MAX_LOG, 0),
        _ => (0, 0),
    };
    let artifact = field(artifact_limit)?;
    let dependencies = field(dependency_limit)?;
    if !wire.is_empty() || (success && toolchain.is_empty()) {
        return Err(invalid());
    }
    match (success, product) {
        (true, Product::Executable(target)) => target
            .validate_elf(&artifact)
            .map_err(|error| format!("Linux Cargo result: {error}"))?,
        (true, Product::Object) if !artifact.starts_with(b"\x7fELF") => return Err(invalid()),
        _ => {}
    }
    let output = CargoOutput {
        stdout,
        stderr,
        success,
        truncated: header[9] == 1,
    };
    let compiler_inputs = if matches!(product, Product::Check) {
        Err(Arc::from(
            "Cargo checked the package without producing an executable.",
        ))
    } else if !success {
        Err(Arc::from("Cargo did not build the Host application."))
    } else if dependencies.is_empty() {
        Err(Arc::from(
            "The Linux Cargo builder did not report compiler dependencies.",
        ))
    } else {
        admit(&dependencies, &output)
    };
    Ok(Build {
        compiler_inputs,
        output,
        artifact,
        toolchain,
        invoked: true,
    })
}
