//! Directory-backed write ownership shared by cooperating Studio and CLI processes.

use std::{
    fs::{File, TryLockError},
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

/// Holds exclusive write ownership until the directory descriptor is dropped.
#[must_use = "keep the write lease alive for the duration of the write ownership"]
#[derive(Debug)]
pub struct WriteLease {
    owner: PathBuf,
    directory: File,
}

impl WriteLease {
    pub fn acquire(owner: &Path) -> Result<Self, String> {
        let owner = owner
            .canonicalize()
            .map_err(|error| format!("Cannot resolve write owner {}: {error}", owner.display()))?;
        let metadata = owner
            .symlink_metadata()
            .map_err(|error| format!("Cannot inspect write owner {}: {error}", owner.display()))?;
        if !metadata.is_dir() {
            return Err(format!(
                "Write owner {} must be a directory.",
                owner.display()
            ));
        }
        let directory = File::open(&owner)
            .map_err(|error| format!("Cannot open write owner {}: {error}", owner.display()))?;
        let lease = Self { owner, directory };
        lease.verify_current()?;
        match lease.directory.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => {
                return Err(format!(
                    "Studio or another Phoxal command already owns {} for writing.",
                    lease.owner.display()
                ));
            }
            Err(TryLockError::Error(error)) => {
                return Err(format!(
                    "Cannot acquire write ownership of {}: {error}",
                    lease.owner.display()
                ));
            }
        }
        lease.verify_current()?;
        Ok(lease)
    }

    pub fn owner(&self) -> &Path {
        &self.owner
    }

    /// Refuse a path whose current directory is no longer the held directory.
    pub fn verify_current(&self) -> Result<(), String> {
        let held = self.directory.metadata().map_err(|error| {
            format!(
                "Cannot inspect held write owner {}: {error}",
                self.owner.display()
            )
        })?;
        let current = self.owner.symlink_metadata();
        if held.is_dir()
            && current.is_ok_and(|current| {
                current.is_dir() && held.dev() == current.dev() && held.ino() == current.ino()
            })
            && self
                .owner
                .canonicalize()
                .is_ok_and(|path| path == self.owner)
        {
            return Ok(());
        }
        Err(format!(
            "Write owner {} changed. Reopen the Project or package before writing.",
            self.owner.display()
        ))
    }
}
