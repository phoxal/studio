//! Publish inert hardware candidates below a private Linux Host directory.

use std::{
    fs::File,
    io::{self, Write as _},
    os::{
        fd::AsRawFd as _,
        unix::fs::{MetadataExt as _, PermissionsExt as _},
    },
    path::Path,
};

use super::{
    APPLICATION, Bundle, CARGO_LOCK, MANIFEST, MANIFEST_LIMIT, Manifest, PackageInspection, Staged,
    bundle::{DIRECTORY, read_file},
    is_sha256, sha256,
};
use rustix::{
    fs::{self, Mode, OFlags, RenameFlags},
    io::Errno,
    process::geteuid,
};

/// A point-in-time capture of the exact, verified staged bytes.
pub struct Capture {
    pub manifest: Manifest,
    pub application: Vec<u8>,
}

pub fn stage(input: &Path, store: &Path) -> Result<Staged, String> {
    let destination = open_store(store)?;
    publish(&Bundle::from_directory(input)?, &destination)
}

pub(crate) fn check_store(path: &Path) -> Result<(), String> {
    open_store(path).map(drop)
}

pub(crate) fn receive_file(store: &Path) -> Result<File, String> {
    let destination = open_store(store)?;
    let directory = format!("/proc/self/fd/{}", destination.as_raw_fd());
    tempfile::tempfile_in(directory)
        .map_err(|error| format!("Cannot receive the hardware candidate: {error}"))
}

pub(crate) fn stage_bundle(bundle: &Bundle, store: &Path) -> Result<Staged, String> {
    let destination = open_store(store)?;
    publish(bundle, &destination)
}

fn publish(bundle: &Bundle, destination: &File) -> Result<Staged, String> {
    let status = bundle.staged();
    let candidate = status.candidate.as_str();

    // Anchor staging and TempDir cleanup to the same opened store as publication.
    let directory = format!("/proc/self/fd/{}", destination.as_raw_fd());
    let temporary = tempfile::Builder::new()
        .prefix(".receiving-")
        .permissions(std::fs::Permissions::from_mode(0o700))
        .tempdir_in(directory)
        .map_err(|error| format!("Cannot prepare candidate store: {error}"))?;
    let incoming = temporary
        .path()
        .file_name()
        .expect("named temporary directory");
    let staged = File::from(
        fs::openat(destination, incoming, DIRECTORY, Mode::empty())
            .map_err(|error| format!("Cannot open the staged candidate: {error}"))?,
    );
    for (name, bytes) in [MANIFEST, APPLICATION, CARGO_LOCK]
        .into_iter()
        .zip(bundle.files())
    {
        write(&staged, name, bytes).map_err(|error| format!("Cannot stage {name}: {error}"))?;
    }
    staged
        .sync_all()
        .map_err(|error| format!("Cannot flush staged candidate: {error}"))?;
    match fs::renameat_with(
        destination,
        incoming,
        destination,
        candidate,
        RenameFlags::NOREPLACE,
    ) {
        Ok(()) => {}
        Err(Errno::EXIST) => {
            verify_staged(destination, candidate)?;
        }
        Err(error) => return Err(format!("Cannot publish staged candidate: {error}")),
    }
    destination
        .sync_all()
        .map_err(|error| format!("Cannot flush candidate store: {error}"))?;

    Ok(status)
}

/// Verify the stored manifest and its files again before using its exact requirements.
fn open_manifest(store: &Path, candidate: &str) -> Result<Manifest, String> {
    Ok(open_staged(store, candidate)?.manifest)
}

pub fn inspect_packages(store: &Path, candidate: &str) -> Result<PackageInspection, String> {
    let request = open_manifest(store, candidate)?.package_request()?;
    Ok(PackageInspection::new(
        candidate.into(),
        crate::inspect_local(&request),
    ))
}

/// Capture the executable and its manifest together, without modifying their stored copies.
pub fn open_staged(store: &Path, candidate: &str) -> Result<Capture, String> {
    if !is_sha256(candidate) {
        return Err("Choose a staged candidate by its 64-character SHA-256 identity.".into());
    }
    verify_staged(&open_store(store)?, candidate)
}

fn verify_staged(store: &File, candidate: &str) -> Result<Capture, String> {
    let directory = File::from(
        fs::openat(store, candidate, DIRECTORY, Mode::empty())
            .map_err(|error| format!("Cannot read staged candidate {candidate}: {error}"))?,
    );
    if !private(&directory).map_err(|error| error.to_string())? {
        return Err("Stored candidate has unexpected permissions.".into());
    }
    let raw = read_file(&directory, MANIFEST, MANIFEST_LIMIT)?;
    if sha256(&raw) != candidate {
        return Err("Stored candidate does not match its identity.".into());
    }
    let manifest = Manifest::from_json(&raw)?;
    let application = read_file(&directory, APPLICATION, manifest.executable.bytes)?;
    manifest.verify(
        &application,
        &read_file(&directory, CARGO_LOCK, manifest.cargo_lock.bytes)?,
    )?;
    Ok(Capture {
        manifest,
        application,
    })
}

fn open_store(path: &Path) -> Result<File, String> {
    let directory = open_directory(path).map_err(|error| format!("Candidate store: {error}"))?;
    if !private(&directory).map_err(|error| error.to_string())? {
        return Err(
            "Choose a candidate store owned by the Host account with no group or public access."
                .into(),
        );
    }
    Ok(directory)
}

fn private(directory: &File) -> io::Result<bool> {
    let metadata = directory.metadata()?;
    Ok(metadata.uid() == geteuid().as_raw() && metadata.mode() & 0o077 == 0)
}

fn open_directory(path: &Path) -> io::Result<File> {
    Ok(File::from(fs::open(path, DIRECTORY, Mode::empty())?))
}

fn write(directory: &File, name: &str, bytes: &[u8]) -> io::Result<()> {
    let flags = OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::CLOEXEC | OFlags::NOFOLLOW;
    let mut file = File::from(fs::openat(directory, name, flags, Mode::RUSR | Mode::WUSR)?);
    file.write_all(bytes)?;
    file.sync_all()
}

#[cfg(test)]
mod tests {
    use std::{fs, os::unix::fs::symlink};

    use super::*;
    use crate::candidate::tests::{LOCK, fixture};

    fn input(directory: &Path) -> Vec<u8> {
        let (application, manifest) = fixture();
        fs::write(
            directory.join(MANIFEST),
            serde_json::to_vec_pretty(&manifest).unwrap(),
        )
        .unwrap();
        fs::write(directory.join(APPLICATION), &application).unwrap();
        fs::write(directory.join(CARGO_LOCK), LOCK).unwrap();
        application
    }

    #[test]
    fn concurrent_retries_publish_one_inactive_candidate_and_preserve_corruption_evidence() {
        let scratch = tempfile::tempdir().unwrap();
        let source = scratch.path().join("input");
        fs::create_dir(&source).unwrap();
        let application = input(&source);
        let store = tempfile::Builder::new()
            .permissions(fs::Permissions::from_mode(0o700))
            .tempdir_in(scratch.path())
            .unwrap();
        let staged = std::thread::scope(|scope| {
            let other = scope.spawn(|| stage(&source, store.path()).unwrap());
            let first = stage(&source, store.path()).unwrap();
            assert_eq!(other.join().unwrap().candidate, first.candidate);
            first
        });
        let saved = store.path().join(&staged.candidate);
        assert_eq!(fs::read(saved.join(APPLICATION)).unwrap(), application);
        assert_eq!(
            fs::metadata(saved.join(APPLICATION))
                .unwrap()
                .permissions()
                .mode()
                & 0o077,
            0
        );
        assert_eq!(
            fs::metadata(saved.join(APPLICATION))
                .unwrap()
                .permissions()
                .mode()
                & 0o100,
            0
        );
        assert_eq!(fs::read_dir(store.path()).unwrap().count(), 1);
        assert!(open_manifest(store.path(), "../input").is_err());
        assert_eq!(
            open_manifest(store.path(), &staged.candidate)
                .unwrap()
                .gpio_requirements()
                .host,
            "computer/cpu"
        );
        fs::write(saved.join(CARGO_LOCK), b"version = 5\n").unwrap();
        assert!(open_manifest(store.path(), &staged.candidate).is_err());
        assert!(
            stage(&source, store.path())
                .unwrap_err()
                .contains(CARGO_LOCK)
        );
        assert_eq!(fs::read(saved.join(CARGO_LOCK)).unwrap(), b"version = 5\n");
        assert_eq!(fs::read_dir(store.path()).unwrap().count(), 1);
    }

    #[test]
    fn failed_candidates_leave_the_store_empty_and_never_follow_input_symlinks() {
        let source = tempfile::tempdir().unwrap();
        let store = tempfile::Builder::new()
            .permissions(fs::Permissions::from_mode(0o700))
            .tempdir()
            .unwrap();
        let application = input(source.path());
        let binary = source.path().join(APPLICATION);
        fs::write(&binary, vec![0; application.len()]).unwrap();
        assert!(
            stage(source.path(), store.path())
                .unwrap_err()
                .contains("differs")
        );
        fs::rename(&binary, source.path().join("copy")).unwrap();
        symlink("copy", &binary).unwrap();
        assert!(stage(source.path(), store.path()).is_err());
        assert_eq!(fs::read_dir(store.path()).unwrap().count(), 0);
        fs::set_permissions(store.path(), fs::Permissions::from_mode(0o755)).unwrap();
        assert!(
            stage(source.path(), store.path())
                .unwrap_err()
                .contains("no group or public access")
        );
    }
}
