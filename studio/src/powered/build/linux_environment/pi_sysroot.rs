//! Resolve and retain Raspbian package selections independently of disposable build images.

use std::{
    collections::BTreeMap,
    fs::{self, File},
    io,
    os::unix::fs::{MetadataExt as _, PermissionsExt as _},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

use sha2::{Digest as _, Sha256};

use super::{apt, apt_requirements, checked_output, command, hex};
use crate::{
    linux_setup,
    powered::{
        build::{acquire_lease, cargo_resolution},
        raspbian_packages::{self, Selection},
    },
    runtime::native::linux_vm::Environment,
};

const INSTALLER: &[u8] =
    include_bytes!("../../../../../crates/runtime/platform/linux-vm/pi_sysroot_provision.rs");
const MAX_MANIFEST: usize = raspbian_packages::MAX_BYTES;
const LOCK_NAME: &str = "packages.tsv";
const DISK_NAME: &str = "sysroot";
const SEAL_NAME: &str = "disk.stamp";

pub(super) fn prepare(
    environment: &Environment,
    seed: &Path,
    requirements: &BTreeMap<String, apt::Requirement>,
    cache: &Path,
    source: Option<&Path>,
    cancel: &AtomicBool,
) -> Result<(PathBuf, [u8; 32], Selection), String> {
    let wire = apt::encode_request(&requirements.values().cloned().collect::<Vec<_>>())
        .map_err(|error| error.to_string())?;
    let key: [u8; 32] = Sha256::new()
        .chain_update(b"phoxal-raspbian-package-selection-v1\0")
        .chain_update(linux_setup::pi_builder::SYSROOT_SHA256)
        .chain_update(wire.as_bytes())
        .finalize()
        .into();
    let locks = lock_directory(source)?;
    let lease = File::open(&locks).map_err(|error| error.to_string())?;
    let _lease = acquire_lease(lease, &locks, cancel)?;
    let key_hex = hex(&key);
    let lock = locks.join(Selection::filename(&key_hex));
    let saved = match crate::file_io::read(&lock, MAX_MANIFEST) {
        Ok(bytes) => Some(bytes),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(format!("Cannot read {}: {error}", lock.display())),
    };
    let destination = cache.join("raspbian-sysroots");
    fs::create_dir_all(&destination).map_err(|error| error.to_string())?;
    let identity = |manifest: &[u8]| -> [u8; 32] {
        Sha256::new()
            .chain_update(b"phoxal-raspbian-sysroot-v1\0")
            .chain_update(key)
            .chain_update(INSTALLER)
            .chain_update(manifest)
            .finalize()
            .into()
    };

    let mut selected = requirements.clone();
    if let Some(saved) = &saved {
        let selection = Selection::new(key_hex.clone(), saved)?;
        for pinned in selection.versions()? {
            apt_requirements::merge(
                &mut selected,
                "Raspberry Pi OS package lock",
                "sysroot",
                pinned,
            )?;
        }
        let revision = identity(saved);
        if saved.is_empty() {
            return Ok((seed.to_owned(), revision, selection));
        }
        let installed = destination.join(hex(&revision));
        if installed.exists() {
            verify_cached(&installed, seed, saved)?;
            return Ok((installed.join(DISK_NAME), revision, selection));
        }
    }

    let staging = tempfile::Builder::new()
        .prefix("preparing-")
        .tempdir_in(&destination)
        .map_err(|error| error.to_string())?;
    let install = environment
        .provision_pi_sysroot(
            staging.path(),
            seed,
            &selected.into_values().collect::<Vec<_>>(),
        )
        .map_err(|error| format!("Cannot prepare a Raspberry Pi OS sysroot clone: {error}"))?;
    let output = checked_output(
        command(install, cancel)?,
        "Raspberry Pi OS APT provisioning",
    )?;
    let manifest = output
        .strip_prefix(b"OK\n")
        .ok_or("The Raspberry Pi provisioner did not return a package receipt")?;
    let selection = Selection::new(key_hex, manifest)?;
    if saved.as_deref().is_some_and(|saved| saved != manifest) {
        return Err(
            "The Raspberry Pi OS package archives differ from the saved Studio selection.".into(),
        );
    }
    if cancel.load(Ordering::Acquire) {
        return Err("Preparation cancelled".into());
    }
    if saved.is_none() {
        cargo_resolution::persist(&lock, manifest)
            .map_err(|error| format!("Cannot save {}: {error}", lock.display()))?;
    }
    let revision = identity(manifest);
    if manifest.is_empty() {
        return Ok((seed.to_owned(), revision, selection));
    }
    let installed = destination.join(hex(&revision));
    if installed.exists() {
        verify_cached(&installed, seed, manifest)?;
        return Ok((installed.join(DISK_NAME), revision, selection));
    }

    let source = staging.path().join(DISK_NAME);
    fs::set_permissions(&source, fs::Permissions::from_mode(0o400))
        .map_err(|error| error.to_string())?;
    let publish = tempfile::Builder::new()
        .prefix("sealing-")
        .tempdir_in(&destination)
        .map_err(|error| error.to_string())?;
    let sealed = publish.path().join(DISK_NAME);
    fs::rename(&source, &sealed).map_err(|error| error.to_string())?;
    fs::write(publish.path().join(LOCK_NAME), manifest).map_err(|error| error.to_string())?;
    let metadata = sealed
        .symlink_metadata()
        .map_err(|error| error.to_string())?;
    fs::write(publish.path().join(SEAL_NAME), disk_stamp(&metadata))
        .map_err(|error| error.to_string())?;
    verify_cached(publish.path(), seed, manifest)?;
    fs::rename(publish.path(), &installed).map_err(|error| error.to_string())?;
    Ok((installed.join(DISK_NAME), revision, selection))
}

fn lock_directory(source: Option<&Path>) -> Result<PathBuf, String> {
    let Some(project) = source
        .filter(|source| !crate::documents::catalog_source(source))
        .and_then(phoxal_tooling::project::directory)
    else {
        let directory = crate::state::state_directory().join("raspbian-package-locks");
        fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
        return Ok(directory);
    };
    let mut path = project.to_owned();
    for part in raspbian_packages::lock_directory().components() {
        path.push(part);
        match fs::create_dir(&path) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(format!("Cannot create {}: {error}", path.display())),
        }
        if !path.is_dir() || path.canonicalize().ok().as_deref() != Some(&path) {
            return Err(format!(
                "{} must be an ordinary Project directory.",
                path.display()
            ));
        }
    }
    Ok(path)
}

fn verify_cached(directory: &Path, seed: &Path, manifest: &[u8]) -> Result<(), String> {
    let disk = directory.join(DISK_NAME);
    let metadata = disk.symlink_metadata().map_err(|error| error.to_string())?;
    let seed_size = seed.metadata().map_err(|error| error.to_string())?.len();
    if !metadata.is_file()
        || metadata.len() != seed_size
        || !metadata.permissions().readonly()
        || crate::file_io::read(&directory.join(SEAL_NAME), 64)
            .as_deref()
            .ok()
            != Some(disk_stamp(&metadata).as_bytes())
        || crate::file_io::read(&directory.join(LOCK_NAME), MAX_MANIFEST)
            .as_deref()
            .ok()
            != Some(manifest)
    {
        return Err(format!(
            "The cached Raspberry Pi OS sysroot is invalid at {}.",
            directory.display()
        ));
    }
    Ok(())
}

fn disk_stamp(metadata: &fs::Metadata) -> String {
    hex(&Sha256::new()
        .chain_update(metadata.dev().to_le_bytes())
        .chain_update(metadata.ino().to_le_bytes())
        .chain_update(metadata.len().to_le_bytes())
        .chain_update(metadata.mode().to_le_bytes())
        .chain_update(metadata.mtime().to_le_bytes())
        .chain_update(metadata.mtime_nsec().to_le_bytes())
        .finalize()
        .into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cached_sysroots_reject_a_substituted_disk() {
        let root = tempfile::tempdir().unwrap();
        let seed = root.path().join("seed");
        let disk = root.path().join(DISK_NAME);
        fs::write(&seed, [0; 512]).unwrap();
        fs::write(&disk, [1; 512]).unwrap();
        fs::set_permissions(&disk, fs::Permissions::from_mode(0o400)).unwrap();
        fs::write(root.path().join(LOCK_NAME), b"packages").unwrap();
        fs::write(
            root.path().join(SEAL_NAME),
            disk_stamp(&disk.metadata().unwrap()),
        )
        .unwrap();
        verify_cached(root.path(), &seed, b"packages").unwrap();
        let replacement = root.path().join("replacement");
        fs::write(&replacement, [2; 512]).unwrap();
        fs::set_permissions(&replacement, fs::Permissions::from_mode(0o400)).unwrap();
        fs::rename(&replacement, &disk).unwrap();
        assert!(verify_cached(root.path(), &seed, b"packages").is_err());
    }
}
