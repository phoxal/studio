//! Record exact restoration paths for linked source excluded from the ZIP.

use std::{
    collections::{BTreeMap, BTreeSet},
    io::ErrorKind,
    path::{Component, Path, PathBuf},
    sync::atomic::AtomicBool,
};

use phoxal_tooling::project::Project;
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use super::{check_cancel, source};
use crate::file_io;

#[derive(Deserialize, Serialize)]
pub(super) struct Group {
    name: String,
    restore_directory: PathBuf,
    files: BTreeMap<PathBuf, Record>,
}

#[derive(Deserialize, Serialize)]
struct Record {
    bytes: usize,
    sha256: String,
    executable: bool,
}

pub(super) fn select(
    snapshot: &source::Snapshot,
    requested: &[PathBuf],
) -> Result<BTreeMap<PathBuf, Group>, String> {
    requested
        .iter()
        .map(|path| {
            let name = snapshot.reference_groups.get(path).ok_or_else(|| {
                format!(
                    "{} is not a linked source directory. Use release sources to list the available paths.",
                    path.display()
                )
            })?;
            Ok((
                path.clone(),
                Group {
                    name: name.clone(),
                    restore_directory: path.clone(),
                    files: BTreeMap::new(),
                },
            ))
        })
        .collect()
}

pub(super) fn omit(
    snapshot: &source::Snapshot,
    groups: &mut BTreeMap<PathBuf, Group>,
    path: &Path,
    file: &source::File,
) -> bool {
    if let Some(group) = snapshot
        .reference_group(path)
        .and_then(|key| groups.get_mut(key))
    {
        group.files.insert(
            path.to_path_buf(),
            Record {
                bytes: file.bytes.len(),
                sha256: format!("{:x}", Sha256::digest(&file.bytes)),
                executable: file.executable,
            },
        );
        true
    } else {
        false
    }
}

pub(crate) fn list(
    project: &Project,
    cancel: &AtomicBool,
) -> Result<BTreeMap<PathBuf, String>, String> {
    Ok(source::Snapshot::capture(project, cancel)?.reference_groups)
}

pub(crate) fn verify(manifest: &Path) -> Result<usize, String> {
    #[derive(Deserialize)]
    struct Release {
        schema: u16,
        #[serde(default)]
        reference_only: Vec<Group>,
    }

    let bytes = file_io::read(manifest, 64 * 1024 * 1024)
        .map_err(|error| format!("{}: {error}", manifest.display()))?;
    let release: Release = serde_json::from_slice(&bytes).map_err(|error| error.to_string())?;
    if release.schema != 1 {
        return Err("The release manifest must use schema 1.".into());
    }
    let extracted = manifest
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
        .canonicalize()
        .map_err(|error| format!("Could not find the extracted release directory: {error}"))?;

    let mut verified = BTreeSet::new();
    let mut total_bytes = 0usize;
    for group in release.reference_only {
        let directory = &group.restore_directory;
        if !portable(directory) || group.files.is_empty() {
            return Err("Invalid reference-only source directory in release.json.".into());
        }
        for (path, record) in group.files {
            if !portable(&path)
                || !path
                    .strip_prefix(directory)
                    .is_ok_and(|rest| !rest.as_os_str().is_empty())
                || !verified.insert(path.clone())
            {
                return Err(format!(
                    "Invalid reference-only source path: {}.",
                    path.display()
                ));
            }
            total_bytes = total_bytes.saturating_add(record.bytes);
            if total_bytes > source::MAX_BYTES || verified.len() > source::MAX_FILES {
                return Err("Reference-only source exceeds the release file or byte limit.".into());
            }
            verify_file(&extracted, &path, &record)?;
        }
    }
    Ok(verified.len())
}

fn portable(path: &Path) -> bool {
    path.starts_with("project")
        && path.components().all(|part| {
            matches!(part, Component::Normal(name) if name.to_str().is_some_and(|name| {
                !name.contains(['\\', ':']) && !name.chars().any(char::is_control)
            }))
        })
        && path.components().collect::<PathBuf>().as_os_str() == path.as_os_str()
}

fn verify_file(extracted: &Path, path: &Path, record: &Record) -> Result<(), String> {
    let location = extracted.join(path);
    let canonical = location.canonicalize().map_err(|error| {
        format!(
            "Restore {} from the original source: {error}",
            path.display()
        )
    })?;
    if canonical != location {
        return Err(format!(
            "Restore {} as an ordinary file without symbolic links.",
            path.display()
        ));
    }
    let differs = || format!("{} differs from the original source.", path.display());
    let bytes = file_io::read(&location, record.bytes).map_err(|error| match error.kind() {
        ErrorKind::InvalidData => differs(),
        _ => format!("Could not verify {}: {error}", path.display()),
    })?;
    if bytes.len() != record.bytes
        || format!("{:x}", Sha256::digest(&bytes)) != record.sha256
        || source::executable(&location)? != record.executable
    {
        return Err(differs());
    }
    Ok(())
}

pub(super) fn require_available<'a>(
    label: &str,
    dependencies: &BTreeSet<PathBuf>,
    mut omitted: impl Iterator<Item = &'a PathBuf>,
) -> Result<(), String> {
    if let Some(path) = omitted.find(|path| dependencies.contains(*path)) {
        return Err(format!(
            "{label} uses reference-only source at {}.",
            path.display()
        ));
    }
    Ok(())
}

pub(super) fn validate_records(
    groups: &BTreeMap<PathBuf, Group>,
    cancel: &AtomicBool,
) -> Result<(), String> {
    for (directory, group) in groups {
        check_cancel(cancel)?;
        if group.files.is_empty()
            || !portable(directory)
            || group.files.keys().any(|path| !portable(path))
        {
            return Err(format!(
                "{} cannot be restored as a reference-only source from this release.",
                directory.display()
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn verification_accepts_the_exact_restored_file_and_rejects_path_escape() {
        let directory = tempfile::tempdir().unwrap();
        let manifest = directory.path().join("release.json");
        let path = directory.path().join("project/marker/license.txt");
        let original = b"original";
        let write_manifest = |relative: &str| {
            let record = Record {
                bytes: original.len(),
                sha256: format!("{:x}", Sha256::digest(original)),
                executable: false,
            };
            let source = Group {
                name: "Marker".into(),
                restore_directory: "project/marker".into(),
                files: [(relative.into(), record)].into(),
            };
            fs::write(
                &manifest,
                serde_json::to_vec(&serde_json::json!({ "schema": 1, "reference_only": [source] }))
                    .unwrap(),
            )
            .unwrap();
        };
        write_manifest("project/marker/license.txt");
        assert!(
            verify(&manifest)
                .unwrap_err()
                .contains("Restore project/marker/license.txt")
        );
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, b"modified").unwrap();
        assert!(
            verify(&manifest)
                .unwrap_err()
                .contains("differs from the original source")
        );
        fs::write(&path, original).unwrap();
        assert_eq!(verify(&manifest).unwrap(), 1);
        write_manifest("project/marker/../../release.json");
        assert!(
            verify(&manifest)
                .unwrap_err()
                .contains("Invalid reference-only source path")
        );
    }
}
