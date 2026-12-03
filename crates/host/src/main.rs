//! Local inspection, candidate staging and timed hardware tests on a Development Host.
use std::{
    ffi::OsStr,
    fs::File,
    io::{self, Read as _, Write as _},
    path::Path,
    process::ExitCode,
};

use phoxal_host::{
    Observation, REQUEST_LIMIT, Request, gpio_inventory, gpio_review, inspect_local,
    serial_inventory, serial_review, usb_inventory,
};
#[cfg(target_os = "linux")]
use phoxal_host::{management::HostEnvironment, usb_bindings};
use serde::Serialize;

const USAGE: &str = "Usage:
  phoxal-host inspect < request.json
  phoxal-host gpio inventory
  phoxal-host gpio review <requirements.json> <bindings.json>
  phoxal-host serial inventory
  phoxal-host serial review <requirements.json> <bindings.json>
  phoxal-host serial check-access <requirements.json> <bindings.json> --allow-open
  phoxal-host usb inventory
  phoxal-host usb review <selection.json>
  phoxal-host usb check-access <selection.json> --allow-open
  phoxal-host candidate stage <candidate-directory> <private-host-store>
  phoxal-host candidate inspect <private-host-store> <candidate-id>
  phoxal-host candidate prepare <private-host-store> <candidate-id> [--gpio-bindings <file>] [--serial-bindings <file>] [--usb-bindings <file>]
  phoxal-host candidate run <private-host-store> <candidate-id> [--gpio-bindings <file>] [--serial-bindings <file>] [--usb-bindings <file>] --activate-for-ms <duration>
  phoxal-host enrollment offer <private-host-state> <dns-name-or-ip> <invitation.json>
  phoxal-host enrollment request <private-workstation-state> <invitation.json> <request.json> --verify-host <fingerprint>
  phoxal-host enrollment approve <private-host-state> <request.json> --verify-workstation <fingerprint>
  phoxal-host enrollment status <private-enrollment-state>
  phoxal-host enrollment reset-workstations <private-host-state>
  phoxal-host service serve <private-host-state> <private-host-store> <listen-ip:port> [--no-discovery] [--environment <physical|emulated>] [--gpio-bindings <file>] [--serial-bindings <file>] [--usb-bindings <file>]
  phoxal-host service discover
  phoxal-host service inspect <private-workstation-state> <host-ip:port>
  phoxal-host service stage <private-workstation-state> <host-ip:port> <candidate-directory>
  phoxal-host service check-packages <private-workstation-state> <host-ip:port> <candidate-directory>

inspect         Check installed Linux packages for the selected target.
gpio inventory  List local GPIO chips, line offsets, names and usage.
gpio review     Check local selections against the saved System and current lines.
                The review leaves all lines unclaimed.
serial inventory  List serial devices by stable identity or physical port.
serial review     Match each saved RS485 bus to one explicit device without opening it.
serial check-access  Temporarily claim all selected ports without exchanging data.
                     Opening a port can change modem control signals.
usb inventory      List USB connector locations and cached device descriptors.
usb review         Match one USB device against explicit identities without opening it.
usb check-access   Verify and temporarily reserve the matched Linux USB device.
                   The check sends no USB transfers.
candidate stage    Verify and store a hardware candidate by its digest.
                   Staging leaves the application inactive.
candidate inspect  Check installed packages for a verified staged candidate.
candidate prepare  Initialize a verified candidate in the Linux sandbox, then stop.
                   Device I/O stays disabled and all reservations are released.
candidate run      Authorize device I/O for a timed hardware test. Ctrl-C stops the test.
enrollment         Exchange public files and compare fingerprints at both computers.
                   Private keys stay in the local enrollment directories.
service serve      Listen for enrolled workstations and advertise on the local network.
service discover   List Development Host addresses advertised on the local network.
service inspect    Verify the enrolled Host and display its declared environment and platform.
service stage      Transfer and verify an inactive hardware candidate on the enrolled Host.
service check-packages  Check installed packages for the exact staged candidate.";

fn main() -> ExitCode {
    let arguments: Vec<_> = std::env::args_os().skip(1).collect();
    if arguments
        .last()
        .is_some_and(|arg| arg == "-h" || arg == "--help")
    {
        return match writeln!(io::stdout().lock(), "{USAGE}") {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => diagnostic(&error.to_string(), ExitCode::FAILURE),
        };
    }
    let result = match arguments.as_slice() {
        [group, ..] if group == "enrollment" => enrollment(&arguments[1..]),
        [group, ..] if group == "service" => service(&arguments[1..]),
        [command] if command == "inspect" => packages(),
        [group, command] if group == "gpio" && command == "inventory" => gpio_inventory::inspect()
            .and_then(|chips| {
                #[derive(Serialize)]
                struct Inventory {
                    schema: u32,
                    chips: Vec<gpio_inventory::Chip>,
                }
                write_json(&Inventory { schema: 1, chips })
            }),
        [group, command, request, bindings] if group == "gpio" && command == "review" => {
            review(request, bindings)
        }
        [group, command] if group == "serial" && command == "inventory" => {
            #[derive(Serialize)]
            struct Inventory {
                schema: u32,
                devices: Vec<serial_inventory::Device>,
            }
            serial_inventory::inspect()
                .and_then(|devices| write_json(&Inventory { schema: 1, devices }))
        }
        [group, command, request, bindings] if group == "serial" && command == "review" => {
            review_serial(request, bindings, false)
        }
        [group, command, request, bindings, allow]
            if group == "serial" && command == "check-access" && allow == "--allow-open" =>
        {
            review_serial(request, bindings, true)
        }
        [group, command] if group == "usb" && command == "inventory" => usb_inventory::inspect()
            .and_then(|devices| write_json(&serde_json::json!({"schema": 1, "devices": devices}))),
        [group, command, selection] if group == "usb" && command == "review" => {
            review_usb(selection)
        }
        [group, command, selection, allow]
            if group == "usb" && command == "check-access" && allow == "--allow-open" =>
        {
            check_usb_access(selection)
        }
        [group, command, candidate, store] if group == "candidate" && command == "stage" => {
            stage(candidate, store)
        }
        [group, command, store, candidate] if group == "candidate" && command == "inspect" => {
            inspect_candidate(store, candidate)
        }
        [group, command, store, candidate, bindings @ ..]
            if group == "candidate" && command == "prepare" =>
        {
            prepare_candidate(store, candidate, bindings)
        }
        [
            group,
            command,
            store,
            candidate,
            bindings @ ..,
            activate,
            duration,
        ] if group == "candidate" && command == "run" && activate == "--activate-for-ms" => {
            run_candidate(store, candidate, bindings, duration)
        }
        _ => return diagnostic(USAGE, ExitCode::from(2)),
    };
    result.unwrap_or_else(|error| diagnostic(&error, ExitCode::FAILURE))
}

fn service(arguments: &[std::ffi::OsString]) -> Result<ExitCode, String> {
    #[cfg(unix)]
    {
        if let Ok(filter) = tracing_subscriber::EnvFilter::try_from_default_env() {
            let _ = tracing_subscriber::fmt()
                .with_env_filter(filter)
                .with_writer(io::stderr)
                .try_init();
        }
        use phoxal_host::management;

        match arguments {
            [command] if command == "discover" => write_json(&management::discovery::browse(
                &std::sync::atomic::AtomicBool::new(false),
            )?),
            [command, state, address] if command == "inspect" => {
                let address = service_address(address)?;
                let runtime = management::runtime()?;
                write_json(&runtime.block_on(management::inspect(Path::new(state), address))?)
            }
            [command, state, address, candidate] if command == "stage" => {
                let address = service_address(address)?;
                let runtime = management::runtime()?;
                write_json(&runtime.block_on(management::stage(
                    Path::new(state),
                    address,
                    Path::new(candidate),
                ))?)
            }
            [command, state, address, candidate] if command == "check-packages" => {
                let address = service_address(address)?;
                let runtime = management::runtime()?;
                let report = runtime.block_on(management::check_packages(
                    Path::new(state),
                    address,
                    Path::new(candidate),
                ))?;
                write_package_check(&report)
            }
            [command, state, store, address, options @ ..] if command == "serve" => {
                #[cfg(target_os = "linux")]
                {
                    let options = service_options(options)?;
                    let address = service_address(address)?;
                    let runtime = management::runtime()?;
                    runtime.block_on(serve_host(
                        Path::new(state),
                        Path::new(store),
                        address,
                        options,
                    ))
                }
                #[cfg(not(target_os = "linux"))]
                {
                    let _ = (state, store, address, options);
                    Err("The Development Host service runs on Linux.".into())
                }
            }
            _ => Ok(diagnostic(USAGE, ExitCode::from(2))),
        }
    }
    #[cfg(not(unix))]
    {
        let _ = arguments;
        Err("Development Host connections are available on macOS and Linux.".into())
    }
}

#[cfg(unix)]
fn service_address(value: &OsStr) -> Result<std::net::SocketAddr, String> {
    value
        .to_str()
        .and_then(|address| address.parse().ok())
        .ok_or_else(|| "Enter an IP address with a port, such as 192.0.2.10:7447.".into())
}

#[cfg(target_os = "linux")]
async fn serve_host(
    state: &Path,
    store: &Path,
    address: std::net::SocketAddr,
    options: ServiceOptions<'_>,
) -> Result<ExitCode, String> {
    let mut server = phoxal_host::management::Server::bind(
        state,
        store,
        address,
        options.environment,
        options.bindings.gpio,
        options.bindings.serial,
        options.bindings.usb,
    )
    .await?;
    if options.discovery
        && let Err(error) = server.advertise()
    {
        let _ = writeln!(
            io::stderr().lock(),
            "{error} Use the Host address to connect."
        );
    }
    let (stopping, mut stopped) = tokio::sync::watch::channel(false);
    ctrlc::set_handler(move || {
        let _ = stopping.send(true);
    })
    .map_err(|error| {
        format!("Cannot install the Development Host service Stop handler: {error}")
    })?;
    write_json(
        &serde_json::json!({"schema": 1, "status": "listening", "address": server.local_addr()?}),
    )?;
    server
        .run(async move {
            let _ = stopped.changed().await;
        })
        .await?;
    Ok(ExitCode::SUCCESS)
}

fn enrollment(arguments: &[std::ffi::OsString]) -> Result<ExitCode, String> {
    #[cfg(unix)]
    {
        use phoxal_host::enrollment;

        let status = match arguments {
            [command, state, name, output] if command == "offer" => {
                let name = name
                    .to_str()
                    .ok_or("Enter a UTF-8 DNS name or IP address.")?;
                enrollment::offer(Path::new(state), name, Path::new(output))?
            }
            [command, state, invite, output, verify, fingerprint]
                if command == "request" && verify == "--verify-host" =>
            {
                let fingerprint = fingerprint
                    .to_str()
                    .ok_or("Enter the Host's SHA-256 fingerprint.")?;
                enrollment::request(
                    Path::new(state),
                    Path::new(invite),
                    fingerprint,
                    Path::new(output),
                )?
            }
            [command, state, request, verify, fingerprint]
                if command == "approve" && verify == "--verify-workstation" =>
            {
                let fingerprint = fingerprint
                    .to_str()
                    .ok_or("Enter the workstation's SHA-256 fingerprint.")?;
                enrollment::approve(Path::new(state), Path::new(request), fingerprint)?
            }
            [command, state] if command == "status" => enrollment::status(Path::new(state))?,
            [command, state] if command == "reset-workstations" => {
                enrollment::reset(Path::new(state))?
            }
            _ => return Ok(diagnostic(USAGE, ExitCode::from(2))),
        };
        write_json(&status)
    }
    #[cfg(not(unix))]
    {
        let _ = arguments;
        Err("Development Host enrollment is available on macOS and Linux.".into())
    }
}

fn diagnostic(message: &str, status: ExitCode) -> ExitCode {
    let _ = writeln!(io::stderr().lock(), "{message}");
    status
}

fn packages() -> Result<ExitCode, String> {
    let mut bytes = Vec::new();
    io::stdin()
        .lock()
        .take(REQUEST_LIMIT as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| format!("Could not read package inspection request: {error}"))?;
    let request = match Request::from_json(&bytes) {
        Ok(request) => request,
        Err(error) => return Ok(diagnostic(&error, ExitCode::from(2))),
    };
    let report = inspect_local(&request);
    let mut output = io::stdout().lock();
    output
        .write_all(&report.to_json()?)
        .and_then(|_| writeln!(output))
        .and_then(|_| output.flush())
        .map_err(|error| format!("Could not write package inspection report: {error}"))?;
    Ok(
        if matches!(report.observation, Observation::Unavailable { .. }) {
            ExitCode::FAILURE
        } else {
            ExitCode::SUCCESS
        },
    )
}

fn stage(candidate: &OsStr, store: &OsStr) -> Result<ExitCode, String> {
    #[cfg(target_os = "linux")]
    {
        let receipt = phoxal_host::candidate::stage(Path::new(candidate), Path::new(store))?;
        write_json(&receipt)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (candidate, store);
        Err("Hardware candidate staging is available on Linux development Hosts.".into())
    }
}

fn inspect_candidate(store: &OsStr, candidate: &OsStr) -> Result<ExitCode, String> {
    #[cfg(target_os = "linux")]
    {
        let candidate = candidate
            .to_str()
            .ok_or("Choose a UTF-8 candidate identity.")?;
        let report = phoxal_host::candidate::inspect_packages(Path::new(store), candidate)?;
        write_package_check(&report)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (store, candidate);
        Err("Staged candidate inspection is available on Linux development Hosts.".into())
    }
}

#[cfg(unix)]
fn write_package_check(
    report: &phoxal_host::candidate::PackageInspection,
) -> Result<ExitCode, String> {
    write_json(report)?;
    Ok(if report.packages_match {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

fn review(requirements: &OsStr, bindings: &OsStr) -> Result<ExitCode, String> {
    let request = read_json(Path::new(requirements), gpio_review::Request::from_json)?;
    let bindings = read_json(Path::new(bindings), gpio_review::Bindings::from_json)?;
    let chips = gpio_inventory::inspect()?;
    write_json(&gpio_review::review(&request, &bindings, &chips)?)
}

fn review_serial(
    requirements: &OsStr,
    bindings: &OsStr,
    allow_open: bool,
) -> Result<ExitCode, String> {
    let request = read_json(Path::new(requirements), serial_review::Request::from_json)?;
    let bindings = read_json(Path::new(bindings), serial_review::Bindings::from_json)?;
    if allow_open {
        return write_json(&serial_review::check_access(&request, &bindings)?);
    }
    let devices = serial_inventory::inspect()?;
    write_json(&serial_review::review(&request, &bindings, &devices)?)
}

fn prepare_candidate(
    store: &OsStr,
    candidate: &OsStr,
    bindings: &[std::ffi::OsString],
) -> Result<ExitCode, String> {
    #[cfg(target_os = "linux")]
    {
        let (candidate, mut application) = local_candidate(store, candidate, bindings)?;
        application.stop().require_clean()?;
        #[derive(Serialize)]
        struct Prepared<'a> {
            schema: u32,
            candidate: &'a str,
            status: &'static str,
            slots_initialized: usize,
            resources_activated: bool,
        }
        write_json(&Prepared {
            schema: 1,
            candidate,
            status: "cold_initialization_verified",
            slots_initialized: application.slots().len(),
            resources_activated: false,
        })
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (store, candidate, bindings);
        Err("Hardware candidate preparation is available on Linux Development Hosts.".into())
    }
}

fn run_candidate(
    store: &OsStr,
    candidate: &OsStr,
    bindings: &[std::ffi::OsString],
    duration: &OsStr,
) -> Result<ExitCode, String> {
    #[cfg(target_os = "linux")]
    {
        use std::sync::{
            Arc, OnceLock,
            atomic::{AtomicBool, Ordering},
        };

        let milliseconds = duration
            .to_str()
            .and_then(|value| value.parse::<u64>().ok())
            .filter(|&value| value != 0 && value <= u64::MAX / 1_000_000)
            .ok_or("Enter a positive duration in milliseconds for --activate-for-ms.")?;
        let stopping = Arc::new((
            AtomicBool::new(false),
            OnceLock::<phoxal_host::execution::Interrupt>::new(),
        ));
        let signal = Arc::clone(&stopping);
        ctrlc::set_handler(move || {
            signal.0.store(true, Ordering::SeqCst);
            if let Some(stop) = signal.1.get() {
                stop.stop();
            }
        })
        .map_err(|error| format!("Cannot install the hardware test Stop handler: {error}"))?;
        let (candidate, application) = local_candidate(store, candidate, bindings)?;
        stopping
            .1
            .set(application.interrupt_handle()?)
            .map_err(|_| "The hardware test Stop channel is already installed.")?;
        if stopping.0.load(Ordering::SeqCst)
            && let Some(stop) = stopping.1.get()
        {
            stop.stop();
        }
        writeln!(
            io::stderr().lock(),
            "Press Ctrl-C to stop the hardware test."
        )
        .map_err(|error| format!("Cannot show the hardware test controls: {error}"))?;
        let report = application.run_for(std::time::Duration::from_millis(milliseconds))?;
        #[derive(Serialize)]
        struct Stopped<'a> {
            schema: u32,
            candidate: &'a str,
            status: &'static str,
            #[serde(flatten)]
            run: phoxal_host::execution::RunReport,
        }
        write_json(&Stopped {
            schema: 1,
            candidate,
            status: "stopped",
            run: report,
        })
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (store, candidate, bindings, duration);
        Err("Hardware tests are available on Linux Development Hosts.".into())
    }
}

#[cfg(target_os = "linux")]
fn local_candidate<'a>(
    store: &OsStr,
    candidate: &'a OsStr,
    bindings: &[std::ffi::OsString],
) -> Result<(&'a str, phoxal_host::execution::Application), String> {
    let candidate = candidate
        .to_str()
        .ok_or("Choose a UTF-8 candidate identity.")?;
    let paths = BindingPaths::parse(bindings)?;
    let bindings = phoxal_host::execution::Bindings {
        gpio: paths
            .gpio
            .map(|path| read_json(path, gpio_review::Bindings::from_json))
            .transpose()?,
        serial: paths
            .serial
            .map(|path| read_json(path, serial_review::Bindings::from_json))
            .transpose()?,
        usb: paths
            .usb
            .map(|path| {
                read_json_bounded(
                    path,
                    usb_bindings::INPUT_LIMIT,
                    usb_bindings::Bindings::from_json,
                )
            })
            .transpose()?,
    };
    let application = phoxal_host::execution::prepare_candidate(
        Path::new(store),
        candidate,
        bindings,
        std::num::NonZeroU64::MIN,
    )?;
    Ok((candidate, application))
}

#[cfg(target_os = "linux")]
#[derive(Default)]
struct BindingPaths<'a> {
    gpio: Option<&'a Path>,
    serial: Option<&'a Path>,
    usb: Option<&'a Path>,
}

#[cfg(target_os = "linux")]
impl<'a> BindingPaths<'a> {
    fn parse(options: &'a [std::ffi::OsString]) -> Result<Self, String> {
        let mut paths = Self::default();
        let mut rest = options;
        if let Some((first, tail)) = rest.split_first()
            && !first.as_encoded_bytes().starts_with(b"-")
        {
            paths.gpio = Some(Path::new(first));
            rest = tail;
        }
        while let [flag, file, remaining @ ..] = rest {
            paths.set(flag, file)?;
            rest = remaining;
        }
        if !rest.is_empty() {
            return Err("Choose a binding file path after each resource option.".into());
        }
        Ok(paths)
    }

    fn set(&mut self, flag: &OsStr, file: &'a OsStr) -> Result<(), String> {
        let binding = match flag.to_str() {
            Some("--gpio-bindings") => &mut self.gpio,
            Some("--serial-bindings") => &mut self.serial,
            Some("--usb-bindings") => &mut self.usb,
            _ => {
                return Err(format!(
                    "Unknown resource option ‘{}’.",
                    flag.to_string_lossy()
                ));
            }
        };
        if binding.is_some() {
            return Err(format!("Choose one file for {}.", flag.to_string_lossy()));
        }
        if file.as_encoded_bytes().starts_with(b"--") {
            return Err(format!(
                "Choose a binding file path after {}.",
                flag.to_string_lossy()
            ));
        }
        *binding = Some(Path::new(file));
        Ok(())
    }
}

#[cfg(target_os = "linux")]
struct ServiceOptions<'a> {
    bindings: BindingPaths<'a>,
    environment: HostEnvironment,
    discovery: bool,
}

#[cfg(target_os = "linux")]
fn service_options(mut options: &[std::ffi::OsString]) -> Result<ServiceOptions<'_>, String> {
    let mut result = ServiceOptions {
        bindings: BindingPaths::default(),
        environment: HostEnvironment::Unspecified,
        discovery: true,
    };
    while let Some((flag, rest)) = options.split_first() {
        if flag == "--no-discovery" {
            result.discovery = false;
            options = rest;
            continue;
        }
        let (value, rest) = rest
            .split_first()
            .ok_or_else(|| format!("Enter a value after {}.", flag.to_string_lossy()))?;
        if flag == "--environment" {
            if result.environment != HostEnvironment::Unspecified {
                return Err("Choose one Development Host environment.".into());
            }
            result.environment = match value.to_str() {
                Some("physical") => HostEnvironment::Physical,
                Some("emulated") => HostEnvironment::Emulated,
                _ => return Err("Choose physical or emulated after --environment.".into()),
            };
        } else {
            result.bindings.set(flag, value)?;
        }
        options = rest;
    }
    Ok(result)
}

fn review_usb(selection: &OsStr) -> Result<ExitCode, String> {
    let selection = read_json(Path::new(selection), usb_inventory::Selection::from_json)?;
    let devices = usb_inventory::inspect()?;
    let matched = selection.review(&devices)?;
    write_json(&serde_json::json!({"schema": 1, "match": matched}))
}

fn check_usb_access(selection: &OsStr) -> Result<ExitCode, String> {
    let selection = read_json(Path::new(selection), usb_inventory::Selection::from_json)?;
    let matched = selection.check_access()?;
    write_json(&serde_json::json!({"schema": 1, "status": "access_verified", "match": matched}))
}

fn read_json<T>(path: &Path, parse: impl FnOnce(&[u8]) -> Result<T, String>) -> Result<T, String> {
    read_json_bounded(path, gpio_review::INPUT_LIMIT, parse)
}

fn read_json_bounded<T>(
    path: &Path,
    limit: usize,
    parse: impl FnOnce(&[u8]) -> Result<T, String>,
) -> Result<T, String> {
    let read = || -> io::Result<Vec<u8>> {
        if !std::fs::metadata(path)?.is_file() {
            return Err(io::Error::other("choose a regular JSON file"));
        }
        let mut bytes = Vec::new();
        File::open(path)?
            .take(limit as u64 + 1)
            .read_to_end(&mut bytes)?;
        Ok(bytes)
    };
    read()
        .map_err(|error| error.to_string())
        .and_then(|bytes| parse(&bytes))
        .map_err(|error| format!("{}: {error}", path.display()))
}

fn write_json(value: &impl Serialize) -> Result<ExitCode, String> {
    let mut output = io::stdout().lock();
    serde_json::to_writer_pretty(&mut output, value).map_err(|error| error.to_string())?;
    writeln!(output)
        .and_then(|_| output.flush())
        .map_err(|error| error.to_string())?;
    Ok(ExitCode::SUCCESS)
}
