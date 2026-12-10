//! Authenticated preparation, observation, and stop for a development hardware test.

use std::{net::SocketAddr, path::Path, time::Duration};

use serde::{Deserialize, Serialize};

use super::{PAYLOAD_LIMIT, QUERY_LIMIT, SCHEMA, request_bytes, wire_error, with_session};
pub use crate::resources::protocol::{ControllerDelivery, ControllerPortKind};
pub use controller::{
    COMMAND_INPUT_LIMIT, CommandInput, CommandReceipt, ControllerCommand, supervise_with_commands,
};

mod controller;
mod report;
pub use report::{ReportHost, TestReport};

#[cfg(target_os = "linux")]
mod owner;
#[cfg(target_os = "linux")]
pub(super) use owner::Hardware;

pub(super) const PREPARE: &str = "phoxal/development-host/v1/hardware-prepare";
pub(super) const ACTIVATE: &str = "phoxal/development-host/v1/hardware-activate";
pub(super) const SUPERVISE: &str = "phoxal/development-host/v1/hardware-supervise";
pub(super) const RENEW: &str = "phoxal/development-host/v1/hardware-renew";
pub(super) const STATUS: &str = "phoxal/development-host/v1/hardware-status";
pub(super) const PORTS: &str = "phoxal/development-host/v1/controller-ports";
pub(super) const OBSERVE: &str = "phoxal/development-host/v1/controller-observe";
pub(super) const STOP: &str = "phoxal/development-host/v1/hardware-stop";

const RENEW_INTERVAL: Duration = Duration::from_millis(400);
const PORTS_REPLY_LIMIT: usize = crate::resources::protocol::MAX_REQUEST_BYTES;
const OBSERVE_REPLY_LIMIT: usize = 48 * 1024;
const EXECUTION_SCHEMA: u32 = 2;
const UNSUPPORTED_SCHEMA: &str = "Unsupported hardware test schema.";

fn operation_schema(key: &str) -> u32 {
    match key {
        // A test must only start when both ends understand its final execution report.
        PREPARE | ACTIVATE | SUPERVISE => EXECUTION_SCHEMA,
        _ => SCHEMA,
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct HardwareStatus {
    schema: u32,
    pub run: Option<HardwareRun>,
    pub can_control: bool,
    /// Time left in the active run when the Host took this snapshot.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remaining_ms: Option<u64>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ControllerCatalog {
    schema: u32,
    pub test: String,
    pub ports: Vec<PublicControllerPort>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PublicControllerPort {
    pub name: String,
    pub kind: ControllerPortKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delivery: Option<ControllerDelivery>,
    pub payload: serde_json::Value,
}

/// A read-only snapshot of one public Controller output from the selected test.
/// The payload represents the application's publication. Its port contract defines what it means.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ControllerObservation {
    pub(crate) schema: u32,
    pub test: String,
    pub port: String,
    pub kind: ControllerPortKind,
    pub live: bool,
    pub observed_at_ns: Option<u64>,
    /// Old events displaced by newer events on this port.
    pub evicted: u64,
    /// Transfers missed by the bounded capture path across this test's public outputs.
    pub capture_omitted: u64,
    /// The latest State or recent Events in publication order.
    pub samples: Vec<ControllerSample>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ControllerSample {
    pub sequence: u64,
    pub stamp: phoxal::port::Stamp,
    pub freshness: ControllerFreshness,
    pub payload: Box<serde_json::value::RawValue>,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ControllerFreshness {
    Fresh,
    Stale,
    Recorded,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ObservationRequest {
    schema: u32,
    id: String,
    port: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct HardwareRun {
    pub id: String,
    pub candidate: String,
    pub state: HardwareState,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "phase", rename_all = "snake_case", deny_unknown_fields)]
pub enum HardwareState {
    Preparing,
    Ready {
        slots_initialized: usize,
    },
    Activating {
        duration_ms: u64,
        authority: ExecutionAuthority,
    },
    Active {
        duration_ms: u64,
        authority: ExecutionAuthority,
    },
    Stopping,
    Stopped {
        reason: StopReason,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        execution: Option<Box<Execution>>,
    },
    Faulted {
        error: String,
    },
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ExecutionAuthority {
    Autonomous,
    Supervised,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StopReason {
    Requested,
    PreparationExpired,
    WorkstationRevoked,
    ServiceStopped,
    DurationElapsed,
    AuthorityExpired,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Execution {
    pub host: ReportHost,
    pub binding_digests: BindingDigests,
    pub authorized_duration_ms: u64,
    pub authority: ExecutionAuthority,
    pub slots_initialized: usize,
    pub completed_unix_seconds: i64,
    pub boundaries: u64,
    pub callbacks: u64,
    /// Number of DDSM115 stations that acknowledged a brake after their last motion request.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ddsm115_brake_acknowledgements: Option<usize>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct BindingDigests {
    #[serde(skip_serializing_if = "Option::is_none")]
    gpio: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    serial: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    usb: Option<String>,
}

impl BindingDigests {
    fn valid(&self) -> bool {
        [&self.gpio, &self.serial, &self.usb]
            .into_iter()
            .flatten()
            .all(|digest| valid_identifier(digest, 64))
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Operation {
    schema: u32,
    id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    duration_ms: Option<u64>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Renewal {
    schema: u32,
    id: String,
    token: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    command: Option<controller::CommandFrame>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct LeaseReply {
    schema: u32,
    token: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    receipt: Option<CommandReceipt>,
}

pub async fn prepare(
    state: &Path,
    address: SocketAddr,
    candidate: &str,
) -> Result<HardwareStatus, String> {
    let result = invoke(state, address, PREPARE, candidate, None).await?;
    if result
        .run
        .as_ref()
        .is_none_or(|run| run.candidate != candidate)
    {
        return Err("The Development Host returned a different hardware candidate.".into());
    }
    Ok(result)
}

pub async fn status(state: &Path, address: SocketAddr) -> Result<HardwareStatus, String> {
    invoke(state, address, STATUS, "", None).await
}

pub async fn ports(
    state: &Path,
    address: SocketAddr,
    run: &str,
) -> Result<ControllerCatalog, String> {
    let catalog: ControllerCatalog = exchange(
        state,
        address,
        PORTS,
        &Operation {
            schema: SCHEMA,
            id: run.into(),
            duration_ms: None,
        },
    )
    .await?;
    if catalog.schema != SCHEMA || catalog.test != run {
        return Err(
            "The Development Host returned a catalog for a different hardware test.".into(),
        );
    }
    if catalog
        .ports
        .iter()
        .any(|port| port.delivery.is_some() != (port.kind == ControllerPortKind::Command))
    {
        return Err(
            "The Development Host returned an invalid Controller delivery contract.".into(),
        );
    }
    Ok(catalog)
}

/// Inspect a public State or Event output without creating or renewing test authority.
pub async fn observe(
    state: &Path,
    address: SocketAddr,
    run: &str,
    port: &str,
) -> Result<ControllerObservation, String> {
    if !valid_identifier(run, 32) || !phoxal::port::valid_path(port) {
        return Err("Choose an exact hardware test ID and a public Controller output name.".into());
    }
    let observation: ControllerObservation = exchange(
        state,
        address,
        OBSERVE,
        &ObservationRequest {
            schema: SCHEMA,
            id: run.into(),
            port: port.into(),
        },
    )
    .await?;
    if observation.schema != SCHEMA || observation.test != run || observation.port != port {
        return Err(
            "The Development Host returned an observation for a different test or port.".into(),
        );
    }
    Ok(observation)
}

/// Explicitly authorize a timed autonomous test of the selected ready application.
pub async fn activate(
    state: &Path,
    address: SocketAddr,
    run: &str,
    duration_ms: u64,
) -> Result<HardwareStatus, String> {
    if !valid_duration(duration_ms) {
        return Err(
            "Choose a positive hardware test duration representable in nanoseconds.".into(),
        );
    }
    let result = invoke(state, address, ACTIVATE, run, Some(duration_ms)).await?;
    require_test(result, run)
}

/// Keep an explicitly selected test authorized while this client is running.
/// A lost session or stale renewal cannot create new authority.
pub async fn supervise_for(
    state: &Path,
    address: SocketAddr,
    run: &str,
    duration_ms: u64,
    cancelled: impl Fn() -> bool,
) -> Result<HardwareStatus, String> {
    supervise(
        state,
        address,
        run,
        duration_ms,
        cancelled,
        None,
        |_| Ok(()),
    )
    .await
}

async fn supervise(
    state: &Path,
    address: SocketAddr,
    run: &str,
    duration_ms: u64,
    cancelled: impl Fn() -> bool,
    mut commands: Option<tokio::sync::mpsc::Receiver<CommandInput>>,
    mut receipt: impl FnMut(CommandReceipt) -> Result<(), String>,
) -> Result<HardwareStatus, String> {
    if !valid_duration(duration_ms) {
        return Err(
            "Choose a positive hardware test duration representable in nanoseconds.".into(),
        );
    }
    if cancelled() {
        return Err("Hardware supervision was cancelled.".into());
    }
    let mut reply: LeaseReply = exchange(
        state,
        address,
        SUPERVISE,
        &Operation {
            schema: operation_schema(SUPERVISE),
            id: run.into(),
            duration_ms: Some(duration_ms),
        },
    )
    .await?;
    let mut granted_at = std::time::Instant::now();
    loop {
        if reply.schema != SCHEMA
            || reply
                .token
                .as_ref()
                .is_some_and(|token| !valid_identifier(token, 32))
        {
            return Err("The Development Host returned an invalid supervision receipt.".into());
        }
        let Some(token) = reply.token else {
            break;
        };
        let next_renewal = tokio::time::Instant::from_std(granted_at + RENEW_INTERVAL);
        let command = if let Some(input) = &mut commands {
            match tokio::time::timeout_at(next_renewal, input.recv()).await {
                Ok(Some(command)) => Some(command),
                Ok(None) => {
                    commands = None;
                    tokio::time::sleep_until(next_renewal).await;
                    None
                }
                Err(_) => None,
            }
        } else {
            tokio::time::sleep_until(next_renewal).await;
            None
        };
        if cancelled() {
            return Err("Hardware supervision was cancelled.".into());
        }
        let command = match command {
            Some(command) => {
                let id = command.command.id;
                match command.frame(granted_at, std::time::Instant::now()) {
                    Ok(frame) => Some(frame),
                    Err(error) => {
                        receipt(CommandReceipt::rejected(id, error))?;
                        None
                    }
                }
            }
            None => None,
        };
        let expected = command.as_ref().map(|frame| frame.command.id);
        let response = exchange(
            state,
            address,
            RENEW,
            &Renewal {
                schema: SCHEMA,
                id: run.into(),
                token,
                command,
            },
        )
        .await;
        reply = match response {
            Ok(reply) => reply,
            Err(error) => {
                if let Some(id) = expected {
                    receipt(CommandReceipt::Unconfirmed {
                        id,
                        reason: error.clone(),
                    })?;
                }
                reject_pending(commands, &mut receipt)?;
                return Err(format!(
                    "Supervision ended. Check Hardware Test status for release. {error}"
                ));
            }
        };
        granted_at = std::time::Instant::now();
        if reply.receipt.as_ref().map(CommandReceipt::id) != expected {
            return Err(
                "The Development Host returned an invalid Controller command receipt.".into(),
            );
        }
        if let Some(command) = reply.receipt.take() {
            receipt(command)?;
        }
    }
    reject_pending(commands, &mut receipt)?;
    // A Stop reply may precede resource release by the worker.
    tokio::time::timeout(QUERY_LIMIT, async {
        loop {
            let result = require_test(status(state, address).await?, run)?;
            if result.run.as_ref().is_some_and(|test| {
                matches!(
                    test.state,
                    HardwareState::Stopped { .. } | HardwareState::Faulted { .. }
                )
            }) {
                return Ok(result);
            }
            tokio::time::sleep(RENEW_INTERVAL).await;
        }
    })
    .await
    .map_err(|_| "Supervision ended. The Host has not confirmed resource release.".to_owned())?
}

fn reject_pending(
    commands: Option<tokio::sync::mpsc::Receiver<CommandInput>>,
    receipt: &mut impl FnMut(CommandReceipt) -> Result<(), String>,
) -> Result<(), String> {
    if let Some(mut commands) = commands {
        commands.close();
        while let Ok(command) = commands.try_recv() {
            receipt(CommandReceipt::rejected(
                command.command.id,
                "The hardware test ended before the command was sent.",
            ))?;
        }
    }
    Ok(())
}

pub async fn stop(state: &Path, address: SocketAddr, run: &str) -> Result<HardwareStatus, String> {
    let result = invoke(state, address, STOP, run, None).await?;
    require_test(result, run)
}

fn require_test(result: HardwareStatus, run: &str) -> Result<HardwareStatus, String> {
    if result.run.as_ref().is_none_or(|test| test.id != run) {
        return Err("The Development Host returned a different hardware test.".into());
    }
    Ok(result)
}

async fn invoke(
    state: &Path,
    address: SocketAddr,
    key: &str,
    id: &str,
    duration_ms: Option<u64>,
) -> Result<HardwareStatus, String> {
    let result: HardwareStatus = exchange(
        state,
        address,
        key,
        &Operation {
            schema: operation_schema(key),
            id: id.into(),
            duration_ms,
        },
    )
    .await?;
    if result.schema != SCHEMA
        || result.run.as_ref().is_some_and(|run| {
            !valid_identifier(&run.id, 32) || !valid_identifier(&run.candidate, 64)
        })
    {
        return Err("The Development Host returned an invalid hardware test status.".into());
    }
    Ok(result)
}

async fn exchange<T: serde::de::DeserializeOwned>(
    state: &Path,
    address: SocketAddr,
    key: &str,
    operation: &impl Serialize,
) -> Result<T, String> {
    let data = serde_json::to_vec(operation).map_err(wire_error)?;
    let limit = match key {
        PORTS => PORTS_REPLY_LIMIT,
        OBSERVE => OBSERVE_REPLY_LIMIT,
        _ => PAYLOAD_LIMIT,
    };
    with_session(state, address, QUERY_LIMIT, async |session, _| {
        let bytes = request_bytes(session, key, data, QUERY_LIMIT, limit)
            .await
            .map_err(|error| {
                if operation_schema(key) == EXECUTION_SCHEMA && error.ends_with(UNSUPPORTED_SCHEMA) {
                    return "Update the Development Host and Studio to matching versions before starting a hardware test.".into();
                }
                error
            })?;
        serde_json::from_slice(&bytes).map_err(wire_error)
    })
    .await
}

fn valid_duration(milliseconds: u64) -> bool {
    (1..=u64::MAX / 1_000_000).contains(&milliseconds)
}

fn valid_identifier(value: &str, length: usize) -> bool {
    value.len() == length
        && value
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}
