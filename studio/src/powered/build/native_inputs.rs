//! Package-declared, digest-pinned bytes for an offline hardware build.

use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicBool, Ordering},
};

use sha2::{Digest as _, Sha256};
use toml_edit::{DocumentMut, Item};

use crate::file_io;

pub(super) const MAX_BYTES: usize = 64 * 1024 * 1024;
const MAX_FILES: usize = 32;

pub(crate) struct Input {
    pub(crate) path: PathBuf,
    pub(crate) bytes: usize,
    url: String,
    digest: String,
}

pub(crate) fn declared(manifest: &Path, document: &DocumentMut) -> Result<Vec<Input>, String> {
    let Some(table) = document
        .get("package")
        .and_then(|item| item.get("metadata"))
        .and_then(|item| item.get("phoxal"))
        .and_then(|item| item.get("requirements"))
        .and_then(|item| item.get("native-inputs"))
    else {
        return Ok(Vec::new());
    };
    let parse = || -> Result<Vec<Input>, String> {
        let table = table
            .as_table_like()
            .ok_or("native-inputs must be a table")?;
        let mut inputs = BTreeMap::new();
        let mut total = 0;
        for (name, value) in table.iter() {
            if name.len() > 128
                || !name
                    .as_bytes()
                    .first()
                    .is_some_and(u8::is_ascii_alphanumeric)
                || !name
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b".-_".contains(&byte))
            {
                return Err(format!("Invalid native input filename {name:?}"));
            }
            let file = value
                .as_table_like()
                .ok_or("Each native input must be a table")?;
            if file.len() != 3 {
                return Err(format!(
                    "Native input {name} requires url, sha256 and bytes"
                ));
            }
            let url = file
                .get("url")
                .and_then(Item::as_str)
                .filter(|url| {
                    url.len() <= 2048
                        && url.strip_prefix("https://").is_some_and(|rest| {
                            !rest.is_empty() && !rest.starts_with('/') && !rest.contains('@')
                        })
                        && url.bytes().all(|byte| byte.is_ascii_graphic())
                })
                .ok_or_else(|| format!("Native input {name} requires an HTTPS URL"))?;
            let digest = file
                .get("sha256")
                .and_then(Item::as_str)
                .filter(|digest| {
                    digest.len() == 64
                        && digest
                            .bytes()
                            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
                })
                .ok_or_else(|| {
                    format!("Native input {name} requires a lowercase SHA-256 digest")
                })?;
            let bytes = file
                .get("bytes")
                .and_then(Item::as_integer)
                .and_then(|bytes| usize::try_from(bytes).ok())
                .filter(|bytes| (1..=MAX_BYTES).contains(bytes))
                .ok_or_else(|| {
                    format!("Native input {name} requires a bounded positive byte count")
                })?;
            total += bytes;
            if total > MAX_BYTES || inputs.len() >= MAX_FILES {
                return Err("Declared native inputs exceed the package file or byte limit".into());
            }
            // A release may be extracted on a case-insensitive filesystem.
            let previous = inputs.insert(
                name.to_ascii_lowercase(),
                Input {
                    path: manifest
                        .parent()
                        .ok_or("Cargo manifest has no directory")?
                        .join("native-inputs")
                        .join(name),
                    bytes,
                    url: url.into(),
                    digest: digest.into(),
                },
            );
            if previous.is_some() {
                return Err(format!("Duplicate native input filename {name}"));
            }
        }
        Ok(inputs.into_values().collect())
    };
    parse().map_err(|detail| format!("{}: {detail}.", manifest.display()))
}

impl Input {
    pub(crate) fn verify(&self, bytes: &[u8]) -> Result<(), String> {
        if bytes.len() != self.bytes || format!("{:x}", Sha256::digest(bytes)) != self.digest {
            return Err(format!(
                "Native input {} differs from its pinned size or SHA-256.",
                self.path.display()
            ));
        }
        Ok(())
    }

    pub(crate) fn materialize(&self, cancel: &AtomicBool) -> Result<PathBuf, String> {
        match fs::symlink_metadata(&self.path) {
            Ok(_) => {
                let path = self
                    .path
                    .canonicalize()
                    .map_err(|error| error.to_string())?;
                if path != self.path {
                    return Err(format!(
                        "Native input {} must be an ordinary package file.",
                        self.path.display()
                    ));
                }
                self.read(&path)?;
                return Ok(path);
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(format!("{}: {error}", self.path.display())),
        }

        let cache = crate::state::state_directory().join("cache/native-inputs");
        fs::create_dir_all(&cache)
            .map_err(|error| format!("Cannot prepare the native input cache: {error}"))?;
        let cache = cache.canonicalize().map_err(|error| error.to_string())?;
        let path = cache.join(&self.digest);
        if self.read(&path).is_ok() {
            return Ok(path);
        }
        let temporary =
            tempfile::NamedTempFile::new_in(&cache).map_err(|error| error.to_string())?;
        let mut curl = Command::new("/usr/bin/curl");
        curl.args([
            "--disable",
            "--fail",
            "--silent",
            "--show-error",
            "--location",
            "--globoff",
            "--proto",
            "=https",
            "--proto-redir",
            "=https",
            "--max-time",
            "120",
            "--max-filesize",
        ])
        .arg(self.bytes.to_string())
        .arg("--output")
        .arg(temporary.path())
        .arg("--")
        .arg(&self.url);
        let output = super::command(curl, cancel)?;
        if !output.success {
            return Err(format!(
                "Cannot download native input {}. {}",
                self.path.display(),
                String::from_utf8_lossy(&output.stderr).trim()
            ));
        }
        self.read(temporary.path())?;
        if cancel.load(Ordering::Acquire) {
            return Err("Native input preparation cancelled.".into());
        }
        temporary
            .persist(&path)
            .map_err(|error| error.to_string())?;
        Ok(path)
    }

    pub(crate) fn read(&self, path: &Path) -> Result<Vec<u8>, String> {
        let bytes = file_io::read(path, self.bytes)
            .map_err(|error| format!("{}: {error}", self.path.display()))?;
        self.verify(&bytes)?;
        Ok(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_inputs_are_checked_without_network_access() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path().canonicalize().unwrap();
        let document = format!(
            "[package.metadata.phoxal.requirements.native-inputs]\n'firmware.tar.xz' = {{url = 'https://example.invalid/firmware', sha256 = '{:x}', bytes = 4}}",
            Sha256::digest(b"test"),
        ).parse().unwrap();
        let inputs = declared(&root.join("Cargo.toml"), &document).unwrap();
        let input = &inputs[0];
        fs::create_dir(root.join("native-inputs")).unwrap();
        fs::write(&input.path, b"test").unwrap();
        let cancel = AtomicBool::new(false);
        assert_eq!(input.materialize(&cancel).unwrap(), input.path);
        fs::write(&input.path, b"rust").unwrap();
        assert!(input.materialize(&cancel).unwrap_err().contains("SHA-256"));
        let bytes = document
            .to_string()
            .replace("firmware.tar.xz", "../firmware");
        assert!(declared(&root.join("Cargo.toml"), &bytes.parse().unwrap()).is_err());
    }
}
