//! Serialize enrollment updates to one atomic record in an owned private directory.

use std::{
    fs::{self, DirBuilder, File},
    io::{self, Read, Write},
    os::unix::fs::{DirBuilderExt, MetadataExt},
    path::{Path, PathBuf},
};

use rustix::{
    fs::{AtFlags, FlockOperation, Mode, OFlags, flock, open, openat, renameat, unlinkat},
    io::Errno,
    process::geteuid,
};
use serde::{Serialize, de::DeserializeOwned};

use super::identity::random_fingerprint;

const RECORD: &str = "identity.json";
const LIMIT: usize = 128 * 1024;
const READ: OFlags = OFlags::RDONLY
    .union(OFlags::CLOEXEC)
    .union(OFlags::NOFOLLOW)
    .union(OFlags::NONBLOCK);
const PRIVATE: Mode = Mode::RUSR.union(Mode::WUSR);

pub(super) struct Directory {
    root: File,
    lock: Option<File>,
}

impl Directory {
    pub fn open(path: &Path, create: bool) -> Result<Self, String> {
        if create {
            match DirBuilder::new().mode(0o700).create(path) {
                Ok(()) => (),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => (),
                Err(error) => {
                    return Err(format!("Cannot create the enrollment directory: {error}"));
                }
            }
        }
        let mut directory = Self::snapshot(path)?;
        let flags =
            OFlags::RDWR | OFlags::CREATE | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK;
        let lock = File::from(
            openat(&directory.root, ".lock", flags, PRIVATE).map_err(|error| error.to_string())?,
        );
        require_private(&lock, false)?;
        flock(&lock, FlockOperation::NonBlockingLockExclusive).map_err(|error| {
            if error == Errno::WOULDBLOCK {
                "Another process is updating this enrollment directory. Try again.".into()
            } else {
                format!("Cannot lock enrollment state: {error}")
            }
        })?;
        directory.lock = Some(lock);
        Ok(directory)
    }

    // Writers replace the entire record by rename. Readers see a complete old or new record.
    pub fn snapshot(path: &Path) -> Result<Self, String> {
        let root = File::from(
            open(path, READ | OFlags::DIRECTORY, Mode::empty())
                .map_err(|error| format!("Cannot open the enrollment directory: {error}"))?,
        );
        let metadata = root.metadata().map_err(|error| error.to_string())?;
        if metadata.uid() != geteuid().as_raw() || metadata.mode() & 0o077 != 0 {
            return Err(
                "Choose an enrollment directory owned by this account with private permissions."
                    .into(),
            );
        }
        Ok(Self { root, lock: None })
    }

    pub fn read<T: DeserializeOwned>(&self) -> Result<Option<T>, String> {
        let file = match openat(&self.root, RECORD, READ, Mode::empty()) {
            Ok(file) => File::from(file),
            Err(Errno::NOENT) => return Ok(None),
            Err(error) => return Err(format!("Cannot read private enrollment state: {error}")),
        };
        require_private(&file, true)?;
        decode(file)
            .map(Some)
            .map_err(|_| "Private enrollment state is invalid or unreadable.".into())
    }

    pub fn write(&self, value: &impl Serialize) -> Result<(), String> {
        if self.lock.is_none() {
            return Err("Enrollment updates require an exclusive directory lock.".into());
        }
        let bytes = encode(value)?;
        let temporary = format!(".enrollment-{}", random_fingerprint()?);
        let flags =
            OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::CLOEXEC | OFlags::NOFOLLOW;
        let mut file = File::from(
            openat(&self.root, &temporary, flags, PRIVATE)
                .map_err(|error| format!("Cannot create a private enrollment update: {error}"))?,
        );
        let result = (|| -> io::Result<()> {
            file.write_all(&bytes)?;
            file.sync_all()?;
            renameat(&self.root, &temporary, &self.root, RECORD)?;
            self.root.sync_all()
        })();
        if result.is_err() {
            let _ = unlinkat(&self.root, &temporary, AtFlags::empty());
        }
        result.map_err(|error| format!("Cannot save private enrollment state: {error}"))
    }
}

fn require_private(file: &File, allow_unlinked: bool) -> Result<(), String> {
    let metadata = file.metadata().map_err(|error| error.to_string())?;
    if !metadata.is_file()
        || metadata.nlink() > 1
        || (metadata.nlink() == 0 && !allow_unlinked)
        || metadata.uid() != geteuid().as_raw()
        || metadata.mode() & 0o077 != 0
    {
        return Err("Private enrollment records must be regular files owned by this account with private permissions.".into());
    }
    Ok(())
}

pub(super) fn read_public<T: DeserializeOwned>(path: &Path) -> Result<T, String> {
    let file = File::from(
        open(path, READ, Mode::empty())
            .map_err(|error| format!("Cannot read {}: {error}", path.display()))?,
    );
    decode(file)
}

pub(super) struct Export {
    temporary: tempfile::NamedTempFile,
    output: PathBuf,
}

impl Export {
    pub fn new(path: &Path) -> Result<Self, String> {
        match fs::symlink_metadata(path) {
            Ok(_) => {
                return Err(format!(
                    "Choose a new enrollment file. {} already exists.",
                    path.display()
                ));
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => (),
            Err(error) => return Err(format!("Cannot check {}: {error}", path.display())),
        }
        let parent = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let temporary = tempfile::NamedTempFile::new_in(parent)
            .map_err(|error| format!("Cannot prepare the enrollment export: {error}"))?;
        Ok(Self {
            temporary,
            output: path.to_owned(),
        })
    }

    pub fn publish(mut self, value: &impl Serialize) -> Result<(), String> {
        let bytes = encode(value)?;
        self.temporary
            .write_all(&bytes)
            .and_then(|()| self.temporary.as_file().sync_all())
            .map_err(|error| export_error(&self.output, &error))?;
        self.temporary
            .persist_noclobber(&self.output)
            .map_err(|error| export_error(&self.output, &error.error))?;
        Ok(())
    }
}

fn export_error(path: &Path, error: &io::Error) -> String {
    let unsupported = error.kind() == io::ErrorKind::Unsupported;
    #[cfg(target_os = "macos")]
    let unsupported = unsupported || error.raw_os_error() == Some(Errno::NOTTY.raw_os_error());
    if unsupported {
        return "This folder does not support a safe enrollment export. Save the file in a local folder, then copy it to the shared folder.".into();
    }
    format!(
        "Cannot save the enrollment export to {}: {error}",
        path.display()
    )
}

fn encode(value: &impl Serialize) -> Result<Vec<u8>, String> {
    let mut bytes = serde_json::to_vec_pretty(value).map_err(|error| error.to_string())?;
    bytes.push(b'\n');
    if bytes.len() > LIMIT {
        return Err("Enrollment record exceeds 128 KiB.".into());
    }
    Ok(bytes)
}

fn decode<T: DeserializeOwned>(file: File) -> Result<T, String> {
    if !file
        .metadata()
        .map_err(|error| error.to_string())?
        .is_file()
    {
        return Err("Choose a regular enrollment JSON file.".into());
    }
    let mut bytes = Vec::new();
    file.take(LIMIT as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| error.to_string())?;
    if bytes.len() > LIMIT {
        return Err("Enrollment record exceeds 128 KiB.".into());
    }
    serde_json::from_slice(&bytes).map_err(|error| format!("Invalid enrollment record: {error}"))
}
