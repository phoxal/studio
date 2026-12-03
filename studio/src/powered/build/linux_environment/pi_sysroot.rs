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
    powered::build::{acquire_lease, cargo_resolution},
    runtime::native::linux_vm::Environment,
};

const INSTALLER: &[u8] =
    include_bytes!("../../../../../crates/runtime/platform/linux-vm/pi_sysroot_provision.rs");
const MAX_MANIFEST: usize = 1024 * 1024;
const LOCK_NAME: &str = "packages.tsv";
const DISK_NAME: &str = "sysroot";
const SEAL_NAME: &str = "disk.stamp";

pub(super) fn prepare(
    environment: &Environment,
    seed: &Path,
    requirements: &BTreeMap<String, apt::Requirement>,
    cache: &Path,
    cancel: &AtomicBool,
) -> Result<(PathBuf, [u8; 32]), String> {
    let wire = apt::encode_request(&requirements.values().cloned().collect::<Vec<_>>())
        .map_err(|error| error.to_string())?;
    let key: [u8; 32] = Sha256::new()
        .chain_update(b"phoxal-raspbian-package-selection-v1\0")
        .chain_update(linux_setup::pi_builder::SYSROOT_SHA256)
        .chain_update(wire.as_bytes())
        .finalize()
        .into();
    let locks = crate::state::state_directory()
        .join("raspbian-package-locks")
        .join(hex(&key));
    fs::create_dir_all(&locks).map_err(|error| error.to_string())?;
    let lease = File::open(&locks).map_err(|error| error.to_string())?;
    let _lease = acquire_lease(lease, &locks, cancel)?;
    let lock = locks.join(LOCK_NAME);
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
        for pinned in locked_packages(saved)? {
            apt_requirements::merge(
                &mut selected,
                "Raspberry Pi OS package lock",
                "sysroot",
                pinned,
            )?;
        }
        let revision = identity(saved);
        if saved.is_empty() {
            return Ok((seed.to_owned(), revision));
        }
        let installed = destination.join(hex(&revision));
        if installed.exists() {
            verify_cached(&installed, seed, saved)?;
            return Ok((installed.join(DISK_NAME), revision));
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
    locked_packages(manifest)?;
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
        return Ok((seed.to_owned(), revision));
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
    let installed = destination.join(hex(&revision));
    fs::rename(publish.path(), &installed).map_err(|error| error.to_string())?;
    Ok((installed.join(DISK_NAME), revision))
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

fn locked_packages(manifest: &[u8]) -> Result<Vec<apt::Requirement>, String> {
    let manifest = std::str::from_utf8(manifest).map_err(|error| error.to_string())?;
    let mut previous = "";
    manifest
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
                || digest.len() != 64
                || !digest
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
            {
                return Err("Invalid Raspberry Pi OS package receipt.".into());
            }
            previous = name;
            format!("{name}={version}").parse().map_err(str::to_owned)
        })
        .collect()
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
        let pinned = locked_packages(receipt.as_bytes()).unwrap();
        assert_eq!(pinned[0].to_string(), "libusb-1.0-0-dev=2:1.0.28-1");
        assert_eq!(pinned[1].to_string(), "universal-data=1.2-3");
        assert!(locked_packages(receipt.replace("armhf", "arm64").as_bytes()).is_err());
        assert!(locked_packages(receipt.replace(&hash, "bad").as_bytes()).is_err());
        assert!(
            locked_packages(
                receipt
                    .replace("universal-data", "libusb-1.0-0-dev")
                    .as_bytes()
            )
            .is_err()
        );
        assert!(locked_packages(b"").unwrap().is_empty());
    }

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
