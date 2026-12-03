//! Supervise the STEP geometry worker with platform-specific process budgets.
use std::{
    fs::File,
    io::{self, Read},
    path::Path,
    process::{Child, Command, ExitStatus, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};

const MIB: u64 = 1024 * 1024;
const MEMORY_LIMIT: u64 = 512 * MIB;
const FILE_LIMIT: u64 = crate::imported::MAX_SOURCE_BYTES as u64;
const POLL_INTERVAL: Duration = Duration::from_millis(20);

/// Run one STEP worker operation in a caller-owned scratch directory.
///
/// A failed operation terminates and reaps the worker before returning.
/// The caller owns the scratch directory and admits outputs only after success.
pub fn run(
    command: Command,
    directory: &Path,
    timeout: Duration,
    cancel: &AtomicBool,
) -> Result<(), String> {
    supervise(
        command,
        directory,
        timeout,
        cancel,
        MEMORY_LIMIT,
        FILE_LIMIT,
    )
}

fn supervise(
    mut command: Command,
    directory: &Path,
    timeout: Duration,
    cancel: &AtomicBool,
    memory_limit: u64,
    _file_limit: u64,
) -> Result<(), String> {
    if cancel.load(Ordering::Acquire) {
        return Err("STEP operation cancelled".into());
    }
    let log = directory.join("import.log");
    let log_file = File::create(&log).map_err(|error| error.to_string())?;
    #[cfg(unix)]
    configure_unix(&mut command, memory_limit, _file_limit);
    let started = Instant::now();
    let mut child = command
        .current_dir(directory)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(log_file)
        .spawn()
        .map_err(|error| format!("Could not start the STEP importer: {error}"))?;
    let status = match wait(&mut child, started, timeout, cancel, memory_limit) {
        Ok(status) => status,
        Err(reason) => {
            terminate(&mut child);
            return Err(reason);
        }
    };
    if status.success() {
        return Ok(());
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt as _;
        if status.signal() == Some(nix::libc::SIGXFSZ) {
            return Err(format!(
                "STEP worker exceeded its {} MiB per-file output budget",
                _file_limit / MIB
            ));
        }
    }
    let mut detail = Vec::new();
    if let Ok(log) = File::open(log) {
        let _ = log.take(4096).read_to_end(&mut detail);
    }
    Err(format!(
        "Could not prepare STEP geometry ({status}). {}",
        String::from_utf8_lossy(&detail).trim(),
    ))
}

fn wait(
    child: &mut Child,
    started: Instant,
    timeout: Duration,
    cancel: &AtomicBool,
    memory_limit: u64,
) -> Result<ExitStatus, String> {
    loop {
        if cancel.load(Ordering::Acquire) {
            return Err("STEP operation cancelled".into());
        }
        let remaining = timeout.saturating_sub(started.elapsed());
        if remaining.is_zero() {
            return Err(format!(
                "STEP operation exceeded {:.3} seconds",
                timeout.as_secs_f64()
            ));
        }
        if memory_footprint(child.id())
            .map_err(|error| format!("Could not measure the STEP worker memory: {error}"))?
            .is_some_and(|bytes| bytes > memory_limit)
        {
            return Err(format!(
                "STEP worker exceeded its {} MiB memory budget",
                memory_limit / MIB
            ));
        }
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status),
            Ok(None) => thread::sleep(POLL_INTERVAL.min(remaining)),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(format!("Could not wait for the STEP importer: {error}")),
        }
    }
}

fn terminate(child: &mut Child) {
    #[cfg(unix)]
    {
        use nix::{
            sys::signal::{self, Signal},
            unistd::Pid,
        };
        let _ = signal::killpg(Pid::from_raw(child.id() as i32), Signal::SIGKILL);
    }
    let _ = child.kill();
    let _ = child.wait();
}

#[cfg(unix)]
fn configure_unix(command: &mut Command, memory_limit: u64, file_limit: u64) {
    use nix::sys::resource::{Resource, getrlimit, rlim_t, setrlimit};
    use std::os::unix::process::CommandExt as _;

    fn lower(resource: Resource, limit: rlim_t) -> Result<(), nix::errno::Errno> {
        let (soft, hard) = getrlimit(resource)?;
        setrlimit(resource, soft.min(limit), hard.min(limit))
    }

    command.process_group(0);
    // Only getrlimit and setrlimit, plus conversion of their numeric errno, run
    // between fork and exec. No allocation, locks, or Studio code is called.
    #[allow(unsafe_code)]
    unsafe {
        command.pre_exec(move || {
            lower(Resource::RLIMIT_CORE, 0)?;
            lower(Resource::RLIMIT_FSIZE, file_limit as rlim_t)?;
            if cfg!(target_os = "linux") {
                lower(Resource::RLIMIT_AS, memory_limit as rlim_t)?;
            }
            Ok(())
        });
    }
}

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
fn memory_footprint(pid: u32) -> io::Result<Option<u64>> {
    use nix::libc;
    let mut report = std::mem::MaybeUninit::<libc::rusage_info_v4>::uninit();
    // libproc fills the V4 buffer for this PID when the call succeeds.
    let result = unsafe {
        libc::proc_pid_rusage(
            pid as libc::pid_t,
            libc::RUSAGE_INFO_V4,
            report.as_mut_ptr().cast(),
        )
    };
    if result != 0 {
        let error = io::Error::last_os_error();
        return if error.raw_os_error() == Some(libc::ESRCH) {
            // The child exited between observations. Its status still needs reaping.
            Ok(None)
        } else {
            Err(error)
        };
    }
    let report = unsafe { report.assume_init() };
    Ok(Some(
        report
            .ri_phys_footprint
            .max(report.ri_lifetime_max_phys_footprint),
    ))
}

#[cfg(not(target_os = "macos"))]
fn memory_footprint(_: u32) -> io::Result<Option<u64>> {
    Ok(None)
}

#[cfg(all(test, any(target_os = "macos", target_os = "linux")))]
mod tests {
    use super::*;
    use nix::{
        errno::Errno,
        sys::wait::{self, WaitPidFlag},
        unistd::Pid,
    };
    use std::io::Write as _;

    const TEST_MEMORY: u64 = 128 * MIB;
    const TEST_FILE: u64 = MIB;

    fn fixture(mode: &str) -> Command {
        let mut command = Command::new(std::env::current_exe().unwrap());
        command
            .args([
                "--exact",
                "step_worker::tests::worker_fixture",
                "--nocapture",
            ])
            .env("PHOXAL_STEP_WORKER_FIXTURE", mode);
        command
    }

    #[test]
    fn worker_fixture() {
        let Ok(mode) = std::env::var("PHOXAL_STEP_WORKER_FIXTURE") else {
            return;
        };
        std::fs::write("pid", std::process::id().to_string()).unwrap();
        match mode.as_str() {
            "wait" => thread::sleep(Duration::from_secs(10)),
            "crash" => std::process::abort(),
            "file" => {
                let mut output = File::create("model.glb").unwrap();
                for _ in 0..1024 {
                    output.write_all(&[11; 4096]).unwrap();
                }
            }
            "memory" => {
                let mut blocks = Vec::new();
                for value in 0..64 {
                    let mut block = Vec::new();
                    if block.try_reserve_exact(8 * MIB as usize).is_err() {
                        writeln!(io::stderr(), "Allocation refused by the worker limit").unwrap();
                        std::process::exit(42);
                    }
                    block.resize(8 * MIB as usize, value);
                    blocks.push(block);
                    std::hint::black_box(&blocks);
                    thread::sleep(Duration::from_millis(10));
                }
            }
            "valid" => std::fs::write("model.glb", b"next operation").unwrap(),
            #[cfg(target_os = "linux")]
            "limits" => {
                use nix::sys::resource::{Resource, getrlimit};
                let limits = [
                    Resource::RLIMIT_AS,
                    Resource::RLIMIT_FSIZE,
                    Resource::RLIMIT_CORE,
                ]
                .map(|resource| getrlimit(resource).unwrap().0);
                std::fs::write(
                    "limits",
                    format!("{} {} {}", limits[0], limits[1], limits[2]),
                )
                .unwrap();
            }
            _ => panic!("unexpected fixture mode"),
        }
    }

    fn require_reaped(directory: &Path) {
        let pid = std::fs::read_to_string(directory.join("pid"))
            .unwrap()
            .parse()
            .unwrap();
        assert_eq!(
            wait::waitpid(Pid::from_raw(pid), Some(WaitPidFlag::WNOHANG)),
            Err(Errno::ECHILD)
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn applies_production_limits_before_exec() {
        use nix::sys::resource::{Resource, getrlimit};

        let directory = tempfile::tempdir().unwrap();
        let path = directory.path();
        let inherited_address_space = getrlimit(Resource::RLIMIT_AS).unwrap().0;
        let inherited_file_size = getrlimit(Resource::RLIMIT_FSIZE).unwrap().0;
        run(
            fixture("limits"),
            path,
            Duration::from_secs(5),
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(
            std::fs::read_to_string(path.join("limits")).unwrap(),
            format!(
                "{} {} 0",
                inherited_address_space.min(MEMORY_LIMIT),
                inherited_file_size.min(FILE_LIMIT),
            )
        );
        require_reaped(path);
    }

    #[test]
    fn rejects_memory_and_file_overruns_and_reaps_the_worker() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path();
        let cancel = AtomicBool::new(false);
        let run = |mode| {
            supervise(
                fixture(mode),
                path,
                Duration::from_secs(5),
                &cancel,
                TEST_MEMORY,
                TEST_FILE,
            )
        };
        let memory_error = run("memory").unwrap_err();
        if cfg!(target_os = "macos") {
            assert!(
                memory_error.contains("128 MiB memory budget"),
                "{memory_error}"
            );
        } else {
            assert!(
                memory_error.contains("Allocation refused by the worker limit"),
                "{memory_error}"
            );
        }
        require_reaped(path);

        let file_error = run("file").unwrap_err();
        assert!(
            file_error.contains("1 MiB per-file output budget"),
            "{file_error}"
        );
        require_reaped(path);
        assert_eq!(
            std::fs::metadata(path.join("model.glb")).unwrap().len(),
            TEST_FILE
        );

        run("valid").unwrap();
        assert_eq!(
            std::fs::read(path.join("model.glb")).unwrap(),
            b"next operation"
        );
    }

    #[test]
    fn reports_crash_timeout_and_cancellation_without_leaving_a_worker() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path();
        let cancel = AtomicBool::new(false);
        let run = |mode, timeout| {
            supervise(
                fixture(mode),
                path,
                timeout,
                &cancel,
                TEST_MEMORY,
                TEST_FILE,
            )
        };
        let crash = run("crash", Duration::from_secs(5)).unwrap_err();
        assert!(crash.contains("Could not prepare STEP geometry"), "{crash}");
        require_reaped(path);
        std::fs::remove_file(path.join("pid")).unwrap();

        let timeout = run("wait", Duration::from_secs(1)).unwrap_err();
        assert!(timeout.contains("exceeded 1.000 seconds"), "{timeout}");
        require_reaped(path);
        std::fs::remove_file(path.join("pid")).unwrap();

        thread::scope(|scope| {
            scope.spawn(|| {
                let deadline = Instant::now() + Duration::from_secs(3);
                while !path.join("pid").is_file() && Instant::now() < deadline {
                    thread::sleep(Duration::from_millis(10));
                }
                cancel.store(true, Ordering::Release);
            });
            let error = run("wait", Duration::from_secs(5)).unwrap_err();
            assert_eq!(error, "STEP operation cancelled");
        });
        require_reaped(path);
    }
}
