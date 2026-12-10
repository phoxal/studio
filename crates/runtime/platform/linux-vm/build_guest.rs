//! Acquire locked dependencies or compile a captured Cargo package in Linux.

pub mod apt;

#[cfg(target_os = "linux")]
use std::os::unix::fs::OpenOptionsExt as _;
use std::{
    fs,
    io::{self, Read as _, Write as _},
    os::unix::fs::FileTypeExt as _,
    path::{Component, Path, PathBuf},
    process::{Command, ExitStatus, Output, Stdio},
    thread,
    time::{Duration, Instant},
};

const INPUT: &str = "/run/phoxal-build/input";
const TARGET_DIR: &str = "/run/phoxal-build/target";
const CARGO_HOME: &str = "/run/phoxal-build/cargo";
const CACHE: &str = "/dev/disk/by-id/virtio-phoxal-build";
const ACQUISITION_DISK: &str = "/dev/disk/by-id/virtio-phoxal-acquire";
const DEPENDENCY_DISK: &str = "/dev/disk/by-id/virtio-phoxal-dependencies";
const DEPENDENCIES: &str = "/run/phoxal-build/dependencies";
const VENDOR: &str = "/run/phoxal-build/dependencies/vendor";
const CARGO_CONFIG: &str = "/run/phoxal-build/dependencies/cargo-config.toml";
const TOOLCHAIN: &str = "/opt/phoxal-rust/bin";
const BUILD_HELPER: &str = "/usr/local/libexec/phoxal-build";
const OBJECT_PATH: &str = "/run/phoxal-build/target/phoxal-inspect.o";
const AARCH64_TARGET: &str = "aarch64-unknown-linux-gnu";
const ARMV7_TARGET: &str = "armv7-unknown-linux-gnueabihf";
const PI_SYSROOT: &str = "/run/phoxal-build/pi-sysroot";
const PI_SYSROOT_PARTITION: &str = "/dev/disk/by-id/virtio-phoxal-pi-sysroot-part2";
const PI_LIBRARY_DIRECTORY: &str = "usr/lib/arm-linux-gnueabihf";
const PI_LINKER: &str = "/usr/bin/arm-linux-gnueabihf-gcc";
const LOG_LIMIT: usize = 1024 * 1024;
const ELF_LIMIT: u64 = 64 * 1024 * 1024;
const OBJECT_LIMIT: u64 = 16 * 1024 * 1024;
const DEP_INFO_LIMIT: u64 = 1024 * 1024;
const CHECK_EVIDENCE_LIMIT: usize = 8 * 1024 * 1024;

struct ResultData {
    success: bool,
    toolchain: Vec<u8>,
    out: Vec<u8>,
    err: Vec<u8>,
    artifact: Vec<u8>,
    dep_info: Vec<u8>,
    truncated: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Operation {
    Build,
    Check,
    CheckEvidence,
    Object,
}

impl Operation {
    fn is_check(self) -> bool {
        matches!(self, Self::Check | Self::CheckEvidence)
    }
}

fn main() -> io::Result<()> {
    let mut args = std::env::args_os().skip(1);
    if let Some(path) = args.next() {
        if path == "--check-evidence" {
            let target = args
                .next()
                .filter(|target| target == AARCH64_TARGET || target == ARMV7_TARGET)
                .ok_or_else(|| io::Error::other("missing check evidence target"))?;
            return copy_check_evidence(&Path::new(TARGET_DIR).join(target));
        }
        if path == "--dep-info" {
            let path = args
                .next()
                .ok_or_else(|| io::Error::other("missing dep-info path"))?;
            return copy_dep_info(Path::new(&path));
        }
        return if path == "--object" {
            copy_artifact(Path::new(OBJECT_PATH), OBJECT_LIMIT)
        } else {
            copy_artifact(Path::new(&path), ELF_LIMIT)
        };
    }
    let task = if is_block_device(ACQUISITION_DISK) {
        prepare_dependencies()
    } else {
        build()
    };
    let result = task.unwrap_or_else(|error| ResultData {
        success: false,
        toolchain: Vec::new(),
        out: Vec::new(),
        err: error.to_string().into_bytes(),
        artifact: Vec::new(),
        dep_info: Vec::new(),
        truncated: false,
    });
    let mut stdout = io::stdout().lock();
    stdout.write_all(b"PXBUILD2")?;
    stdout.write_all(&[u8::from(result.success), u8::from(result.truncated)])?;
    for bytes in [
        result.toolchain,
        result.out,
        result.err,
        result.artifact,
        result.dep_info,
    ] {
        stdout.write_all(&(bytes.len() as u32).to_le_bytes())?;
        stdout.write_all(&bytes)?;
    }
    stdout.flush()
}

fn bounded_file(path: &Path, limit: u64) -> io::Result<fs::File> {
    if !fs::symlink_metadata(path)?.is_file() {
        return Err(io::Error::other("Cargo produced an invalid artifact file"));
    }
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(target_os = "linux")]
    options.custom_flags(0o4000); // O_NONBLOCK on the Linux builder.
    let file = options.open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() || metadata.len() > limit {
        return Err(io::Error::other("Cargo produced an invalid artifact file"));
    }
    Ok(file)
}

fn copy_artifact(path: &Path, limit: u64) -> io::Result<()> {
    io::copy(
        &mut bounded_file(path, limit)?.take(limit + 1),
        &mut io::stdout().lock(),
    )?;
    Ok(())
}

fn copy_check_evidence(target: &Path) -> io::Result<()> {
    let root = Path::new(TARGET_DIR);
    let mut archive = Vec::new();
    let mut append = |file: &Path| -> io::Result<()> {
        let relative = file
            .strip_prefix(root)
            .map_err(io::Error::other)?
            .to_str()
            .filter(|path| path.len() <= 1024)
            .ok_or_else(|| io::Error::other("invalid Cargo evidence path"))?;
        let mut contents = Vec::new();
        bounded_file(file, DEP_INFO_LIMIT)?
            .take(DEP_INFO_LIMIT + 1)
            .read_to_end(&mut contents)?;
        if contents.len() > DEP_INFO_LIMIT as usize
            || archive.len() + 8 + relative.len() + contents.len() > CHECK_EVIDENCE_LIMIT
        {
            return Err(io::Error::other(
                "Cargo check evidence exceeds its size limit",
            ));
        }
        archive.extend_from_slice(&(relative.len() as u32).to_le_bytes());
        archive.extend_from_slice(relative.as_bytes());
        archive.extend_from_slice(&(contents.len() as u32).to_le_bytes());
        archive.extend_from_slice(&contents);
        Ok(())
    };
    for location in [root, target] {
        let debug = location.join("debug");
        for directory in ["deps", "build"] {
            let files = match fs::read_dir(debug.join(directory)) {
                Ok(files) => files,
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                Err(error) => return Err(error),
            };
            for entry in files {
                let entry = entry?;
                let kind = entry.file_type()?;
                let path = entry.path();
                if directory == "deps"
                    && kind.is_file()
                    && path.extension().is_some_and(|ext| ext == "d")
                {
                    append(&path)?;
                } else if directory == "build" && kind.is_dir() {
                    for child in fs::read_dir(path)? {
                        let child = child?;
                        let child_path = child.path();
                        if child.file_type()?.is_file()
                            && (child.file_name() == "output"
                                || child_path.extension().is_some_and(|ext| ext == "d"))
                        {
                            append(&child_path)?;
                        }
                    }
                }
            }
        }
    }
    io::stdout().lock().write_all(&archive)
}

fn copy_dep_info(path: &Path) -> io::Result<()> {
    let observed = fs::symlink_metadata(path)?;
    if !observed.is_file() || observed.len() > DEP_INFO_LIMIT {
        return Ok(());
    }
    let mut options = fs::OpenOptions::new();
    options.read(true);
    // A file replaced by a pipe after inspection must not block the helper.
    #[cfg(target_os = "linux")]
    options.custom_flags(0o4000); // O_NONBLOCK on the Linux builder.
    let file = options.open(path)?;
    if !file.metadata()?.is_file() {
        return Ok(());
    }
    let mut bytes = Vec::new();
    file.take(DEP_INFO_LIMIT + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 <= DEP_INFO_LIMIT {
        io::stdout().lock().write_all(&bytes)?;
    }
    Ok(())
}

fn mount_input() -> io::Result<String> {
    for directory in [INPUT, CARGO_HOME, DEPENDENCIES] {
        fs::create_dir(directory)?;
    }
    invoke(
        "/usr/bin/mount",
        &[
            "-t",
            "virtiofs",
            "-o",
            "ro,nodev,nosuid",
            "phoxal-input",
            INPUT,
        ],
    )?;
    invoke("/usr/bin/chown", &["65534:65534", CARGO_HOME])?;
    fs::read_to_string(Path::new(INPUT).join("job"))
}

fn expose_sources(workspace: &Path) -> io::Result<()> {
    if !valid_path(workspace) {
        return Err(io::Error::other("invalid Cargo workspace path"));
    }
    for entry in fs::read_dir(Path::new(INPUT).join("tree"))? {
        let entry = entry?;
        expose(&entry.path(), &Path::new("/").join(entry.file_name()))?;
    }
    if !workspace.join("Cargo.toml").is_file() {
        return Err(io::Error::other("captured Cargo manifest is missing"));
    }
    Ok(())
}

fn mount_writable_disk(disk: &str, directory: &str) -> io::Result<()> {
    let filesystem = Command::new("/usr/sbin/blkid")
        .args(["-o", "value", "-s", "TYPE", disk])
        .output()?;
    match (filesystem.status.code(), filesystem.stdout.as_slice()) {
        (Some(0), b"ext4\n") => {}
        (Some(2), b"") => invoke("/usr/sbin/mkfs.ext4", &["-q", "-F", disk])?,
        _ => return Err(io::Error::other("unexpected Cargo disk filesystem")),
    }
    invoke(
        "/usr/bin/mount",
        &["-t", "ext4", "-o", "nodev,nosuid", disk, directory],
    )?;
    invoke("/usr/bin/chown", &["65534:65534", directory])
}

fn toolchain() -> io::Result<Vec<u8>> {
    let toolchain = Command::new(format!("{TOOLCHAIN}/rustc"))
        .arg("-vV")
        .output()?;
    if !toolchain.status.success() || toolchain.stdout.len() > 4096 {
        return Err(io::Error::other("cannot identify the Linux Rust toolchain"));
    }
    Ok(toolchain.stdout)
}

fn tool(name: &str) -> Command {
    let mut cargo = unprivileged();
    cargo
        .arg(format!("{TOOLCHAIN}/{name}"))
        .env_clear()
        .env("PATH", format!("{TOOLCHAIN}:/usr/bin:/bin"))
        .env("HOME", CARGO_HOME)
        .env("CARGO_HOME", CARGO_HOME)
        .env("CARGO_NET_GIT_FETCH_WITH_CLI", "false")
        .env("CARGO_TERM_COLOR", "never");
    cargo
}

fn cargo() -> Command { tool("cargo") }

fn prepare_dependencies() -> io::Result<ResultData> {
    let job = mount_input()?;
    let mut lines = job.lines();
    let workspace = lines
        .next()
        .map(Path::new)
        .ok_or_else(|| io::Error::other("missing Cargo workspace"))?;
    if Path::new(INPUT).join("resolution").is_file() {
        return match lines.next() {
            Some("metadata") => resolve(workspace, lines.next(), false, false),
            Some("metadata-locked") => resolve(workspace, lines.next(), true, false),
            Some("metadata-layout") => resolve(workspace, None, false, true),
            _ => Err(io::Error::other("invalid Cargo resolution operation")),
        };
    }
    expose_sources(workspace)?;
    mount_writable_disk(ACQUISITION_DISK, DEPENDENCIES)?;
    let toolchain = toolchain()?;
    let mut cargo = cargo();
    // Cargo discovers directory config from its working directory. No authored config
    // or ambient credential helpers are available to networked Cargo.
    cargo
        .current_dir(CARGO_HOME)
        .args(["vendor", "--locked", "--versioned-dirs", "--manifest-path"])
        .arg(workspace.join("Cargo.toml"))
        .arg(VENDOR);
    let (status, out, err, truncated) = capture(&mut cargo)?;
    let success = status.success() && !truncated;
    if success {
        fs::write(CARGO_CONFIG, &out)?;
    }
    invoke("/usr/bin/umount", &[DEPENDENCIES])?;
    Ok(ResultData {
        success,
        toolchain,
        out: Vec::new(),
        err,
        artifact: Vec::new(),
        dep_info: Vec::new(),
        truncated,
    })
}

fn resolve(
    workspace: &Path,
    target: Option<&str>,
    locked: bool,
    layout: bool,
) -> io::Result<ResultData> {
    if !valid_path(workspace) {
        return Err(io::Error::other("invalid Cargo workspace path"));
    }
    for entry in fs::read_dir(Path::new(INPUT).join("tree"))? {
        let entry = entry?;
        copy_resolution_inputs(&entry.path(), &Path::new("/").join(entry.file_name()))?;
    }
    let mut cargo = cargo();
    cargo
        .current_dir(CARGO_HOME)
        .args(["metadata", "--format-version", "1", "--manifest-path"])
        .arg(workspace.join("Cargo.toml"));
    if layout {
        cargo.args(["--no-deps", "--offline"]);
    } else {
        let lockfile = workspace.join("Cargo.lock");
        if locked {
            cargo.arg("--locked");
        } else {
            invoke(
                "/usr/bin/chown",
                &[
                    "65534:65534",
                    workspace
                        .to_str()
                        .ok_or_else(|| io::Error::other("invalid Cargo workspace"))?,
                ],
            )?;
            if lockfile.is_file() {
                invoke(
                    "/usr/bin/chown",
                    &[
                        "65534:65534",
                        lockfile
                            .to_str()
                            .ok_or_else(|| io::Error::other("invalid Cargo lockfile"))?,
                    ],
                )?;
            }
        }
        if let Some(target) = target {
            if target.is_empty()
                || target.len() > 128
                || !target
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte))
            {
                return Err(io::Error::other("unsupported Cargo metadata target"));
            }
            cargo.args(["--filter-platform", target]);
        }
    }
    let (status, out, err, truncated) = capture(&mut cargo)?;
    let success = status.success() && !truncated;
    let mut artifact = Vec::new();
    if success && !layout && !locked {
        bounded_file(&workspace.join("Cargo.lock"), LOG_LIMIT as u64)?
            .take(LOG_LIMIT as u64 + 1)
            .read_to_end(&mut artifact)?;
    }
    Ok(ResultData {
        success,
        toolchain: toolchain()?,
        out,
        err,
        artifact,
        dep_info: Vec::new(),
        truncated,
    })
}

fn copy_resolution_inputs(source: &Path, destination: &Path) -> io::Result<()> {
    let kind = fs::symlink_metadata(source)?.file_type();
    if kind.is_dir() {
        match fs::create_dir(destination) {
            Ok(()) => {}
            Err(error)
                if error.kind() == io::ErrorKind::AlreadyExists
                    && fs::symlink_metadata(destination)?.is_dir() => {}
            Err(error) => return Err(error),
        }
        for entry in fs::read_dir(source)? {
            let entry = entry?;
            copy_resolution_inputs(&entry.path(), &destination.join(entry.file_name()))?;
        }
    } else if kind.is_file() {
        let mut output = fs::File::create_new(destination)?;
        io::copy(&mut fs::File::open(source)?, &mut output)?;
    } else {
        return Err(io::Error::other("unsupported Cargo resolution input"));
    }
    Ok(())
}

fn mount_build_disks() -> io::Result<()> {
    wait_for_disk(DEPENDENCY_DISK, "the offline Cargo dependency disk")?;
    invoke(
        "/usr/bin/mount",
        &[
            "-t",
            "ext4",
            "-o",
            "ro,noload,nodev,nosuid",
            DEPENDENCY_DISK,
            DEPENDENCIES,
        ],
    )?;
    fs::create_dir(TARGET_DIR)?;
    mount_writable_disk(CACHE, TARGET_DIR)?;
    Ok(())
}

fn build() -> io::Result<ResultData> {
    let job = mount_input()?;
    let mut lines = job.lines();
    let workspace = lines
        .next()
        .map(PathBuf::from)
        .ok_or_else(|| io::Error::other("missing Cargo workspace"))?;
    if Path::new(INPUT).join("language-server").is_file() {
        use std::os::unix::process::CommandExt as _;
        expose_sources(&workspace)?;
        mount_build_disks()?;
        fs::copy(CARGO_CONFIG, Path::new(CARGO_HOME).join("config.toml"))?;
        return Err(tool("rust-analyzer")
            .current_dir(&workspace)
            .env("CARGO_TARGET_DIR", TARGET_DIR)
            .env("CARGO_NET_OFFLINE", "true")
            .exec());
    }
    let binary = lines
        .next()
        .ok_or_else(|| io::Error::other("missing Cargo target selector"))?;
    let operation = match lines.next() {
        Some("check") => Operation::Check,
        Some("check-evidence") => Operation::CheckEvidence,
        Some("object") => Operation::Object,
        None => Operation::Build,
        Some(_) => return Err(io::Error::other("unsupported Cargo operation")),
    };
    let features = lines.next().filter(|value| !value.is_empty());
    if (!operation.is_check() && binary.is_empty())
        || (operation == Operation::Build && features.is_some())
        || binary.len() > 192
        || !binary
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte))
        || features.is_some_and(|value| {
            value.len() > 1024
                || value.split(',').any(|name| {
                    name.is_empty()
                        || !name
                            .bytes()
                            .all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte))
                })
        })
        || lines.next().is_some()
    {
        return Err(io::Error::other("invalid Cargo job"));
    }
    let target = read_target(&Path::new(INPUT).join("target"))?;
    let cross_flags = if target == ARMV7_TARGET {
        Some(prepare_pi_sysroot()?)
    } else {
        None
    };
    expose_sources(&workspace)?;
    mount_build_disks()?;
    let toolchain = toolchain()?;
    let mut cargo = cargo();
    cargo
        .env("CARGO_TARGET_DIR", TARGET_DIR)
        .current_dir(workspace)
        .args([
            match operation {
                Operation::Build => "build",
                Operation::Check | Operation::CheckEvidence => "check",
                Operation::Object => "rustc",
            },
            "--message-format=json",
            "--locked",
            "--offline",
            "--target",
            target,
            "--config",
        ])
        .arg(CARGO_CONFIG)
        .args(["--config", r#"build.dep-info-basedir="/dev/null""#]);
    if !operation.is_check() {
        cargo.arg("--release");
    }
    if binary.is_empty() || operation == Operation::Object {
        cargo.arg("--lib");
    } else {
        cargo.args(["--bin", binary]);
    }
    if let Some(features) = features {
        cargo.args(["--features", features]);
    }
    if let Some(flags) = cross_flags {
        configure_pi_cargo(&mut cargo, &flags);
    }
    if operation == Operation::Object {
        match fs::remove_file(OBJECT_PATH) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        cargo
            .arg("--")
            .arg(format!("--emit=obj={OBJECT_PATH}"))
            .args(["-C", "codegen-units=1"]);
    }
    let (status, out, err, truncated) = capture(&mut cargo)?;
    let (artifact, dep_info) = if status.success() && operation == Operation::Build {
        let path = Path::new(TARGET_DIR)
            .join(target)
            .join("release")
            .join(binary);
        let output = unprivileged().arg(BUILD_HELPER).arg(&path).output()?;
        if !output.status.success()
            || output.stdout.len() as u64 > ELF_LIMIT
            || !output.stdout.starts_with(b"\x7fELF")
        {
            return Err(io::Error::other(
                "Cargo application is not a bounded Linux ELF",
            ));
        }
        (output.stdout, read_dep_info(&path))
    } else if status.success() && operation == Operation::Object {
        let output = unprivileged().arg(BUILD_HELPER).arg("--object").output()?;
        if !output.status.success()
            || output.stdout.len() as u64 > OBJECT_LIMIT
            || !output.stdout.starts_with(b"\x7fELF")
        {
            return Err(io::Error::other(
                "Cargo did not produce a bounded Linux object",
            ));
        }
        let library = Path::new(TARGET_DIR)
            .join(target)
            .join("release")
            .join(format!("lib{binary}.rlib"));
        (output.stdout, read_dep_info(&library))
    } else if status.success() && operation == Operation::CheckEvidence {
        let evidence = unprivileged()
            .arg(BUILD_HELPER)
            .args(["--check-evidence", target])
            .stderr(Stdio::null())
            .output()
            .ok()
            .filter(|result| result.status.success())
            .map_or_else(Vec::new, |result| result.stdout);
        (Vec::new(), evidence)
    } else {
        (Vec::new(), Vec::new())
    };
    invoke("/usr/bin/umount", &[TARGET_DIR])?;
    Ok(ResultData {
        success: status.success(),
        toolchain,
        out,
        err,
        artifact,
        dep_info,
        truncated,
    })
}

fn read_dep_info(artifact: &Path) -> Vec<u8> {
    unprivileged()
        .arg(BUILD_HELPER)
        .arg("--dep-info")
        .arg(artifact.with_extension("d"))
        .stderr(Stdio::null())
        .output()
        .ok()
        .filter(|output| output.status.success())
        .map_or_else(Vec::new, |output| output.stdout)
}

fn read_target(path: &Path) -> io::Result<&'static str> {
    let input_error = |error: io::Error| {
        io::Error::new(
            error.kind(),
            format!("Cannot read the Cargo target input: {error}"),
        )
    };
    if !fs::symlink_metadata(path).map_err(input_error)?.is_file() {
        return Err(io::Error::other(
            "Cargo target input must be an ordinary file",
        ));
    }
    let mut input = Vec::new();
    fs::File::open(path)
        .map_err(input_error)?
        .take((AARCH64_TARGET.len().max(ARMV7_TARGET.len()) + 2) as u64)
        .read_to_end(&mut input)
        .map_err(input_error)?;
    [AARCH64_TARGET, ARMV7_TARGET]
        .into_iter()
        .find(|target| input.strip_suffix(b"\n") == Some(target.as_bytes()))
        .ok_or_else(|| io::Error::other("Unsupported or malformed Cargo target input"))
}

fn is_block_device(path: &str) -> bool {
    fs::metadata(path).is_ok_and(|metadata| metadata.file_type().is_block_device())
}

fn wait_for_disk(path: &str, label: &str) -> io::Result<()> {
    // The Cargo job can start before a secondary disk gets its device link.
    let deadline = Instant::now() + Duration::from_secs(5);
    while !is_block_device(path) {
        if Instant::now() >= deadline {
            return Err(io::Error::other(format!("Missing {label}")));
        }
        thread::sleep(Duration::from_millis(50));
    }
    Ok(())
}

fn configure_pi_cargo(cargo: &mut Command, rust_flags: &str) {
    let package_directories = [PI_LIBRARY_DIRECTORY, "usr/lib", "usr/share"]
        .map(|directory| format!("{PI_SYSROOT}/{directory}/pkgconfig"))
        .join(":");
    // Cargo applies Rust flags to the explicit target. The target-suffixed
    // variables let pkg-config-rs and cc-rs keep native build dependencies on ARM64.
    cargo
        .env(
            "CARGO_TARGET_ARMV7_UNKNOWN_LINUX_GNUEABIHF_LINKER",
            PI_LINKER,
        )
        .env("CARGO_ENCODED_RUSTFLAGS", rust_flags)
        .env(
            "PKG_CONFIG_SYSROOT_DIR_armv7_unknown_linux_gnueabihf",
            PI_SYSROOT,
        )
        .env(
            "PKG_CONFIG_LIBDIR_armv7_unknown_linux_gnueabihf",
            package_directories,
        )
        .env("CC_armv7_unknown_linux_gnueabihf", PI_LINKER)
        .env(
            "CFLAGS_armv7_unknown_linux_gnueabihf",
            format!("--sysroot={PI_SYSROOT}"),
        );
}

fn prepare_pi_sysroot() -> io::Result<String> {
    wait_for_disk(PI_SYSROOT_PARTITION, "the Raspberry Pi sysroot partition")?;
    if !Path::new(PI_LINKER).is_file() {
        return Err(io::Error::other(
            "The Raspberry Pi builder is missing its ARM hard-float GNU linker",
        ));
    }
    fs::create_dir(PI_SYSROOT)?;
    invoke(
        "/usr/bin/mount",
        &[
            "-t",
            "ext4",
            "-o",
            "ro,noload,nodev,nosuid,noexec",
            PI_SYSROOT_PARTITION,
            PI_SYSROOT,
        ],
    )?;
    verify_pi_sysroot_requirements()?;
    let libraries = format!("{PI_SYSROOT}/{PI_LIBRARY_DIRECTORY}");
    for file in ["crt1.o", "Scrt1.o", "crti.o", "crtn.o", "libc.so"] {
        if !Path::new(&libraries).join(file).is_file() {
            return Err(io::Error::other(format!(
                "The Raspberry Pi sysroot is missing {file}"
            )));
        }
    }
    let sysroot = format!("--sysroot={PI_SYSROOT}");
    let prefix = format!("-B{libraries}/");
    let startup = Command::new(PI_LINKER)
        .env_clear()
        .args([&sysroot, &prefix, "-print-file-name=Scrt1.o"])
        .output()?;
    let expected = Path::new(&libraries).join("Scrt1.o").canonicalize()?;
    if !startup.status.success()
        || !Path::new(String::from_utf8_lossy(&startup.stdout).trim())
            .canonicalize()
            .is_ok_and(|actual| actual == expected)
    {
        return Err(io::Error::other(
            "The cross linker did not select the Raspberry Pi startup object",
        ));
    }
    // Prefer the Pi startup objects over the Ubuntu cross compiler's default CRT.
    Ok([
        format!("-Clink-arg={sysroot}"),
        format!("-Clink-arg={prefix}"),
        format!("-Lnative={libraries}"),
        format!("-Clink-arg=-Wl,-rpath-link,{libraries}"),
    ]
    .join("\x1f"))
}

fn verify_pi_sysroot_requirements() -> io::Result<()> {
    let request = Path::new(INPUT).join(apt::SYSROOT_REQUEST_FILE);
    if !request.try_exists()? {
        return Ok(());
    }
    let packages = apt::read_request(bounded_file(&request, apt::REQUEST_LIMIT as u64)?)?;
    let mut query = Command::new("/usr/bin/dpkg-query");
    query
        .env_clear()
        .env("LC_ALL", "C")
        .arg(format!("--admindir={PI_SYSROOT}/var/lib/dpkg"))
        .args([
            "--no-pager",
            "--show",
            "--showformat=${db:Status-Status}\\t${db:Status-Eflag}\\t${Package}\\t${Architecture}\\t${Version}\\n",
        ]);
    let (status, records, diagnostic, truncated) = capture(&mut query)?;
    if !status.success() || truncated {
        return Err(io::Error::other(format!(
            "Cannot read the Raspberry Pi OS sysroot package database: {}",
            String::from_utf8_lossy(&diagnostic).trim(),
        )));
    }
    check_pi_packages(
        std::str::from_utf8(&records).map_err(io::Error::other)?,
        &packages,
    )
}

fn check_pi_packages(records: &str, packages: &[apt::Requirement]) -> io::Result<()> {
    let mut unavailable = Vec::new();
    for package in packages {
        let installed = records.lines().find_map(|line| {
            let mut fields = line.split('\t');
            match (
                fields.next(),
                fields.next(),
                fields.next(),
                fields.next(),
                fields.next(),
                fields.next(),
            ) {
                (
                    Some("installed"),
                    Some("ok"),
                    Some(name),
                    Some("armhf" | "all"),
                    Some(version),
                    None,
                ) if name == package.name && !version.is_empty() => Some(version),
                _ => None,
            }
        });
        match installed {
            Some(actual)
                if package
                    .version
                    .as_deref()
                    .is_none_or(|expected| actual == expected) => {}
            Some(actual) => unavailable.push(format!("{package} (installed: {actual})")),
            None => unavailable.push(format!("{package} (missing)")),
        }
    }
    if unavailable.is_empty() {
        return Ok(());
    }
    Err(io::Error::other(format!(
        "The pinned Raspberry Pi OS Trixie ARM32 sysroot does not satisfy: {}.",
        unavailable.join(", "),
    )))
}

fn unprivileged() -> Command {
    let mut command = Command::new("/usr/bin/setpriv");
    command.args([
        "--reuid=65534",
        "--regid=65534",
        "--clear-groups",
        "--no-new-privs",
        "--",
    ]);
    command
}

fn valid_path(path: &Path) -> bool {
    path.is_absolute()
        && path.components().count() > 1
        && path
            .components()
            .all(|part| matches!(part, Component::RootDir | Component::Normal(_)))
}

fn expose(source: &Path, target: &Path) -> io::Result<()> {
    let kind = fs::symlink_metadata(source)?.file_type();
    match fs::symlink_metadata(target) {
        Ok(metadata) if metadata.is_dir() && kind.is_dir() => {
            // Existing guest directories may contain the selected path deeper down.
            for entry in fs::read_dir(source)? {
                let entry = entry?;
                expose(&entry.path(), &target.join(entry.file_name()))?;
            }
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            if kind.is_dir() {
                fs::create_dir(target)?;
            } else if kind.is_file() {
                fs::File::create_new(target)?;
            } else {
                return Err(io::Error::other("unsupported captured Cargo input"));
            }
            let source = source
                .to_str()
                .ok_or_else(|| io::Error::other("non-UTF-8 source path"))?;
            let target = target
                .to_str()
                .ok_or_else(|| io::Error::other("non-UTF-8 destination path"))?;
            invoke("/usr/bin/mount", &["--bind", source, target])?;
        }
        Ok(_) => {
            return Err(io::Error::other(format!(
                "Cargo input collides with a Linux image path {}",
                target.display()
            )));
        }
        Err(error) => return Err(error),
    }
    Ok(())
}

fn invoke(program: &str, args: &[&str]) -> io::Result<()> {
    let Output { status, stderr, .. } = Command::new(program).args(args).output()?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "{program} failed: {}",
            String::from_utf8_lossy(&stderr).trim()
        )))
    }
}

fn capture(command: &mut Command) -> io::Result<(ExitStatus, Vec<u8>, Vec<u8>, bool)> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let stdout = child.stdout.take().expect("piped Cargo output");
    let stderr = child.stderr.take().expect("piped Cargo diagnostics");
    let out = thread::spawn(move || capped(stdout));
    let err = thread::spawn(move || capped(stderr));
    let status = child.wait()?;
    let (out, out_truncated) = out
        .join()
        .map_err(|_| io::Error::other("Cargo output reader failed"))??;
    let (err, err_truncated) = err
        .join()
        .map_err(|_| io::Error::other("Cargo diagnostic reader failed"))??;
    Ok((status, out, err, out_truncated || err_truncated))
}

fn capped(mut input: impl io::Read) -> io::Result<(Vec<u8>, bool)> {
    let mut output = Vec::new();
    let mut bytes = [0; 8192];
    let mut truncated = false;
    loop {
        let read = input.read(&mut bytes)?;
        if read == 0 {
            return Ok((output, truncated));
        }
        let keep = read.min(LOG_LIMIT - output.len());
        output.extend_from_slice(&bytes[..keep]);
        truncated |= keep != read;
    }
}

#[cfg(test)]
mod tests {
    use super::{PI_LINKER, PI_SYSROOT, apt, cargo, check_pi_packages, configure_pi_cargo};

    #[test]
    fn pi_build_tools_use_the_target_sysroot_without_overriding_native_tools() {
        let mut command = cargo();
        configure_pi_cargo(&mut command, "--target-only-rust-flags");
        let environment = command
            .get_envs()
            .filter_map(|(name, value)| Some((name.to_str()?, value?.to_str()?)))
            .collect::<std::collections::BTreeMap<_, _>>();
        assert_eq!(
            environment["PKG_CONFIG_SYSROOT_DIR_armv7_unknown_linux_gnueabihf"],
            PI_SYSROOT
        );
        let search = environment["PKG_CONFIG_LIBDIR_armv7_unknown_linux_gnueabihf"]
            .split(':')
            .collect::<Vec<_>>();
        assert_eq!(
            search,
            [
                format!("{PI_SYSROOT}/usr/lib/arm-linux-gnueabihf/pkgconfig"),
                format!("{PI_SYSROOT}/usr/lib/pkgconfig"),
                format!("{PI_SYSROOT}/usr/share/pkgconfig"),
            ]
        );
        assert_eq!(environment["CC_armv7_unknown_linux_gnueabihf"], PI_LINKER);
        assert_eq!(
            environment["CFLAGS_armv7_unknown_linux_gnueabihf"],
            format!("--sysroot={PI_SYSROOT}")
        );
        for global in [
            "PKG_CONFIG_ALLOW_CROSS",
            "PKG_CONFIG_SYSROOT_DIR",
            "PKG_CONFIG_LIBDIR",
            "CC",
            "CFLAGS",
        ] {
            assert!(!environment.contains_key(global), "{global}");
        }
    }

    #[test]
    fn sysroot_requires_installed_armhf_or_architecture_independent_packages() {
        let records = concat!(
            "installed\tok\tlibusb-1.0-0\tarmhf\t2:1.0\n",
            "installed\tok\tshared-data\tall\t1\n",
            "installed\tok\thost-library\tarm64\t1\n",
            "config-files\tok\tremoved-library\tarmhf\t1\n",
            "installed\treinstreq\tbroken-library\tarmhf\t1\n",
        );
        let parse = |selectors: &[&str]| {
            selectors
                .iter()
                .map(|selector| selector.parse().unwrap())
                .collect::<Vec<apt::Requirement>>()
        };
        let matched = parse(&["libusb-1.0-0=2:1.0", "shared-data"]);
        let wire = apt::encode_request(&matched).unwrap();
        assert_eq!(apt::read_request(wire.as_bytes()).unwrap(), matched);
        assert!(check_pi_packages(records, &matched).is_ok());

        let requirements = parse(&[
            "libusb-1.0-0=1",
            "host-library",
            "removed-library",
            "broken-library",
        ]);
        let diagnostic = check_pi_packages(records, &requirements)
            .unwrap_err()
            .to_string();
        for expected in [
            "libusb-1.0-0=1 (installed: 2:1.0)",
            "host-library (missing)",
            "removed-library (missing)",
            "broken-library (missing)",
        ] {
            assert!(diagnostic.contains(expected), "{diagnostic}");
        }
    }
}
