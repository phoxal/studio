//! Derive a Raspberry Pi cross-builder from the shared Linux builder seed.
use std::{
    fmt::Write as _,
    fs,
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicBool, Ordering},
};

use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use super::{
    BUILDER_RUST, Stage, UBUNTU_SHA256, UBUNTU_SIZE, checksum, clone_file, hex,
    installation_revision, lease_at, publish_installation, run, supported, write,
};
use crate::runtime::native::linux_vm::{Environment, apt};

#[path = "pi_assets.rs"]
mod pi_assets;

const TARGET: &str = "armv7-unknown-linux-gnueabihf";
const SYSROOT_NAME: &str = "raspios.img";
const SYSROOT_SIZE: u64 = 2_785_017_856;
pub(crate) const SYSROOT_SHA256: &str =
    "acf39427d33c997fc2bbc237cc48a30f3b00c9cd60b831d67fedc9e3205fa816";
const RUST_STD_SIZE: u64 = 28_347_764;
const RUST_STD_SHA256: &str = "eb3f7baa17fda216a8ca6c871393ab61d656c9a7111c7f8e3a16736ad7c25463";
const PACKAGES: usize = 18;
const PACKAGES_SIZE: u64 = 42_456_782;
const PACKAGES_SHA256: &str = "b471379de9d18c4ced48d9fa7a630cf60ec8b0acc6267b88c455d5a9114bb4c4";
const RECEIPT: &str = "pi-builder.json";

fn rust_std_name() -> String {
    format!("rust-std-{BUILDER_RUST}-{TARGET}.tar.xz")
}

fn revision() -> [u8; 32] {
    Sha256::new()
        .chain_update(b"phoxal-pi-builder-v3\0")
        .chain_update(installation_revision())
        .chain_update(TARGET)
        .chain_update(SYSROOT_SHA256)
        .chain_update(RUST_STD_SHA256)
        .chain_update(PACKAGES_SHA256)
        .finalize()
        .into()
}

fn directory(recipe: &[u8; 32]) -> PathBuf {
    let key = hex(recipe);
    crate::state::state_directory()
        .join("linux-vm")
        .join(format!("pi-builder-{}", &key[..24]))
}

#[derive(Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Pin {
    name: String,
    bytes: u64,
    sha256: String,
}

impl Pin {
    fn new(name: &str, bytes: u64, sha256: &str) -> Self {
        Self {
            name: name.into(),
            bytes,
            sha256: sha256.into(),
        }
    }
}

#[derive(Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Inputs {
    ubuntu: Pin,
    sysroot: Pin,
    rust_std: Pin,
    packages: Vec<Pin>,
}

impl Inputs {
    fn pinned(&self) -> bool {
        self.ubuntu == Pin::new("ubuntu.img", UBUNTU_SIZE, UBUNTU_SHA256)
            && self.sysroot == Pin::new(SYSROOT_NAME, SYSROOT_SIZE, SYSROOT_SHA256)
            && self.rust_std == Pin::new(&rust_std_name(), RUST_STD_SIZE, RUST_STD_SHA256)
            && packages_pinned(&self.packages)
    }
}

fn packages_pinned(packages: &[Pin]) -> bool {
    if packages.len() != PACKAGES {
        return false;
    }
    let mut bytes = 0_u64;
    let mut manifest = String::new();
    for package in packages {
        let Some(total) = bytes.checked_add(package.bytes) else {
            return false;
        };
        bytes = total;
        writeln!(manifest, "{}  {}", package.sha256, package.name).expect("writing to a String");
    }
    bytes == PACKAGES_SIZE && hex(&Sha256::digest(manifest)) == PACKAGES_SHA256
}

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Stamp {
    dev: u64,
    ino: u64,
    bytes: u64,
    mode: u32,
    modified: [i64; 2],
    changed: [i64; 2],
}

impl Stamp {
    fn read(path: &Path) -> Result<Self, String> {
        let metadata = ordinary_file(path)?;
        Ok(Self {
            dev: metadata.dev(),
            ino: metadata.ino(),
            bytes: metadata.len(),
            mode: metadata.mode(),
            modified: [metadata.mtime(), metadata.mtime_nsec()],
            changed: [metadata.ctime(), metadata.ctime_nsec()],
        })
    }
}

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct EfiIdentity {
    file: Stamp,
    sha256: String,
}

impl EfiIdentity {
    fn read(path: &Path) -> Result<Self, String> {
        let mut file = Stamp::read(path)?;
        let bytes = crate::file_io::read(path, 1024 * 1024)
            .map_err(|error| format!("Cannot capture EFI state at {}: {error}", path.display()))?;
        if file != Stamp::read(path)? || file.bytes != bytes.len() as u64 {
            return Err("The Raspberry Pi builder EFI state changed while it was read.".into());
        }
        // On macOS, provenance metadata can update after the VM exits even
        // when the firmware store's bytes and file identity stay the same.
        file.changed = [0; 2];
        Ok(Self {
            file,
            sha256: hex(&Sha256::digest(bytes)),
        })
    }
}

#[derive(Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct GuestFiles {
    disk: Stamp,
    efi: EfiIdentity,
}

impl GuestFiles {
    fn read(path: &Path) -> Result<Self, String> {
        ordinary_directory(path)?;
        Ok(Self {
            disk: Stamp::read(&path.join("disk"))?,
            efi: EfiIdentity::read(&path.join("efi"))?,
        })
    }
}

#[derive(Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct BaseFiles {
    launcher: Stamp,
    builder: GuestFiles,
}

impl BaseFiles {
    fn read(base: &Path) -> Result<Self, String> {
        ordinary_directory(base)?;
        Ok(Self {
            launcher: Stamp::read(&base.join("phoxal-vz-host"))?,
            builder: GuestFiles::read(&base.join("builder"))?,
        })
    }
}

#[derive(Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct InstalledFiles {
    builder: GuestFiles,
    sysroot: Stamp,
}

impl InstalledFiles {
    fn read(install: &Path) -> Result<Self, String> {
        let files = Self {
            builder: GuestFiles::read(&install.join("builder"))?,
            sysroot: Stamp::read(&install.join(SYSROOT_NAME))?,
        };
        if files.sysroot.bytes != SYSROOT_SIZE || files.sysroot.mode & 0o222 != 0 {
            return Err(
                "The installed Raspberry Pi sysroot must be the read-only pinned image.".into(),
            );
        }
        Ok(files)
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Receipt {
    recipe: String,
    inputs: Inputs,
    base: BaseFiles,
    files: InstalledFiles,
}

fn verify_installation(install: &Path, base: &Path, recipe: &[u8; 32]) -> Result<[u8; 32], String> {
    ordinary_directory(install)?;
    let path = install.join(RECEIPT);
    let bytes = crate::file_io::read(&path, 16 * 1024)
        .map_err(|error| format!("Cannot read {}: {error}", path.display()))?;
    let receipt: Receipt = serde_json::from_slice(&bytes)
        .map_err(|error| format!("Cannot read {}: {error}", path.display()))?;
    if receipt.recipe != hex(recipe) || !receipt.inputs.pinned() {
        return Err(
            "The installed Raspberry Pi builder receipt does not match the current recipe.".into(),
        );
    }
    if receipt.base != BaseFiles::read(base)? {
        return Err("The shared Linux builder changed since Raspberry Pi setup.".into());
    }
    if receipt.files != InstalledFiles::read(install)? {
        return Err("The installed Raspberry Pi builder files changed since setup.".into());
    }
    // A fresh seed may resolve newer Ubuntu host packages. Reuse Cargo results
    // only for this verified installation, even when its recipe is unchanged.
    Ok(Sha256::digest(&bytes).into())
}

pub(crate) fn builder() -> Result<(Environment, PathBuf, [u8; 32]), String> {
    if !supported() {
        return Err("The managed Raspberry Pi builder requires an Apple silicon Mac.".into());
    }
    let recipe = revision();
    let install = directory(&recipe);
    let base = super::directory();
    let installed_revision = verify_installation(&install, &base, &recipe)
        .map_err(|error| format!("Cannot use the Raspberry Pi build environment: {error}"))?;
    let environment = Environment::managed_builder(&base)
        .map_err(|error| error.to_string())?
        .with_image(install.join("builder"));
    Ok((environment, install.join(SYSROOT_NAME), installed_revision))
}

pub(crate) fn toolchain_packages() -> Result<Vec<apt::Requirement>, String> {
    pi_assets::PACKAGES
        .iter()
        .map(|&(_, archive, _)| {
            let invalid = || format!("Invalid pinned Raspberry Pi toolchain package {archive}.");
            let (package, suffix) = archive.split_once('_').ok_or_else(invalid)?;
            let (version, _) = suffix.split_once('_').ok_or_else(invalid)?;
            format!("{package}={}", version.replace("%3a", ":"))
                .parse()
                .map_err(|_| invalid())
        })
        .collect()
}

pub(crate) fn setup_required() -> Result<bool, String> {
    let recipe = revision();
    let path = directory(&recipe);
    super::setup_required(&path, || {
        verify_installation(&path, &super::directory(), &recipe).is_ok()
    })
}

pub(super) fn download_size() -> u64 {
    pi_assets::download_size()
}

pub(crate) fn ensure(
    local_ubuntu: Option<&Path>,
    assets: Option<&Path>,
    cancel: &AtomicBool,
    progress: impl Fn(Stage),
) -> Result<(PathBuf, bool), String> {
    if !supported() {
        return Err("The managed Raspberry Pi builder requires an Apple silicon Mac.".into());
    }
    let (base, _) = super::ensure(local_ubuntu, cancel, &progress)?;
    let recipe = revision();
    let destination = directory(&recipe);
    let parent = destination
        .parent()
        .ok_or("Missing build environment location.")?;
    let _lease = lease_at(parent, cancel)?;
    if !super::setup_required(&destination, || {
        verify_installation(&destination, &base, &recipe).is_ok()
    })? {
        return Ok((
            destination
                .canonicalize()
                .map_err(|error| error.to_string())?,
            true,
        ));
    }
    let work = tempfile::Builder::new()
        .prefix("setting-up-pi-builder-")
        .tempdir_in(parent)
        .map_err(|error| error.to_string())?;
    let work = work.path();
    let install = work.join("install");
    fs::create_dir(&install).map_err(|error| error.to_string())?;
    let base_identity = BaseFiles::read(&base)?;
    let additions = work.join("toolchain");
    let downloaded;
    let assets = if let Some(assets) = assets {
        progress(Stage::Disk);
        assets
    } else {
        downloaded = pi_assets::prepare(work, cancel, &progress)?;
        &downloaded
    };
    let inputs = stage_inputs(assets, &additions, &install, cancel)?;

    progress(Stage::PiToolchain);
    let media = work.join("toolchain.iso");
    let mut iso = Command::new("/usr/bin/hdiutil");
    iso.args(["makehybrid", "-quiet", "-iso", "-joliet", "-o"])
        .arg(&media)
        .arg(&additions);
    run(iso, "Preparing Raspberry Pi toolchain media", cancel)?;
    let builder = install.join("builder");
    fs::create_dir(&builder).map_err(|error| error.to_string())?;
    let environment = Environment::managed_builder(&base).map_err(|error| error.to_string())?;
    let provision = environment
        .provision_pi_toolchain(&builder, &media)
        .map_err(|error| error.to_string())?;
    run(provision, "Installing Raspberry Pi build tools", cancel)?;

    let receipt = Receipt {
        recipe: hex(&recipe),
        inputs,
        base: base_identity,
        files: InstalledFiles::read(&install)?,
    };
    let bytes = serde_json::to_vec_pretty(&receipt).map_err(|error| error.to_string())?;
    write(&install.join(RECEIPT), &bytes)?;
    verify_installation(&install, &base, &recipe)?;
    if cancel.load(Ordering::Acquire) {
        return Err("Raspberry Pi builder setup cancelled.".into());
    }
    publish_installation(&install, &destination)?;
    Ok((
        destination
            .canonicalize()
            .map_err(|error| error.to_string())?,
        false,
    ))
}

fn stage_inputs(
    assets: &Path,
    additions: &Path,
    install: &Path,
    cancel: &AtomicBool,
) -> Result<Inputs, String> {
    ordinary_directory(assets)?;
    let packages = assets.join("packages");
    ordinary_directory(&packages)?;
    let mut paths = fs::read_dir(&packages)
        .map_err(|error| format!("{}: {error}", packages.display()))?
        .take(PACKAGES + 1)
        .map(|entry| {
            entry
                .map(|entry| entry.path())
                .map_err(|error| error.to_string())
        })
        .collect::<Result<Vec<_>, _>>()?;
    paths.sort_unstable();
    if paths.len() != PACKAGES {
        return Err(format!(
            "{} must contain exactly {PACKAGES} pinned Debian packages.",
            packages.display()
        ));
    }
    let staged_packages = additions.join("packages");
    fs::create_dir_all(&staged_packages).map_err(|error| error.to_string())?;
    let mut staged = Vec::new();
    let mut remaining = PACKAGES_SIZE;
    for path in paths {
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .filter(|name| {
                name.ends_with(".deb")
                    && name
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || b".-_+~%".contains(&byte))
            })
            .ok_or_else(|| {
                format!(
                    "Expected a pinned Debian package filename at {}.",
                    path.display()
                )
            })?;
        let bytes = ordinary_file(&path)?.len();
        if bytes > remaining {
            return Err(format!(
                "{} exceeds the pinned Debian package byte budget.",
                path.display()
            ));
        }
        remaining -= bytes;
        // Joliet cannot retain every original Debian filename. The receipt
        // attests the original names and dpkg reads identity from each archive.
        let member = format!("{:02}.deb", staged.len() + 1);
        staged.push(stage_file(
            &path,
            &staged_packages.join(member),
            name,
            bytes,
            cancel,
        )?);
    }
    if !packages_pinned(&staged) {
        return Err(
            "Debian package checksums do not match the pinned Raspberry Pi builder recipe.".into(),
        );
    }

    let name = rust_std_name();
    let rust_std = stage_file(
        &assets.join(&name),
        &additions.join("std.xz"),
        &name,
        RUST_STD_SIZE,
        cancel,
    )?;
    if rust_std != Pin::new(&name, RUST_STD_SIZE, RUST_STD_SHA256) {
        return Err(
            "The Rust standard library archive does not match the pinned ARMv7 toolchain.".into(),
        );
    }

    let image = install.join(SYSROOT_NAME);
    let sysroot = stage_file(
        &assets.join(SYSROOT_NAME),
        &image,
        SYSROOT_NAME,
        SYSROOT_SIZE,
        cancel,
    )?;
    if sysroot != Pin::new(SYSROOT_NAME, SYSROOT_SIZE, SYSROOT_SHA256) {
        return Err(
            "The Raspberry Pi OS image checksum does not match the pinned Trixie ARM32 sysroot."
                .into(),
        );
    }
    fs::set_permissions(&image, fs::Permissions::from_mode(0o444))
        .map_err(|error| error.to_string())?;
    Ok(Inputs {
        ubuntu: Pin::new("ubuntu.img", UBUNTU_SIZE, UBUNTU_SHA256),
        sysroot,
        rust_std,
        packages: staged,
    })
}

fn stage_file(
    source: &Path,
    destination: &Path,
    name: &str,
    size: u64,
    cancel: &AtomicBool,
) -> Result<Pin, String> {
    if ordinary_file(source)?.len() != size {
        return Err(format!(
            "{} does not match the pinned size of {size} bytes.",
            source.display()
        ));
    }
    clone_file(
        source,
        destination,
        "Staging the Raspberry Pi builder input",
        cancel,
    )?;
    if ordinary_file(destination)?.len() != size {
        return Err(format!(
            "{} changed while staging the Raspberry Pi builder input.",
            source.display()
        ));
    }
    Ok(Pin::new(name, size, &checksum(destination, cancel)?))
}

fn ordinary_file(path: &Path) -> Result<fs::Metadata, String> {
    let metadata = path
        .symlink_metadata()
        .map_err(|error| format!("{}: {error}", path.display()))?;
    if !metadata.is_file() || metadata.len() == 0 {
        return Err(format!(
            "{} must be a nonempty ordinary file.",
            path.display()
        ));
    }
    Ok(metadata)
}

fn ordinary_directory(path: &Path) -> Result<(), String> {
    if !path
        .symlink_metadata()
        .is_ok_and(|metadata| metadata.is_dir())
    {
        return Err(format!("{} must be an ordinary directory.", path.display()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::linux_setup::SetupPlan;

    #[test]
    fn pi_tools_only_count_the_shared_ubuntu_download_on_a_cold_setup() {
        let warm = SetupPlan {
            pi_builder: true,
            ..SetupPlan::default()
        };
        let cold = SetupPlan {
            standard: true,
            ..warm
        };
        assert_eq!(warm.build_download_size(), pi_assets::download_size());
        assert_eq!(
            cold.build_download_size(),
            UBUNTU_SIZE + pi_assets::download_size()
        );
    }

    #[test]
    fn builder_efi_uses_exact_content_instead_of_metadata_change_time() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("efi");
        fs::write(&path, "first").unwrap();
        let original = EfiIdentity::read(&path).unwrap();
        let permissions = fs::metadata(&path).unwrap().permissions();
        fs::set_permissions(&path, permissions).unwrap();
        assert_eq!(EfiIdentity::read(&path).unwrap(), original);
        let file = fs::OpenOptions::new().write(true).open(&path).unwrap();
        let before = file.metadata().unwrap().modified().unwrap();
        fs::write(&path, "other").unwrap();
        file.set_times(fs::FileTimes::new().set_modified(before))
            .unwrap();
        assert_ne!(EfiIdentity::read(&path).unwrap().sha256, original.sha256);
    }
}
