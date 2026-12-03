//! Root-side installer for a trusted image booted with Studio provisioning media.

mod apt;

use std::{
    fs::{self, File},
    io::{self, BufRead as _, BufReader, Read as _, Write as _},
    path::Path,
    process::{Command, Output},
};

const TOOLCHAIN_DEVICE: &str = "/dev/disk/by-id/virtio-phoxal-toolchain";
const APT_DEVICE: &str = "/dev/disk/by-id/virtio-phoxal-provision";

fn main() -> io::Result<()> {
    let pi_toolchain = Path::new(TOOLCHAIN_DEVICE).try_exists()?;
    let mut output = io::stdout().lock();
    match provision(pi_toolchain) {
        Ok(installed) => {
            output.write_all(b"OK\n")?;
            output.write_all(&installed)?;
            output.flush()?;
            if pi_toolchain {
                // This headless boot requests poweroff directly after flushing
                // the provisioned disk and returning its result to the host.
                let status = Command::new("/usr/bin/systemctl")
                    .args(["poweroff", "--no-block"])
                    .status()?;
                if !status.success() {
                    return Err(io::Error::other(
                        "could not shut down the Pi toolchain guest",
                    ));
                }
            }
        }
        Err(error) => {
            writeln!(output, "ERROR\n{error}")?;
        }
    }
    output.flush()
}

fn provision(pi_toolchain: bool) -> io::Result<Vec<u8>> {
    if pi_toolchain {
        if Path::new(APT_DEVICE).try_exists()? {
            return Err(io::Error::other("multiple provisioning devices attached"));
        }
        install_pi_toolchain()?;
        return Ok(Vec::new());
    }

    let packages = read_request()?;
    let status = Command::new("/lib/systemd/systemd-networkd-wait-online")
        .args(["--ipv4", "--any", "--timeout=30"])
        .status()?;
    if !status.success() {
        return Err(io::Error::other(
            "guest provisioning could not reach its IPv4 network",
        ));
    }

    let apt = || {
        let mut command = Command::new("/usr/bin/apt-get");
        command
            .env("DEBIAN_FRONTEND", "noninteractive")
            .env("LC_ALL", "C")
            .args(["-o", "Acquire::Retries=2", "-o", "DPkg::Lock::Timeout=45"]);
        command
    };
    check(
        "APT package index update",
        apt()
            .args(["-o", "APT::Update::Error-Mode=any", "update"])
            .output()?,
    )?;
    let dependencies = packages
        .iter()
        .map(|package| match &package.version {
            Some(version) => format!("{} (= {version})", package.name),
            None => package.name.clone(),
        })
        .collect::<Vec<_>>()
        .join(", ");
    check(
        &format!("APT package installation ({dependencies})"),
        apt()
            .args(["--yes", "--no-install-recommends", "--no-remove", "satisfy"])
            .arg(&dependencies)
            .output()?,
    )?;

    let query = |packages: &[apt::Requirement]| {
        let mut command = Command::new("/usr/bin/dpkg-query");
        command
            .args([
                "--show",
                "--showformat=${db:Status-Status}\t${binary:Package}\t${Version}\\n",
            ])
            .args(packages.iter().map(|package| &package.name));
        command.output()
    };
    let selected = check("APT package verification", query(&packages)?)?;
    let selected = std::str::from_utf8(&selected).map_err(io::Error::other)?;
    for package in &packages {
        let present = selected.lines().any(|line| {
            let mut fields = line.split('\t');
            matches!(
                (fields.next(), fields.next(), fields.next()),
                (Some("installed"), Some(name), Some(version))
                    if name.split(':').next() == Some(&package.name)
                    && package.version.as_deref().is_none_or(|expected| expected == version)
            )
        });
        if !present {
            return Err(io::Error::other(format!("APT did not install {package}")));
        }
    }
    let installed = check("APT installed package manifest", query(&[])?)?;
    let installed = std::str::from_utf8(&installed).map_err(io::Error::other)?;
    let mut records: Vec<_> = installed
        .lines()
        .filter_map(|line| line.strip_prefix("installed\t"))
        .collect();
    records.sort_unstable();
    let mut manifest = records.join("\n").into_bytes();
    manifest.push(b'\n');
    flush_disk()?;
    Ok(manifest)
}

fn install_pi_toolchain() -> io::Result<()> {
    const TARGET: &str = "armv7-unknown-linux-gnueabihf";
    let media = Path::new("/run/phoxal-toolchain");
    let std = Path::new("/run/phoxal-rust-std");
    fs::create_dir(media)?;
    fs::create_dir(std)?;
    check(
        "Mount Raspberry Pi tools",
        Command::new("/usr/bin/mount")
            .args([
                "-t",
                "iso9660",
                "-o",
                "ro,nodev,nosuid,noexec",
                TOOLCHAIN_DEVICE,
            ])
            .arg(media)
            .output()?,
    )?;
    // The host checks the names, size, and content of every archive before
    // exposing the read-only installation media.
    let mut packages = fs::read_dir(media.join("packages"))?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<io::Result<Vec<_>>>()?;
    packages.sort_unstable();
    check(
        "Install Raspberry Pi cross compiler",
        Command::new("/usr/bin/dpkg")
            .env("DEBIAN_FRONTEND", "noninteractive")
            .arg("--install")
            .args(packages)
            .output()?,
    )?;
    let compiler_target = check(
        "Verify Raspberry Pi cross compiler",
        Command::new("/usr/bin/arm-linux-gnueabihf-gcc")
            .arg("-dumpmachine")
            .output()?,
    )?;
    if compiler_target != b"arm-linux-gnueabihf\n" {
        return Err(io::Error::other(
            "the cross compiler does not target ARM hard float",
        ));
    }
    check(
        "Unpack the ARMv7 Rust standard library",
        Command::new("/usr/bin/tar")
            .arg("-xJf")
            .arg(media.join("std.xz"))
            .arg("--strip-components=1")
            .arg("-C")
            .arg(std)
            .output()?,
    )?;
    check(
        "Install the ARMv7 Rust standard library",
        Command::new("/usr/bin/bash")
            .arg(std.join("install.sh"))
            .args(["--prefix=/opt/phoxal-rust", "--disable-ldconfig"])
            .output()?,
    )?;
    let target_libdir = check(
        "Locate the ARMv7 Rust standard library",
        Command::new("/opt/phoxal-rust/bin/rustc")
            .args(["--target", TARGET, "--print", "target-libdir"])
            .output()?,
    )?;
    let target_libdir = std::str::from_utf8(&target_libdir).map_err(io::Error::other)?;
    for entry in fs::read_dir(target_libdir.trim())? {
        let entry = entry?;
        if entry.file_name().to_str().is_some_and(|name| {
            name.starts_with("libstd-") && name.ends_with(".rlib") && entry.path().is_file()
        }) {
            return flush_disk();
        }
    }
    Err(io::Error::other(
        "the ARMv7 Rust standard library is missing",
    ))
}

fn flush_disk() -> io::Result<()> {
    if !Command::new("/usr/bin/sync").status()?.success() {
        return Err(io::Error::other("could not flush the provisioned disk"));
    }
    Ok(())
}

fn read_request() -> io::Result<Vec<apt::Requirement>> {
    let mut input = BufReader::new(File::open(APT_DEVICE)?.take(apt::REQUEST_LIMIT as u64));
    let mut line = String::new();
    input.read_line(&mut line)?;
    if line.strip_suffix('\n') != Some(apt::REQUEST_HEADER) {
        return Err(io::Error::other("invalid APT provisioning request"));
    }
    let mut packages = Vec::new();
    loop {
        line.clear();
        input.read_line(&mut line)?;
        let selector = line
            .strip_suffix('\n')
            .ok_or_else(|| io::Error::other("truncated APT provisioning request"))?;
        if selector.is_empty() && !packages.is_empty() {
            return Ok(packages);
        }
        if packages.len() == apt::MAX_PACKAGES {
            return Err(io::Error::other("too many APT requirements"));
        }
        packages.push(selector.parse().map_err(io::Error::other)?);
    }
}

fn check(operation: &str, output: Output) -> io::Result<Vec<u8>> {
    if output.status.success() {
        return Ok(output.stdout);
    }
    let tail = |bytes: Vec<u8>| {
        String::from_utf8_lossy(&bytes[bytes.len().saturating_sub(4096)..])
            .trim()
            .to_owned()
    };
    let details = [tail(output.stderr), tail(output.stdout)]
        .into_iter()
        .filter(|text| !text.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    Err(io::Error::other(format!("{operation} failed: {details}",)))
}
