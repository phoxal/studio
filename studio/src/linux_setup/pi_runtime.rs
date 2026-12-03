//! Install the Raspberry Pi ARM32 user-mode runtime on a separate Ubuntu seed.
use std::{
    fs, io,
    os::unix::fs::MetadataExt as _,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use super::{
    BOOTSTRAP, SeedRole, SetupPlan, Stage, UBUNTU_SIZE, boot_seed, checksum, download, hex,
    installation_revision, lease_at, pi_builder, prepare_base, prepare_seed, setup_tools,
    supported, write,
};
use crate::runtime::native::linux_vm::Environment;

const PACKAGE_URL: &str = "https://ports.ubuntu.com/ubuntu-ports/pool/universe/q/qemu/qemu-user_8.2.2+ds-0ubuntu1.18_arm64.deb";
const PACKAGE_VERSION: &str = "1:8.2.2+ds-0ubuntu1.18";
const PACKAGE_SIZE: u64 = 11_912_872;
const PACKAGE_SHA256: &str = "0160e88bbcabb5fa400b6242ebc921302ad574e4d302c0123dabe4375438ae79";
const RECEIPT: &str = "pi-runtime.json";
const SETUP: &str = "phoxal-studio setup-linux-vm --raspberry-pi-runtime";
const STAGE_UNIT: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../crates/runtime/platform/linux-vm/guest/phoxal-pi-host-stage.conf"
));
const HOST_UNIT: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../crates/runtime/platform/linux-vm/guest/phoxal-pi-host-service.conf"
));

const ADDON: &str = r#"
printf 'Installing the pinned ARM user-mode emulator\n' >/dev/hvc0
pi_apt() {
    apt-get -q -o Dpkg::Use-Pty=0 -o Acquire::ForceIPv4=true \
        -o Acquire::Languages=none -o Acquire::Retries=2 -o Acquire::https::Timeout=20 "$@"
}
pi_apt -o APT::Update::Error-Mode=any update
pi_apt -o DPkg::Lock::Timeout=45 --yes --no-install-recommends --no-remove install "$payload/pi/qemu-user.deb"
test "$(dpkg-query -W -f='${Version}' qemu-user:arm64)" = '@VERSION@'
if dpkg-query -W -f='${db:Status-Status}' qemu-user-binfmt 2>/dev/null | grep -qx installed; then
    printf 'The Raspberry Pi runtime must launch QEMU explicitly without binfmt registration\n' >&2
    exit 1
fi
/usr/bin/qemu-arm --version
install -D -m644 "$payload/pi/stage.conf" /etc/systemd/system/phoxal-host-stage.service.d/10-pi.conf
install -D -m644 "$payload/pi/host.conf" /etc/systemd/system/phoxal-host@.service.d/10-pi.conf
"#;

fn seed_script() -> Result<String, String> {
    // The normal runtime keeps its original units and script. On the Pi seed,
    // finish installing the emulator within the same readiness and error trap.
    let bootstrap = std::str::from_utf8(BOOTSTRAP).map_err(|error| error.to_string())?;
    let boundary = "systemctl mask ssh.socket ssh.service";
    let (before, after) = bootstrap
        .split_once(boundary)
        .ok_or("The Ubuntu seed has no runtime finalization step.")?;
    let addon = ADDON.replace("@VERSION@", PACKAGE_VERSION);
    Ok(format!("{before}{addon}\n{boundary}{after}"))
}

fn revision() -> [u8; 32] {
    Sha256::new()
        .chain_update(b"phoxal-pi-runtime-v1\0")
        .chain_update(installation_revision())
        .chain_update(PACKAGE_VERSION)
        .chain_update(PACKAGE_SIZE.to_le_bytes())
        .chain_update(PACKAGE_SHA256)
        .chain_update(ADDON)
        .chain_update(STAGE_UNIT)
        .chain_update(HOST_UNIT)
        .finalize()
        .into()
}

fn directory(recipe: &[u8; 32]) -> PathBuf {
    let key = hex(recipe);
    crate::state::state_directory()
        .join("linux-vm")
        .join(format!("pi-runtime-{}", &key[..24]))
}

pub(crate) fn setup_plan() -> Result<SetupPlan, String> {
    let builder = pi_builder::missing();
    if !builder {
        pi_builder::builder()?;
    }
    let recipe = revision();
    let install = directory(&recipe);
    let runtime = match install.symlink_metadata() {
        Ok(_) => {
            verify_installation(&install, &recipe).map_err(|error| {
                format!("{error} Move {} aside and retry setup.", install.display())
            })?;
            false
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => true,
        Err(error) => return Err(format!("{}: {error}", install.display())),
    };
    Ok(SetupPlan {
        standard: builder && super::standard_setup_missing()?,
        pi_builder: builder,
        pi_runtime: runtime,
    })
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Receipt {
    recipe: String,
    qemu_version: String,
    qemu_bytes: u64,
    qemu_sha256: String,
    seed_stamp: String,
}

fn seed_stamp(install: &Path) -> Result<[u8; 32], String> {
    let mut hash = Sha256::new();
    for entry in ["phoxal-vz-host", "runtime/disk", "runtime/efi"] {
        let path = install.join(entry);
        let metadata = path
            .symlink_metadata()
            .map_err(|error| format!("{}: {error}", path.display()))?;
        if !metadata.is_file() || metadata.len() == 0 {
            return Err(format!(
                "{} must be a nonempty ordinary file.",
                path.display()
            ));
        }
        hash.update(metadata.dev().to_le_bytes());
        hash.update(metadata.ino().to_le_bytes());
        hash.update(metadata.len().to_le_bytes());
        hash.update(metadata.mode().to_le_bytes());
        hash.update(metadata.mtime().to_le_bytes());
        hash.update(metadata.mtime_nsec().to_le_bytes());
        hash.update(metadata.ctime().to_le_bytes());
        hash.update(metadata.ctime_nsec().to_le_bytes());
    }
    Ok(hash.finalize().into())
}

fn verify_installation(install: &Path, recipe: &[u8; 32]) -> Result<[u8; 32], String> {
    for path in [install.to_path_buf(), install.join("runtime")] {
        if !path
            .symlink_metadata()
            .is_ok_and(|metadata| metadata.is_dir())
        {
            return Err(format!("{} must be an ordinary directory.", path.display()));
        }
    }
    let path = install.join(RECEIPT);
    let bytes = crate::file_io::read(&path, 4096)
        .map_err(|error| format!("Cannot read {}: {error}", path.display()))?;
    let receipt: Receipt = serde_json::from_slice(&bytes)
        .map_err(|error| format!("Cannot read {}: {error}", path.display()))?;
    if receipt.recipe != hex(recipe)
        || receipt.qemu_version != PACKAGE_VERSION
        || receipt.qemu_bytes != PACKAGE_SIZE
        || receipt.qemu_sha256 != PACKAGE_SHA256
    {
        return Err(
            "The installed Raspberry Pi runtime receipt does not match the current recipe.".into(),
        );
    }
    if receipt.seed_stamp != hex(&seed_stamp(install)?) {
        return Err("The installed Raspberry Pi runtime files changed since setup.".into());
    }
    Ok(Sha256::digest(&bytes).into())
}

pub(crate) fn environment() -> Result<(Environment, [u8; 32]), String> {
    let (_, sysroot, builder_revision) = pi_builder::builder()?;
    let recipe = revision();
    let install = directory(&recipe);
    let runtime_revision = verify_installation(&install, &recipe).map_err(|error| {
        if install
            .symlink_metadata()
            .is_err_and(|error| error.kind() == io::ErrorKind::NotFound)
        {
            format!("The Raspberry Pi simulation runtime is missing. Run {SETUP} to prepare it.")
        } else {
            format!(
                "Cannot use the managed Raspberry Pi runtime: {error} Run {SETUP} to prepare it."
            )
        }
    })?;
    let environment =
        Environment::managed_pi_runtime(&install, &sysroot).map_err(|error| error.to_string())?;
    let revision = Sha256::new()
        .chain_update(b"phoxal-pi-runtime-capture-v1\0")
        .chain_update(builder_revision)
        .chain_update(runtime_revision)
        .finalize()
        .into();
    Ok((environment, revision))
}

pub(crate) fn ensure(
    ubuntu: Option<&Path>,
    cancel: &AtomicBool,
    progress: impl Fn(Stage),
) -> Result<(PathBuf, bool), String> {
    if !supported() {
        return Err("The managed Raspberry Pi runtime requires an Apple silicon Mac.".into());
    }
    let recipe = revision();
    let destination = directory(&recipe);
    let parent = destination
        .parent()
        .ok_or("Missing Linux VM state directory.")?;
    let _lease = lease_at(parent, cancel)?;
    // The runtime attaches the exact builder's verified raw disk. Setup does
    // not clone or modify the builder's Ubuntu disk or EFI store.
    pi_builder::builder()?;
    match destination.symlink_metadata() {
        Ok(_) => {
            verify_installation(&destination, &recipe).map_err(|error| {
                format!(
                    "{error} Move {} aside and retry setup.",
                    destination.display()
                )
            })?;
            return Ok((
                destination
                    .canonicalize()
                    .map_err(|error| error.to_string())?,
                true,
            ));
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(format!("{}: {error}", destination.display())),
    }

    let config = seed_script()?;
    let work = tempfile::Builder::new()
        .prefix("setting-up-pi-runtime-")
        .tempdir_in(parent)
        .map_err(|error| error.to_string())?;
    let work = work.path();
    let install = work.join("install");
    fs::create_dir(&install).map_err(|error| error.to_string())?;

    progress(Stage::Tools);
    let tools = setup_tools(work, cancel)?;
    let launcher = install.join("phoxal-vz-host");
    fs::copy(&tools.launcher, &launcher).map_err(|error| error.to_string())?;
    let download_total = PACKAGE_SIZE + if ubuntu.is_none() { UBUNTU_SIZE } else { 0 };
    let raw = prepare_base(work, ubuntu, cancel, &|stage| {
        progress(match stage {
            Stage::Download { received, .. } => Stage::DownloadPiRuntime {
                received,
                total: download_total,
            },
            other => other,
        });
    })?;
    progress(Stage::PiRuntime);
    prepare_seed(
        work,
        &install,
        &raw,
        &tools,
        SeedRole::Runtime,
        config.as_bytes(),
        cancel,
    )?;
    let additions = work.join("runtime-seed/kit/pi");
    write(&additions.join("stage.conf"), STAGE_UNIT)?;
    write(&additions.join("host.conf"), HOST_UNIT)?;
    let package = additions.join("qemu-user.deb");
    download(
        PACKAGE_URL,
        PACKAGE_SIZE,
        &package,
        "Downloading the pinned Ubuntu QEMU package",
        cancel,
        |received| {
            progress(Stage::DownloadPiRuntime {
                received: download_total - PACKAGE_SIZE + received,
                total: download_total,
            })
        },
    )?;
    if !package
        .symlink_metadata()
        .is_ok_and(|metadata| metadata.is_file() && metadata.len() == PACKAGE_SIZE)
        || checksum(&package, cancel)? != PACKAGE_SHA256
    {
        return Err(
            "Ubuntu qemu-user:arm64 does not match the pinned package size and checksum.".into(),
        );
    }
    progress(Stage::PiRuntime);
    boot_seed(work, &install, SeedRole::Runtime, &launcher, cancel)?;

    let receipt = Receipt {
        recipe: hex(&recipe),
        qemu_version: PACKAGE_VERSION.into(),
        qemu_bytes: PACKAGE_SIZE,
        qemu_sha256: PACKAGE_SHA256.into(),
        seed_stamp: hex(&seed_stamp(&install)?),
    };
    let bytes = serde_json::to_vec_pretty(&receipt).map_err(|error| error.to_string())?;
    write(&install.join(RECEIPT), &bytes)?;
    verify_installation(&install, &recipe)?;
    if cancel.load(Ordering::Acquire) {
        return Err("Raspberry Pi runtime setup cancelled.".into());
    }
    fs::rename(&install, &destination)
        .map_err(|error| format!("Cannot publish the Raspberry Pi runtime: {error}"))?;
    Ok((
        destination
            .canonicalize()
            .map_err(|error| error.to_string())?,
        false,
    ))
}
