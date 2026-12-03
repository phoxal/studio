//! Start the exact admitted ELF with only system libraries and a private resource endpoint.

use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek, Write},
    num::NonZeroU64,
    os::{
        fd::OwnedFd,
        unix::{
            fs::{MetadataExt, OpenOptionsExt, PermissionsExt},
            net::{UnixListener, UnixStream},
            process::CommandExt,
        },
    },
    path::Path,
    process::{Command, Stdio},
    sync::{Arc, Mutex, mpsc},
    thread,
    time::{Duration, Instant},
};

use phoxal_runtime::native::Host;
use rustix::{
    event::{PollFd, PollFlags, Timespec, poll},
    fs::{FlockOperation, Mode, OFlags, flock, open},
    net::sockopt::socket_peercred,
    process::geteuid,
};

use crate::{
    Observation, PackageStatus, Request, Target, candidate, gpio_inventory, gpio_review,
    inspect_local,
    resources::{GpioOwner, ResourceBroker, protocol::SOCKET},
    serial_review,
};

use super::{Application, Bindings};

const BWRAP: &str = "/usr/bin/bwrap";
const PROGRAM: &str = "/phoxal/application";
const RESOURCE_SOCKET: &str = "/phoxal/resources";
const CONNECTION_LIMIT: Duration = Duration::from_secs(5);
const STDERR_LIMIT: usize = 4096;
const STDERR_DRAIN_LIMIT: Duration = Duration::from_millis(50);
const SANDBOX_PROBE_LIMIT: Duration = Duration::from_secs(2);

/// Verify and start a locally selected candidate, stopping at cold readiness.
/// A Host account owns one preparation or test across all its candidate stores.
pub fn prepare_candidate(
    store: &Path,
    candidate_id: &str,
    bindings: Bindings,
    generation: NonZeroU64,
) -> Result<Application, String> {
    let captured = candidate::open_staged(store, candidate_id)?;
    verify_environment(&captured.manifest.package_request()?)?;
    let requirements = captured.manifest.gpio_requirements().clone();
    let serial = captured.manifest.serial_requirements();
    let usb = match (captured.manifest.usb_requirements(), bindings.usb) {
        (Some(request), Some(bindings)) => bindings.resolve(request)?,
        (None, None) => Vec::new(),
        (None, Some(_)) => {
            return Err("The hardware candidate declares no raw USB resources.".into());
        }
        (Some(_), None) => {
            return Err(
                "Configure Host-local USB selections with --usb-bindings for this candidate."
                    .into(),
            );
        }
    };
    if serial.is_none() && bindings.serial.is_some() {
        return Err("The hardware candidate declares no serial resources.".into());
    }
    if serial.is_some() && bindings.serial.is_none() {
        return Err(
            "Configure Host-local serial selections with --serial-bindings for this candidate."
                .into(),
        );
    }
    let gpio = match bindings.gpio {
        Some(gpio) => gpio,
        None if requirements.requirements.is_empty() => gpio_review::Bindings {
            schema: 1,
            target: requirements.target.clone(),
            host: requirements.host.clone(),
            bindings: Vec::new(),
        },
        None => {
            return Err(
                "Configure Host-local GPIO selections with --gpio-bindings for this candidate."
                    .into(),
            );
        }
    };
    verify_sandbox()?;
    let uid = geteuid().as_raw();
    let admission = acquire_admission(Path::new(&format!("/tmp/phoxal-hardware-{uid}.lock")))?;
    if !gpio.bindings.is_empty() || !requirements.requirements.is_empty() {
        gpio_review::review(&requirements, &gpio, &gpio_inventory::inspect()?)?;
    } else {
        gpio_review::review(&requirements, &gpio, &[])?;
    }
    let serial = serial
        .zip(bindings.serial.as_ref())
        .map(|(request, bindings)| serial_review::claim_buses(request, bindings))
        .transpose()?
        .unwrap_or_default();

    // Keep the socket path short enough for sun_path regardless of the store location.
    let scratch = tempfile::Builder::new()
        .prefix("phoxal-test-")
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir_in("/tmp")
        .map_err(|error| {
            format!("Cannot prepare the private hardware launcher directory: {error}")
        })?;
    let application = scratch.path().join("application");
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o500)
        .open(&application)
        .and_then(|mut executable| executable.write_all(&captured.application))
        .map_err(|error| format!("Cannot materialize the verified hardware executable: {error}"))?;
    let socket_path = scratch.path().join("resources");
    let listener = UnixListener::bind(&socket_path)
        .map_err(|error| format!("Cannot create the private resource endpoint: {error}"))?;
    let (writer, diagnostics) = Capture::start()
        .map_err(|error| format!("Cannot capture hardware startup diagnostics: {error}"))?;
    let mut command = confined_command(&application, &socket_path)?;
    command.stderr(Stdio::from(OwnedFd::from(writer)));
    let process =
        Host::start(command).map_err(|error| format!("Cannot start Bubblewrap: {error}"))?;
    let socket = match accept(&listener) {
        Ok(socket) => socket,
        Err(error) => {
            drop(process);
            return Err(diagnostics.annotate(error));
        }
    };
    drop(listener);
    Application::prepare(
        process,
        socket,
        move || {
            let mut owner = GpioOwner::default();
            let lease = if gpio.bindings.is_empty() {
                owner.admit([])?
            } else {
                owner.reserve_local(&requirements, &gpio)?
            };
            let mut broker = ResourceBroker::new(lease, &gpio.bindings)?;
            broker.add_serial_buses(serial)?;
            broker.add_usb_ports(usb)?;
            Ok(broker)
        },
        generation,
        admission,
    )
    .map_err(|error| diagnostics.annotate(error))
}

fn acquire_admission(path: &Path) -> Result<File, String> {
    let flags =
        OFlags::CREATE | OFlags::RDWR | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK;
    let lock =
        File::from(open(path, flags, Mode::RUSR | Mode::WUSR).map_err(|error| {
            format!("Cannot open the Development Host admission lock: {error}")
        })?);
    let metadata = lock.metadata().map_err(|error| error.to_string())?;
    if !metadata.is_file()
        || metadata.uid() != geteuid().as_raw()
        || metadata.nlink() != 1
        || metadata.mode() & 0o077 != 0
    {
        return Err(
            "The Development Host admission lock must be a private file owned by the Host account."
                .into(),
        );
    }
    // Keep the inode in place so competing processes always contend for the same lock.
    match flock(&lock, FlockOperation::NonBlockingLockExclusive) {
        Ok(()) => Ok(lock),
        Err(rustix::io::Errno::WOULDBLOCK) => Err("This Development Host already has a hardware candidate open. Stop that test before preparing another.".into()),
        Err(error) => Err(format!("Cannot lock the Development Host for a hardware test: {error}")),
    }
}

fn verify_environment(request: &Request) -> Result<(), String> {
    verify_observation(request.target, inspect_local(request).observation)
}

fn verify_observation(target: Target, observation: Observation) -> Result<(), String> {
    let (host, packages) = match observation {
        Observation::Observed { host, packages } => (host, packages),
        Observation::Unavailable { error } => {
            return Err(format!(
                "Cannot check the Development Host before launch: {error}"
            ));
        }
    };
    if !host.architecture_matches {
        return Err(format!(
            "The candidate requires {} packages. This Host uses {}.",
            target.architecture(),
            host.dpkg_architecture
        ));
    }
    let (id, version, name) = match target {
        Target::RaspberryPi2B => ("raspbian", "13", "Raspberry Pi OS Trixie"),
        Target::JetsonOrinNano => ("ubuntu", "24.04", "Ubuntu 24.04"),
    };
    if host.os.id.as_deref() != Some(id) || host.os.version_id.as_deref() != Some(version) {
        let actual = host
            .os
            .pretty_name
            .or(host.os.id)
            .unwrap_or_else(|| "an unknown operating system".into());
        return Err(format!(
            "This candidate requires {name}. The Development Host reports {actual}."
        ));
    }
    let problems = packages
        .iter()
        .filter_map(|package| {
            let reason = match package.status {
                PackageStatus::Installed => return None,
                PackageStatus::Missing => "missing",
                PackageStatus::WrongVersion => "wrong version",
                PackageStatus::WrongArchitecture => "wrong architecture",
            };
            Some(format!("{} ({reason})", package.requirement))
        })
        .collect::<Vec<_>>();
    if !problems.is_empty() {
        return Err(format!(
            "Install matching runtime packages on the Development Host: {}.",
            problems.join(", ")
        ));
    }
    Ok(())
}

fn verify_launcher() -> Result<(), String> {
    let hint = "Install the updated Bubblewrap package from the Development Host's OS repository.";
    let metadata = fs::symlink_metadata(BWRAP)
        .map_err(|error| format!("Cannot open {BWRAP}: {error}. {hint}"))?;
    if !metadata.is_file()
        || metadata.uid() != 0
        || metadata.mode() & 0o6022 != 0
        || metadata.mode() & 0o111 == 0
    {
        return Err(format!(
            "Expected a root-owned regular launcher at {BWRAP} with standard package permissions. {hint}"
        ));
    }
    Ok(())
}

/// Run a fixed system executable in the same namespace as a hardware candidate.
pub(crate) fn verify_sandbox() -> Result<(), String> {
    verify_launcher()?;
    let mut command = namespace_command()?;
    let mut diagnostics = tempfile::tempfile().map_err(|error| error.to_string())?;
    let stderr = diagnostics.try_clone().map_err(|error| error.to_string())?;
    command
        .args(["--ro-bind", "/usr/bin/true", PROGRAM])
        .args(["--remount-ro", "/", "--", PROGRAM])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::from(stderr));
    close_inherited_descriptors(&mut command);
    let mut child = command
        .spawn()
        .map_err(|error| format!("Cannot start the hardware sandbox probe: {error}"))?;
    match crate::probe::wait(&mut child, Instant::now() + SANDBOX_PROBE_LIMIT) {
        Ok(status) if status.success() => Ok(()),
        Ok(status) => {
            let detail = diagnostics
                .rewind()
                .and_then(|()| crate::probe::read_bounded(diagnostics, STDERR_LIMIT))
                .ok()
                .and_then(|bytes| diagnostic_line(&bytes))
                .unwrap_or_else(|| format!("Bubblewrap exited with {status}."));
            Err(format!(
                "The Development Host cannot create the hardware sandbox. {detail}"
            ))
        }
        Err(error) => {
            let _ = child.kill();
            let _ = child.wait();
            Err(format!(
                "The Development Host's hardware sandbox probe failed: {error}"
            ))
        }
    }
}

fn namespace_command() -> Result<Command, String> {
    let mut command = Command::new(BWRAP);
    command.env_clear().args([
        "--unshare-all",
        "--unshare-user",
        "--disable-userns",
        "--cap-drop",
        "ALL",
        "--new-session",
        "--die-with-parent",
        "--clearenv",
        "--chdir",
        "/",
        "--dev",
        "/dev",
        "--remount-ro",
        "/dev",
        "--ro-bind",
        "/usr/lib",
        "/usr/lib",
        "--ro-bind-try",
        "/etc/ld.so.cache",
        "/etc/ld.so.cache",
    ]);
    let libraries = Path::new("/lib");
    if libraries
        .canonicalize()
        .map_err(|error| format!("Cannot resolve system runtime libraries at /lib: {error}"))?
        == Path::new("/usr/lib")
    {
        command.args(["--symlink", "/usr/lib", "/lib"]);
    } else {
        command.args(["--ro-bind", "/lib", "/lib"]);
    }
    Ok(command)
}

fn confined_command(application: &Path, socket: &Path) -> Result<Command, String> {
    let mut command = namespace_command()?;
    command
        .arg("--ro-bind")
        .arg(application)
        .arg(PROGRAM)
        .arg("--ro-bind")
        .arg(socket)
        .arg(RESOURCE_SOCKET)
        .args([
            "--setenv",
            SOCKET,
            RESOURCE_SOCKET,
            "--remount-ro",
            "/",
            "--",
            PROGRAM,
        ]);
    close_inherited_descriptors(&mut command);
    Ok(command)
}

#[allow(unsafe_code)]
fn close_inherited_descriptors(command: &mut Command) {
    // SAFETY: In the child this hook only marks existing descriptors close-on-exec
    // and reads errno on failure. The spawn error pipe remains usable until exec.
    unsafe {
        command.pre_exec(|| {
            let result = libc::syscall(
                libc::SYS_close_range,
                3 as libc::c_uint,
                libc::c_uint::MAX,
                libc::CLOSE_RANGE_CLOEXEC,
            );
            if result == 0 {
                Ok(())
            } else {
                Err(io::Error::last_os_error())
            }
        });
    }
}

fn accept(listener: &UnixListener) -> Result<UnixStream, String> {
    listener
        .set_nonblocking(true)
        .map_err(|error| error.to_string())?;
    let deadline = Instant::now() + CONNECTION_LIMIT;
    let mut fds = [PollFd::new(listener, PollFlags::IN)];
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err("The confined application did not connect to its resource endpoint. Check that the Linux kernel allows Bubblewrap user namespaces.".into());
        }
        let timeout = Timespec {
            tv_sec: remaining.as_secs() as _,
            tv_nsec: remaining.subsec_nanos().into(),
        };
        match poll(&mut fds, Some(&timeout)) {
            Ok(0) | Err(rustix::io::Errno::INTR) => continue,
            Ok(_) => {}
            Err(error) => {
                return Err(format!(
                    "Cannot wait for the confined resource connection: {error}"
                ));
            }
        }
        let (socket, _) = match listener.accept() {
            Ok(peer) => peer,
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::Interrupted | io::ErrorKind::WouldBlock
                ) =>
            {
                continue;
            }
            Err(error) => {
                return Err(format!(
                    "Cannot accept the confined resource connection: {error}"
                ));
            }
        };
        let peer = socket_peercred(&socket)
            .map_err(|error| format!("Cannot verify the resource peer: {error}"))?;
        // The socket lives in a service-owned 0700 directory and is mounted only in this sandbox.
        if peer.uid != geteuid() {
            return Err(
                "The resource connection does not belong to the Development Host account.".into(),
            );
        }
        return Ok(socket);
    }
}

struct Capture {
    bytes: Arc<Mutex<Vec<u8>>>,
    drained: mpsc::Receiver<()>,
}

impl Capture {
    fn start() -> io::Result<(UnixStream, Self)> {
        let (mut reader, writer) = UnixStream::pair()?;
        let bytes = Arc::new(Mutex::new(Vec::new()));
        let output = Arc::clone(&bytes);
        let (finished, drained) = mpsc::channel();
        // Keep draining after the prefix fills so an application's stderr cannot block its callbacks.
        // The child owns the only writing endpoint; process retirement ends this reader.
        thread::Builder::new()
            .name("phoxal-startup-log".into())
            .spawn(move || {
                let mut buffer = [0; 1024];
                loop {
                    let size = match reader.read(&mut buffer) {
                        Ok(0) => break,
                        Ok(size) => size,
                        Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                        Err(_) => break,
                    };
                    if let Ok(mut output) = output.lock() {
                        let room = STDERR_LIMIT.saturating_sub(output.len());
                        output.extend_from_slice(&buffer[..size.min(room)]);
                    }
                }
                let _ = finished.send(());
            })?;
        Ok((writer, Self { bytes, drained }))
    }

    fn annotate(&self, mut error: String) -> String {
        let _ = self.drained.recv_timeout(STDERR_DRAIN_LIMIT);
        if let Ok(prefix) = self.bytes.lock()
            && let Some(message) = diagnostic_line(&prefix)
        {
            error.push_str(" Startup diagnostic: ");
            error.push_str(&message);
        }
        error
    }
}

fn diagnostic_line(bytes: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(bytes);
    let line = text.lines().find(|line| !line.trim().is_empty())?;
    Some(
        line.chars()
            .filter(|ch| !ch.is_control())
            .take(512)
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Inventory, evaluate};

    #[test]
    fn admission_reuses_the_same_private_lock_after_stop() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("lock");
        let owned = acquire_admission(&path).unwrap();
        assert!(
            acquire_admission(&path)
                .unwrap_err()
                .contains("already has a hardware candidate")
        );
        drop(owned);
        assert!(acquire_admission(&path).is_ok());
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(
            acquire_admission(&path)
                .unwrap_err()
                .contains("private file")
        );
    }

    #[test]
    fn execution_checks_os_release_and_reports_exact_package_mismatches() {
        let target = Target::JetsonOrinNano;
        let request = Request::new(target, ["libgpio=2.0"]).unwrap();
        let inspect = |os: &[u8], architecture: &[u8], packages: &[u8]| {
            let inventory = Inventory::from_probe(os, architecture, packages).unwrap();
            verify_observation(target, evaluate(&request, inventory).observation)
        };
        let ubuntu = b"ID=ubuntu\nVERSION_ID=24.04\n";
        assert!(inspect(ubuntu, b"arm64\n", b"libgpio\t2.0\tarm64\tinstalled\tok\n").is_ok());
        assert!(
            inspect(ubuntu, b"armhf\n", b"")
                .unwrap_err()
                .contains("requires arm64")
        );
        assert!(
            inspect(ubuntu, b"arm64\n", b"libgpio\t1.0\tarm64\tinstalled\tok\n")
                .unwrap_err()
                .contains("libgpio=2.0 (wrong version)")
        );
        assert!(
            inspect(b"ID=ubuntu\nVERSION_ID=22.04\n", b"arm64\n", b"")
                .unwrap_err()
                .contains("requires Ubuntu 24.04")
        );
        assert!(
            verify_observation(
                target,
                Observation::Unavailable {
                    error: "inventory unavailable".into()
                }
            )
            .unwrap_err()
            .contains("inventory unavailable")
        );
    }
}
