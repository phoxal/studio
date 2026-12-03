//! Admit the compiler-reported inputs to a release before offering the artifact.
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::Arc,
};

#[path = "../../../../crates/runtime/platform/linux-vm/dep_info.rs"]
mod dep_info;

use super::fingerprint::absolute_path;

pub(super) use dep_info::MAX_BYTES;
pub(super) const CHECK_EVIDENCE_LIMIT: usize = 8 * 1024 * 1024;
pub(crate) type Witness = Result<(), Arc<str>>;

#[derive(Default)]
pub(super) struct Scope {
    files: BTreeSet<PathBuf>,
    directories: BTreeSet<PathBuf>,
}

impl Scope {
    pub(super) fn source(&mut self, file: PathBuf, roots: &[&Path]) {
        for ancestor in file.ancestors().skip(1) {
            if !roots.iter().any(|root| ancestor.starts_with(root)) {
                break;
            }
            self.directories.insert(ancestor.to_path_buf());
        }
        self.files.insert(file);
    }

    pub(super) fn require(
        &self,
        bytes: &[u8],
        artifact: &Path,
        target_directory: &Path,
        cargo_report: &[u8],
        resolve: impl Fn(&Path) -> Result<PathBuf, String>,
    ) -> Witness {
        let paths = dep_info::parse(bytes, artifact).map_err(Arc::from)?;
        self.require_paths(
            paths,
            &build_outputs(cargo_report, target_directory, "release"),
            resolve,
        )
        .map_err(Arc::from)
    }

    fn require_paths(
        &self,
        dependencies: Vec<PathBuf>,
        build_outputs: &BTreeSet<PathBuf>,
        resolve: impl Fn(&Path) -> Result<PathBuf, String>,
    ) -> Result<(), String> {
        for dependency in dependencies {
            let path = resolve(&dependency)?;
            if !self.files.contains(&path)
                && !self.directories.contains(&path)
                && !build_outputs.iter().any(|folder| path.starts_with(folder))
            {
                return Err(format!(
                    "Compiler input {} was outside the captured Cargo sources. Keep its source in a declared Project package.",
                    dependency.display()
                ));
            }
        }
        Ok(())
    }
    /// Validate bounded guest evidence for every compiled local package.
    pub(super) fn require_check(
        &self,
        metadata: &serde_json::Value,
        target: &Path,
        archive: &[u8],
        output: &super::CargoOutput,
    ) -> Witness {
        require_check(self, metadata, target, archive, output).map_err(Arc::from)
    }
}

fn require_check(
    scope: &Scope,
    metadata: &serde_json::Value,
    target: &Path,
    archive: &[u8],
    output: &super::CargoOutput,
) -> Result<(), String> {
    if !output.success || output.truncated {
        return Err(
            "The compile check did not return complete compiler dependency evidence.".into(),
        );
    }
    let root = metadata["resolve"]["root"]
        .as_str()
        .ok_or("Cargo metadata did not identify the generated application.")?;
    let mut packages = BTreeMap::new();
    for package in metadata["packages"]
        .as_array()
        .ok_or("Cargo metadata missing packages")?
    {
        let id = package["id"]
            .as_str()
            .ok_or("Cargo metadata missing a package ID.")?;
        let manifest = package["manifest_path"]
            .as_str()
            .ok_or("Cargo metadata missing a manifest path.")?;
        packages.insert(id, (Path::new(manifest), package["source"].is_null()));
    }
    let evidence = check_archive(archive)?;
    let read = |file: &Path| {
        file.strip_prefix(target)
            .ok()
            .and_then(|path| evidence.get(path).copied())
            .ok_or_else(|| {
                format!(
                    "Cargo did not return compiler evidence at {}.",
                    file.display()
                )
            })
    };
    let generated = build_outputs(&output.stdout, target, "debug");
    let mut saw_root = false;
    let mut finished = false;
    let mut checked = BTreeSet::new();
    let mut scripts = BTreeSet::new();
    let mut ran_scripts = BTreeSet::new();
    for line in output
        .stdout
        .split(|byte| *byte == b'\n')
        .filter(|line| !line.is_empty())
    {
        let record: serde_json::Value = serde_json::from_slice(line)
            .map_err(|_| "Could not read the compile check’s compiler artifact record.")?;
        if record["reason"] == "build-finished" {
            finished = record["success"] == true;
        }
        if record["reason"] != "compiler-artifact" && record["reason"] != "build-script-executed" {
            continue;
        }
        let id = record["package_id"]
            .as_str()
            .ok_or("A compiler artifact has no package ID.")?;
        let &(manifest, local) = packages.get(id).ok_or_else(|| {
            format!("The compile check used {id}, which is outside its locked Cargo metadata.")
        })?;
        if !local {
            continue;
        }
        let directory = manifest
            .parent()
            .ok_or("A compiler artifact has no package directory.")?;
        if record["reason"] == "build-script-executed" {
            require_build_script_inputs(scope, directory, &record, &generated, read)?;
            ran_scripts.insert(manifest);
            continue;
        }
        if record["manifest_path"].as_str().map(Path::new) != Some(manifest) {
            return Err(format!(
                "Compiler evidence does not identify the selected manifest {}.",
                manifest.display()
            ));
        }
        let build_script = record["target"]["kind"]
            .as_array()
            .is_some_and(|kinds| kinds.iter().any(|kind| kind == "custom-build"));
        if build_script {
            scripts.insert(manifest);
        }
        let sidecar = check_sidecar(&record, target, build_script).ok_or_else(|| {
            format!(
                "Cargo did not identify the compile check dependencies for {}.",
                manifest.display()
            )
        })?;
        if checked.insert(sidecar.clone()) {
            let bytes = read(&sidecar)?;
            // Rustc puts the sidecar's own rule first, then emits artifact
            // aliases, phony rules, and optional environment annotations.
            let rule = bytes
                .split_inclusive(|byte| *byte == b'\n')
                .next()
                .ok_or("The rustc dependency sidecar is empty.")?;
            let dependencies = dep_info::parse_rule(rule, &sidecar, Some(directory))?;
            scope.require_paths(dependencies, &generated, absolute_path)?;
        }
        saw_root |= id == root;
    }
    if !finished || !saw_root {
        return Err(
            "Cargo did not report completed compiler evidence for the generated application."
                .into(),
        );
    }
    if let Some(manifest) = scripts.difference(&ran_scripts).next() {
        return Err(format!(
            "Cargo did not report inputs from the build script at {}.",
            manifest.display()
        ));
    }
    Ok(())
}

fn check_archive(mut archive: &[u8]) -> Result<BTreeMap<&Path, &[u8]>, String> {
    let invalid = || "Invalid managed compiler evidence.".to_owned();
    fn field<'a>(input: &mut &'a [u8], limit: usize) -> Option<&'a [u8]> {
        let (size, remainder) = input.split_at_checked(4)?;
        let size = u32::from_le_bytes(size.try_into().ok()?) as usize;
        if size > limit {
            return None;
        }
        let (bytes, remainder) = remainder.split_at_checked(size)?;
        *input = remainder;
        Some(bytes)
    }
    if archive.len() > CHECK_EVIDENCE_LIMIT {
        return Err(invalid());
    }
    let mut files = BTreeMap::new();
    while !archive.is_empty() {
        let path = std::str::from_utf8(field(&mut archive, 1024).ok_or_else(invalid)?)
            .map(Path::new)
            .map_err(|_| invalid())?;
        let bytes = field(&mut archive, MAX_BYTES).ok_or_else(invalid)?;
        if path.as_os_str().is_empty()
            || !path
                .components()
                .all(|part| matches!(part, std::path::Component::Normal(_)))
            || files.insert(path, bytes).is_some()
        {
            return Err(invalid());
        }
    }
    Ok(files)
}

fn check_sidecar(record: &serde_json::Value, target: &Path, build_script: bool) -> Option<PathBuf> {
    record["filenames"].as_array()?.iter().find_map(|output| {
        let artifact = Path::new(output.as_str()?);
        let relative = artifact.strip_prefix(target).ok()?;
        if !relative
            .components()
            .all(|part| matches!(part, std::path::Component::Normal(_)))
        {
            return None;
        }
        let parent = relative.parent()?;
        if build_script {
            if artifact.file_name()? != "build-script-build"
                || parent.parent()?.file_name()? != "build"
                || parent.parent()?.parent()?.file_name()? != "debug"
            {
                return None;
            }
            let (_, suffix) = parent.file_name()?.to_str()?.rsplit_once('-')?;
            return Some(artifact.with_file_name(format!("build_script_build-{suffix}.d")));
        }
        if parent.file_name()? != "deps"
            || parent.parent()?.file_name()? != "debug"
            || !matches!(artifact.extension()?.to_str()?, "rmeta" | "rlib" | "so")
        {
            return None;
        }
        let base = artifact.file_stem()?.to_str()?.strip_prefix("lib")?;
        Some(artifact.with_file_name(format!("{base}.d")))
    })
}

fn require_build_script_inputs<'a>(
    scope: &Scope,
    directory: &Path,
    record: &serde_json::Value,
    generated: &BTreeSet<PathBuf>,
    read: impl Fn(&Path) -> Result<&'a [u8], String>,
) -> Result<(), String> {
    let out_dir = record["out_dir"]
        .as_str()
        .map(Path::new)
        .filter(|path| generated.contains(*path))
        .ok_or("Cargo did not identify the build script's output directory.")?;
    let output = out_dir
        .parent()
        .expect("Cargo out directory has a parent")
        .join("output");
    let bytes = read(&output)?;
    let text = std::str::from_utf8(bytes).map_err(|_| "Cargo build script output is not UTF-8.")?;
    let mut paths = Vec::new();
    for directive in text.lines().filter_map(|line| {
        line.strip_prefix("cargo::")
            .or_else(|| line.strip_prefix("cargo:"))
    }) {
        if directive.starts_with("rerun-if-env-changed=") {
            return Err(format!(
                "The build script at {} depends on environment values outside captured Rust inputs.",
                directory.display()
            ));
        }
        if let Some(path) = directive
            .strip_prefix("rerun-if-changed=")
            .filter(|path| !path.is_empty())
        {
            paths.push(directory.join(path));
        }
    }
    if paths.is_empty() {
        return Err(format!(
            "The build script at {} did not report its input files.",
            directory.display()
        ));
    }
    scope.require_paths(paths, &BTreeSet::new(), absolute_path)
}

fn build_outputs(report: &[u8], target: &Path, profile: &str) -> BTreeSet<PathBuf> {
    report
        .split(|&byte| byte == b'\n')
        .filter_map(|line| {
            let value: serde_json::Value = serde_json::from_slice(line).ok()?;
            if value["reason"] != "build-script-executed" {
                return None;
            }
            let path = Path::new(value["out_dir"].as_str()?);
            let relative = path.strip_prefix(target).ok()?;
            let components = relative.components().collect::<Vec<_>>();
            if components
                .iter()
                .any(|part| !matches!(part, std::path::Component::Normal(_)))
                || !matches!(components.as_slice(), [_, _, _, _] | [_, _, _, _, _])
                || path.file_name()? != "out"
                || path.parent()?.parent()?.file_name()? != "build"
                || path.parent()?.parent()?.parent()?.file_name()? != profile
            {
                return None;
            }
            Some(path.to_path_buf())
        })
        .collect()
}
