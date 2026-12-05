//! Stable, bounded fingerprints of the Rust sources used by a prepared program.
use sha2::{Digest, Sha256};
use std::ffi::OsStr;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::{borrow::Cow, collections::BTreeMap};

use super::native_inputs;
use crate::file_io;

const MAX_FILES: usize = 16_384;
const MAX_BYTES: usize = 64 * 1024 * 1024;

fn ignored_name(name: &OsStr) -> bool {
    [
        "target",
        ".cargo-ok",
        ".cargo_vcs_info.json",
        ".git",
        ".github",
        ".gitignore",
        ".DS_Store",
        ".idea",
        ".vscode",
    ]
    .iter()
    .any(|ignored| name == *ignored)
}

fn cargo_credentials(path: &Path) -> bool {
    path.parent().and_then(Path::file_name) == Some(OsStr::new(".cargo"))
        && matches!(
            path.file_name().and_then(OsStr::to_str),
            Some("credentials" | "credentials.toml")
        )
}

fn driver_workspace(root: &Path) -> Result<bool, String> {
    let manifest = root.join("Cargo.toml");
    Ok(root.file_name().is_some_and(|name| name == "driver")
        && manifest.is_file()
        && super::workspace::declared(&super::read_manifest(&manifest)?))
}

fn driver_member(root: &Path, name: &OsStr) -> bool {
    (name == "hardware" || name == "simulation") && root.join(name).join("Cargo.toml").is_file()
}

pub(super) fn package_files(root: &Path) -> Result<Vec<PathBuf>, String> {
    fn walk(path: &Path, driver_workspace: bool, files: &mut Vec<PathBuf>) -> Result<(), String> {
        for entry in fs::read_dir(path).map_err(|e| e.to_string())? {
            let entry = entry.map_err(|e| e.to_string())?;
            let name = entry.file_name();
            if ignored_name(&name)
                || cargo_credentials(&entry.path())
                || phoxal_tooling::project::is_dependency_lock_directory(&entry.path())
            {
                continue;
            }
            let kind = entry.file_type().map_err(|e| e.to_string())?;
            // A selected member is enumerated from its own Cargo metadata entry.
            // The API package must not include the source of unselected members.
            if driver_workspace && kind.is_dir() && driver_member(path, &name) {
                continue;
            }
            if kind.is_symlink() {
                return Err(format!(
                    "Portable package input {} is a symlink; use an ordinary source file",
                    entry.path().display()
                ));
            }
            if kind.is_dir() {
                walk(&entry.path(), false, files)?;
            } else if kind.is_file() {
                if files.len() >= MAX_FILES {
                    return Err("Portable source closure exceeds 16384 files".into());
                }
                files.push(entry.path());
            }
        }
        Ok(())
    }
    let mut files = Vec::new();
    walk(root, driver_workspace(root)?, &mut files)?;
    Ok(files)
}

pub(crate) fn fingerprint(directories: &[(String, PathBuf)]) -> Result<[u8; 32], String> {
    fingerprint_with_files(directories, &[])
}

fn fingerprint_with_files(
    directories: &[(String, PathBuf)],
    extra: &[ExtraFile],
) -> Result<[u8; 32], String> {
    fingerprint_with_source(directories, extra, |path, limit| {
        file_io::read(path, limit)
            .map(Cow::Owned)
            .map_err(|error| error.to_string())
    })
}

fn fingerprint_with_source<'a>(
    directories: &[(String, PathBuf)],
    extra: &[ExtraFile],
    mut read: impl FnMut(&Path, usize) -> Result<Cow<'a, [u8]>, String>,
) -> Result<[u8; 32], String> {
    let mut hash = Sha256::new();
    let mut total = 0;
    for (name, path) in selected_files(directories, extra)? {
        let bytes = read(&path, MAX_BYTES - total)?;
        if bytes.len() > MAX_BYTES - total {
            return Err("Portable source closure exceeds 64 MiB.".into());
        }
        total += bytes.len();
        let name = name.to_string_lossy();
        hash.update((name.len() as u64).to_le_bytes());
        hash.update(name.as_bytes());
        hash.update((bytes.len() as u64).to_le_bytes());
        hash.update(bytes);
    }
    Ok(hash.finalize().into())
}

fn selected_files(
    directories: &[(String, PathBuf)],
    extra: &[ExtraFile],
) -> Result<Vec<(PathBuf, PathBuf)>, String> {
    let mut files = extra
        .iter()
        .map(|file| (file.label.clone(), file.canonical.clone()))
        .collect::<Vec<_>>();
    for (label, root) in directories {
        for path in package_files(root)? {
            if files.len() >= MAX_FILES {
                return Err("Portable source closure exceeds 16384 files".into());
            }
            let name = Path::new(label).join(path.strip_prefix(root).map_err(|e| e.to_string())?);
            files.push((name, path));
        }
    }
    // A Cargo package and a generated input can have the same logical label.
    files.sort_unstable();
    Ok(files)
}
#[derive(Clone)]
struct ExtraFile {
    label: PathBuf,
    spelling: PathBuf,
    staged: PathBuf,
    canonical: PathBuf,
}

fn canonical(path: &Path) -> Result<PathBuf, String> {
    path.canonicalize()
        .map_err(|error| format!("Cannot inspect Rust input {}: {error}", path.display()))
}

/// Cargo metadata can retain parent components. The guest mirror needs an
/// ordinary absolute path, while freshness also checks the original spelling.
pub(super) fn absolute_path(path: &Path) -> Result<PathBuf, String> {
    if !path.is_absolute() {
        return Err(format!("Cargo input {} is not absolute.", path.display()));
    }
    let mut normalized = PathBuf::new();
    for part in path.components() {
        match part {
            Component::ParentDir => {
                normalized.pop();
            }
            Component::CurDir => {}
            part => normalized.push(part),
        }
    }
    Ok(normalized)
}

fn within_package(package: &Path, path: &Path) -> Result<bool, String> {
    let Ok(relative) = path.strip_prefix(package) else {
        return Ok(false);
    };
    if relative
        .components()
        .any(|part| ignored_name(part.as_os_str()))
        || cargo_credentials(path)
        || relative.ancestors().any(|ancestor| {
            phoxal_tooling::project::is_dependency_lock_directory(&package.join(ancestor))
        })
    {
        return Ok(false);
    }
    if let Some(first) = relative.components().next()
        && driver_workspace(package)?
        && driver_member(package, first.as_os_str())
    {
        return Ok(false);
    }
    Ok(true)
}

fn tracked_target(target: &serde_json::Value) -> bool {
    target["kind"].as_array().is_some_and(|kinds| {
        kinds.iter().any(|kind| {
            matches!(
                kind.as_str(),
                Some(
                    "lib"
                        | "rlib"
                        | "dylib"
                        | "cdylib"
                        | "staticlib"
                        | "proc-macro"
                        | "custom-build"
                )
            )
        })
    })
}

pub(super) fn workspace_manifest(package: &Path) -> Result<Option<PathBuf>, String> {
    let manifest = package.join("Cargo.toml");
    if !manifest.is_file() {
        // Generated binding files can have their own tracked directory.
        return Ok(None);
    }
    let read = |path: &Path| {
        let bytes = file_io::read(&canonical(path)?, MAX_BYTES)
            .map_err(|error| format!("Cannot read {}: {error}", path.display()))?;
        let text = std::str::from_utf8(&bytes)
            .map_err(|error| format!("Cannot read {}: {error}", path.display()))?;
        text.parse::<toml_edit::DocumentMut>()
            .map_err(|error| format!("Cannot read {}: {error}", path.display()))
    };
    let document = read(&manifest)?;
    if super::workspace::declared(&document) {
        return Ok(None);
    }
    let snapshot = phoxal_tooling::library::bundled_snapshot(package).or_else(|| {
        let cache = phoxal_tooling::library::cache_directory()
            .canonicalize()
            .ok()?;
        phoxal_tooling::library::containing(&cache, package)
    });
    if let Some(path) = document
        .get("package")
        .and_then(|package| package.get("workspace"))
        .and_then(toml_edit::Item::as_str)
    {
        let workspace = package.join(path).join("Cargo.toml");
        if let Some(snapshot) = &snapshot
            && !canonical(&workspace)?.starts_with(snapshot)
        {
            return Err(format!(
                "{} points outside its Library snapshot.",
                manifest.display()
            ));
        }
        return Ok(Some(workspace));
    }
    let inheritance = |item: &toml_edit::Item| {
        item.get("workspace").and_then(toml_edit::Item::as_bool) == Some(true)
    };
    let inherited_in = |table: &dyn toml_edit::TableLike| {
        table.iter().any(|(section, value)| {
            matches!(
                section,
                "package"
                    | "dependencies"
                    | "dev-dependencies"
                    | "build-dependencies"
                    | "dev_dependencies"
                    | "build_dependencies"
            ) && value
                .as_table_like()
                .is_some_and(|fields| fields.iter().any(|(_, item)| inheritance(item)))
        })
    };
    let inherits = inherited_in(document.as_table())
        || document.get("lints").is_some_and(inheritance)
        || document
            .get("target")
            .and_then(toml_edit::Item::as_table_like)
            .is_some_and(|targets| {
                targets
                    .iter()
                    .any(|(_, target)| target.as_table_like().is_some_and(inherited_in))
            });
    for ancestor in package.ancestors().skip(1).take_while(|ancestor| {
        snapshot
            .as_ref()
            .is_none_or(|root| ancestor.starts_with(root))
    }) {
        let candidate = ancestor.join("Cargo.toml");
        if candidate.is_file() {
            let parent = read(&candidate)?;
            if let Some(workspace) = parent
                .get("workspace")
                .and_then(toml_edit::Item::as_table_like)
            {
                let relative = package.strip_prefix(ancestor).expect("workspace ancestor");
                let matches = |section| {
                    workspace
                        .get(section)
                        .and_then(toml_edit::Item::as_array)
                        .is_some_and(|patterns| {
                            patterns
                                .iter()
                                .filter_map(toml_edit::Value::as_str)
                                .any(|pattern| {
                                    glob::Pattern::new(
                                        pattern.trim_start_matches("./").trim_end_matches('/'),
                                    )
                                    .is_ok_and(|pattern| {
                                        pattern.matches_path_with(
                                            relative,
                                            glob::MatchOptions {
                                                require_literal_separator: true,
                                                ..glob::MatchOptions::new()
                                            },
                                        )
                                    })
                                })
                        })
                };
                // Prepared applications own profiles and patches. Retain the
                // parent when it declares this member or supplies its inputs.
                return Ok(
                    (inherits || matches("members") && !matches("exclude")).then_some(candidate)
                );
            }
        }
    }
    Ok(None)
}

fn selected_extra_files(
    metadata: &serde_json::Value,
    selected: &[(String, PathBuf)],
) -> Result<Vec<ExtraFile>, String> {
    let directories = selected
        .iter()
        .map(|(label, path)| Ok((path.as_path(), (label.as_str(), canonical(path)?))))
        .collect::<Result<BTreeMap<_, _>, String>>()?;
    let mut files = BTreeMap::new();
    let mut record = |role: PathBuf, package: &Path, spelling: &Path| -> Result<(), String> {
        let staged = absolute_path(spelling)?;
        let resolved = canonical(spelling)?;
        if staged == resolved {
            for (input, (_, directory)) in &directories {
                if absolute_path(input)? == *directory && within_package(directory, &resolved)? {
                    return Ok(());
                }
            }
        }
        let common = package
            .ancestors()
            .find(|ancestor| staged.starts_with(ancestor))
            .ok_or("Cargo source path does not share a filesystem root with its package.")?;
        let relative = staged
            .strip_prefix(common)
            .map_err(|error| error.to_string())?;
        if relative
            .components()
            .any(|part| ignored_name(part.as_os_str()))
            || cargo_credentials(&staged)
            || cargo_credentials(&resolved)
        {
            return Err(format!(
                "{} is excluded from captured Cargo source.",
                spelling.display()
            ));
        }
        if !files.contains_key(spelling) && files.len() >= MAX_FILES {
            return Err(format!("Portable source closure exceeds {MAX_FILES} files"));
        }
        files.entry(spelling.to_path_buf()).or_insert(ExtraFile {
            label: role,
            spelling: spelling.to_path_buf(),
            staged,
            canonical: resolved,
        });
        Ok(())
    };

    for package in metadata["packages"]
        .as_array()
        .ok_or("Cargo metadata missing packages")?
    {
        let Some(directory) = package["manifest_path"]
            .as_str()
            .and_then(|path| Path::new(path).parent())
        else {
            continue;
        };
        let Some((label, _)) = directories.get(directory) else {
            continue;
        };
        for target in package["targets"]
            .as_array()
            .ok_or("Cargo metadata missing targets")?
        {
            if !tracked_target(target) {
                continue;
            }
            let name = target["name"].as_str().ok_or("Cargo target name missing")?;
            let source = target["src_path"]
                .as_str()
                .ok_or("Cargo target source missing")?;
            let role = Path::new(".cargo-input")
                .join(label)
                .join("target")
                .join(name);
            record(role, directory, Path::new(source))?;
        }
    }
    // Inspect the original authored manifests as well as Cargo's prepared
    // packages. Workspace inheritance is not represented per dependency in
    // Cargo metadata for the generated application's workspace.
    for (directory, (label, _)) in &directories {
        if let Some(manifest) = workspace_manifest(directory)? {
            let role = Path::new(".cargo-input").join(label).join("workspace");
            record(role, directory, &manifest)?;
        }
    }
    Ok(files.into_values().collect())
}

/// Local packages selected by Cargo and their captured source identity.
#[derive(Clone)]
pub(crate) struct CheckedInputs {
    directories: Arc<[(String, PathBuf)]>,
    staged_directories: Arc<[PathBuf]>,
    aliases: Arc<[(PathBuf, PathBuf)]>,
    extra: Arc<[ExtraFile]>,
    native: Arc<[(native_inputs::Input, PathBuf)]>,
    revision: [u8; 32],
}

pub(crate) struct ReviewedInputs {
    inputs: CheckedInputs,
    files: BTreeMap<PathBuf, file_io::FileStamp>,
}

impl ReviewedInputs {
    /// Recheck the selected paths and file identities after the off-thread content check.
    pub(crate) fn verify_current(&self) -> Result<(), String> {
        if self.inputs.file_stamps()? != self.files {
            return Err("The reviewed Rust inputs changed. Review the replacement again.".into());
        }
        Ok(())
    }
}

impl CheckedInputs {
    pub(crate) fn capture(metadata: &serde_json::Value) -> Result<Self, String> {
        let directories = super::local_inputs(metadata)?;
        let extra = selected_extra_files(metadata, &directories)?;
        Self::from_inputs(&directories, extra)
    }

    pub(super) fn capture_hardware(
        metadata: &serde_json::Value,
        application: &Path,
        cancel: &AtomicBool,
    ) -> Result<Self, String> {
        let mut directories = super::local_inputs(metadata)?;
        let mut declared = Vec::new();
        for (label, directory) in &directories {
            let manifest = canonical(directory)?.join("Cargo.toml");
            if !manifest.is_file() {
                // Generated bindings also have separately captured source directories.
                continue;
            }
            let document = super::read_manifest(&manifest)?;
            for input in native_inputs::declared(&manifest, &document)? {
                declared.push((label, directory, input));
            }
        }
        if declared
            .iter()
            .map(|(_, _, input)| input.bytes)
            .sum::<usize>()
            > native_inputs::MAX_BYTES
        {
            return Err("The hardware Build declares more than 64 MiB of native inputs.".into());
        }
        let mut native = Vec::new();
        let mut additional = Vec::new();
        for (label, directory, input) in declared {
            let file = input.materialize(cancel)?;
            if file != input.path {
                let relative = input
                    .path
                    .strip_prefix(canonical(directory)?)
                    .map_err(|error| error.to_string())?;
                additional.push(ExtraFile {
                    label: Path::new(label).join(relative),
                    spelling: file.clone(),
                    staged: absolute_path(directory)?.join(relative),
                    canonical: file.clone(),
                });
            }
            native.push((input, file));
        }
        directories.push((
            "generated-hardware-application".into(),
            application.to_path_buf(),
        ));
        let mut extra = selected_extra_files(metadata, &directories)?;
        extra.extend(additional);
        let mut checked = Self::from_inputs(&directories, extra)?;
        checked.native = native.into();
        checked.verify_native()?;
        Ok(checked)
    }

    #[cfg(test)]
    fn from_directories(directories: &[(String, PathBuf)]) -> Result<Self, String> {
        Self::from_inputs(directories, Vec::new())
    }

    fn from_inputs(
        directories: &[(String, PathBuf)],
        extra: Vec<ExtraFile>,
    ) -> Result<Self, String> {
        let mut directories = directories.to_vec();
        let mut aliases = Vec::new();
        let mut staged_directories = Vec::with_capacity(directories.len());
        for (_, path) in &mut directories {
            let resolved = canonical(path)?;
            staged_directories.push(if path.is_absolute() {
                absolute_path(path)?
            } else {
                resolved.clone()
            });
            if *path != resolved {
                aliases.push((path.clone(), resolved.clone()));
                *path = resolved;
            }
        }
        let revision = fingerprint_with_files(&directories, &extra)?;
        Ok(Self {
            directories: directories.into(),
            staged_directories: staged_directories.into(),
            aliases: aliases.into(),
            extra: extra.into(),
            native: Arc::new([]),
            revision,
        })
    }

    pub(crate) fn revision(&self) -> [u8; 32] {
        self.revision
    }

    /// Guest input roots with their corresponding canonical source roots.
    pub(crate) fn directories(&self) -> impl Iterator<Item = (&Path, &Path)> {
        self.staged_directories
            .iter()
            .zip(self.directories.iter())
            .map(|(staged, (_, path))| (staged.as_path(), path.as_path()))
    }

    /// Guest input locations with the corresponding verified ordinary source.
    pub(crate) fn extra_files(&self) -> impl Iterator<Item = (&Path, &Path)> {
        self.extra
            .iter()
            .map(|file| (file.staged.as_path(), file.canonical.as_path()))
    }

    fn verify_bindings(&self) -> Result<(), String> {
        let paths = self
            .directories
            .iter()
            .map(|(_, path)| (path, path))
            .chain(self.aliases.iter().map(|(path, expected)| (path, expected)))
            .chain(self.extra.iter().flat_map(|file| {
                [
                    (&file.spelling, &file.canonical),
                    (&file.canonical, &file.canonical),
                ]
            }));
        for (path, expected) in paths {
            if &canonical(path)? != expected {
                return Err(format!("Rust input {} changed location.", path.display()));
            }
        }
        Ok(())
    }

    pub(crate) fn current_revision(&self) -> Result<[u8; 32], String> {
        self.verify_bindings()?;
        self.verify_native()?;
        fingerprint_with_files(&self.directories, &self.extra)
    }

    fn verify_native(&self) -> Result<(), String> {
        for (input, captured) in self.native.iter() {
            input.read(captured)?;
        }
        Ok(())
    }

    fn file_stamps(&self) -> Result<BTreeMap<PathBuf, file_io::FileStamp>, String> {
        self.verify_bindings()?;
        selected_files(&self.directories, &self.extra)?
            .into_iter()
            .map(|(_, path)| {
                let stamp = file_io::FileStamp::read(&path).ok_or_else(|| {
                    format!("Rust input {} changed during review.", path.display())
                })?;
                Ok((path, stamp))
            })
            .collect()
    }

    /// Bind the exact compiled contents to the ordinary files used for final admission.
    pub(crate) fn reviewed_files(&self) -> Result<ReviewedInputs, String> {
        let review = ReviewedInputs {
            files: self.file_stamps()?,
            inputs: self.clone(),
        };
        if self.current_revision()? != self.revision {
            return Err("The compiled Rust inputs changed. Review the replacement again.".into());
        }
        review.verify_current()?;
        Ok(review)
    }

    pub(crate) fn changed(&self) -> bool {
        self.current_revision() != Ok(self.revision)
    }

    /// Match the exact local Rust fingerprint against the bytes entering a release.
    pub(crate) fn require_frozen<'a>(
        &self,
        frozen: impl Fn(&Path) -> Option<&'a [u8]>,
        generated_application: Option<&Path>,
    ) -> Result<(), String> {
        let revision = fingerprint_with_source(&self.directories, &self.extra, |path, limit| {
            if let Some(bytes) = frozen(path) {
                return Ok(Cow::Borrowed(bytes));
            }
            if let Some(bytes) = self
                .extra
                .iter()
                .filter(|file| file.canonical == path)
                .find_map(|file| frozen(&file.staged))
            {
                return Ok(Cow::Borrowed(bytes));
            }
            // Hardware captures also fingerprint the exact Studio-generated application package.
            // Its reviewed bytes prove freshness without putting generated files in the release.
            if generated_application.is_some_and(|root| path.starts_with(root)) {
                return file_io::read(path, limit)
                    .map(Cow::Owned)
                    .map_err(|error| error.to_string());
            }
            if let Some(bytes) = super::super::packages::release_input(path, &frozen, limit)? {
                return Ok(Cow::Owned(bytes));
            }
            Err(format!(
                "Build input {} is outside the release source. Keep local Rust inputs in the Project's authored packages.",
                path.display()
            ))
        })?;
        if revision != self.revision {
            return Err("Packaged Rust inputs differ from the captured inputs.".into());
        }
        Ok(())
    }

    /// Whether a new directory would become part of one of these captured Rust packages.
    pub(crate) fn tracks_output(&self, output: &Path) -> Result<bool, String> {
        for (_, root) in self.directories.iter() {
            if within_package(root, output)? {
                return Ok(true);
            }
        }
        Ok(self
            .extra
            .iter()
            .any(|file| file.staged.starts_with(output) || file.canonical.starts_with(output)))
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::{CheckedInputs, fingerprint, workspace_manifest};

    #[test]
    fn reviewed_inputs_require_the_same_files_and_membership_at_apply() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        let path = root.join("lib.rs");
        fs::write(&path, "version A").unwrap();
        let inputs = CheckedInputs::from_directories(&[("api".into(), root.clone())]).unwrap();
        let review = inputs.reviewed_files().unwrap();
        let ignored = root.join("target");
        fs::create_dir(&ignored).unwrap();
        fs::write(ignored.join("output"), "build").unwrap();
        fs::write(root.join(".cargo-ok"), "").unwrap();
        fs::write(root.join(".gitignore"), "/target\n").unwrap();
        fs::create_dir(root.join(".github")).unwrap();
        fs::write(root.join(".github/verify.sh"), "#!/bin/sh\n").unwrap();
        review.verify_current().unwrap();

        let extra = root.join("settings.rs");
        fs::write(&extra, "extra input").unwrap();
        assert!(review.verify_current().is_err());
        fs::remove_file(extra).unwrap();
        review.verify_current().unwrap();

        // Replacing the reviewed file with identical contents invalidates its identity.
        let next = root.join("next.rs");
        fs::write(&next, "version A").unwrap();
        fs::rename(next, &path).unwrap();
        assert!(review.verify_current().is_err());
        let renewed = inputs.reviewed_files().unwrap();
        fs::write(&path, "version B").unwrap();
        assert!(renewed.verify_current().is_err());
        assert!(inputs.reviewed_files().is_err());
    }

    #[test]
    fn source_fingerprint_tracks_each_package_with_the_same_label() {
        let directory = tempfile::tempdir().unwrap();
        let mut selected = Vec::new();
        for name in ["first", "second"] {
            let package = directory.path().join(name);
            fs::create_dir_all(package.join("src")).unwrap();
            fs::write(package.join("src/lib.rs"), "// original\n").unwrap();
            selected.push((
                "shared-package-0.1.0".into(),
                package.canonicalize().unwrap(),
            ));
        }
        let original = fingerprint(&selected).unwrap();
        let checked = CheckedInputs::from_directories(&selected).unwrap();
        let mut reordered = selected.clone();
        reordered.reverse();
        assert_eq!(fingerprint(&reordered).unwrap(), original);
        for (_, package) in &selected {
            let source = package.join("src/lib.rs");
            fs::write(&source, "// changed\n").unwrap();
            assert_ne!(
                fingerprint(&selected).unwrap(),
                original,
                "{}",
                source.display()
            );
            assert!(checked.changed());
            fs::write(&source, "// original\n").unwrap();
            assert_eq!(fingerprint(&selected).unwrap(), original);
            assert!(!checked.changed());
        }
    }

    #[cfg(unix)]
    #[test]
    fn checked_inputs_detect_a_retargeted_directory_alias_with_equal_contents() {
        use std::os::unix::fs::symlink;

        let directory = tempfile::tempdir().unwrap();
        let first = directory.path().join("first");
        let second = directory.path().join("second");
        for package in [&first, &second] {
            fs::create_dir(package).unwrap();
            fs::write(package.join("lib.rs"), "// original\n").unwrap();
        }
        let alias = directory.path().join("dependency");
        symlink(&first, &alias).unwrap();
        let checked =
            CheckedInputs::from_directories(&[("dependency".into(), alias.clone())]).unwrap();
        assert!(!checked.changed());
        fs::remove_file(&alias).unwrap();
        symlink(&second, &alias).unwrap();
        assert!(checked.changed());
    }

    #[test]
    fn driver_fingerprint_tracks_the_shared_api_and_selected_member() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("driver");
        let hardware = root.join("hardware");
        let simulation = root.join("simulation");
        for member in [&hardware, &simulation] {
            fs::create_dir_all(member.join("src")).unwrap();
            fs::write(member.join("Cargo.toml"), "[package]\n").unwrap();
            fs::write(member.join("src/lib.rs"), "// original\n").unwrap();
        }
        let manifest = "[workspace]\nmembers = ['hardware', 'simulation']\n";
        fs::write(root.join("Cargo.toml"), manifest).unwrap();
        let hardware_source = hardware.join("src/lib.rs");
        let selected = [
            ("api".into(), root.clone()),
            ("simulation".into(), simulation.clone()),
        ];
        let original = fingerprint(&selected).unwrap();

        fs::write(hardware_source, "// hardware edit\n").unwrap();
        assert_eq!(fingerprint(&selected).unwrap(), original);

        let simulation_source = simulation.join("src/lib.rs");
        fs::write(&simulation_source, "// simulation edit\n").unwrap();
        assert_ne!(fingerprint(&selected).unwrap(), original);
        fs::write(simulation_source, "// original\n").unwrap();

        fs::write(
            root.join("Cargo.toml"),
            format!("{manifest}[workspace.dependencies]\nsdk = '1.0'\n"),
        )
        .unwrap();
        assert_ne!(fingerprint(&selected).unwrap(), original);
    }

    #[test]
    fn bundled_library_packages_only_inherit_workspaces_inside_the_snapshot() {
        let directory = tempfile::tempdir().unwrap();
        let owner = directory.path().canonicalize().unwrap();
        let release = phoxal_tooling::library::Release::new("v1.0.0", &"ab".repeat(20)).unwrap();
        let snapshot = release
            .directory(
                &owner
                    .join("Phoxal.app/Contents/Resources")
                    .join(phoxal_tooling::library::BUNDLED_CACHE),
            )
            .join("source");
        let package = snapshot.join("behavior");
        fs::create_dir_all(&package).unwrap();
        fs::write(owner.join("Cargo.toml"), "[workspace]\n").unwrap();
        fs::write(
            package.join("Cargo.toml"),
            "[package]\nname = 'behavior'\nversion = '0.1.0'\n",
        )
        .unwrap();
        assert_eq!(workspace_manifest(&package).unwrap(), None);

        let workspace = snapshot.join("Cargo.toml");
        fs::write(&workspace, "[workspace]\nmembers = ['behavior']\n").unwrap();
        assert_eq!(workspace_manifest(&package).unwrap(), Some(workspace));

        fs::write(
            package.join("Cargo.toml"),
            format!("[package]\nname = 'behavior'\nworkspace = {:?}\n", owner),
        )
        .unwrap();
        let error = workspace_manifest(&package).unwrap_err();
        assert!(error.contains("outside its Library snapshot"), "{error}");
    }

    #[test]
    fn enclosing_workspace_is_captured_only_when_it_owns_or_supplies_the_package() {
        let directory = tempfile::tempdir().unwrap();
        let owner = directory.path().canonicalize().unwrap();
        let package = owner.join("target/review/program");
        fs::create_dir_all(&package).unwrap();
        let parent = owner.join("Cargo.toml");
        fs::write(&parent, "[workspace]\nmembers = ['crates/*']\n").unwrap();
        let manifest = package.join("Cargo.toml");
        fs::write(&manifest, "[package]\nname = 'review'\nversion = '0.1.0'\n").unwrap();
        assert_eq!(workspace_manifest(&package).unwrap(), None);

        fs::write(
            &manifest,
            "[package]\nname = 'review'\nversion.workspace = true\n",
        )
        .unwrap();
        assert_eq!(workspace_manifest(&package).unwrap(), Some(parent.clone()));

        fs::write(&manifest, "[package]\nname = 'review'\nversion = '0.1.0'\n").unwrap();
        fs::write(
            &parent,
            "[workspace]\nmembers = ['target/review/*']\nexclude = ['target/review/program']\n",
        )
        .unwrap();
        assert_eq!(workspace_manifest(&package).unwrap(), None);
    }

    #[test]
    fn cargo_inputs_track_named_external_targets_and_the_inherited_workspace() {
        use serde_json::json;

        let directory = tempfile::tempdir().unwrap();
        let owner = directory.path().canonicalize().unwrap();
        let member = owner.join("package");
        let shared = owner.join("shared");
        fs::create_dir(&member).unwrap();
        fs::create_dir(&shared).unwrap();
        let manifest = owner.join("Cargo.toml");
        let source = shared.join("lib.rs");
        let build_script = shared.join("build.rs");
        let unrelated = shared.join("private.txt");
        let inputs = [
            (&manifest, "[workspace]\nmembers = ['package']\n"),
            (&source, "pub fn value() {}\n"),
            (&build_script, "fn main() {}\n"),
            (
                &unrelated,
                "private files are outside the selected Cargo input set",
            ),
        ];
        for (path, contents) in inputs {
            fs::write(path, contents).unwrap();
        }
        fs::write(member.join("Cargo.toml"), "[package]\nname = 'member'\n").unwrap();
        let metadata = json!({
            "resolve": {"root": "wrapper"},
            "packages": [{
                "id": "member", "name": "member", "version": "0.1.0",
                "source": null, "manifest_path": member.join("Cargo.toml"),
                "targets": [
                    {"name": "member", "kind": ["lib"], "src_path": member.join("../shared/lib.rs")},
                    {"name": "build-script-build", "kind": ["custom-build"], "src_path": member.join("../shared/build.rs")},
                    {"name": "unbuilt-example", "kind": ["example"], "src_path": &unrelated}
                ],
            }],
        });
        let checked = CheckedInputs::capture(&metadata).unwrap();
        assert_eq!(checked.extra_files().count(), 3);
        for (path, contents) in &inputs[..3] {
            assert!(
                checked
                    .extra_files()
                    .any(|(mirrored, canonical)| mirrored == *path && canonical == *path)
            );
            fs::write(path, format!("{contents}\n")).unwrap();
            assert!(checked.changed(), "{}", path.display());
            fs::write(path, contents).unwrap();
            assert!(!checked.changed(), "{}", path.display());
        }
        fs::write(&unrelated, "this sibling remains private").unwrap();
        assert!(!checked.changed());
    }

    #[cfg(unix)]
    #[test]
    fn cargo_inputs_detect_a_retargeted_explicit_workspace_alias() {
        use serde_json::json;
        use std::os::unix::fs::symlink;

        let directory = tempfile::tempdir().unwrap();
        let owner = directory.path().canonicalize().unwrap();
        let member = owner.join("package");
        let alias = owner.join("workspace");
        fs::create_dir(&member).unwrap();
        for name in ["first", "second"] {
            fs::create_dir(owner.join(name)).unwrap();
            fs::write(owner.join(name).join("Cargo.toml"), "[workspace]\n").unwrap();
        }
        symlink(owner.join("first"), &alias).unwrap();
        fs::write(
            member.join("Cargo.toml"),
            "[package]\nname = 'member'\nworkspace = '../workspace'\n",
        )
        .unwrap();
        let metadata = json!({
            "resolve": {"root": "wrapper"},
            "packages": [{
                "id": "member", "name": "member", "version": "0.1.0",
                "source": null, "manifest_path": member.join("Cargo.toml"),
                "targets": [],
            }],
        });
        let checked = CheckedInputs::capture(&metadata).unwrap();
        assert_eq!(
            checked.extra_files().collect::<Vec<_>>(),
            vec![(
                alias.join("Cargo.toml").as_path(),
                owner.join("first/Cargo.toml").as_path()
            )]
        );
        fs::remove_file(&alias).unwrap();
        symlink(owner.join("second"), &alias).unwrap();
        assert!(checked.changed());
    }

    #[test]
    fn relocated_packages_capture_source_from_selected_roots_under_target() {
        use serde_json::json;

        let directory = tempfile::tempdir().unwrap();
        let owner = directory.path().canonicalize().unwrap();
        let relocated = owner.join("prepared");
        let authored = owner.join("target/library-cache/collector/test");
        fs::create_dir(&relocated).unwrap();
        fs::create_dir_all(authored.join("src")).unwrap();
        let manifest = relocated.join("Cargo.toml");
        let source = authored.join("src/lib.rs");
        fs::write(&manifest, "[package]\nname = 'scenario'\n").unwrap();
        fs::write(&source, "pub fn value() {}\n").unwrap();
        let mut metadata = json!({
            "resolve": {"root": "wrapper"},
            "packages": [{
                "id": "scenario", "name": "scenario", "version": "0.1.0",
                "source": null, "manifest_path": manifest,
                "metadata": {"phoxal-program-source": authored},
                "targets": [{"name": "scenario", "kind": ["lib"], "src_path": source}]
            }],
        });
        let checked = CheckedInputs::capture(&metadata).unwrap();
        assert_eq!(checked.extra_files().count(), 0);
        fs::write(&source, "pub fn changed() {}\n").unwrap();
        assert!(checked.changed());

        let excluded = authored.join("target/output.rs");
        fs::create_dir(excluded.parent().unwrap()).unwrap();
        fs::write(&excluded, "pub fn generated() {}\n").unwrap();
        metadata["packages"][0]["targets"][0]["src_path"] = json!(excluded);
        assert!(
            matches!(CheckedInputs::capture(&metadata), Err(error) if error.contains("excluded from captured Cargo source"))
        );
    }

    #[cfg(unix)]
    #[test]
    fn absolute_target_is_retained_when_its_package_tree_uses_an_alias() {
        use serde_json::json;
        use std::os::unix::fs::symlink;

        let directory = tempfile::tempdir().unwrap();
        let owner = directory.path().canonicalize().unwrap();
        let real = owner.join("real");
        let alias = owner.join("alias");
        fs::create_dir(&real).unwrap();
        fs::write(real.join("Cargo.toml"), "[package]\nname = 'member'\n").unwrap();
        let target = real.join("lib.rs");
        fs::write(&target, "pub fn value() {}\n").unwrap();
        symlink(&real, &alias).unwrap();
        let metadata = json!({
            "resolve": {"root": "wrapper"},
            "packages": [{
                "id": "member", "name": "member", "version": "0.1.0",
                "source": null, "manifest_path": alias.join("Cargo.toml"),
                "targets": [{"name": "member", "kind": ["lib"], "src_path": &target}],
            }],
        });
        let checked = CheckedInputs::capture(&metadata).unwrap();
        assert_eq!(
            checked.directories().collect::<Vec<_>>(),
            vec![(alias.as_path(), real.as_path())]
        );
        assert_eq!(
            checked.extra_files().collect::<Vec<_>>(),
            vec![(target.as_path(), target.as_path())]
        );
    }

    #[test]
    fn source_fingerprints_enforce_the_combined_read_budget() {
        let directory = tempfile::tempdir().unwrap();
        for name in ["a.rs", "b.rs"] {
            fs::File::create(directory.path().join(name))
                .unwrap()
                .set_len(32 * 1024 * 1024)
                .unwrap();
        }
        fs::write(directory.path().join("c.rs"), "over budget").unwrap();
        assert!(fingerprint(&[("driver".into(), directory.path().to_path_buf())]).is_err());
    }
}
