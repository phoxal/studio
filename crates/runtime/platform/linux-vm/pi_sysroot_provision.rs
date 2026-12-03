//! Add authenticated Raspbian packages to a disposable Pi OS disk.

use super::{apt::Requirement, check, flush_disk};
use std::{
    collections::BTreeMap,
    ffi::{OsStr, OsString},
    fs, io,
    os::unix::fs::{FileTypeExt as _, PermissionsExt as _},
    path::{Path, PathBuf},
    process::Command,
    thread,
    time::{Duration, Instant},
};

const ROOT: &str = "/run/phoxal-target";
// The guest can mount /run noexec. The binfmt interpreter needs an executable
// filesystem, and this entire provisioning root is a disposable clone.
const WORK: &str = "/opt/phoxal-target-apt";
const APT_STATE: &str = "/run/phoxal-apt";
const TARGET_PARTITION: &str = "/dev/disk/by-id/virtio-phoxal-pi-sysroot-part2";
const BINFMT: &str = "/proc/sys/fs/binfmt_misc";
const TARGET_APT: &str = r#"
#clear APT::Architectures;
APT::Architecture "armhf";
APT::Architectures { "armhf"; };
APT::Install-Recommends "false";
Acquire::Languages "none";
Acquire::Retries "2";
Dpkg::Use-Pty "false";
Dir::State::lists "/run/phoxal-apt/lists";
Dir::Cache::archives "/run/phoxal-apt/archives";
"#;

#[derive(Eq, Ord, PartialEq, PartialOrd)]
struct Package {
    name: String,
    arch: String,
}

type Installed = BTreeMap<Package, String>;

pub(super) fn provision(requirements: &[Requirement]) -> io::Result<Vec<u8>> {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !fs::metadata(TARGET_PARTITION)
        .is_ok_and(|metadata| metadata.file_type().is_block_device())
    {
        if Instant::now() >= deadline {
            return Err(io::Error::other(
                "Missing the Raspberry Pi OS sysroot partition",
            ));
        }
        thread::sleep(Duration::from_millis(50));
    }
    fs::create_dir(ROOT)?;
    fs::create_dir(WORK)?;
    mount(&[
        "-t",
        "ext4",
        "-o",
        "rw,nodev,nosuid",
        TARGET_PARTITION,
        ROOT,
    ])?;

    let base = installed_packages()?;
    if requirements
        .iter()
        .all(|required| satisfies(&base, required))
    {
        unmount_target()?;
        return Ok(Vec::new());
    }

    enable_arm_emulation()?;
    prepare_target_apt()?;
    run(
        "Refresh signed Raspberry Pi OS package indexes",
        target_apt(false).args(["-o", "APT::Update::Error-Mode=any", "update"]),
    )?;
    let dependencies = requirements
        .iter()
        .map(|package| match &package.version {
            Some(version) => format!("{} (= {version})", package.name),
            None => package.name.clone(),
        })
        .collect::<Vec<_>>()
        .join(", ");
    run(
        &format!("Download Raspberry Pi OS packages ({dependencies})"),
        target_apt(false)
            .args(["--yes", "--no-remove", "--download-only", "satisfy"])
            .arg(&dependencies),
    )?;
    let downloads = verified_downloads(&base)?;
    install_offline(&dependencies)?;
    let installed = installed_packages()?;
    if base
        .iter()
        .any(|(package, version)| installed.get(package) != Some(version))
        || installed.len() != base.len() + downloads.len()
        || downloads
            .iter()
            .any(|(package, (version, _))| installed.get(package) != Some(version))
        || !requirements
            .iter()
            .all(|required| satisfies(&installed, required))
    {
        return Err(io::Error::other(
            "The Raspberry Pi package installation differs from its authenticated download plan",
        ));
    }
    flush_disk()?;
    unmount_target()?;
    let mut result = String::new();
    use std::fmt::Write as _;
    for (package, (version, digest)) in downloads {
        writeln!(
            result,
            "{}\t{}\t{version}\t{digest}",
            package.name, package.arch
        )
        .expect("writing to a String");
    }
    Ok(result.into_bytes())
}

fn mount(args: &[&str]) -> io::Result<()> {
    run(
        "Mount Raspberry Pi provisioning files",
        Command::new("/usr/bin/mount").args(args),
    )
}

fn unmount_target() -> io::Result<()> {
    run(
        "Unmount the provisioned Raspberry Pi OS disk",
        Command::new("/usr/bin/umount").args(["--recursive", ROOT]),
    )
}

fn run(label: &str, command: &mut Command) -> io::Result<()> {
    check(label, command.output()?).map(|_| ())
}

fn installed_packages() -> io::Result<Installed> {
    let output = check(
        "Read the Raspberry Pi OS package database",
        Command::new("/usr/bin/dpkg-query")
            .args([
                "--admindir=/run/phoxal-target/var/lib/dpkg",
                "--show",
                "--showformat=${db:Status-Status}\\t${Package}\\t${Architecture}\\t${Version}\\n",
            ])
            .output()?,
    )?;
    let text = std::str::from_utf8(&output).map_err(io::Error::other)?;
    text.lines()
        .filter_map(|line| line.strip_prefix("installed\t"))
        .map(|line| {
            let mut fields = line.split('\t');
            let (Some(name), Some(arch), Some(version), None) =
                (fields.next(), fields.next(), fields.next(), fields.next())
            else {
                return Err(io::Error::other(
                    "Invalid installed Raspberry Pi OS package record",
                ));
            };
            Ok((
                Package {
                    name: name.into(),
                    arch: arch.into(),
                },
                version.into(),
            ))
        })
        .collect()
}

fn satisfies(installed: &Installed, required: &Requirement) -> bool {
    installed.iter().any(|(package, version)| {
        package.name == required.name
            && matches!(package.arch.as_str(), "armhf" | "all")
            && required
                .version
                .as_ref()
                .is_none_or(|required| required == version)
    })
}

fn enable_arm_emulation() -> io::Result<()> {
    run(
        "Connect the package preparation guest",
        Command::new("/lib/systemd/systemd-networkd-wait-online").args([
            "--ipv4",
            "--any",
            "--timeout=30",
        ]),
    )?;
    let apt = || {
        let mut apt = Command::new("/usr/bin/apt-get");
        apt.current_dir(WORK).env("LC_ALL", "C").args([
            "-q",
            "-o",
            "Acquire::Languages=none",
            "-o",
            "Acquire::Retries=2",
        ]);
        apt
    };
    run(
        "Refresh signed Ubuntu package indexes",
        apt().args(["-o", "APT::Update::Error-Mode=any", "update"]),
    )?;
    run(
        "Download the ARM user-mode emulator",
        apt().args(["download", "qemu-user-static:arm64"]),
    )?;
    let [archive] = archives(Path::new(WORK))?
        .try_into()
        .map_err(|_: Vec<PathBuf>| {
            io::Error::other("Ubuntu did not provide one ARM user-mode emulator archive")
        })?;
    let emulator = Path::new(WORK).join("emulator");
    run(
        "Extract the ARM user-mode emulator",
        Command::new("/usr/bin/dpkg-deb")
            .arg("--extract")
            .arg(archive)
            .arg(&emulator),
    )?;
    let binary = emulator.join("usr/bin/qemu-arm-static");
    if !binary.is_file() {
        return Err(io::Error::other(
            "Ubuntu did not provide a static ARM emulator",
        ));
    }
    if !Path::new(BINFMT).join("register").exists() {
        mount(&["-t", "binfmt_misc", "binfmt_misc", BINFMT])?;
    }
    // F holds the interpreter open outside the chroot, including for child
    // processes. This registration exists only inside the provisioning guest.
    let rule = format!(
        ":phoxal-arm:M::{}:{}:{}:F",
        r"\x7fELF\x01\x01\x01\x00\x00\x00\x00\x00\x00\x00\x00\x00\x02\x00\x28\x00",
        r"\xff\xff\xff\xff\xff\xff\xff\x00\xff\xff\xff\xff\xff\xff\xff\xff\xfe\xff\xff\xff",
        binary.display()
    );
    fs::write(Path::new(BINFMT).join("register"), rule).map_err(|error| {
        io::Error::other(format!(
            "Cannot register the ARM user-mode emulator: {error}"
        ))
    })?;
    let target = check(
        "Identify the Raspberry Pi OS package architecture",
        chroot(false)
            .args(["/usr/bin/dpkg", "--print-architecture"])
            .output()?,
    )?;
    if target != b"armhf\n" {
        return Err(io::Error::other(
            "The Raspberry Pi OS package database is not ARM hard float",
        ));
    }
    Ok(())
}

fn chroot(offline: bool) -> Command {
    if offline {
        let mut command = Command::new("/usr/bin/unshare");
        command.args(["--net", "--", "/usr/sbin/chroot", ROOT]);
        command
    } else {
        let mut command = Command::new("/usr/sbin/chroot");
        command.arg(ROOT);
        command
    }
}

fn prepare_target_apt() -> io::Result<()> {
    mount(&[
        "-t",
        "proc",
        "-o",
        "nodev,nosuid,noexec",
        "proc",
        "/run/phoxal-target/proc",
    ])?;
    mount(&[
        "-t",
        "tmpfs",
        "-o",
        "nodev,nosuid,mode=755,size=512M",
        "tmpfs",
        "/run/phoxal-target/run",
    ])?;
    mount(&["--bind", "/dev/null", "/run/phoxal-target/dev/null"])?;
    mount(&["--bind", "/dev/urandom", "/run/phoxal-target/dev/urandom"])?;
    let resolver = "/run/phoxal-target/etc/resolv.conf";
    if !fs::symlink_metadata(resolver)?.is_file() {
        return Err(io::Error::other(
            "The pinned Raspberry Pi OS resolver path is not a regular file",
        ));
    }
    mount(&["--bind", "/etc/resolv.conf", resolver])?;
    fs::create_dir_all(target_path(format!("{APT_STATE}/lists")))?;
    fs::create_dir_all(target_path(format!("{APT_STATE}/archives")))?;
    fs::write(target_path(format!("{APT_STATE}/apt.conf")), TARGET_APT)
}

fn target_apt(offline: bool) -> Command {
    let mut command = chroot(offline);
    command
        .env("DEBIAN_FRONTEND", "noninteractive")
        .env("LC_ALL", "C")
        .env("RUNLEVEL", "1")
        .args(["/usr/bin/apt-get", "-c", "/run/phoxal-apt/apt.conf"]);
    command
}

fn target_path(path: impl Into<OsString>) -> PathBuf {
    let path = PathBuf::from(path.into());
    Path::new(ROOT).join(path.strip_prefix("/").unwrap_or(&path))
}

fn archives(directory: &Path) -> io::Result<Vec<PathBuf>> {
    let entries = fs::read_dir(directory)?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<io::Result<Vec<_>>>()?;
    Ok(entries
        .into_iter()
        .filter(|path| path.extension() == Some(OsStr::new("deb")))
        .collect())
}

fn verified_downloads(base: &Installed) -> io::Result<BTreeMap<Package, (String, String)>> {
    let mut downloads = BTreeMap::new();
    for archive in archives(&target_path(format!("{APT_STATE}/archives")))? {
        let field = |key| -> io::Result<String> {
            let bytes = check(
                "Read the authenticated package metadata",
                Command::new("/usr/bin/dpkg-deb")
                    .arg("--field")
                    .arg(&archive)
                    .arg(key)
                    .output()?,
            )?;
            let text = String::from_utf8(bytes).map_err(io::Error::other)?;
            Ok(text.trim().to_owned())
        };
        let package = Package {
            name: field("Package")?,
            arch: field("Architecture")?,
        };
        let version = field("Version")?;
        if !matches!(package.arch.as_str(), "armhf" | "all") {
            return Err(io::Error::other(format!(
                "Unexpected {} package {} in the Raspberry Pi build",
                package.arch, package.name
            )));
        }
        if base.keys().any(|installed| installed.name == package.name) {
            return Err(io::Error::other(format!(
                "Installing {}={version} would replace a package in the pinned Raspberry Pi OS image",
                package.name
            )));
        }
        let bytes = check(
            "Hash the authenticated package archive",
            Command::new("/usr/bin/sha256sum").arg(&archive).output()?,
        )?;
        let digest = std::str::from_utf8(&bytes)
            .map_err(io::Error::other)?
            .split_ascii_whitespace()
            .next()
            .ok_or_else(|| io::Error::other("Missing package archive SHA-256"))?;
        if downloads
            .insert(package, (version, digest.to_owned()))
            .is_some()
        {
            return Err(io::Error::other(
                "Duplicate archive in Raspberry Pi OS package preparation",
            ));
        }
    }
    Ok(downloads)
}

fn install_offline(dependencies: &str) -> io::Result<()> {
    // Suppress daemon activation during installation. A failure discards the
    // entire clone, including any partially installed packages.
    let path = target_path("/usr/sbin/policy-rc.d");
    let previous = path.with_extension("phoxal-original");
    let preserved = path.symlink_metadata().is_ok();
    if preserved {
        fs::rename(&path, &previous)?;
    }
    fs::write(&path, b"#!/bin/sh\nexit 101\n")?;
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755))?;
    run(
        "Install authenticated Raspberry Pi OS packages without networking",
        target_apt(true)
            .args(["--yes", "--no-remove", "--no-download", "satisfy"])
            .arg(dependencies),
    )?;
    fs::remove_file(&path)?;
    if preserved {
        fs::rename(previous, path)?;
    }
    Ok(())
}
