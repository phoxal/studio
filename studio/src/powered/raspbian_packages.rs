//! Portable package selection for a captured Raspberry Pi sysroot.

use std::path::{Path, PathBuf};

use phoxal_tooling::project;
use serde::{Deserialize, Serialize};

use crate::runtime::native::linux_vm::apt;

pub(crate) const DIRECTORY: &str = "raspbian";
pub(crate) const MAX_BYTES: usize = 1024 * 1024;
const EXTENSION: &str = ".tsv";

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Selection {
    key: String,
    manifest: String,
}

impl Selection {
    pub(crate) fn new(key: String, manifest: &[u8]) -> Result<Self, String> {
        let selection = Self {
            key,
            manifest: std::str::from_utf8(manifest)
                .map_err(|error| error.to_string())?
                .into(),
        };
        selection.versions()?;
        Ok(selection)
    }

    pub(crate) fn filename(key: &str) -> String {
        format!("{key}{EXTENSION}")
    }

    pub(crate) fn relative_path(&self) -> PathBuf {
        lock_directory().join(Self::filename(&self.key))
    }

    pub(crate) fn contents(&self) -> &[u8] {
        self.manifest.as_bytes()
    }

    pub(crate) fn versions(&self) -> Result<Vec<apt::Requirement>, String> {
        if !is_digest(&self.key) || self.manifest.len() > MAX_BYTES {
            return Err("Invalid Raspberry Pi OS package selection.".into());
        }
        let mut previous = "";
        self.manifest
            .lines()
            .map(|line| {
                let mut fields = line.split('\t');
                let (Some(name), Some(architecture), Some(version), Some(digest), None) = (
                    fields.next(),
                    fields.next(),
                    fields.next(),
                    fields.next(),
                    fields.next(),
                ) else {
                    return Err("Invalid Raspberry Pi OS package receipt.".into());
                };
                if name <= previous
                    || !matches!(architecture, "armhf" | "all")
                    || !is_digest(digest)
                {
                    return Err("Invalid Raspberry Pi OS package receipt.".into());
                }
                previous = name;
                format!("{name}={version}").parse().map_err(str::to_owned)
            })
            .collect()
    }

    pub(crate) fn require_saved(&self, project: &Path) -> Result<(), String> {
        self.versions()?;
        let relative = self.relative_path();
        let path = project.join(&relative);
        if path.canonicalize().ok().as_deref() != Some(&path) {
            return Err(format!(
                "Restore the captured Raspberry Pi OS package selection at {} or build the saved Project again.",
                relative.display()
            ));
        }
        let saved = crate::file_io::read(&path, MAX_BYTES).map_err(|error| {
            format!(
                "Cannot read the captured Raspberry Pi OS package selection at {}: {error}",
                relative.display()
            )
        })?;
        if saved != self.contents() {
            return Err(
                "The Raspberry Pi OS package selection changed. Build the saved Project again."
                    .into(),
            );
        }
        Ok(())
    }

    pub(crate) fn require_current_for_source(&self, source: &Path) -> Result<(), String> {
        if let Some(project) = project_directory(source) {
            self.require_saved(project)?;
        }
        Ok(())
    }
}

pub(super) fn project_directory(source: &Path) -> Option<&Path> {
    project::directory(source).filter(|_| !crate::documents::catalog_source(source))
}

pub(crate) fn lock_directory() -> PathBuf {
    Path::new(project::DEPENDENCY_LOCKS).join(DIRECTORY)
}

pub(crate) fn is_lock_path(relative: &Path) -> bool {
    relative.parent() == Some(lock_directory().as_path())
        && relative
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(|name| name.strip_suffix(EXTENSION))
            .is_some_and(is_digest)
}

fn is_digest(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_package_lock_retains_the_exact_target_closure() {
        let hash = "a".repeat(64);
        let receipt = format!(
            "libusb-1.0-0-dev\tarmhf\t2:1.0.28-1\t{hash}\nuniversal-data\tall\t1.2-3\t{hash}\n"
        );
        let parse = |bytes: &[u8]| Selection::new("0".repeat(64), bytes).and_then(|v| v.versions());
        let pinned = parse(receipt.as_bytes()).unwrap();
        assert_eq!(pinned[0].to_string(), "libusb-1.0-0-dev=2:1.0.28-1");
        assert_eq!(pinned[1].to_string(), "universal-data=1.2-3");
        assert!(parse(receipt.replace("armhf", "arm64").as_bytes()).is_err());
        assert!(parse(receipt.replace(&hash, "bad").as_bytes()).is_err());
        assert!(
            parse(
                receipt
                    .replace("universal-data", "libusb-1.0-0-dev")
                    .as_bytes()
            )
            .is_err()
        );
        assert!(parse(b"").unwrap().is_empty());
    }

    #[test]
    fn a_capture_requires_its_project_selection_and_ignores_other_selections() {
        let directory = tempfile::tempdir().unwrap();
        let project = directory.path().canonicalize().unwrap();
        let selection = Selection::new("1".repeat(64), b"").unwrap();
        let path = project.join(selection.relative_path());
        assert!(is_lock_path(&selection.relative_path()));
        assert!(!is_lock_path(Path::new(
            "dependency-locks/raspbian/not-a-digest.tsv"
        )));
        assert!(Selection::new("../packages".into(), b"").is_err());
        assert!(selection.require_saved(&project).is_err());
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, selection.contents()).unwrap();
        std::fs::write(
            path.with_file_name(Selection::filename(&"2".repeat(64))),
            b"another capture",
        )
        .unwrap();
        selection.require_saved(&project).unwrap();
        std::fs::write(&path, b"changed").unwrap();
        assert!(
            selection
                .require_saved(&project)
                .unwrap_err()
                .contains("changed")
        );
    }
}
