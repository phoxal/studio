//! Publish a prepared Build through the directory selected before compilation.
use std::{
    ffi::OsStr,
    fs::File,
    io::{self, Write as _},
    path::{Path, PathBuf},
};

use nix::{
    errno::Errno,
    fcntl::{AtFlags, OFlag, open, openat},
    sys::stat::{FileStat, Mode, fstat, fstatat, lstat, mkdirat},
    unistd::{UnlinkatFlags, linkat, unlinkat},
};

const DIRECTORY: OFlag = OFlag::O_RDONLY
    .union(OFlag::O_DIRECTORY)
    .union(OFlag::O_NOFOLLOW)
    .union(OFlag::O_CLOEXEC);
const PENDING_RECEIPT: &str = ".build-receipt.pending";

pub(in crate::cli) struct Destination {
    path: PathBuf,
    parent: File,
}

impl Destination {
    pub(in crate::cli) fn new(path: &Path) -> Result<Self, String> {
        let name = path
            .file_name()
            .ok_or("Choose a new build output directory.")?;
        let parent_path = path
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
            .unwrap_or(Path::new("."))
            .canonicalize()
            .map_err(|error| format!("{}: {error}", path.display()))?;
        let parent = File::from(
            open(&parent_path, DIRECTORY, Mode::empty())
                .map_err(|error| format!("{}: {error}", parent_path.display()))?,
        );
        let destination = Self {
            path: parent_path.join(name),
            parent,
        };
        destination.require_current()?;
        match fstatat(&destination.parent, name, AtFlags::AT_SYMLINK_NOFOLLOW) {
            Err(Errno::ENOENT) => Ok(destination),
            Err(error) => Err(format!("{}: {error}", destination.path.display())),
            Ok(_) => Err(format!(
                "Build output already exists at {}.",
                destination.path.display()
            )),
        }
    }

    pub(in crate::cli) fn path(&self) -> &Path {
        &self.path
    }

    fn require_current(&self) -> Result<(), String> {
        let path = self.path.parent().expect("canonical output parent");
        let current = lstat(path).map(identity).ok();
        let held = fstat(&self.parent).map(identity).ok();
        if current.is_some()
            && current == held
            && path.canonicalize().is_ok_and(|resolved| resolved == path)
        {
            return Ok(());
        }
        Err(format!(
            "The build output parent changed at {}.",
            path.display()
        ))
    }

    pub(in crate::cli) fn publish(
        &self,
        files: &[(&str, &[u8], u32)],
        check: impl FnOnce() -> Result<(), String>,
    ) -> Result<(), String> {
        let ((receipt, bytes, permissions), artifacts) = files
            .split_last()
            .ok_or("The build has no output receipt.")?;
        if files.iter().any(|(name, _, _)| {
            *name == PENDING_RECEIPT || Path::new(name).file_name() != Some(OsStr::new(name))
        }) {
            return Err("Build output names must identify direct files.".into());
        }
        let failure = |error: io::Error| {
            format!(
                "Could not publish the build to {}: {error}",
                self.path.display()
            )
        };

        self.require_current()?;
        let name = self.path.file_name().expect("validated output name");
        let mut staged = StagedOutput::reserve(&self.parent, name).map_err(failure)?;
        for &(name, bytes, permissions) in artifacts {
            staged.write(name, bytes, permissions).map_err(failure)?;
        }
        let stamp = staged
            .write(PENDING_RECEIPT, bytes, *permissions)
            .map_err(failure)?;
        staged.directory().sync_all().map_err(failure)?;
        self.parent.sync_all().map_err(failure)?;
        check()?;
        self.require_current()?;
        staged.require_current().map_err(failure)?;

        // Publish the complete receipt only after the other files are ready.
        linkat(
            staged.directory(),
            PENDING_RECEIPT,
            staged.directory(),
            *receipt,
            AtFlags::empty(),
        )
        .map_err(|error| failure(error.into()))?;
        staged.owned_files.push(((*receipt).into(), stamp));
        if entry_identity(staged.directory(), OsStr::new(receipt)) != Some(stamp)
            || entry_identity(staged.directory(), OsStr::new(PENDING_RECEIPT)) != Some(stamp)
        {
            return Err("The build receipt changed during publication.".into());
        }
        unlinkat(
            staged.directory(),
            PENDING_RECEIPT,
            UnlinkatFlags::NoRemoveDir,
        )
        .map_err(|error| failure(error.into()))?;
        staged.directory().sync_all().map_err(failure)?;
        self.require_current()?;
        staged.require_current().map_err(failure)?;
        staged.committed = true;
        Ok(())
    }
}

type Identity = (nix::libc::dev_t, nix::libc::ino_t);

fn identity(stat: FileStat) -> Identity {
    (stat.st_dev, stat.st_ino)
}

fn entry_identity(directory: &File, name: &OsStr) -> Option<Identity> {
    fstatat(directory, name, AtFlags::AT_SYMLINK_NOFOLLOW)
        .map(identity)
        .ok()
}

struct StagedOutput<'a> {
    parent: &'a File,
    name: &'a OsStr,
    stamp: Identity,
    directory: Option<File>,
    owned_files: Vec<(String, Identity)>,
    committed: bool,
}

impl<'a> StagedOutput<'a> {
    fn reserve(parent: &'a File, name: &'a OsStr) -> io::Result<Self> {
        mkdirat(parent, name, Mode::S_IRWXU)?;
        let stamp = identity(fstatat(parent, name, AtFlags::AT_SYMLINK_NOFOLLOW)?);
        let mut output = Self {
            parent,
            name,
            stamp,
            directory: None,
            owned_files: Vec::new(),
            committed: false,
        };
        let directory = File::from(openat(parent, name, DIRECTORY, Mode::empty())?);
        if identity(fstat(&directory)?) != stamp {
            return Err(io::Error::other("The build output directory changed"));
        }
        output.directory = Some(directory);
        Ok(output)
    }

    fn directory(&self) -> &File {
        self.directory.as_ref().expect("opened output directory")
    }

    fn require_current(&self) -> io::Result<()> {
        if entry_identity(self.parent, self.name) == Some(self.stamp) {
            Ok(())
        } else {
            Err(io::Error::other("The build output directory changed"))
        }
    }

    fn write(&mut self, name: &str, bytes: &[u8], permissions: u32) -> io::Result<Identity> {
        let mut file = File::from(openat(
            self.directory(),
            name,
            OFlag::O_WRONLY | OFlag::O_EXCL | OFlag::O_CREAT | OFlag::O_CLOEXEC,
            Mode::from_bits_truncate(permissions as nix::libc::mode_t),
        )?);
        let stamp = identity(fstat(&file)?);
        self.owned_files.push((name.into(), stamp));
        file.write_all(bytes)?;
        file.sync_all()?;
        Ok(stamp)
    }
}

impl Drop for StagedOutput<'_> {
    fn drop(&mut self) {
        if self.committed {
            return;
        }
        if let Some(directory) = &self.directory {
            for (name, stamp) in self.owned_files.iter().rev() {
                if entry_identity(directory, OsStr::new(name)) == Some(*stamp) {
                    let _ = unlinkat(directory, name.as_str(), UnlinkatFlags::NoRemoveDir);
                }
            }
        }
        if self.require_current().is_ok() {
            let _ = unlinkat(self.parent, self.name, UnlinkatFlags::RemoveDir);
        }
    }
}
