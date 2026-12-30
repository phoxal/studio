//! Bounded reads of ordinary files. Source and transaction owners enforce containment separately.
use std::{
    fs::{self, OpenOptions},
    io::{self, Read},
    path::Path,
};

pub(crate) fn read(path: &Path, maximum: usize) -> io::Result<Vec<u8>> {
    let before = fs::symlink_metadata(path)?;
    if !before.is_file() || before.file_type().is_symlink() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Expected an ordinary file, not a directory, component or symbolic link",
        ));
    }
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        // Refuse a link or FIFO substituted between inspection and opening.
        options.custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_NONBLOCK);
    }
    let file = options.open(path)?;
    let opened = file.metadata()?;
    if !opened.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "The opened path is not an ordinary file",
        ));
    }
    if opened.len() > maximum as u64 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("File exceeds its {maximum}-byte read budget"),
        ));
    }
    read_limited(file, maximum)
}

fn read_limited(reader: impl Read, maximum: usize) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    reader.take(maximum as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > maximum {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("File grew beyond its {maximum}-byte read budget"),
        ));
    }
    Ok(bytes)
}

/// Identity of a canonical ordinary file checked during authoring review.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FileStamp {
    device: u64,
    inode: u64,
    bytes: u64,
    modified: (i64, i64),
    changed: (i64, i64),
}

impl FileStamp {
    pub(crate) fn read(path: &Path) -> Option<Self> {
        let stamp = Self::of_canonical_path(path)?;
        (path.canonicalize().ok().as_deref() == Some(path)).then_some(stamp)
    }

    /// The caller has already canonicalized this path while resolving a reference.
    pub(crate) fn of_canonical_path(path: &Path) -> Option<Self> {
        Self::ordinary(&path.symlink_metadata().ok()?)
    }

    pub(crate) fn from_file(file: &fs::File) -> Option<Self> {
        Self::ordinary(&file.metadata().ok()?)
    }

    fn ordinary(file: &fs::Metadata) -> Option<Self> {
        use std::os::unix::fs::MetadataExt as _;
        if !file.is_file() {
            return None;
        }
        Some(Self {
            device: file.dev(),
            inode: file.ino(),
            bytes: file.len(),
            modified: (file.mtime(), file.mtime_nsec()),
            changed: (file.ctime(), file.ctime_nsec()),
        })
    }
}
