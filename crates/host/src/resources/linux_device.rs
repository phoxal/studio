//! Verify and reserve a Linux character device before handing a descriptor to a resource owner.

use std::{
    fs::{File, Metadata},
    io,
    os::{
        fd::AsRawFd as _,
        unix::fs::{FileTypeExt as _, MetadataExt as _},
    },
    path::Path,
};

use rustix::fs::{FlockOperation, Mode, OFlags, flock, open};

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct CharacterDevice {
    filesystem: u64,
    inode: u64,
    pub(crate) number: u64,
}

impl CharacterDevice {
    pub(crate) fn read(metadata: &Metadata) -> Option<Self> {
        metadata.file_type().is_char_device().then(|| Self {
            filesystem: metadata.dev(),
            inode: metadata.ino(),
            number: metadata.rdev(),
        })
    }

    pub(crate) fn open_locked(&self, path: &Path) -> io::Result<File> {
        let pinned = File::from(open(
            path,
            OFlags::PATH | OFlags::CLOEXEC | OFlags::NOFOLLOW,
            Mode::empty(),
        )?);
        if Self::read(&pinned.metadata()?).as_ref() != Some(self) {
            return Err(io::Error::other(
                "the device differs from the inventoried node",
            ));
        }
        // Reopen the pinned inode. Replacing the pathname cannot redirect I/O.
        let file = File::from(open(
            format!("/proc/self/fd/{}", pinned.as_raw_fd()),
            OFlags::RDWR | OFlags::NONBLOCK | OFlags::NOCTTY | OFlags::CLOEXEC,
            Mode::empty(),
        )?);
        if Self::read(&file.metadata()?).as_ref() != Some(self) {
            return Err(io::Error::other(
                "the opened device differs from the inventoried node",
            ));
        }
        flock(&file, FlockOperation::NonBlockingLockExclusive).map_err(|error| {
            if error == rustix::io::Errno::WOULDBLOCK {
                io::Error::other("the device is reserved by another process")
            } else {
                error.into()
            }
        })?;
        Ok(file)
    }
}
