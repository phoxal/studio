//! Verify the recorded files of an extracted Project release.
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

use serde::{Deserialize, Serialize};

use super::{FileRecord, import::PI_TARGET, reference, source};
use crate::file_io::{self, FileStamp};

#[derive(Deserialize)]
struct Manifest {
    schema: u16,
    name: String,
    project_manifest: PathBuf,
    library: Option<BundledDirectory>,
    sdk: Option<BundledDirectory>,
    artifacts: Vec<Artifact>,
    files: BTreeMap<PathBuf, FileRecord>,
    #[serde(default)]
    reference_only: Vec<reference::Group>,
}

#[derive(Deserialize)]
struct BundledDirectory {
    directory: PathBuf,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Artifact {
    Simulation {
        executable: PathBuf,
        cargo_lock: PathBuf,
        rust_target: Option<String>,
        raspbian_packages: Option<PathBuf>,
        qualification: Option<Qualification>,
    },
    Hardware {
        target: phoxal_host::Target,
        executable: PathBuf,
        cargo_lock: PathBuf,
        manifest: PathBuf,
        source_seal: PathBuf,
        test_report: Option<PathBuf>,
        raspbian_packages: Option<PathBuf>,
    },
}

#[derive(Deserialize)]
struct Qualification {
    report: PathBuf,
    program: PathBuf,
    cargo_lock: PathBuf,
}

#[derive(Serialize)]
pub(crate) struct Report {
    status: &'static str,
    name: String,
    files: usize,
    restored_files: usize,
    artifacts: usize,
}

impl Manifest {
    fn executable_paths(&self) -> Result<BTreeSet<&Path>, String> {
        if self.schema != 1 {
            return Err("The release manifest must use schema 1.".into());
        }
        super::require_name(&self.name)?;
        self.require_file(&self.project_manifest, "project")?;
        if self.artifacts.is_empty() {
            return Err("The release has no application artifacts.".into());
        }
        for directory in self.library.iter().chain(&self.sdk) {
            let path = &directory.directory;
            if !reference::portable_directory(path)
                || !self
                    .files
                    .keys()
                    .any(|entry| reference::belongs_to(path, entry))
            {
                return Err(format!(
                    "The release lists no bundled files for {}.",
                    path.display()
                ));
            }
        }
        let mut executables = BTreeSet::new();
        for artifact in &self.artifacts {
            match artifact {
                Artifact::Simulation {
                    executable,
                    cargo_lock,
                    rust_target,
                    raspbian_packages,
                    qualification,
                } => {
                    self.require_file(executable, "artifacts")?;
                    self.require_file(cargo_lock, "artifacts")?;
                    if let Some(selection) = raspbian_packages {
                        self.require_raspbian_lock(
                            selection,
                            rust_target.as_deref() == Some(PI_TARGET),
                        )?;
                    }
                    executables.insert(executable.as_path());
                    if let Some(test) = qualification {
                        self.require_file(&test.report, "qualification")?;
                        self.require_file(&test.program, "qualification")?;
                        self.require_file(&test.cargo_lock, "qualification")?;
                        executables.insert(test.program.as_path());
                    }
                }
                Artifact::Hardware {
                    target,
                    executable,
                    cargo_lock,
                    manifest,
                    source_seal,
                    test_report,
                    raspbian_packages,
                } => {
                    for path in [executable, cargo_lock, manifest, source_seal]
                        .into_iter()
                        .chain(test_report)
                    {
                        self.require_file(path, "artifacts")?;
                    }
                    if let Some(selection) = raspbian_packages {
                        self.require_raspbian_lock(
                            selection,
                            *target == phoxal_host::Target::RaspberryPi2B,
                        )?;
                    }
                }
            }
        }
        Ok(executables)
    }

    fn require_raspbian_lock(&self, selection: &Path, is_pi: bool) -> Result<(), String> {
        use crate::powered::raspbian_packages;

        self.require_file(selection, "project")?;
        let directory = self
            .project_manifest
            .parent()
            .ok_or("The release Project has no directory.")?;
        if !is_pi
            || !selection
                .strip_prefix(directory)
                .is_ok_and(raspbian_packages::is_lock_path)
            || self.files[selection].bytes > raspbian_packages::MAX_BYTES
        {
            return Err(
                "Invalid Raspberry Pi OS package selection in the release manifest.".into(),
            );
        }
        Ok(())
    }

    fn require_file(&self, path: &Path, root: &str) -> Result<(), String> {
        if reference::belongs_to(Path::new(root), path) && self.files.contains_key(path) {
            Ok(())
        } else {
            Err(format!(
                "The release manifest does not record {} under {root}/.",
                path.display()
            ))
        }
    }
}

pub(crate) fn extracted(manifest_path: &Path, cancel: &AtomicBool) -> Result<Report, String> {
    let bytes = file_io::read(manifest_path, 64 * 1024 * 1024)
        .map_err(|error| format!("{}: {error}", manifest_path.display()))?;
    let manifest: Manifest = serde_json::from_slice(&bytes)
        .map_err(|error| format!("The release manifest is incomplete or invalid: {error}"))?;
    let executables = manifest.executable_paths()?;
    let root = manifest_path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
        .canonicalize()
        .map_err(|error| format!("Could not find the extracted release directory: {error}"))?;

    for (path, record) in &manifest.files {
        check_cancel(cancel)?;
        if !["project", "artifacts", "qualification"]
            .iter()
            .any(|folder| reference::belongs_to(Path::new(folder), path))
        {
            return Err(format!("Invalid bundled file path {}.", path.display()));
        }
        let executable = executables.contains(path.as_path()).then_some(true);
        verify_file(&root, path, record, executable, false)?;
    }

    let mut restored = BTreeSet::new();
    let mut restored_bytes = 0usize;
    for source in &manifest.reference_only {
        let directory = &source.restore_directory;
        if !reference::portable_directory(directory) || source.files.is_empty() {
            return Err("Invalid reference-only source directory in the release manifest.".into());
        }
        for (path, record) in &source.files {
            check_cancel(cancel)?;
            if !reference::belongs_to(directory, path)
                || manifest.files.contains_key(path)
                || !restored.insert(path)
            {
                return Err(format!(
                    "Invalid reference-only source path {}.",
                    path.display()
                ));
            }
            restored_bytes = restored_bytes.saturating_add(record.file.bytes);
            if restored_bytes > source::MAX_BYTES || restored.len() > source::MAX_FILES {
                return Err("Reference-only source exceeds the release file or byte limit.".into());
            }
            verify_file(&root, path, &record.file, Some(record.executable), true)?;
        }
    }

    Ok(Report {
        status: "verified",
        name: manifest.name,
        files: manifest.files.len(),
        restored_files: restored.len(),
        artifacts: manifest.artifacts.len(),
    })
}

fn verify_file(
    root: &Path,
    relative: &Path,
    record: &FileRecord,
    executable: Option<bool>,
    restored: bool,
) -> Result<(), String> {
    let display = relative.display();
    let location = root.join(relative);
    if record.bytes > source::MAX_BYTES {
        return Err(format!(
            "The recorded size of {display} exceeds the release file limit."
        ));
    }
    let canonical = location.canonicalize().map_err(|error| {
        if restored {
            format!("Restore {display} from the original source: {error}")
        } else {
            format!("Could not open bundled file {display}. Extract the release again. {error}")
        }
    })?;
    if canonical != location {
        return Err(format!(
            "Expected {display} as an ordinary file without symbolic links."
        ));
    }
    let differs = || format!("{display} differs from the release manifest.");
    let before = FileStamp::read(&location).ok_or_else(differs)?;
    let bytes = file_io::read(&location, record.bytes).map_err(|error| {
        if error.kind() == std::io::ErrorKind::InvalidData {
            differs()
        } else {
            format!("Could not verify {display}: {error}")
        }
    })?;
    let mode_matches = match executable {
        Some(expected) => source::executable(&location)? == expected,
        None => true,
    };
    if !record.matches(&bytes)
        || !mode_matches
        || FileStamp::read(&location).as_ref() != Some(&before)
    {
        return Err(differs());
    }
    Ok(())
}

fn check_cancel(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Acquire) {
        return Err("Release verification cancelled.".into());
    }
    Ok(())
}
