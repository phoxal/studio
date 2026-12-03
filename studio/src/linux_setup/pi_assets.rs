//! Fetch the same pinned inputs accepted by the offline Raspberry Pi builder.

use std::{
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};

use sha2::{Digest as _, Sha256};

use super::super::{Stage, checksum, download, hex};
use super::{
    RUST_STD_SIZE, SYSROOT_NAME, SYSROOT_SHA256, SYSROOT_SIZE, ordinary_file, rust_std_name,
};

const IMAGE_URL: &str = "https://downloads.raspberrypi.com/raspios_lite_armhf/images/raspios_lite_armhf-2026-10-06/2026-10-06-raspios-trixie-armhf-lite.img.xz";
const IMAGE_SIZE: u64 = 569_747_828;
const IMAGE_SHA256: &str = "2c302771f34c67a0b7ae7aa2e0dcdd3eac660504be59193c011ba79d412e1632";
const RUST_DIST: &str = "https://static.rust-lang.org/dist";
const UBUNTU_POOL: &str = "https://snapshot.ubuntu.com/ubuntu/20261129T120000Z/pool/main";
const UBUNTU_PORTS: &str = "https://ports.ubuntu.com/ubuntu-ports/pool/main";

// Pool directory, offline kit filename, and verified payload size. The offline
// staging path also verifies the original filenames and all 18 SHA-256 values
// together against the pinned manifest before using the packages in the builder.
pub(super) const PACKAGES: &[(&str, &str, u64)] = &[
    (
        "b/binutils",
        "binutils-arm-linux-gnueabihf_2.42-4ubuntu2.11_arm64.deb",
        3_448_904,
    ),
    (
        "g/gcc-13-cross",
        "cpp-13-arm-linux-gnueabihf_13.3.0-6ubuntu2~24.04.1cross1_arm64.deb",
        9_910_170,
    ),
    (
        "g/gcc-defaults",
        "cpp-arm-linux-gnueabihf_4%3a13.2.0-7ubuntu1_arm64.deb",
        5_328,
    ),
    (
        "g/gcc-13-cross",
        "gcc-13-arm-linux-gnueabihf-base_13.3.0-6ubuntu2~24.04.1cross1_arm64.deb",
        51_820,
    ),
    (
        "g/gcc-13-cross",
        "gcc-13-arm-linux-gnueabihf_13.3.0-6ubuntu2~24.04.1cross1_arm64.deb",
        19_092_522,
    ),
    (
        "g/gcc-13-cross",
        "gcc-13-cross-base_13.3.0-6ubuntu2~24.04.1cross1_all.deb",
        46_536,
    ),
    (
        "g/gcc-14-cross",
        "gcc-14-cross-base_14.2.0-4ubuntu2~24.04.1cross1_all.deb",
        46_132,
    ),
    (
        "g/gcc-defaults",
        "gcc-arm-linux-gnueabihf_4%3a13.2.0-7ubuntu1_arm64.deb",
        1_232,
    ),
    (
        "g/gcc-14-cross",
        "libasan8-armhf-cross_14.2.0-4ubuntu2~24.04.1cross1_all.deb",
        2_899_712,
    ),
    (
        "g/gcc-14-cross",
        "libatomic1-armhf-cross_14.2.0-4ubuntu2~24.04.1cross1_all.deb",
        7_612,
    ),
    (
        "c/cross-toolchain-base",
        "libc6-armhf-cross_2.39-0ubuntu8cross1_all.deb",
        1_319_680,
    ),
    (
        "c/cross-toolchain-base",
        "libc6-dev-armhf-cross_2.39-0ubuntu8cross1_all.deb",
        1_386_934,
    ),
    (
        "g/gcc-13-cross",
        "libgcc-13-dev-armhf-cross_13.3.0-6ubuntu2~24.04.1cross1_all.deb",
        899_314,
    ),
    (
        "g/gcc-14-cross",
        "libgcc-s1-armhf-cross_14.2.0-4ubuntu2~24.04.1cross1_all.deb",
        41_594,
    ),
    (
        "g/gcc-14-cross",
        "libgomp1-armhf-cross_14.2.0-4ubuntu2~24.04.1cross1_all.deb",
        122_740,
    ),
    (
        "g/gcc-14-cross",
        "libstdc++6-armhf-cross_14.2.0-4ubuntu2~24.04.1cross1_all.deb",
        664_066,
    ),
    (
        "g/gcc-14-cross",
        "libubsan1-armhf-cross_14.2.0-4ubuntu2~24.04.1cross1_all.deb",
        1_153_202,
    ),
    (
        "c/cross-toolchain-base",
        "linux-libc-dev-armhf-cross_6.8.0-25.25cross1_all.deb",
        1_359_284,
    ),
];

pub(super) fn download_size() -> u64 {
    IMAGE_SIZE + RUST_STD_SIZE + PACKAGES.iter().map(|(_, _, bytes)| bytes).sum::<u64>()
}

pub(super) fn prepare(
    work: &Path,
    cancel: &AtomicBool,
    progress: &impl Fn(Stage),
) -> Result<PathBuf, String> {
    let assets = work.join("pi-assets");
    let packages = assets.join("packages");
    fs::create_dir_all(&packages).map_err(|error| error.to_string())?;

    let total = download_size();
    let report = |complete, received| {
        progress(Stage::DownloadPi {
            received: complete + received,
            total,
        })
    };
    let archive = assets.join("raspios.img.xz");
    download_exact(
        IMAGE_URL,
        IMAGE_SIZE,
        &archive,
        "Downloading Raspberry Pi OS Lite",
        cancel,
        |received| report(0, received),
    )?;
    if checksum(&archive, cancel)? != IMAGE_SHA256 {
        return Err(
            "The downloaded Raspberry Pi OS archive does not match its pinned checksum.".into(),
        );
    }
    let rust_std = rust_std_name();
    download_exact(
        &format!("{RUST_DIST}/{rust_std}"),
        RUST_STD_SIZE,
        &assets.join(&rust_std),
        "Downloading the ARMv7 Rust standard library",
        cancel,
        |received| report(IMAGE_SIZE, received),
    )?;
    let mut complete = IMAGE_SIZE + RUST_STD_SIZE;
    for &(pool, name, bytes) in PACKAGES {
        // Ubuntu's package URLs omit Debian version epochs. The kit and receipt
        // preserve the names used in the pinned local package inventory.
        let filename = name.replace("_4%3a", "_");
        let destination = packages.join(name);
        let step = format!("Downloading Ubuntu cross-builder package {filename}");
        let member = format!("{pool}/{filename}");
        if let Err(snapshot) = download_exact(
            &format!("{UBUNTU_POOL}/{member}"),
            bytes,
            &destination,
            &step,
            cancel,
            |received| report(complete, received),
        ) {
            if cancel.load(Ordering::Acquire) {
                return Err(snapshot);
            }
            discard_partial(&destination)?;
            download_exact(
                &format!("{UBUNTU_PORTS}/{member}"),
                bytes,
                &destination,
                &format!("{step} from Ubuntu Ports"),
                cancel,
                |received| report(complete, received),
            )
            .map_err(|ports| format!("{snapshot}\n{ports}"))?;
        }
        complete += bytes;
    }

    progress(Stage::Disk);
    decode(
        &archive,
        &assets.join(SYSROOT_NAME),
        SYSROOT_SIZE,
        SYSROOT_SHA256,
        cancel,
    )?;
    fs::remove_file(archive).map_err(|error| error.to_string())?;
    Ok(assets)
}

fn discard_partial(path: &Path) -> Result<(), String> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!(
            "Cannot discard the partial download {}: {error}",
            path.display()
        )),
    }
}

fn download_exact(
    url: &str,
    bytes: u64,
    destination: &Path,
    step: &str,
    cancel: &AtomicBool,
    progress: impl Fn(u64),
) -> Result<(), String> {
    download(url, bytes, destination, step, cancel, progress)?;
    if ordinary_file(destination)?.len() != bytes {
        return Err(format!("{step}: expected exactly {bytes} bytes."));
    }
    Ok(())
}

fn decode(
    source: &Path,
    destination: &Path,
    size: u64,
    sha256: &str,
    cancel: &AtomicBool,
) -> Result<(), String> {
    fn check(cancel: &AtomicBool, started: Instant) -> Result<(), String> {
        if cancel.load(Ordering::Acquire) {
            return Err("Raspberry Pi OS decoding cancelled.".into());
        }
        if started.elapsed() > Duration::from_secs(300) {
            return Err("Raspberry Pi OS decoding exceeded five minutes.".into());
        }
        Ok(())
    }
    let started = Instant::now();
    check(cancel, started)?;
    let output = File::create_new(destination)
        .map_err(|error| format!("Cannot prepare the Raspberry Pi OS disk: {error}"))?;
    let mut child = Command::new("/usr/bin/compression_tool")
        .args(["-decode", "-a", "lzma", "-i"])
        .arg(source)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| format!("Cannot start the macOS Raspberry Pi OS decoder: {error}"))?;
    let stdout = child
        .stdout
        .take()
        .expect("piped Raspberry Pi OS decoder output");

    thread::scope(|scope| {
        let stream = scope.spawn(move || write_image(stdout, output, size, sha256));
        let result = (|| {
            let interval = Duration::from_millis(20);
            while !stream.is_finished() {
                check(cancel, started)?;
                thread::sleep(interval);
            }
            stream
                .join()
                .map_err(|_| "The Raspberry Pi OS decoder output reader stopped.")??;
            loop {
                check(cancel, started)?;
                if let Some(status) = child.try_wait().map_err(|error| error.to_string())? {
                    return if status.success() {
                        Ok(())
                    } else {
                        Err(format!(
                            "The macOS Raspberry Pi OS decoder exited with {status}."
                        ))
                    };
                }
                thread::sleep(interval);
            }
        })();
        if result.is_err() {
            let _ = child.kill();
            let _ = child.wait();
        }
        result
    })
}

fn write_image(
    mut source: impl Read,
    mut destination: impl Write,
    size: u64,
    sha256: &str,
) -> Result<(), String> {
    let mut remaining = size;
    let mut hash = Sha256::new();
    let mut buffer = vec![0; 1024 * 1024];
    loop {
        let bytes = source
            .read(&mut buffer)
            .map_err(|error| format!("Cannot read the decoded Raspberry Pi OS image: {error}"))?;
        if bytes == 0 {
            break;
        }
        remaining = remaining
            .checked_sub(bytes as u64)
            .ok_or("Decoded Raspberry Pi OS image exceeds its pinned size.")?;
        destination
            .write_all(&buffer[..bytes])
            .map_err(|error| format!("Cannot write the decoded Raspberry Pi OS image: {error}"))?;
        hash.update(&buffer[..bytes]);
    }
    if remaining != 0 {
        return Err("Decoded Raspberry Pi OS image is shorter than its pinned size.".into());
    }
    if hex(&hash.finalize()) != sha256 {
        return Err("Decoded Raspberry Pi OS image does not match its pinned checksum.".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_image_is_bounded_and_must_match_the_pinned_bytes() {
        let bytes = b"Pi image fixture";
        let size = bytes.len() as u64;
        let checksum = hex(&Sha256::digest(bytes));
        let mut output = Vec::new();
        assert!(write_image(bytes.as_slice(), &mut output, size - 1, &checksum).is_err());
        assert!(output.is_empty());
        assert!(write_image(bytes.as_slice(), &mut output, size + 1, &checksum).is_err());
        output.clear();
        assert!(write_image(bytes.as_slice(), &mut output, size, "wrong checksum").is_err());
        output.clear();
        write_image(bytes.as_slice(), &mut output, size, &checksum).unwrap();
        assert_eq!(output, bytes);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_decoder_streams_the_verified_image_and_honors_cancellation() {
        let work = tempfile::tempdir().unwrap();
        let source = work.path().join("source");
        let archive = work.path().join("source.xz");
        let result = work.path().join("image");
        let bytes = b"Pi image decoder fixture";
        let size = bytes.len() as u64;
        let checksum = hex(&Sha256::digest(bytes));
        fs::write(&source, bytes).unwrap();
        assert!(
            Command::new("/usr/bin/compression_tool")
                .args(["-encode", "-a", "lzma", "-i"])
                .arg(&source)
                .arg("-o")
                .arg(&archive)
                .status()
                .unwrap()
                .success()
        );

        let cancel = AtomicBool::new(true);
        assert!(
            decode(&archive, &result, size, &checksum, &cancel)
                .unwrap_err()
                .contains("cancelled")
        );
        assert!(!result.exists());
        cancel.store(false, Ordering::Release);
        decode(&archive, &result, size, &checksum, &cancel).unwrap();
        assert_eq!(fs::read(result).unwrap(), bytes);
    }
}
