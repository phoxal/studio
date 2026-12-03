//! A verified capture of the three exact files in a hardware export.

#[cfg(unix)]
use std::{
    fs::File,
    io::{self, Read as _},
    path::Path,
};

#[cfg(unix)]
use rustix::fs::{self, Mode, OFlags};

#[cfg(unix)]
use super::{APPLICATION, CARGO_LOCK, MANIFEST, MANIFEST_LIMIT};
use super::{Manifest, SCHEMA, Staged, sha256};

#[cfg(unix)]
pub(super) const DIRECTORY: OFlags = OFlags::RDONLY
    .union(OFlags::DIRECTORY)
    .union(OFlags::NOFOLLOW)
    .union(OFlags::CLOEXEC);

pub struct Bundle {
    manifest: Manifest,
    canonical: Vec<u8>,
    application: Vec<u8>,
    lock: Vec<u8>,
}

impl Bundle {
    #[cfg(unix)]
    pub fn from_directory(path: &Path) -> Result<Self, String> {
        let directory = fs::open(path, DIRECTORY, Mode::empty())
            .map(File::from)
            .map_err(|error| format!("Cannot open the hardware export: {error}"))?;
        let manifest = Manifest::from_json(&read_file(&directory, MANIFEST, MANIFEST_LIMIT)?)?;
        let application = read_file(&directory, APPLICATION, manifest.executable.bytes)?;
        let lock = read_file(&directory, CARGO_LOCK, manifest.cargo_lock.bytes)?;
        Self::new(manifest, application, lock)
    }

    #[cfg(target_os = "linux")]
    pub fn from_transfer(raw: &[u8], application: Vec<u8>, lock: Vec<u8>) -> Result<Self, String> {
        Self::new(Manifest::from_json(raw)?, application, lock)
    }

    pub fn new(manifest: Manifest, application: Vec<u8>, lock: Vec<u8>) -> Result<Self, String> {
        manifest.verify(&application, &lock)?;
        let canonical = manifest.to_json()?;
        Ok(Self {
            manifest,
            canonical,
            application,
            lock,
        })
    }

    pub fn files(&self) -> [&[u8]; 3] {
        [&self.canonical, &self.application, &self.lock]
    }

    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    pub fn package_request(&self) -> Result<crate::Request, String> {
        self.manifest.package_request()
    }

    pub fn staged(&self) -> Staged {
        Staged {
            schema: SCHEMA,
            candidate: sha256(&self.canonical),
            system_uid: self.manifest.system_uid.clone(),
            source_revision: self.manifest.source_revision.clone(),
            target: self.manifest.target,
            logical_host: self.manifest.gpio.host.clone(),
            status: "staged".into(),
        }
    }
}

#[cfg(unix)]
pub(super) fn read_file(directory: &File, name: &str, limit: usize) -> Result<Vec<u8>, String> {
    let read = || -> io::Result<Vec<u8>> {
        let flags = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NONBLOCK | OFlags::NOFOLLOW;
        let file = File::from(fs::openat(directory, name, flags, Mode::empty())?);
        if !file.metadata()?.is_file() {
            return Err(io::Error::other("expected a regular file"));
        }
        let mut bytes = Vec::new();
        file.take(limit as u64 + 1).read_to_end(&mut bytes)?;
        if bytes.len() > limit {
            return Err(io::Error::other("file exceeds its byte limit"));
        }
        Ok(bytes)
    };
    read().map_err(|error| format!("Hardware candidate {name}: {error}"))
}
