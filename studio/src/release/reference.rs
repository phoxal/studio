//! Record exact restoration paths for linked source excluded from the ZIP.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};

use phoxal_tooling::project::Project;
use serde::{Deserialize, Serialize};

use super::{FileRecord, check_cancel, portable_path, source};

#[derive(Deserialize, Serialize)]
pub(super) struct Group {
    name: String,
    pub(super) restore_directory: PathBuf,
    pub(super) files: BTreeMap<PathBuf, Record>,
}

#[derive(Deserialize, Serialize)]
pub(super) struct Record {
    #[serde(flatten)]
    pub(super) file: FileRecord,
    pub(super) executable: bool,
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
                file: FileRecord::new(&file.bytes),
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
            || !portable_directory(directory)
            || group.files.keys().any(|path| !belongs_to(directory, path))
        {
            return Err(format!(
                "{} cannot be restored as a reference-only source from this release.",
                directory.display()
            ));
        }
    }
    Ok(())
}

pub(super) fn portable_directory(directory: &Path) -> bool {
    directory.starts_with("project") && portable_path(directory)
}

pub(super) fn belongs_to(directory: &Path, path: &Path) -> bool {
    portable_path(path)
        && path
            .strip_prefix(directory)
            .is_ok_and(|rest| !rest.as_os_str().is_empty())
}
