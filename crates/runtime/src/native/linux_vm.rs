//! Isolated Linux application staging and launcher ownership.

#[path = "../../platform/linux-vm/apt.rs"]
pub mod apt;

use super::{Error, Host, bulk_camera::Cameras};
use phoxal::native::{CameraKey, camera::Layout};
use std::{
    fs::{self, OpenOptions},
    io::{self, Read as _, Write as _},
    os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _},
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

pub const STARTUP_TIMEOUT: Duration = Duration::from_secs(60);
pub const BUILD_TARGET: &str = "aarch64-unknown-linux-gnu";
pub const APPLICATION_SOURCE: &str = include_str!("../../platform/linux-vm/guest_application.rs");
const DISK_SECTOR_BYTES: usize = 512;
pub use crate::elf::ApplicationTarget;

pub struct Image {
    environment: Environment,
    application: tempfile::TempDir,
    executable_size: usize,
}

#[derive(Clone)]
pub struct Environment {
    launcher: PathBuf,
    guest: PathBuf,
    pi_sysroot: Option<PathBuf>,
}

impl Environment {
    pub fn configured(installation: &Path) -> io::Result<Self> {
        Self::from_variable(installation, "PHOXAL_LINUX_VM_IMAGE", "runtime")
    }

    pub fn configured_builder(installation: &Path) -> io::Result<Option<Self>> {
        let variable = "PHOXAL_LINUX_VM_BUILD_IMAGE";
        let configured = std::env::var_os(variable).is_some()
            || (std::env::var_os("PHOXAL_LINUX_VM_IMAGE").is_none()
                && installation.join("builder/disk").is_file());
        configured
            .then(|| Self::from_variable(installation, variable, "builder"))
            .transpose()
    }

    /// Open the runtime and builder installed together by Studio's Linux VM setup.
    pub fn managed_pair(installation: &Path) -> io::Result<(Self, Self)> {
        Self::require_supported()?;
        let installation = installation.canonicalize()?;
        let launcher = installation.join("phoxal-vz-host");
        let runtime = Self::from_paths(launcher.clone(), installation.join("runtime"))?;
        let builder = Self::from_paths(launcher, installation.join("builder"))?;
        Ok((runtime, builder))
    }

    /// Open the builder from a managed installation without requiring a runtime image.
    pub fn managed_builder(installation: &Path) -> io::Result<Self> {
        Self::require_supported()?;
        let installation = installation.canonicalize()?;
        Self::from_paths(
            installation.join("phoxal-vz-host"),
            installation.join("builder"),
        )
    }

    /// Open the managed Pi runtime with the caller's verified Raspbian disk image.
    pub fn managed_pi_runtime(installation: &Path, sysroot: &Path) -> io::Result<Self> {
        Self::require_supported()?;
        let installation = installation.canonicalize()?;
        validate_sysroot(sysroot)?;
        let mut runtime = Self::from_paths(
            installation.join("phoxal-vz-host"),
            installation.join("runtime"),
        )?;
        runtime.pi_sysroot = Some(sysroot.canonicalize()?);
        Ok(runtime)
    }

    fn from_variable(installation: &Path, variable: &str, role: &str) -> io::Result<Self> {
        Self::require_supported()?;
        let launcher = configured_path(
            "PHOXAL_LINUX_VM_LAUNCHER",
            installation.join("phoxal-vz-host"),
        )?;
        let guest = configured_path(variable, installation.join(role))?;
        Self::from_paths(launcher, guest)
    }

    fn require_supported() -> io::Result<()> {
        if !cfg!(all(target_os = "macos", target_arch = "aarch64")) {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "The Linux VM launcher currently requires Apple silicon",
            ));
        }
        Ok(())
    }

    fn from_paths(launcher: PathBuf, guest: PathBuf) -> io::Result<Self> {
        for path in [&launcher, &guest.join("disk"), &guest.join("efi")] {
            if !path.is_file() {
                return Err(io::Error::new(
                    io::ErrorKind::NotFound,
                    format!("Missing Linux VM file {}", path.display()),
                ));
            }
        }
        Ok(Self {
            launcher,
            guest,
            pi_sysroot: None,
        })
    }

    pub fn image_directory(&self) -> &Path {
        &self.guest
    }

    pub fn with_image(self, guest: PathBuf) -> Self {
        Self { guest, ..self }
    }

    pub fn with_pi_sysroot(self, path: &Path) -> io::Result<Self> {
        if self.pi_sysroot.is_none() {
            return Err(io::Error::other(
                "The managed runtime has no Raspberry Pi sysroot",
            ));
        }
        validate_sysroot(path)?;
        Ok(Self {
            pi_sysroot: Some(path.canonicalize()?),
            ..self
        })
    }

    pub fn digest_command(&self) -> Command {
        let mut command = Command::new(&self.launcher);
        command
            .env_clear()
            .arg("digest")
            .args([self.guest.join("disk"), self.guest.join("efi")]);
        command
    }

    /// Prepare a disposable package installation clone. The launcher adds networking
    /// for this boot and attaches a request disk in place of a Driver executable.
    pub fn provision(
        &self,
        directory: &Path,
        packages: &[apt::Requirement],
    ) -> io::Result<Command> {
        let wire = apt::encode_request(packages)?;
        self.clone_guest(directory)?;
        let request = directory.join("request");
        write_disk(&request, wire.as_bytes())?;
        let mut command = Command::new(&self.launcher);
        command
            .env_clear()
            .current_dir(directory)
            .arg("provision")
            .args([directory.join("disk"), directory.join("efi"), request]);
        Ok(command)
    }

    /// Derive an offline builder image from this seed using Studio's pinned tools.
    pub fn provision_pi_toolchain(&self, directory: &Path, image: &Path) -> io::Result<Command> {
        self.clone_guest(directory)?;
        let mut command = Command::new(&self.launcher);
        command
            .env_clear()
            .current_dir(directory)
            .arg("provision-pi-toolchain")
            .arg(directory.join("disk"))
            .arg(directory.join("efi"))
            .arg(image);
        Ok(command)
    }

    /// Derive a target disk without exposing project source to privileged provisioning.
    pub fn provision_pi_sysroot(
        &self,
        directory: &Path,
        seed: &Path,
        packages: &[apt::Requirement],
    ) -> io::Result<Command> {
        validate_sysroot(seed)?;
        let wire = apt::encode_request(packages)?;
        self.clone_guest(directory)?;
        let request = directory.join("request");
        let target = directory.join("sysroot");
        write_disk(&request, wire.as_bytes())?;
        clone_disk(seed, &target)?;
        fs::set_permissions(&target, fs::Permissions::from_mode(0o600))?;
        let mut command = Command::new(&self.launcher);
        command.env_clear().current_dir(directory);
        command.arg("provision-pi-sysroot").args([
            directory.join("disk"),
            directory.join("efi"),
            request,
            target,
        ]);
        Ok(command)
    }

    /// Fetch Cargo inputs in a disposable networked guest. Only the dependency disk is retained.
    pub fn acquire_dependencies(&self, directory: &Path, input: &Path) -> io::Result<Command> {
        self.clone_guest(directory)?;
        let dependencies = directory.join("dependencies");
        sparse_cargo_disk(&dependencies)?;
        let result = directory.join("result");
        fs::File::create_new(&result)?;
        let mut command = Command::new(&self.launcher);
        command
            .env_clear()
            .arg("acquire")
            .args([directory.join("disk"), directory.join("efi"), dependencies])
            .arg(input)
            .arg(result);
        Ok(command)
    }

    /// Stage an offline build with read-only dependencies and an optional verified Pi sysroot.
    pub fn build(
        &self,
        directory: &Path,
        input: &Path,
        previous_cache: &Path,
        dependencies: &Path,
        sysroot: Option<&Path>,
    ) -> io::Result<Command> {
        self.builder_command(
            directory,
            input,
            Some(previous_cache),
            dependencies,
            sysroot,
        )
    }

    /// Keep a private offline builder alive for one document's LSP connection.
    pub fn language_server(
        &self,
        directory: &Path,
        input: &Path,
        dependencies: &Path,
    ) -> io::Result<Command> {
        self.builder_command(directory, input, None, dependencies, None)
    }

    fn builder_command(
        &self,
        directory: &Path,
        input: &Path,
        previous_cache: Option<&Path>,
        dependencies: &Path,
        sysroot: Option<&Path>,
    ) -> io::Result<Command> {
        if let Some(sysroot) = sysroot {
            validate_sysroot(sysroot)?;
        }
        self.clone_guest(directory)?;
        let cache = directory.join("cache");
        if let Some(previous_cache) = previous_cache.filter(|p| p.is_file()) {
            clone_disk(previous_cache, &cache)?;
        } else {
            sparse_cargo_disk(&cache)?;
        }
        let result = directory.join("result");
        fs::File::create_new(&result)?;
        let mut command = Command::new(&self.launcher);
        command
            .env_clear()
            .arg(if previous_cache.is_some() {
                "build"
            } else {
                "analyze"
            })
            .args([directory.join("disk"), directory.join("efi"), cache])
            .arg(input)
            .arg(result)
            .arg(dependencies);
        if let Some(sysroot) = sysroot {
            command.arg(sysroot);
        }
        Ok(command)
    }

    fn clone_guest(&self, directory: &Path) -> io::Result<()> {
        clone_disk(&self.guest.join("disk"), &directory.join("disk"))?;
        fs::copy(self.guest.join("efi"), directory.join("efi"))?;
        Ok(())
    }
}

fn sparse_cargo_disk(path: &Path) -> io::Result<()> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?
        .set_len(4 * 1024 * 1024 * 1024)
}

impl Image {
    pub fn capture(mut environment: Environment, bytes: &[u8]) -> io::Result<Self> {
        let target = if environment.pi_sysroot.is_some() {
            ApplicationTarget::ArmHardFloat
        } else {
            ApplicationTarget::Aarch64
        };
        target.validate_elf(bytes)?;
        let application = private_directory()?;
        // A captured Run owns its disk snapshot even when the build cache is cleared.
        environment.clone_guest(application.path())?;
        if let Some(sysroot) = &mut environment.pi_sysroot {
            validate_sysroot(sysroot)?;
            let captured = application.path().join("pi-sysroot");
            clone_disk(sysroot, &captured)?;
            *sysroot = captured;
        }
        write_disk(&application.path().join("application"), bytes)?;
        let environment = environment.with_image(application.path().to_path_buf());
        Ok(Self {
            environment,
            application,
            executable_size: bytes.len(),
        })
    }

    /// Read the exact executable from the capture-owned disk without its sector padding.
    pub fn read_executable(&self) -> io::Result<Vec<u8>> {
        let mut disk = OpenOptions::new()
            .read(true)
            .custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_NONBLOCK)
            .open(self.application.path().join("application"))?;
        let metadata = disk.metadata()?;
        if !metadata.is_file()
            || metadata.len() != self.executable_size.next_multiple_of(DISK_SECTOR_BYTES) as u64
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "The captured Linux Host application disk has an unexpected size or file type",
            ));
        }
        let mut bytes = vec![0; self.executable_size];
        disk.read_exact(&mut bytes)?;
        Ok(bytes)
    }

    pub fn start(&self, layouts: &[(CameraKey, Layout)]) -> Result<Host, Error> {
        let disks = private_directory().map_err(Error::Transport)?;
        let disk = disks.path().join("disk");
        let efi = disks.path().join("efi");
        let application = disks.path().join("application");
        self.environment
            .clone_guest(disks.path())
            .map_err(Error::Transport)?;
        fs::hard_link(self.application.path().join("application"), &application)
            .map_err(Error::Transport)?;
        let mut command = Command::new(&self.environment.launcher);
        command.env_clear().current_dir(disks.path());
        if let Some(sysroot) = &self.environment.pi_sysroot {
            let run_sysroot = disks.path().join("pi-sysroot");
            fs::hard_link(sysroot, &run_sysroot).map_err(Error::Transport)?;
            command
                .arg("run-pi")
                .args([disk, efi, application, run_sysroot]);
        } else {
            command.args([disk, efi, application]);
        }
        let cameras = if layouts.is_empty() {
            None
        } else {
            command.arg("bulk");
            Some(Cameras::bind(disks.path(), layouts).map_err(Error::Transport)?)
        };
        let mut host = Host::start(command)?;
        host.bulk_cameras = cameras;
        host.scratch = Some(disks);
        Ok(host)
    }
}

fn validate_sysroot(sysroot: &Path) -> io::Result<()> {
    let metadata = fs::symlink_metadata(sysroot)?;
    if !metadata.is_file() || metadata.len() == 0 || metadata.len() % DISK_SECTOR_BYTES as u64 != 0
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "The Pi sysroot must be an ordinary sector-aligned disk image",
        ));
    }
    Ok(())
}

fn write_disk(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut disk = OpenOptions::new().write(true).create_new(true).open(path)?;
    disk.write_all(bytes)?;
    disk.set_len(bytes.len().next_multiple_of(DISK_SECTOR_BYTES) as u64)
}

fn private_directory() -> io::Result<tempfile::TempDir> {
    tempfile::Builder::new()
        .prefix("phoxal-linux-vm-")
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir()
}

fn configured_path(variable: &str, fallback: PathBuf) -> io::Result<PathBuf> {
    let value = std::env::var_os(variable)
        .map(PathBuf::from)
        .unwrap_or(fallback);
    fs::canonicalize(&value).map_err(|error| {
        io::Error::new(
            error.kind(),
            format!(
                "Cannot open Linux VM file {}: {error}. Run phoxal-studio setup-linux-vm or set {variable}.",
                Path::new(&value).display()
            ),
        )
    })
}

fn clone_disk(source: &Path, destination: &Path) -> io::Result<()> {
    let status = Command::new("/bin/cp")
        .arg("-c")
        .arg(source)
        .arg(destination)
        .status()?;
    if !status.success() {
        return Err(io::Error::other(format!(
            "Cannot copy the Linux VM disk at {}",
            source.display()
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn captured_linux_executable_keeps_original_tail_without_disk_padding() {
        let application = private_directory().unwrap();
        let disk = application.path().join("application");
        let bytes = [1, 2, 3, 0, 0];
        write_disk(&disk, &bytes).unwrap();
        assert_eq!(fs::metadata(&disk).unwrap().len(), DISK_SECTOR_BYTES as u64);
        let image = Image {
            environment: Environment {
                launcher: PathBuf::new(),
                guest: PathBuf::new(),
                pi_sysroot: None,
            },
            application,
            executable_size: bytes.len(),
        };
        assert_eq!(image.read_executable().unwrap(), bytes);

        OpenOptions::new()
            .write(true)
            .open(&disk)
            .unwrap()
            .set_len(bytes.len() as u64)
            .unwrap();
        assert_eq!(
            image.read_executable().unwrap_err().kind(),
            io::ErrorKind::InvalidData,
        );
    }

    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    #[test]
    fn captured_pi_image_keeps_its_sysroot_after_the_source_is_removed() {
        let installation = private_directory().unwrap();
        let root = installation.path();
        fs::create_dir(root.join("runtime")).unwrap();
        for file in ["phoxal-vz-host", "runtime/disk", "runtime/efi"] {
            fs::write(root.join(file), b"fixture").unwrap();
        }
        let sysroot = root.join("sysroot.img");
        let disk = [17_u8; DISK_SECTOR_BYTES];
        fs::write(&sysroot, disk).unwrap();
        let runtime = Environment::managed_pi_runtime(root, &sysroot).unwrap();
        let native =
            Environment::from_paths(root.join("phoxal-vz-host"), root.join("runtime")).unwrap();

        let mut arm = [0_u8; 52];
        arm[..7].copy_from_slice(b"\x7fELF\x01\x01\x01");
        arm[16] = 3;
        arm[18] = 40;
        arm[20] = 1;
        arm[36..40].copy_from_slice(&0x0500_0400_u32.to_le_bytes());
        arm[40] = 52;
        assert!(Image::capture(native, &arm).is_err());
        let image = Image::capture(runtime, &arm).unwrap();
        fs::remove_file(sysroot).unwrap();
        assert_eq!(image.read_executable().unwrap(), arm);
        let captured = image.environment.pi_sysroot.as_ref().unwrap();
        assert!(captured.starts_with(image.application.path()));
        assert_eq!(fs::read(captured).unwrap(), disk);
    }
}
