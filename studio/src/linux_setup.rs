//! Prepare the macOS Studio VM installation from the pinned Ubuntu cloud image.
pub(crate) mod pi_builder;
pub(crate) mod pi_runtime;
mod qcow;

use std::{
    borrow::Cow,
    fs,
    io::{self, Read as _, Write as _},
    path::{Path, PathBuf},
    process::Command,
    sync::{
        OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use sha2::{Digest as _, Sha256};

use crate::powered::build::{command, command_with_progress, lease_at};
use crate::runtime::native::linux_vm::Environment;

const UBUNTU: &str = "https://cloud-images.ubuntu.com/releases/noble/release-20261017/ubuntu-24.04-server-cloudimg-arm64.img";
const UBUNTU_SHA256: &str = "50e24e1fb79e89116e939d90aa7738f7af48c442fa1bc2510131e0b39c50348e";
const UBUNTU_SIZE: u64 = 616_522_752;
const BUILDER_RUST: &str = "1.99.0";
const NETWORK: &[u8] = b"version: 2\nethernets:\n  phoxal-provision:\n    match:\n      driver: virtio_net\n    dhcp4: true\n    dhcp6: false\n    dhcp-identifier: mac\n";

macro_rules! platform {
    ($file:literal) => {
        include_bytes!(concat!("../../crates/runtime/platform/linux-vm/", $file))
    };
}

const LAUNCHER: &[u8] = platform!("Launcher.swift");
const ENTITLEMENTS: &[u8] = platform!("virtualization.entitlements");
const BOOTSTRAP: &[u8] = platform!("seed-init.sh");
const COMMON: &[(&str, &[u8])] = &[
    (
        "systemd/phoxal-provision.socket",
        platform!("guest/phoxal-provision.socket"),
    ),
    (
        "systemd/phoxal-provision.template",
        platform!("guest/phoxal-provision@.service"),
    ),
    (
        "udev/70-phoxal-provision.rules",
        platform!("guest/70-phoxal-provision.rules"),
    ),
    (
        "network/00-phoxal-provision.network",
        platform!("guest/00-phoxal-provision.network"),
    ),
];
const RUNTIME: &[(&str, &[u8])] = &[
    (
        "systemd/phoxal-host-stage.service",
        platform!("guest/phoxal-host-stage.service"),
    ),
    (
        "systemd/phoxal-host.socket",
        platform!("guest/phoxal-host.socket"),
    ),
    (
        "systemd/phoxal-host.template",
        platform!("guest/phoxal-host@.service"),
    ),
];
const BUILDER: &[(&str, &[u8])] = &[
    (
        "systemd/phoxal-build.socket",
        platform!("guest/phoxal-build.socket"),
    ),
    (
        "systemd/phoxal-build.template",
        platform!("guest/phoxal-build@.service"),
    ),
    (
        "udev/71-phoxal-build.rules",
        platform!("guest/71-phoxal-build.rules"),
    ),
];
const PROVISION_AGENT: &[u8] = platform!("provision_guest.rs");
const PI_SYSROOT_INSTALLER: &[u8] = platform!("pi_sysroot_provision.rs");
const PACKAGE_SELECTOR: &[u8] = platform!("apt.rs");
const BUILD_AGENT: &[u8] = platform!("build_guest.rs");

fn installation_revision() -> String {
    let mut revision = Sha256::new();
    revision.update(b"phoxal-linux-vm-installation-v1\0");
    revision.update(UBUNTU_SHA256);
    revision.update(BUILDER_RUST);
    for bytes in [
        LAUNCHER,
        ENTITLEMENTS,
        BOOTSTRAP,
        NETWORK,
        PROVISION_AGENT,
        PI_SYSROOT_INSTALLER,
        PACKAGE_SELECTOR,
        BUILD_AGENT,
    ] {
        revision.update((bytes.len() as u64).to_le_bytes());
        revision.update(bytes);
    }
    for (name, contents) in COMMON.iter().chain(RUNTIME).chain(BUILDER) {
        revision.update(name);
        revision.update([0]);
        revision.update(contents);
        revision.update([0]);
    }
    hex(&revision.finalize())
}

pub(crate) fn directory() -> PathBuf {
    static KEY: OnceLock<String> = OnceLock::new();
    let key = KEY.get_or_init(installation_revision);
    crate::state::state_directory()
        .join("linux-vm")
        .join(&key[..24])
}

pub(crate) fn supported() -> bool {
    cfg!(all(target_os = "macos", target_arch = "aarch64"))
}

fn bundle_contents() -> Option<PathBuf> {
    let executable = std::env::current_exe().ok()?;
    let contents = executable.parent()?.parent()?;
    contents
        .join("Info.plist")
        .is_file()
        .then(|| contents.to_path_buf())
}

pub(crate) fn standard_setup_required() -> Result<bool, String> {
    let path = directory();
    setup_required(&path, || installation_ready(&path))
}

fn installation_exists(path: &Path) -> Result<bool, String> {
    match path.symlink_metadata() {
        Ok(metadata) if metadata.is_dir() => Ok(true),
        Ok(_) => Err(format!(
            "The build environment location must be a regular directory. Check {} and try again.",
            path.display()
        )),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(format!(
            "Cannot access the build environment at {}: {error}",
            path.display()
        )),
    }
}

fn setup_required(path: &Path, ready: impl FnOnce() -> bool) -> Result<bool, String> {
    Ok(!installation_exists(path)? || !ready())
}

/// Publish under the setup lease after validating the replacement in its staging directory.
fn publish_installation(staged: &Path, destination: &Path) -> Result<(), String> {
    let publish = || {
        fs::rename(staged, destination)
            .map_err(|error| format!("Cannot install the build environment: {error}"))
    };
    if !installation_exists(destination)? {
        return publish();
    }

    let parent = destination
        .parent()
        .ok_or("Missing build environment location")?;
    let backup = tempfile::Builder::new()
        .prefix("incomplete-")
        .tempdir_in(parent)
        .map_err(|error| format!("Cannot set aside the incomplete build environment: {error}"))?;
    let original = backup.path().join("installation");
    fs::rename(destination, &original)
        .map_err(|error| format!("Cannot set aside the incomplete build environment: {error}"))?;
    if let Err(error) = publish() {
        if let Err(restore) = fs::rename(&original, destination) {
            let retained = backup.keep();
            return Err(format!(
                "{error}. The earlier files are available at {} ({restore}).",
                retained.display()
            ));
        }
        return Err(error);
    }
    let retained = backup.keep();
    tracing::info!(path = %retained.display(), "Set aside an incomplete build environment");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn setup_repairs_an_incomplete_installation_and_preserves_its_files() {
        let parent = tempfile::tempdir().unwrap();
        let destination = parent.path().join("environment");
        let ready = || setup_required(&destination, || destination.join("receipt").is_file());
        assert!(ready().unwrap());
        fs::create_dir(&destination).unwrap();
        fs::write(destination.join("old"), b"prior installation").unwrap();
        assert!(ready().unwrap());

        let staged = parent.path().join("staged");
        fs::create_dir(&staged).unwrap();
        fs::write(staged.join("receipt"), b"verified replacement").unwrap();
        publish_installation(&staged, &destination).unwrap();
        assert!(!ready().unwrap());
        assert_eq!(
            fs::read(destination.join("receipt")).unwrap(),
            b"verified replacement"
        );
        let retained = fs::read_dir(parent.path())
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .find(|path| {
                path.file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with("incomplete-")
            })
            .unwrap();
        assert_eq!(
            fs::read(retained.join("installation/old")).unwrap(),
            b"prior installation"
        );
    }

    #[test]
    fn failed_publication_restores_the_original_installation() {
        let parent = tempfile::tempdir().unwrap();
        let destination = parent.path().join("environment");
        fs::create_dir(&destination).unwrap();
        fs::write(destination.join("old"), b"prior installation").unwrap();

        assert!(publish_installation(&parent.path().join("missing"), &destination).is_err());
        assert_eq!(
            fs::read(destination.join("old")).unwrap(),
            b"prior installation"
        );
        assert_eq!(fs::read_dir(parent.path()).unwrap().count(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn setup_never_replaces_a_link_to_an_external_directory() {
        let parent = tempfile::tempdir().unwrap();
        let external = tempfile::tempdir().unwrap();
        let destination = parent.path().join("environment");
        let staged = parent.path().join("staged");
        fs::create_dir(&staged).unwrap();
        std::os::unix::fs::symlink(external.path(), &destination).unwrap();

        assert!(setup_required(&destination, || panic!("followed a link")).is_err());
        assert!(publish_installation(&staged, &destination).is_err());
        assert_eq!(fs::read_link(destination).unwrap(), external.path());
        assert!(staged.is_dir());
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct SetupPlan {
    pub(crate) standard: bool,
    pub(crate) pi_builder: bool,
    pub(crate) pi_runtime: bool,
}

impl SetupPlan {
    pub(crate) fn is_empty(self) -> bool {
        self == Self::default()
    }

    pub(crate) fn build_download_size(self) -> u64 {
        let standard = if self.standard { UBUNTU_SIZE } else { 0 };
        standard
            + if self.pi_builder {
                pi_builder::download_size()
            } else {
                0
            }
    }

    pub(crate) fn download_size(self) -> u64 {
        self.build_download_size()
            + if self.pi_runtime {
                pi_runtime::download_size()
            } else {
                0
            }
    }

    pub(crate) fn download_notice(self) -> &'static str {
        match (self.standard, self.pi_builder, self.pi_runtime) {
            (true, true, true) => {
                "Setup downloads the shared Linux environment and Raspberry Pi build and runtime files."
            }
            (true, false, true) => {
                "Setup downloads the shared Linux environment and Raspberry Pi runtime files."
            }
            (true, true, false) => {
                "Setup downloads the shared Linux environment and Raspberry Pi build tools."
            }
            (false, true, true) => {
                "Setup downloads the Raspberry Pi build tools and runtime files."
            }
            (false, true, false) => "Setup downloads the Raspberry Pi build tools and sysroot.",
            (false, false, true) => "Setup downloads the Raspberry Pi runtime files.",
            _ => "Setup downloads the shared Linux environment. Later runs reuse it.",
        }
    }

    pub(crate) fn install(
        self,
        cancel: &AtomicBool,
        progress: impl Fn(Stage),
    ) -> Result<(), String> {
        progress(Stage::Preparing);
        if self.standard {
            ensure(None, cancel, &progress)?;
        }
        if self.pi_builder {
            pi_builder::ensure(None, None, cancel, &progress)?;
        }
        if self.pi_runtime {
            pi_runtime::ensure(None, cancel, &progress)?;
        }
        Ok(())
    }
}

pub(crate) fn managed_environments() -> Result<(Environment, Environment), String> {
    if !supported() {
        return Err(
            "The managed Ubuntu 24.04 ARM64 environment requires an Apple silicon Mac.".into(),
        );
    }
    let installation = directory();
    if setup_required(&installation, || installation_ready(&installation))? {
        return Err("The Linux build environment needs to be prepared.".into());
    }
    Environment::managed_pair(&installation).map_err(|error| {
        format!(
            "Cannot open the managed Ubuntu 24.04 ARM64 runtime and builder at {}: {error}",
            installation.display()
        )
    })
}

#[derive(Clone, Copy)]
pub(crate) enum Stage {
    Preparing,
    Tools,
    Download { received: u64, total: u64 },
    DownloadPi { received: u64, total: u64 },
    DownloadPiRuntime { received: u64, total: u64 },
    Disk,
    Runtime,
    Builder,
    PiToolchain,
    PiRuntime,
}

impl Stage {
    pub(crate) fn compact_label(self) -> Cow<'static, str> {
        let (label, received, total) = match self {
            Self::Download { received, total } => ("Downloading", received, total),
            Self::DownloadPi { received, total } => ("Downloading Pi files", received, total),
            Self::DownloadPiRuntime { received, total } => {
                ("Downloading Pi runtime", received, total)
            }
            _ => return self.label(),
        };
        let (received, total) = (received as f64 / 1e6, total as f64 / 1e6);
        format!("{label} · {received:.0}\u{a0}/\u{a0}{total:.0}\u{a0}MB").into()
    }

    pub(crate) fn label(self) -> Cow<'static, str> {
        fn transfer(name: &str, received: u64, total: u64) -> String {
            let (received, total) = (received as f64 / 1e6, total as f64 / 1e6);
            format!("Downloading {name} ({received:.0} of {total:.0} MB)…")
        }
        match self {
            Self::Preparing => "Preparing the build environment…",
            Self::Tools => "Checking build environment tools…",
            Self::Download { received, total } => {
                return transfer("build environment", received, total).into();
            }
            Self::DownloadPi { received, total } => {
                return transfer("Raspberry Pi Host files", received, total).into();
            }
            Self::DownloadPiRuntime { received, total } => {
                return transfer("Raspberry Pi runtime", received, total).into();
            }
            Self::Disk => "Verifying build environment files…",
            Self::Runtime => "Preparing the shared runtime…",
            Self::Builder => "Preparing the Rust build tools…",
            Self::PiToolchain => "Installing Raspberry Pi build tools…",
            Self::PiRuntime => "Preparing the Raspberry Pi runtime…",
        }
        .into()
    }
}

struct Tools {
    launcher: PathBuf,
    provisioner: PathBuf,
    builder: PathBuf,
}

impl Tools {
    fn development(directory: &Path) -> Self {
        Self {
            launcher: directory.join("phoxal-vz-host"),
            provisioner: directory.join("phoxal-provision"),
            builder: directory.join("phoxal-build"),
        }
    }

    fn bundled(contents: &Path) -> Self {
        let resources = contents.join("Resources/linux-vm");
        Self {
            launcher: contents.join("Helpers/phoxal-vz-host"),
            provisioner: resources.join("phoxal-provision"),
            builder: resources.join("phoxal-build"),
        }
    }

    fn files(&self) -> [&Path; 3] {
        [&self.launcher, &self.provisioner, &self.builder]
    }
}

#[derive(serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct ToolReceipt {
    revision: String,
    sha256: [String; 3],
}

fn tool_receipt(tools: &Tools, cancel: &AtomicBool) -> Result<ToolReceipt, String> {
    let [launcher, provisioner, builder] = tools.files();
    Ok(ToolReceipt {
        revision: installation_revision(),
        sha256: [
            checksum(launcher, cancel)?,
            checksum(provisioner, cancel)?,
            checksum(builder, cancel)?,
        ],
    })
}

pub(super) fn bundle_tools(
    contents: &Path,
    signing_identity: Option<&str>,
) -> Result<bool, String> {
    if !cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        return Err("Bundling the Linux VM tools requires an Apple silicon Mac".into());
    }
    let work = tempfile::tempdir().map_err(|error| error.to_string())?;
    let cancel = AtomicBool::new(false);
    let compiled = compile_tools(work.path(), &cancel, signing_identity)?;
    let bundled = Tools::bundled(contents);
    for (from, to) in compiled.files().into_iter().zip(bundled.files()) {
        fs::create_dir_all(to.parent().ok_or("Missing app bundle tool directory")?)
            .map_err(|error| error.to_string())?;
        let temporary = tempfile::NamedTempFile::new_in(to.parent().unwrap())
            .map_err(|error| error.to_string())?;
        fs::copy(from, temporary.path()).map_err(|error| error.to_string())?;
        temporary.persist(to).map_err(|error| error.to_string())?;
    }
    let receipt =
        serde_json::to_vec(&tool_receipt(&bundled, &cancel)?).map_err(|error| error.to_string())?;
    write(&contents.join("Resources/linux-vm/tools.json"), &receipt)?;
    Ok(true)
}

fn setup_tools(work: &Path, cancel: &AtomicBool) -> Result<Tools, String> {
    if let Some(contents) = bundle_contents() {
        let tools = Tools::bundled(&contents);
        let receipt_path = contents.join("Resources/linux-vm/tools.json");
        let receipt = fs::read(&receipt_path).map_err(|error| {
            format!(
                "Studio’s build tools are unavailable. Reinstall Studio and retry.\n{}: {error}",
                receipt_path.display()
            )
        })?;
        let receipt: ToolReceipt = serde_json::from_slice(&receipt).map_err(|error| {
            format!(
                "Studio’s build tools could not be verified. Reinstall Studio and retry.\n{error}"
            )
        })?;
        if receipt != tool_receipt(&tools, cancel)? {
            return Err(
                "Studio’s build tools do not match this version. Reinstall Studio and retry."
                    .into(),
            );
        }
        return Ok(tools);
    }
    compile_tools(work, cancel, None)
}

pub(super) fn install(local_ubuntu: Option<&Path>) -> Result<bool, String> {
    let (directory, reused) = ensure(local_ubuntu, &AtomicBool::new(false), |stage| {
        let _ = writeln!(io::stderr(), "{}", stage.label());
    })?;
    writeln!(
        io::stdout(),
        "{}",
        serde_json::json!({
            "status": "ready", "reused": reused, "installation": directory,
        })
    )
    .map_err(|error| error.to_string())?;
    Ok(true)
}

pub(crate) fn ensure(
    local_ubuntu: Option<&Path>,
    cancel: &AtomicBool,
    progress: impl Fn(Stage),
) -> Result<(PathBuf, bool), String> {
    if !supported() {
        return Err("Preparing the Linux build environment requires an Apple silicon Mac.".into());
    }
    let destination = directory();
    let downloads = destination
        .parent()
        .ok_or("Missing build environment location")?;
    let _lease = lease_at(downloads, cancel)?;
    let reused = !setup_required(&destination, || installation_ready(&destination))?;
    if !reused {
        let work = tempfile::Builder::new()
            .prefix("setting-up-")
            .tempdir_in(downloads)
            .map_err(|error| error.to_string())?;
        setup(work.path(), local_ubuntu, cancel, progress)?;
        if cancel.load(Ordering::Acquire) {
            return Err("Build environment preparation cancelled".into());
        }
        publish_installation(&work.path().join("install"), &destination)?;
    }
    let directory = destination
        .canonicalize()
        .map_err(|error| error.to_string())?;
    Ok((directory, reused))
}

fn installation_ready(path: &Path) -> bool {
    [
        "phoxal-vz-host",
        "runtime/disk",
        "runtime/efi",
        "builder/disk",
        "builder/efi",
    ]
    .iter()
    .all(|entry| {
        fs::metadata(path.join(entry))
            .is_ok_and(|metadata| metadata.is_file() && metadata.len() != 0)
    })
}

fn setup(
    work: &Path,
    local_ubuntu: Option<&Path>,
    cancel: &AtomicBool,
    progress: impl Fn(Stage),
) -> Result<(), String> {
    progress(Stage::Tools);
    let install = work.join("install");
    fs::create_dir(&install).map_err(|error| error.to_string())?;
    let tools = setup_tools(work, cancel)?;
    let launcher = install.join("phoxal-vz-host");
    fs::copy(&tools.launcher, &launcher).map_err(|error| error.to_string())?;

    let raw = prepare_base(work, local_ubuntu, cancel, &progress)?;

    for (role, stage) in [
        (SeedRole::Runtime, Stage::Runtime),
        (SeedRole::Builder, Stage::Builder),
    ] {
        progress(stage);
        prepare_seed(work, &install, &raw, &tools, role, BOOTSTRAP, cancel)?;
        boot_seed(work, &install, role, &launcher, cancel)?;
    }
    if !installation_ready(&install) {
        return Err("The prepared build environment did not pass verification. Try again.".into());
    }
    Ok(())
}

fn prepare_base(
    work: &Path,
    local_ubuntu: Option<&Path>,
    cancel: &AtomicBool,
    progress: &impl Fn(Stage),
) -> Result<PathBuf, String> {
    let image = work.join("ubuntu.img");
    if let Some(local) = local_ubuntu {
        let file = local
            .canonicalize()
            .map_err(|error| format!("Cannot access Ubuntu base image: {error}"))?;
        verify_image_size(&file)?;
        clone_file(&file, &image, "Staging the Ubuntu base image", cancel)?;
    } else {
        download(
            UBUNTU,
            UBUNTU_SIZE,
            &image,
            "Downloading the Ubuntu base image",
            cancel,
            |received| {
                progress(Stage::Download {
                    received,
                    total: UBUNTU_SIZE,
                })
            },
        )?;
    }
    progress(Stage::Disk);
    verify_base(&image, cancel)?;
    let raw = work.join("ubuntu.raw");
    let disk = fs::File::create_new(&raw).map_err(|error| error.to_string())?;
    disk.set_len(qcow::DISK_SIZE)
        .map_err(|error| error.to_string())?;
    let verified = fs::File::open(&image).map_err(|error| error.to_string())?;
    qcow::expand(verified, disk, cancel)
        .map_err(|error| format!("Preparing the verified Ubuntu base disk: {error}"))?;

    Ok(raw)
}

fn download(
    url: &str,
    size: u64,
    destination: &Path,
    step: &str,
    cancel: &AtomicBool,
    progress: impl Fn(u64),
) -> Result<(), String> {
    let mut download = Command::new("/usr/bin/curl");
    download
        .args([
            "--fail",
            "--silent",
            "--show-error",
            "--location",
            "--proto",
            "=https",
            "--proto-redir",
            "=https",
            "--max-time",
            "240",
        ])
        .arg("--max-filesize")
        .arg(size.to_string())
        .arg("--output")
        .arg(destination)
        .arg(url);
    let received_bytes = || fs::metadata(destination).map_or(0, |file| file.len().min(size));
    let mut last_report = Instant::now();
    let mut last_received = 0;
    progress(0);
    let result = command_with_progress(download, cancel, || {
        if last_report.elapsed() >= Duration::from_secs(1) {
            last_report = Instant::now();
            let received = received_bytes();
            if received > last_received {
                last_received = received;
                progress(received);
            }
        }
    });
    command_result(result, step)?;
    progress(received_bytes());
    Ok(())
}

#[derive(Clone, Copy)]
enum SeedRole {
    Runtime,
    Builder,
}

impl SeedRole {
    fn name(self) -> &'static str {
        match self {
            Self::Runtime => "runtime",
            Self::Builder => "builder",
        }
    }
}

fn prepare_seed(
    work: &Path,
    install: &Path,
    raw: &Path,
    tools: &Tools,
    role: SeedRole,
    user_data: &[u8],
    cancel: &AtomicBool,
) -> Result<(), String> {
    let entries = match role {
        SeedRole::Runtime => RUNTIME,
        SeedRole::Builder => BUILDER,
    };
    let name = role.name();
    let destination = install.join(name);
    fs::create_dir(&destination).map_err(|error| error.to_string())?;
    let disk = destination.join("disk");
    clone_file(raw, &disk, "Cloning the verified Ubuntu base disk", cancel)?;

    let config = work.join(format!("{name}-seed"));
    write(&config.join("user-data"), user_data)?;
    write(&config.join("network-config"), NETWORK)?;
    write(
        &config.join("meta-data"),
        format!("instance-id: phoxal-{name}\nlocal-hostname: phoxal-{name}\n").as_bytes(),
    )?;
    let kit = config.join("kit");
    for (name, contents) in COMMON.iter().chain(entries) {
        write(&kit.join(name), contents)?;
    }
    fs::copy(&tools.provisioner, kit.join("phoxal-provision"))
        .map_err(|error| error.to_string())?;
    if matches!(role, SeedRole::Builder) {
        fs::copy(&tools.builder, kit.join("phoxal-build")).map_err(|error| error.to_string())?;
        write(&kit.join("toolchain"), BUILDER_RUST.as_bytes())?;
    }
    Ok(())
}

fn boot_seed(
    work: &Path,
    install: &Path,
    role: SeedRole,
    launcher: &Path,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let role = role.name();
    let destination = install.join(role);
    let config = work.join(format!("{role}-seed"));
    let media = work.join(format!("{role}.iso"));
    let mut iso = Command::new("/usr/bin/hdiutil");
    iso.args([
        "makehybrid",
        "-quiet",
        "-iso",
        "-joliet",
        "-default-volume-name",
        "CIDATA",
        "-o",
    ])
    .arg(&media)
    .arg(config);
    run(iso, "Creating the Ubuntu bootstrap media", cancel)?;
    let log = work.join(format!("{role}.log"));
    write(&log, b"")?;
    let mut boot = Command::new(launcher);
    boot.arg("bootstrap").args([
        destination.join("disk"),
        destination.join("efi"),
        media,
        log,
    ]);
    run(
        boot,
        &format!("Bootstrapping the Ubuntu {role} seed"),
        cancel,
    )?;
    Ok(())
}

fn compile_tools(
    work: &Path,
    cancel: &AtomicBool,
    signing_identity: Option<&str>,
) -> Result<Tools, String> {
    let tools = Tools::development(work);
    let swift = work.join("Launcher.swift");
    let entitlements = work.join("virtualization.entitlements");
    write(&swift, LAUNCHER)?;
    write(&entitlements, ENTITLEMENTS)?;
    let mut compile = Command::new("/usr/bin/swiftc");
    if let Ok(minimum) = std::env::var("MACOSX_DEPLOYMENT_TARGET") {
        compile.args(["-target", &format!("arm64-apple-macos{minimum}")]);
    }
    compile
        .args([
            "-swift-version",
            "6",
            "-parse-as-library",
            "-O",
            "-framework",
            "Virtualization",
        ])
        .arg(swift)
        .arg("-o")
        .arg(&tools.launcher);
    run(compile, "Compiling the Linux launcher", cancel)?;
    let mut sign = Command::new("/usr/bin/codesign");
    sign.args(["--force", "--sign", signing_identity.unwrap_or("-")])
        .arg("--entitlements")
        .arg(entitlements);
    if signing_identity.is_some() {
        sign.args(["--timestamp", "--options", "runtime"]);
    }
    sign.arg(&tools.launcher);
    run(sign, "Signing the Linux launcher", cancel)?;
    let provisioner = work.join("provision_guest.rs");
    let builder = work.join("build_guest.rs");
    write(&provisioner, PROVISION_AGENT)?;
    write(&work.join("pi_sysroot_provision.rs"), PI_SYSROOT_INSTALLER)?;
    write(&work.join("apt.rs"), PACKAGE_SELECTOR)?;
    write(&builder, BUILD_AGENT)?;
    guest_agent(&provisioner, &tools.provisioner, cancel)?;
    guest_agent(&builder, &tools.builder, cancel)?;
    Ok(tools)
}

fn guest_agent(source: &Path, output: &Path, cancel: &AtomicBool) -> Result<(), String> {
    let mut compiler = Command::new("rustc");
    compiler
        .args([
            "--edition",
            "2024",
            "--target",
            "aarch64-unknown-linux-musl",
            "-C",
            "linker=rust-lld",
            "-C",
            "linker-flavor=ld.lld",
            "-C",
            "opt-level=2",
            "-C",
            "strip=symbols",
        ])
        .arg(source)
        .arg("-o")
        .arg(output);
    run(compiler, "Compiling the Linux guest agent", cancel)
}

fn verify_base(path: &Path, cancel: &AtomicBool) -> Result<(), String> {
    verify_image_size(path)?;
    let actual = checksum(path, cancel)?;
    if actual != UBUNTU_SHA256 {
        return Err(format!(
            "Ubuntu base image checksum differs for {}. Expected {UBUNTU_SHA256}, found {actual}",
            path.display()
        ));
    }
    Ok(())
}

fn checksum(path: &Path, cancel: &AtomicBool) -> Result<String, String> {
    let mut bytes = vec![0; 1024 * 1024];
    let mut file =
        fs::File::open(path).map_err(|error| format!("Cannot read {}: {error}", path.display()))?;
    let mut hash = Sha256::new();
    loop {
        if cancel.load(Ordering::Acquire) {
            return Err("Preparation cancelled".into());
        }
        let count = file.read(&mut bytes).map_err(|error| error.to_string())?;
        if count == 0 {
            break;
        }
        hash.update(&bytes[..count]);
    }
    Ok(hex(&hash.finalize()))
}

fn verify_image_size(path: &Path) -> Result<(), String> {
    let metadata = fs::metadata(path).map_err(|error| error.to_string())?;
    if metadata.is_file() && metadata.len() == UBUNTU_SIZE {
        Ok(())
    } else {
        Err(format!(
            "Ubuntu image does not match the pinned image size and checksum at {}",
            path.display()
        ))
    }
}

fn clone_file(
    source: &Path,
    destination: &Path,
    step: &str,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let mut copy = Command::new("/bin/cp");
    copy.arg("-c").arg(source).arg(destination);
    run(copy, step, cancel)
}

fn write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    fs::create_dir_all(path.parent().ok_or("Missing setup file directory")?)
        .map_err(|error| error.to_string())?;
    fs::write(path, bytes).map_err(|error| error.to_string())
}

fn run(process: Command, step: &str, cancel: &AtomicBool) -> Result<(), String> {
    command_result(command(process, cancel), step)
}

fn command_result(
    result: Result<crate::powered::build::CargoOutput, String>,
    step: &str,
) -> Result<(), String> {
    let result = result.map_err(|error| format!("{step}: {error}"))?;
    if result.success {
        Ok(())
    } else {
        let diagnostics = if result.stderr.is_empty() {
            &result.stdout
        } else {
            &result.stderr
        };
        Err(format!(
            "{step}: {}",
            String::from_utf8_lossy(diagnostics).trim()
        ))
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
