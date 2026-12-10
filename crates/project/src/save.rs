//! Journaled package save. Recovery never overwrites a later unrelated edit.
use phoxal_tooling::resolution;
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
const JOURNAL: &str = ".phoxal-save-journal";
const MANIFEST: &str = "manifest";
const COMPLETE: &str = "complete";
const COMPLETING: &str = "complete.pending";
const COMPLETION_MARKER: &str = "complete\n";
const MAX_JOURNAL_BYTES: usize = 1024 * 1024;
pub(super) fn pending(root: &Path) -> bool {
    root.join(JOURNAL).symlink_metadata().is_ok()
}

pub(super) fn reserve_directory(path: &Path, created: &mut Vec<PathBuf>) -> Result<(), String> {
    fs::create_dir(path).map_err(|error| format!("Cannot reserve {}: {error}", path.display()))?;
    created.push(path.to_path_buf());
    sync_directory(path.parent().expect("new package directory has a parent"))
        .map_err(|error| format!("Cannot save directory {}: {error}", path.display()))
}

pub(super) struct FileChange {
    pub path: PathBuf,
    pub before: Option<String>,
    pub after: Vec<u8>,
}
struct Entry {
    path: PathBuf,
    new: PathBuf,
    old: PathBuf,
    before: String,
    after: String,
}
fn digest(value: &[u8]) -> String {
    Sha256::digest(value)
        .iter()
        .map(|v| format!("{v:02x}"))
        .collect()
}
fn current(path: &Path) -> Result<String, String> {
    match fs::read(path) {
        Ok(bytes) => Ok(digest(&bytes)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok("absent".into()),
        Err(e) => Err(e.to_string()),
    }
}

fn write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|e| e.to_string())?;
    file.write_all(bytes)
        .and_then(|_| file.sync_all())
        .map_err(|e| e.to_string())
}

fn sync_directory(path: &Path) -> Result<(), String> {
    fs::File::open(path)
        .and_then(|directory| directory.sync_all())
        .map_err(|error| format!("{}: {error}", path.display()))
}
fn relative(root: &Path, path: &Path) -> Result<String, String> {
    let value = path
        .strip_prefix(root)
        .map_err(|_| "save path escapes package")?
        .to_str()
        .ok_or("source paths must be UTF-8")?;
    if value.is_empty()
        || value.chars().any(char::is_control)
        || Path::new(value)
            .components()
            .any(|c| !matches!(c, std::path::Component::Normal(_)))
    {
        return Err("invalid save path".into());
    }
    Ok(value.into())
}
pub(super) fn transaction(root: &Path, changes: &[FileChange]) -> Result<(), String> {
    transaction_checked(root, changes, || Ok(()))
}

/// Validate untouched inputs after acquiring the same journal used by ordinary saves.
pub(super) fn transaction_checked(
    root: &Path,
    changes: &[FileChange],
    check: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    transaction_with_removals(root, changes, &[], check)
}

pub(super) fn transaction_with_removals(
    root: &Path,
    changes: &[FileChange],
    removals: &[(PathBuf, String)],
    check: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    if changes.is_empty() && removals.is_empty() {
        return Ok(());
    }
    let files = || {
        changes
            .iter()
            .map(|file| {
                (
                    &file.path,
                    file.before.as_deref(),
                    Some(file.after.as_slice()),
                )
            })
            .chain(
                removals
                    .iter()
                    .map(|(path, before)| (path, Some(before.as_str()), None)),
            )
    };
    let journal = root.join(JOURNAL);
    fs::create_dir(&journal).map_err(|e| {
        format!(
            "cannot acquire package save journal: {e}; recover an unfinished save before retrying"
        )
    })?;
    let mut entries = Vec::new();
    let mut manifest = String::from("PHOXAL-SAVE-1\n");
    let planned = (|| -> Result<(), String> {
        check()?;
        for (index, (path, before, after)) in files().enumerate() {
            let parent = path.parent().ok_or("source has no parent")?;
            if !parent
                .canonicalize()
                .map_err(|e| e.to_string())?
                .starts_with(root)
            {
                return Err("save parent escapes package".into());
            }
            let before = before
                .map(|s| digest(s.as_bytes()))
                .unwrap_or_else(|| "absent".into());
            if current(path)? != before {
                return Err(format!(
                    "{} changed before save. The draft is retained.",
                    path.display()
                ));
            }
            let tag = format!("{}-{index}", std::process::id());
            let entry = Entry {
                path: path.clone(),
                new: parent.join(format!(".phoxal-new-{tag}")),
                old: parent.join(format!(".phoxal-old-{tag}")),
                before,
                after: after.map(digest).unwrap_or_else(|| "absent".into()),
            };
            if entry.new.exists() || entry.old.exists() {
                return Err("save staging file already exists; recover it explicitly".into());
            }
            manifest.push_str(&format!(
                "{}\t{}\t{}\t{}\t{}\n",
                relative(root, &entry.path)?,
                relative(root, &entry.new)?,
                relative(root, &entry.old)?,
                entry.before,
                entry.after
            ));
            if manifest.len() > MAX_JOURNAL_BYTES {
                return Err("Save journal exceeds its 1 MiB recovery limit.".into());
            }
            entries.push(entry);
        }
        validate_entries(root, &entries)?;
        // Persist the complete recovery plan before creating staging files or mutating source.
        write(&journal.join(MANIFEST), manifest.as_bytes())?;
        sync_directory(&journal)?;
        sync_directory(root)?;
        Ok(())
    })();
    if let Err(e) = planned {
        let _ = fs::remove_file(journal.join(MANIFEST));
        let _ = fs::remove_dir(&journal);
        return Err(e);
    }
    let publish = (|| {
        for (entry, (_, before, after)) in entries.iter().zip(files()) {
            if let Some(before) = before {
                write(&entry.old, before.as_bytes())?;
            }
            if let Some(after) = after {
                write(&entry.new, after)?;
            }
            sync_directory(entry.path.parent().expect("planned source has a parent"))?;
        }
        for entry in &entries {
            if current(&entry.path)? != entry.before {
                return Err(format!(
                    "source changed during save at {}",
                    entry.path.display()
                ));
            }
            let result = if entry.after == "absent" {
                fs::remove_file(&entry.path)
            } else {
                fs::rename(&entry.new, &entry.path)
            };
            result.map_err(|error| format!("{}: {error}", entry.path.display()))?;
            sync_directory(entry.path.parent().expect("planned source has a parent"))?;
        }
        // The marker becomes visible in one operation after its contents are synced.
        let completing = journal.join(COMPLETING);
        write(&completing, COMPLETION_MARKER.as_bytes())?;
        let complete = journal.join(COMPLETE);
        match complete.symlink_metadata() {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.to_string()),
            Ok(_) => {
                return Err(
                    "could not publish the save completion marker because its path is occupied"
                        .into(),
                );
            }
        }
        fs::rename(completing, complete)
            .map_err(|error| format!("could not publish the save completion marker: {error}"))
    })();
    if let Err(error) = publish {
        return Err(match recover_journal(root, false) {
            Ok(()) => format!("Save failed ({error}). Previous source was restored."),
            Err(rollback) => format!(
                "Save failed ({error}). Recovery could not finish ({rollback}). The save journal was retained."
            ),
        });
    }

    // Source is committed. Keep the marker and plan if cleanup cannot finish.
    let _ = cleanup(&journal, &entries, true);
    Ok(())
}

fn remove_if_present(path: &Path) -> Result<(), String> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!("{}: {error}", path.display())),
    }
}

fn cleanup(journal: &Path, entries: &[Entry], completed: bool) -> Result<(), String> {
    // Preserve the durable completion marker until all staging files have been removed.
    if completed {
        sync_directory(journal)?;
    }
    for item in fs::read_dir(journal).map_err(|error| error.to_string())? {
        let item = item.map_err(|error| error.to_string())?;
        if !matches!(
            item.file_name().to_str(),
            Some(COMPLETE | COMPLETING | MANIFEST)
        ) {
            return Err(format!(
                "Unexpected journal entry {} was preserved",
                item.path().display()
            ));
        }
    }
    check_staging(entries)?;
    for e in entries {
        for path in [&e.new, &e.old] {
            remove_if_present(path)?;
        }
        sync_directory(e.path.parent().expect("recovery source has a parent"))?;
    }
    remove_if_present(&journal.join(COMPLETING))?;
    if !completed {
        remove_if_present(&journal.join(COMPLETE))?;
    }
    remove_if_present(&journal.join(MANIFEST))?;
    if completed {
        sync_directory(journal)?;
        remove_if_present(&journal.join(COMPLETE))?;
    }
    fs::remove_dir(journal).map_err(|error| error.to_string())
}

fn validate_entries(root: &Path, entries: &[Entry]) -> Result<(), String> {
    let journal = root.join(JOURNAL);
    let mut paths = BTreeSet::new();
    let valid_digest = |value: &str| {
        value == "absent"
            || value.len() == 64
                && value
                    .bytes()
                    .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
    };
    for entry in entries {
        if !valid_digest(&entry.before)
            || !valid_digest(&entry.after)
            || entry.before == "absent" && entry.after == "absent"
        {
            return Err("Malformed save journal digests.".into());
        }
        let tag = |path: &Path, prefix| {
            path.file_name()
                .and_then(|name| name.to_str())
                .and_then(|name| name.strip_prefix(prefix))
                .filter(|tag| !tag.is_empty())
                .map(str::to_owned)
        };
        let staged = tag(&entry.new, ".phoxal-new-");
        if staged.is_none()
            || staged != tag(&entry.old, ".phoxal-old-")
            || entry.new.parent() != entry.path.parent()
            || entry.old.parent() != entry.path.parent()
        {
            return Err("Mismatched staging paths in the save journal.".into());
        }
        for path in [&entry.path, &entry.new, &entry.old] {
            let parent = path.parent().ok_or("Missing save journal path parent.")?;
            let spelling = relative(root, path)?;
            if Path::new(&spelling)
                .components()
                .collect::<PathBuf>()
                .as_os_str()
                != spelling.as_str()
                || path.starts_with(&journal)
                || !paths.insert(path)
                || parent.canonicalize().ok().as_deref() != Some(parent)
                || path.is_symlink()
                || path
                    .symlink_metadata()
                    .is_ok_and(|metadata| !metadata.is_file())
            {
                return Err(format!(
                    "Invalid or overlapping save journal path {}.",
                    path.display()
                ));
            }
        }
    }
    Ok(())
}

fn check_staging(entries: &[Entry]) -> Result<(), String> {
    for entry in entries {
        for (path, expected) in [(&entry.new, &entry.after), (&entry.old, &entry.before)] {
            let actual = current(path)?;
            if actual != "absent" && &actual != expected {
                return Err(format!(
                    "staging file changed at {}; preserved for inspection",
                    path.display()
                ));
            }
        }
    }
    Ok(())
}
/// Recover an opened definition's package without parsing its interrupted source.
pub fn recover_source(path: impl AsRef<Path>) -> Result<(), String> {
    let path = path.as_ref();
    let directory = if path.is_dir() {
        path
    } else {
        path.parent()
            .filter(|path| !path.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."))
    };
    let directory = directory
        .canonicalize()
        .map_err(|error| error.to_string())?;
    let owner = phoxal_tooling::project::directory(&directory)
        .filter(|project| project.join(JOURNAL).exists());
    if directory.join(JOURNAL).exists() {
        recover(&directory)
    } else {
        recover(owner.unwrap_or(&directory))
    }
}

/// Explicit restart recovery. A conflicting later edit leaves the journal for inspection.
pub fn recover(root: impl AsRef<Path>) -> Result<(), String> {
    let root = root.as_ref().canonicalize().map_err(|e| e.to_string())?;
    recover_journal(&root, true)
}

fn recover_journal(root: &Path, check_completion: bool) -> Result<(), String> {
    let journal = root.join(JOURNAL);
    match journal.symlink_metadata() {
        Ok(metadata) if metadata.is_dir() => {}
        Ok(_) => return Err("The save journal must be an ordinary directory.".into()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error.to_string()),
    }
    let mut completed = false;
    if check_completion {
        let marker = journal.join(COMPLETE);
        match marker.symlink_metadata() {
            Ok(metadata) if metadata.is_file() => {
                completed =
                    resolution::read_text(&marker, COMPLETION_MARKER.len())? == COMPLETION_MARKER;
                if !completed {
                    return Err(
                        "The save completion marker is damaged. The journal was preserved.".into(),
                    );
                }
            }
            Ok(_) => return Err("The save completion marker must be an ordinary file.".into()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.to_string()),
        }
    }
    let manifest = journal.join(MANIFEST);
    if !manifest.exists()
        && (completed
            || fs::read_dir(&journal)
                .map_err(|e| e.to_string())?
                .next()
                .is_none())
    {
        return cleanup(&journal, &[], completed);
    }
    let text = resolution::read_text(&manifest, MAX_JOURNAL_BYTES)?;
    let mut lines = text.lines();
    if lines.next() != Some("PHOXAL-SAVE-1") {
        return Err("unsupported save journal; original files preserved".into());
    }
    let mut entries = Vec::new();
    for line in lines {
        let fields = line.split('\t').collect::<Vec<_>>();
        if fields.len() != 5 {
            return Err("malformed save journal".into());
        }
        let mut paths = Vec::new();
        paths.extend(fields[..3].iter().map(|field| root.join(field)));
        entries.push(Entry {
            path: paths[0].clone(),
            new: paths[1].clone(),
            old: paths[2].clone(),
            before: fields[3].into(),
            after: fields[4].into(),
        });
    }
    validate_entries(root, &entries)?;
    if completed {
        return cleanup(&journal, &entries, true);
    }
    // Preflight the entire rollback so a late conflict does not partially restore a package.
    check_staging(&entries)?;
    for e in &entries {
        let value = current(&e.path)?;
        if value != e.before && value != e.after {
            return Err(format!(
                "later edit at {}; recovery will not overwrite it",
                e.path.display()
            ));
        }
        if value != e.before && e.before != "absent" && current(&e.old)? != e.before {
            return Err("recovery backup is missing or changed".into());
        }
    }
    for e in &entries {
        let value = current(&e.path)?;
        if value == e.before {
            continue;
        }
        if value == e.after {
            if e.before == "absent" {
                fs::remove_file(&e.path).map_err(|e| e.to_string())?;
            } else {
                fs::rename(&e.old, &e.path).map_err(|e| e.to_string())?;
            }
            sync_directory(e.path.parent().expect("recovery source has a parent"))?;
        } else {
            return Err(format!("later edit at {} was preserved", e.path.display()));
        }
    }
    cleanup(&journal, &entries, false)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use super::{
        COMPLETE, COMPLETION_MARKER, FileChange, JOURNAL, MANIFEST, digest, recover, relative,
        transaction_checked, transaction_with_removals,
    };

    #[test]
    fn journal_paths_are_normal_relative_paths_within_the_package() {
        let package = Path::new("package");
        assert!(relative(package, &package.join("system.xml")).is_ok());
        assert!(relative(package, package).is_err());
        assert!(relative(package, Path::new("other/system.xml")).is_err());
        assert!(relative(package, &package.join("../outside.xml")).is_err());
        assert!(relative(package, &package.join("bad\nname.xml")).is_err());
    }

    fn planned_sources(root: &Path) -> [FileChange; 2] {
        let source = root.join("system.xml");
        fs::write(&source, "saved").unwrap();
        [
            FileChange {
                path: source,
                before: Some("saved".into()),
                after: b"edited".to_vec(),
            },
            FileChange {
                path: root.join("component.xml"),
                before: None,
                after: b"added".to_vec(),
            },
        ]
    }

    #[test]
    fn refused_completion_restores_sources_and_retains_an_obstructed_journal() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let changes = planned_sources(&root);
        let journal = root.join(JOURNAL);
        let obstruction = journal.join(COMPLETE);
        let error = transaction_checked(&root, &changes, || {
            fs::create_dir(&obstruction).map_err(|error| error.to_string())
        })
        .unwrap_err();
        assert!(error.contains("could not publish the save completion marker"));
        assert!(error.contains("The save journal was retained"));
        assert_eq!(fs::read(&changes[0].path).unwrap(), b"saved");
        assert!(!changes[1].path.exists());
        assert!(journal.join(MANIFEST).is_file());

        fs::remove_dir(obstruction).unwrap();
        recover(&root).unwrap();
        assert!(!journal.exists());
    }

    #[test]
    fn committed_sources_survive_failed_or_interrupted_cleanup() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let changes = planned_sources(&root);
        let journal = root.join(JOURNAL);
        let obstruction = journal.join("unexpected");
        transaction_checked(&root, &changes, || {
            fs::write(&obstruction, "leave this file alone").map_err(|error| error.to_string())
        })
        .unwrap();
        assert_eq!(fs::read(&changes[0].path).unwrap(), b"edited");
        assert_eq!(fs::read(&changes[1].path).unwrap(), b"added");
        assert_eq!(
            fs::read_to_string(journal.join(COMPLETE)).unwrap(),
            COMPLETION_MARKER
        );
        assert!(recover(&root).is_err());
        assert_eq!(
            fs::read_to_string(&obstruction).unwrap(),
            "leave this file alone"
        );

        fs::remove_file(obstruction).unwrap();
        recover(&root).unwrap();
        assert!(!journal.exists());
        // A crash can interrupt cleanup after removal of the manifest and staging files.
        fs::create_dir(&journal).unwrap();
        fs::write(journal.join(COMPLETE), COMPLETION_MARKER).unwrap();
        recover(&root).unwrap();
        assert!(!journal.exists());
        assert_eq!(fs::read(&changes[0].path).unwrap(), b"edited");
        assert_eq!(fs::read(&changes[1].path).unwrap(), b"added");
    }

    #[test]
    fn inverse_save_restores_all_sources_before_completion_and_keeps_committed_absence() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let changes = planned_sources(&root);
        let child = root.join("removed.xml");
        fs::write(&child, "created Component").unwrap();
        let removals = [(child.clone(), "created Component".into())];
        let journal = root.join(JOURNAL);
        let marker_obstruction = journal.join(COMPLETE);
        let error = transaction_with_removals(&root, &changes, &removals, || {
            fs::create_dir(&marker_obstruction).map_err(|error| error.to_string())
        })
        .unwrap_err();
        assert!(error.contains("could not publish the save completion marker"));
        assert_eq!(fs::read(&changes[0].path).unwrap(), b"saved");
        assert!(!changes[1].path.exists());
        assert_eq!(fs::read(&child).unwrap(), b"created Component");
        fs::remove_dir(marker_obstruction).unwrap();
        recover(&root).unwrap();

        let cleanup_obstruction = journal.join("unexpected");
        transaction_with_removals(&root, &changes, &removals, || {
            fs::write(&cleanup_obstruction, "keep this").map_err(|error| error.to_string())
        })
        .unwrap();
        assert_eq!(fs::read(&changes[0].path).unwrap(), b"edited");
        assert_eq!(fs::read(&changes[1].path).unwrap(), b"added");
        assert!(!child.exists());
        assert!(recover(&root).is_err());
        fs::remove_file(cleanup_obstruction).unwrap();
        recover(&root).unwrap();
        assert!(!child.exists());
    }

    #[test]
    fn malformed_inverse_journal_preserves_all_sources_and_backups() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let journal = root.join(JOURNAL);
        fs::create_dir(&journal).unwrap();
        let source = root.join("system.xml");
        let backup = root.join(".phoxal-old-first");
        fs::write(&source, "after source").unwrap();
        fs::write(&backup, "before source").unwrap();
        let first = format!(
            "system.xml\t.phoxal-new-first\t.phoxal-old-first\t{}\t{}\n",
            digest(b"before source"),
            digest(b"after source")
        );
        let before = digest(b"removed Component");
        for second in [
            "component.xml\t.phoxal-new-second\t.phoxal-old-second\tbad-digest\tabsent\n"
                .to_owned(),
            format!("component.xml\t.phoxal-new-second\t.phoxal-old-first\t{before}\tabsent\n"),
            format!("component.xml\t.phoxal-new-first\t.phoxal-old-first\t{before}\tabsent\n"),
            format!(
                "{JOURNAL}/protected.xml\t{JOURNAL}/.phoxal-new-other\t{JOURNAL}/.phoxal-old-other\t{before}\tabsent\n"
            ),
        ] {
            fs::write(
                journal.join(MANIFEST),
                format!("PHOXAL-SAVE-1\n{first}{second}"),
            )
            .unwrap();
            assert!(recover(&root).is_err());
            assert_eq!(fs::read(&source).unwrap(), b"after source");
            assert_eq!(fs::read(&backup).unwrap(), b"before source");
        }
    }
}
