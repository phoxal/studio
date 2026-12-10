//! Own the cold application beyond the lifetime of a single authenticated request.

use std::{
    fs::File,
    io::Read as _,
    num::NonZeroU64,
    os::unix::fs::MetadataExt as _,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, mpsc},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use rustix::{
    fs::{self, Mode, OFlags},
    process::geteuid,
};
use zenoh::bytes::ZBytes;

use crate::{
    controller_observation::ControllerObservations,
    enrollment::Workstation,
    execution::{self, Application, Bindings, Interrupt, PortDelivery, RunEnd},
    gpio_review,
    resources::protocol::{ControllerPort, ControllerPortKind},
    serial_review, usb_bindings,
};

use super::{
    ACTIVATE, CommandReceipt, ControllerCatalog, ControllerCommand, ControllerDelivery, Execution,
    ExecutionAuthority, HardwareRun, HardwareState, HardwareStatus, LeaseReply, OBSERVE,
    OBSERVE_REPLY_LIMIT, ObservationRequest, Operation, PORTS, PORTS_REPLY_LIMIT, PREPARE,
    PublicControllerPort, RENEW, Renewal, SCHEMA, STATUS, STOP, SUPERVISE, StopReason,
    UNSUPPORTED_SCHEMA,
    controller::{COMMAND_INPUT_LIMIT, CommandFrame},
    operation_schema, valid_duration, valid_identifier, wire_error,
};

const PREPARATION_LEASE: Duration = Duration::from_secs(120);
const TRUST_INTERVAL: Duration = Duration::from_millis(250);
const LEASE_INTERVAL: Duration = Duration::from_millis(50);
const SUPERVISED_LEASE: Duration = Duration::from_secs(2);

type DeliveryReply = (Instant, tokio::sync::oneshot::Receiver<Result<(), String>>);
type RenewalResult = (Option<String>, Result<Option<DeliveryReply>, String>);

pub(in crate::management) struct Hardware {
    enrollment: PathBuf,
    store: PathBuf,
    gpio_bindings: Option<PathBuf>,
    serial_bindings: Option<PathBuf>,
    usb_bindings: Option<PathBuf>,
    host: super::ReportHost,
    bench: Mutex<Bench>,
}

#[derive(Default)]
struct Bench {
    run: Option<HardwareRun>,
    job: Option<Job>,
    closed: bool,
}

struct Job {
    workstation: Workstation,
    control: mpsc::SyncSender<Control>,
    deliveries: mpsc::SyncSender<PortDelivery>,
    interrupt: Option<Interrupt>,
    stop_reason: Option<StopReason>,
    lease: Option<Lease>,
    controller: Option<Vec<ControllerPort>>,
    observations: Option<Arc<ControllerObservations>>,
    active_until: Option<Instant>,
    worker: Option<JoinHandle<()>>,
}

impl Job {
    fn queue_command(
        &self,
        command: ControllerCommand,
        payload: Vec<u8>,
        deadline: Instant,
    ) -> Result<DeliveryReply, String> {
        let port = self
            .controller
            .as_ref()
            .into_iter()
            .flatten()
            .find(|port| port.name == command.port && port.kind == ControllerPortKind::Command)
            .ok_or("Choose a public Command input from this test's Controller catalog.")?;
        let delivery = port
            .delivery
            .ok_or("This Controller Command has no admitted delivery contract.")?;
        let (answer, received) = tokio::sync::oneshot::channel();
        self.deliveries
            .try_send(PortDelivery {
                slot: port.slot,
                port: port.path.clone(),
                payload,
                continuous: delivery == ControllerDelivery::Continuous,
                deadline,
                answer,
            })
            .map_err(|_| "The Controller command could not enter the hardware scheduler.")?;
        Ok((deadline, received))
    }
}

struct Lease {
    token: String,
    issued: Instant,
    expires: Instant,
}

impl Lease {
    fn new(now: Instant) -> Result<Self, String> {
        let mut bytes = [0; 16];
        getrandom::fill(&mut bytes).map_err(wire_error)?;
        Ok(Self {
            token: format!("{:032x}", u128::from_be_bytes(bytes)),
            issued: now,
            expires: now + SUPERVISED_LEASE,
        })
    }

    fn renew(&mut self, token: &str, now: Instant) -> Result<(), String> {
        if now >= self.expires {
            return Err("The hardware control authorization expired.".into());
        }
        if self.token != token {
            return Err("The hardware control renewal is stale.".into());
        }
        *self = Self::new(now)?;
        Ok(())
    }

    fn command_deadline(&self, frame: &CommandFrame, now: Instant) -> Result<Instant, String> {
        let deadline = self.issued
            + Duration::from_millis(
                frame
                    .deadline_offset_ms
                    .min(SUPERVISED_LEASE.as_millis() as u64),
            );
        let deadline = deadline
            .min(self.expires)
            .min(now + Duration::from_millis(frame.command.ttl_ms));
        if deadline <= now {
            return Err("The Controller command expired in transit.".into());
        }
        Ok(deadline)
    }
}

#[derive(Clone, Copy)]
enum Control {
    Activate(u64, ExecutionAuthority),
    Stop(StopReason),
}

impl Hardware {
    pub fn new(
        enrollment: PathBuf,
        store: PathBuf,
        gpio_bindings: Option<PathBuf>,
        serial_bindings: Option<PathBuf>,
        usb_bindings: Option<PathBuf>,
        host: super::ReportHost,
    ) -> Self {
        Self {
            enrollment,
            store,
            gpio_bindings,
            serial_bindings,
            usb_bindings,
            host,
            bench: Mutex::default(),
        }
    }

    pub async fn respond(
        self: &Arc<Self>,
        key: &str,
        payload: Option<&ZBytes>,
        workstation: &Workstation,
    ) -> Result<Vec<u8>, String> {
        let limit = if key == RENEW {
            COMMAND_INPUT_LIMIT
        } else {
            256
        };
        let payload = payload
            .filter(|value| value.len() <= limit)
            .ok_or("Missing or oversized hardware test request.")?;
        if key == RENEW {
            let renewal: Renewal = serde_json::from_slice(&payload.to_bytes())
                .map_err(|_| "Invalid hardware control renewal.")?;
            if renewal.schema != SCHEMA
                || !valid_identifier(&renewal.id, 32)
                || !valid_identifier(&renewal.token, 32)
            {
                return Err("Invalid hardware control renewal.".into());
            }
            return self.renew(renewal, workstation).await;
        }
        if key == OBSERVE {
            let request: ObservationRequest = serde_json::from_slice(&payload.to_bytes())
                .map_err(|_| "Invalid Controller observation request.")?;
            return self.observe(request);
        }
        let operation: Operation = serde_json::from_slice(&payload.to_bytes())
            .map_err(|_| "Invalid hardware test request.")?;
        if operation.schema != operation_schema(key) {
            return Err(UNSUPPORTED_SCHEMA.into());
        }
        let response = match (key, operation.duration_ms) {
            (STATUS, None) if operation.id.is_empty() => self.lock()?.snapshot(workstation),
            (PORTS, None) if valid_identifier(&operation.id, 32) => {
                return self.lock()?.controller_catalog(&operation.id);
            }
            (PREPARE, None) if valid_identifier(&operation.id, 64) => {
                self.prepare(operation.id, workstation)?
            }
            (ACTIVATE | SUPERVISE, Some(duration))
                if valid_identifier(&operation.id, 32) && valid_duration(duration) =>
            {
                let authority = if key == SUPERVISE {
                    ExecutionAuthority::Supervised
                } else {
                    ExecutionAuthority::Autonomous
                };
                let (status, token) =
                    self.activate(&operation.id, duration, authority, workstation)?;
                if key == SUPERVISE {
                    return lease_reply(token, None);
                }
                status
            }
            (STOP, None) if valid_identifier(&operation.id, 32) => {
                self.stop(&operation.id, workstation)?
            }
            _ => {
                return Err("Choose a valid hardware candidate or test ID and supply a positive duration for activation.".into());
            }
        };
        serde_json::to_vec(&response).map_err(wire_error)
    }

    fn observe(&self, request: ObservationRequest) -> Result<Vec<u8>, String> {
        if request.schema != SCHEMA
            || !valid_identifier(&request.id, 32)
            || !phoxal::port::valid_path(&request.port)
        {
            return Err(
                "Choose an exact hardware test ID and a public Controller output name.".into(),
            );
        }
        let observations = {
            let bench = self.lock()?;
            bench.require_test(&request.id)?;
            bench
                .job
                .as_ref()
                .and_then(|job| job.observations.clone())
                .ok_or("The Host has not admitted this hardware test's Controller catalog.")?
        };
        let reply =
            serde_json::to_vec(&observations.snapshot(&request.id, &request.port, Instant::now)?)
                .map_err(wire_error)?;
        if reply.len() > OBSERVE_REPLY_LIMIT {
            return Err("The Controller observation exceeds its reply limit.".into());
        }
        Ok(reply)
    }

    fn prepare(
        self: &Arc<Self>,
        candidate: String,
        workstation: &Workstation,
    ) -> Result<HardwareStatus, String> {
        if self.gpio_bindings.is_none()
            && self.serial_bindings.is_none()
            && self.usb_bindings.is_none()
        {
            return Err("Configure Host-local selections with --gpio-bindings, --serial-bindings or --usb-bindings before preparing a candidate.".into());
        }
        let mut bench = self.lock()?;
        if bench.closed {
            return Err("The Development Host service is stopping.".into());
        }
        if let Some(job) = &bench.job
            && job.worker.is_some()
        {
            if job.workstation.same_credential(workstation)
                && bench.run.as_ref().is_some_and(|run| {
                    run.candidate == candidate
                        && matches!(
                            run.state,
                            HardwareState::Preparing | HardwareState::Ready { .. }
                        )
                })
            {
                return Ok(bench.snapshot(workstation));
            }
            return Err("The Development Host already has a hardware test open. Stop it before preparing another.".into());
        }
        let mut nonce = [0; 16];
        getrandom::fill(&mut nonce).map_err(wire_error)?;
        let run = HardwareRun {
            id: format!("{:032x}", u128::from_be_bytes(nonce)),
            candidate,
            state: HardwareState::Preparing,
        };
        let generation = NonZeroU64::new(u64::from_be_bytes(
            nonce[..8].try_into().map_err(wire_error)?,
        ))
        .unwrap_or(NonZeroU64::MIN);
        let (control, commands) = mpsc::sync_channel(1);
        let (deliveries, inbox) = mpsc::sync_channel(1);
        let owner = Arc::clone(self);
        let requested = run.clone();
        let peer = workstation.clone();
        let worker = thread::Builder::new()
            .name("phoxal-hardware".into())
            .spawn(move || {
                owner.supervise(&requested, &peer, generation, &commands, &inbox);
            })
            .map_err(|error| format!("Cannot start hardware supervision: {error}"))?;
        bench.run = Some(run);
        bench.job = Some(Job {
            workstation: workstation.clone(),
            control,
            deliveries,
            interrupt: None,
            stop_reason: None,
            lease: None,
            controller: None,
            observations: None,
            active_until: None,
            worker: Some(worker),
        });
        Ok(bench.snapshot(workstation))
    }

    fn activate(
        &self,
        id: &str,
        duration_ms: u64,
        authority: ExecutionAuthority,
        workstation: &Workstation,
    ) -> Result<(HardwareStatus, Option<String>), String> {
        let mut bench = self.lock()?;
        bench.require_owner(id, workstation)?;
        let Bench {
            run: Some(run),
            job: Some(job),
            ..
        } = &mut *bench
        else {
            return Err("Prepare a hardware test before requesting activation.".into());
        };
        let mut token = None;
        match run.state {
            HardwareState::Ready { .. } => {
                let lease = (authority == ExecutionAuthority::Supervised)
                    .then(|| Lease::new(Instant::now()))
                    .transpose()?;
                job.control
                    .try_send(Control::Activate(duration_ms, authority))
                    .map_err(|_| "The hardware test is no longer ready for activation.")?;
                token = lease.as_ref().map(|lease| lease.token.clone());
                job.lease = lease;
                run.state = HardwareState::Activating {
                    duration_ms,
                    authority,
                };
            }
            HardwareState::Activating {
                duration_ms: existing,
                authority: ExecutionAuthority::Autonomous,
            }
            | HardwareState::Active {
                duration_ms: existing,
                authority: ExecutionAuthority::Autonomous,
            } if authority == ExecutionAuthority::Autonomous && existing == duration_ms => (),
            _ => {
                return Err(
                    "Activate a ready hardware test. Check the current Hardware Test status."
                        .into(),
                );
            }
        }
        Ok((bench.snapshot(workstation), token))
    }

    async fn renew(
        &self,
        mut renewal: Renewal,
        workstation: &Workstation,
    ) -> Result<Vec<u8>, String> {
        let command = renewal.command.take();
        let id = command.as_ref().map(|frame| frame.command.id);
        let (token, delivery) = self.renew_lease(&renewal, command, workstation)?;
        let receipt = if let Some(id) = id {
            Some(match delivery {
                Err(reason) => CommandReceipt::rejected(id, reason),
                Ok(None) => {
                    CommandReceipt::rejected(id, "The hardware test no longer has supervision.")
                }
                Ok(Some((deadline, reply))) => {
                    match tokio::time::timeout_at(tokio::time::Instant::from_std(deadline), reply)
                        .await
                    {
                        Ok(Ok(Ok(()))) => CommandReceipt::Staged { id },
                        Ok(Ok(Err(reason))) => CommandReceipt::rejected(id, reason),
                        Ok(Err(_)) => CommandReceipt::rejected(
                            id,
                            "The hardware test stopped before staging the command.",
                        ),
                        Err(_) => CommandReceipt::Unconfirmed {
                            id,
                            reason: "The Controller command expired before staging was confirmed."
                                .into(),
                        },
                    }
                }
            })
        } else {
            None
        };
        lease_reply(token, receipt)
    }

    fn renew_lease(
        &self,
        renewal: &Renewal,
        command: Option<CommandFrame>,
        workstation: &Workstation,
    ) -> Result<RenewalResult, String> {
        let mut bench = self.lock()?;
        bench.require_owner(&renewal.id, workstation)?;
        let now = Instant::now();
        if bench.expire_lease(now) {
            return Ok((None, Ok(None)));
        }
        if let Some(job) = &mut bench.job
            && let Some(lease) = &mut job.lease
        {
            let command = command
                .map(|frame| {
                    let payload = frame.command.validate()?;
                    let deadline = lease.command_deadline(&frame, now)?;
                    Ok::<_, String>((frame.command, payload, deadline))
                })
                .transpose();
            lease.renew(&renewal.token, now)?;
            let token = lease.token.clone();
            let delivery = command.and_then(|command| {
                command
                    .map(|(command, payload, deadline)| {
                        job.queue_command(command, payload, deadline)
                    })
                    .transpose()
            });
            return Ok((Some(token), delivery));
        }
        if bench.run.as_ref().is_some_and(|run| {
            matches!(
                run.state,
                HardwareState::Stopping
                    | HardwareState::Stopped { .. }
                    | HardwareState::Faulted { .. }
            )
        }) {
            return Ok((None, Ok(None)));
        }
        Err("The hardware test has no supervised authority.".into())
    }

    fn stop(&self, id: &str, workstation: &Workstation) -> Result<HardwareStatus, String> {
        let mut bench = self.lock()?;
        bench.require_owner(id, workstation)?;
        bench.signal_stop(StopReason::Requested);
        Ok(bench.snapshot(workstation))
    }

    fn lock(&self) -> Result<MutexGuard<'_, Bench>, String> {
        let mut bench = self
            .bench
            .lock()
            .map_err(|_| "Hardware test supervision is unavailable.")?;
        bench.reap_worker();
        Ok(bench)
    }

    pub fn request_shutdown(&self) {
        if let Ok(mut bench) = self.bench.lock() {
            bench.closed = true;
            bench.signal_stop(StopReason::ServiceStopped);
        }
    }

    pub fn shutdown(&self) -> Result<(), String> {
        self.request_shutdown();
        let worker = self.lock()?.job.as_mut().and_then(|job| job.worker.take());
        if let Some(worker) = worker {
            worker
                .join()
                .map_err(|_| "Hardware supervision stopped unexpectedly.")?;
            if let Some(HardwareRun {
                state: HardwareState::Faulted { error },
                ..
            }) = &self.lock()?.run
            {
                return Err(format!(
                    "Hardware test ended with a fault during service shutdown: {error}"
                ));
            }
        }
        Ok(())
    }

    fn supervise(
        &self,
        run: &HardwareRun,
        workstation: &Workstation,
        generation: NonZeroU64,
        commands: &mpsc::Receiver<Control>,
        deliveries: &mpsc::Receiver<PortDelivery>,
    ) {
        let state = self
            .prepare_application(run, workstation, generation, commands, deliveries)
            .unwrap_or_else(|error| HardwareState::Faulted { error });
        if let Ok(mut bench) = self.bench.lock()
            && let Some(current) = &mut bench.run
            && current.id == run.id
        {
            current.state = state;
            if let Some(job) = &mut bench.job {
                job.interrupt = None;
                job.lease = None;
            }
        }
    }

    fn prepare_application(
        &self,
        run: &HardwareRun,
        workstation: &Workstation,
        generation: NonZeroU64,
        commands: &mpsc::Receiver<Control>,
        deliveries: &mpsc::Receiver<PortDelivery>,
    ) -> Result<HardwareState, String> {
        if let Ok(Control::Stop(reason)) = commands.try_recv() {
            return Ok(stopped(reason));
        }
        if !workstation.is_approved(&self.enrollment) {
            return Ok(stopped(StopReason::WorkstationRevoked));
        }
        let mut binding_digests = super::BindingDigests::default();
        let bindings = Bindings {
            gpio: self
                .gpio_bindings
                .as_deref()
                .map(|path| {
                    read_bindings(
                        path,
                        "GPIO",
                        gpio_review::INPUT_LIMIT,
                        gpio_review::Bindings::from_json,
                        &mut binding_digests.gpio,
                    )
                })
                .transpose()?,
            serial: self
                .serial_bindings
                .as_deref()
                .map(|path| {
                    read_bindings(
                        path,
                        "serial",
                        serial_review::INPUT_LIMIT,
                        serial_review::Bindings::from_json,
                        &mut binding_digests.serial,
                    )
                })
                .transpose()?,
            usb: self
                .usb_bindings
                .as_deref()
                .map(|path| {
                    read_bindings(
                        path,
                        "USB",
                        usb_bindings::INPUT_LIMIT,
                        usb_bindings::Bindings::from_json,
                        &mut binding_digests.usb,
                    )
                })
                .transpose()?,
        };
        let mut application =
            execution::prepare_candidate(&self.store, &run.candidate, bindings, generation)?;
        match self.wait_cold(run, workstation, &application, commands) {
            Ok(Control::Activate(duration_ms, authority)) => self.run_active(
                run,
                workstation,
                application,
                (duration_ms, authority),
                binding_digests,
                deliveries,
            ),
            Ok(Control::Stop(reason)) => application.stop().finish(Ok(stopped(reason))),
            Err(error) => application.stop().finish(Err(error)),
        }
    }

    fn wait_cold(
        &self,
        run: &HardwareRun,
        workstation: &Workstation,
        application: &Application,
        commands: &mpsc::Receiver<Control>,
    ) -> Result<Control, String> {
        if !workstation.is_approved(&self.enrollment) {
            return Ok(Control::Stop(StopReason::WorkstationRevoked));
        }
        application.cold_health()?;
        {
            let mut bench = self
                .bench
                .lock()
                .map_err(|_| "Hardware test supervision is unavailable.")?;
            if let Bench {
                run: Some(current),
                job: Some(job),
                ..
            } = &mut *bench
                && current.id == run.id
                && matches!(current.state, HardwareState::Preparing)
            {
                job.interrupt = Some(application.interrupt_handle()?);
                job.controller = Some(application.controller().to_vec());
                job.observations = Some(Arc::new(ControllerObservations::new(
                    application.controller(),
                )));
                current.state = HardwareState::Ready {
                    slots_initialized: application.slots().len(),
                };
            }
        }
        let expiry = Instant::now() + PREPARATION_LEASE;
        loop {
            match commands
                .recv_timeout(TRUST_INTERVAL.min(expiry.saturating_duration_since(Instant::now())))
            {
                Ok(Control::Activate(..)) if Instant::now() >= expiry => {
                    return Ok(Control::Stop(StopReason::PreparationExpired));
                }
                Ok(command) => return Ok(command),
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return Ok(Control::Stop(StopReason::ServiceStopped));
                }
                Err(mpsc::RecvTimeoutError::Timeout) => (),
            }
            if Instant::now() >= expiry {
                return Ok(Control::Stop(StopReason::PreparationExpired));
            }
            if !workstation.is_approved(&self.enrollment) {
                return Ok(Control::Stop(StopReason::WorkstationRevoked));
            }
            if let Err(error) = application.cold_health() {
                if let Ok(Control::Stop(reason)) = commands.try_recv() {
                    return Ok(Control::Stop(reason));
                }
                return Err(error);
            }
        }
    }

    fn run_active(
        &self,
        run: &HardwareRun,
        workstation: &Workstation,
        mut application: Application,
        (duration_ms, authority): (u64, ExecutionAuthority),
        binding_digests: super::BindingDigests,
        deliveries: &mpsc::Receiver<PortDelivery>,
    ) -> Result<HardwareState, String> {
        if !workstation.is_approved(&self.enrollment) {
            return application
                .stop()
                .finish(Ok(stopped(StopReason::WorkstationRevoked)));
        }
        let slots_initialized = application.slots().len();
        let observations = {
            let mut bench = self.lock()?;
            bench.expire_lease(Instant::now());
            bench.job.as_ref().and_then(|job| job.observations.clone())
        };
        let report = thread::scope(|scope| {
            let (finished, active) = mpsc::channel::<()>();
            let watch = thread::Builder::new()
                .name("phoxal-hardware-authority".into())
                .spawn_scoped(scope, move || {
                    self.watch_authority(workstation, authority, &active);
                });
            if let Err(error) = watch {
                return application.stop().finish(Err(format!(
                    "Cannot monitor hardware test authorization: {error}"
                )));
            }
            let report = application.run_for_observed(
                Duration::from_millis(duration_ms),
                (authority == ExecutionAuthority::Supervised).then_some(deliveries),
                observations.as_deref(),
                |expiry| {
                    let mut bench = self.lock()?;
                    if let Some(current) = &mut bench.run
                        && current.id == run.id
                        && matches!(current.state, HardwareState::Activating { .. })
                    {
                        current.state = HardwareState::Active {
                            duration_ms,
                            authority,
                        };
                        if let Some(job) = &mut bench.job {
                            job.active_until = Some(expiry);
                        }
                    }
                    Ok(())
                },
            );
            drop(finished);
            report
        })?;
        let reason = match report.reason {
            RunEnd::DurationElapsed => StopReason::DurationElapsed,
            RunEnd::StopRequested => self
                .lock()?
                .job
                .as_ref()
                .and_then(|job| job.stop_reason)
                .unwrap_or(StopReason::Requested),
        };
        Ok(HardwareState::Stopped {
            reason,
            execution: Some(Box::new(Execution {
                host: self.host.clone(),
                binding_digests,
                authorized_duration_ms: duration_ms,
                authority,
                slots_initialized,
                completed_unix_seconds: time::OffsetDateTime::now_utc().unix_timestamp(),
                boundaries: report.boundaries,
                callbacks: report.callbacks,
                ddsm115_brake_acknowledgements: report.ddsm115_brake_acknowledgements,
            })),
        })
    }

    fn watch_authority(
        &self,
        workstation: &Workstation,
        authority: ExecutionAuthority,
        active: &mpsc::Receiver<()>,
    ) {
        let check_interval = match authority {
            ExecutionAuthority::Autonomous => TRUST_INTERVAL,
            ExecutionAuthority::Supervised => LEASE_INTERVAL,
        };
        let mut check_trust_at = Instant::now() + TRUST_INTERVAL;
        while active.recv_timeout(check_interval) == Err(mpsc::RecvTimeoutError::Timeout) {
            let now = Instant::now();
            if authority == ExecutionAuthority::Supervised
                && let Ok(mut bench) = self.bench.lock()
                && bench.expire_lease(now)
            {
                break;
            }
            if now >= check_trust_at {
                check_trust_at = now + TRUST_INTERVAL;
                if !workstation.is_approved(&self.enrollment) {
                    if let Ok(mut bench) = self.bench.lock() {
                        bench.signal_stop(StopReason::WorkstationRevoked);
                    }
                    break;
                }
            }
        }
    }
}

impl Bench {
    fn snapshot(&self, workstation: &Workstation) -> HardwareStatus {
        let remaining_ms = self
            .run
            .as_ref()
            .filter(|run| matches!(run.state, HardwareState::Active { .. }))
            .and_then(|_| self.job.as_ref()?.active_until)
            .map(|expiry| expiry.saturating_duration_since(Instant::now()).as_millis() as u64);
        HardwareStatus {
            schema: SCHEMA,
            run: self.run.clone(),
            can_control: self
                .job
                .as_ref()
                .is_some_and(|job| job.workstation.same_credential(workstation)),
            remaining_ms,
        }
    }

    fn require_test(&self, id: &str) -> Result<(), String> {
        if self.run.as_ref().is_none_or(|run| run.id != id) {
            return Err(
                "The hardware test ID is stale. Check the current Hardware Test status.".into(),
            );
        }
        Ok(())
    }

    fn controller_catalog(&self, id: &str) -> Result<Vec<u8>, String> {
        self.require_test(id)?;
        let ports = self
            .job
            .as_ref()
            .and_then(|job| job.controller.as_ref())
            .ok_or("The Host has not admitted this hardware test's Controller catalog.")?;
        let reply = serde_json::to_vec(&ControllerCatalog {
            schema: SCHEMA,
            test: id.into(),
            ports: ports
                .iter()
                .map(|port| PublicControllerPort {
                    name: port.name.clone(),
                    kind: port.kind,
                    delivery: port.delivery,
                    payload: port.payload.clone(),
                })
                .collect(),
        })
        .map_err(wire_error)?;
        if reply.len() > PORTS_REPLY_LIMIT {
            return Err("The Controller catalog exceeds its reply limit.".into());
        }
        Ok(reply)
    }

    fn reap_worker(&mut self) {
        if let Some(job) = &mut self.job
            && job.worker.as_ref().is_some_and(JoinHandle::is_finished)
            && let Some(worker) = job.worker.take()
            && worker.join().is_err()
            && let Some(run) = &mut self.run
        {
            run.state = HardwareState::Faulted {
                error: "Hardware supervision stopped unexpectedly.".into(),
            };
        }
    }

    fn signal_stop(&mut self, reason: StopReason) {
        if let (Some(job), Some(run)) = (&mut self.job, &mut self.run)
            && matches!(
                run.state,
                HardwareState::Preparing
                    | HardwareState::Ready { .. }
                    | HardwareState::Activating { .. }
                    | HardwareState::Active { .. }
            )
        {
            job.stop_reason = Some(reason);
            job.lease = None;
            let _ = job.control.try_send(Control::Stop(reason));
            if let Some(interrupt) = &job.interrupt {
                interrupt.stop();
            }
            run.state = HardwareState::Stopping;
        }
    }

    fn expire_lease(&mut self, now: Instant) -> bool {
        if self
            .job
            .as_ref()
            .and_then(|job| job.lease.as_ref())
            .is_some_and(|lease| now >= lease.expires)
        {
            self.signal_stop(StopReason::AuthorityExpired);
            return true;
        }
        false
    }

    fn require_owner(&self, id: &str, workstation: &Workstation) -> Result<(), String> {
        if self.run.as_ref().is_none_or(|run| run.id != id) {
            return Err(
                "The hardware test ID is stale. Check the current Hardware Test status.".into(),
            );
        }
        if !self
            .job
            .as_ref()
            .is_some_and(|job| job.workstation.same_credential(workstation))
        {
            return Err(
                "Only the workstation that prepared this hardware test can control it remotely."
                    .into(),
            );
        }
        Ok(())
    }
}

fn lease_reply(token: Option<String>, receipt: Option<CommandReceipt>) -> Result<Vec<u8>, String> {
    serde_json::to_vec(&LeaseReply {
        schema: SCHEMA,
        token,
        receipt,
    })
    .map_err(wire_error)
}

fn stopped(reason: StopReason) -> HardwareState {
    HardwareState::Stopped {
        reason,
        execution: None,
    }
}

fn read_bindings<T>(
    path: &Path,
    resource: &str,
    limit: usize,
    parse: impl FnOnce(&[u8]) -> Result<T, String>,
    receipt: &mut Option<String>,
) -> Result<T, String> {
    use sha2::{Digest, Sha256};
    let flags = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK;
    let read = || -> Result<T, String> {
        let file = File::from(fs::open(path, flags, Mode::empty()).map_err(wire_error)?);
        let metadata = file.metadata().map_err(wire_error)?;
        if !metadata.is_file()
            || metadata.uid() != geteuid().as_raw()
            || metadata.mode() & 0o077 != 0
        {
            return Err(
                "Choose a regular file owned by the Host account with no group or public access."
                    .into(),
            );
        }
        let mut bytes = Vec::new();
        file.take(limit as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(wire_error)?;
        let bindings = parse(&bytes)?;
        *receipt = Some(format!("{:x}", Sha256::digest(&bytes)));
        Ok(bindings)
    };
    read().map_err(|error| format!("Cannot use the Host-local {resource} bindings: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transit_and_renewal_do_not_extend_a_command_deadline() {
        let issued = Instant::now();
        let lease = Lease::new(issued).unwrap();
        let mut frame = CommandFrame {
            command: ControllerCommand {
                id: 1,
                port: "set".into(),
                ttl_ms: 500,
                value: serde_json::json!({"on": true}),
            },
            deadline_offset_ms: 510,
        };
        let at = |ms| issued + Duration::from_millis(ms);
        assert_eq!(lease.command_deadline(&frame, at(250)).unwrap(), at(510));
        assert!(lease.command_deadline(&frame, at(510)).is_err());
        frame.deadline_offset_ms = u64::MAX;
        assert_eq!(lease.command_deadline(&frame, at(1750)).unwrap(), at(2000));
    }

    #[test]
    fn a_renewal_is_single_use_and_never_restores_expired_authority() {
        let start = Instant::now();
        let mut lease = Lease::new(start).unwrap();
        let initial = lease.token.clone();
        let renewal_at = start + Duration::from_millis(800);
        lease.renew(&initial, renewal_at).unwrap();
        let renewed = lease.token.clone();
        assert_ne!(initial, renewed);
        let expiry = renewal_at + SUPERVISED_LEASE;
        assert_eq!(lease.expires, expiry);
        assert!(lease.renew(&initial, renewal_at).is_err());
        assert_eq!(lease.expires, expiry);
        assert!(lease.renew(&renewed, expiry).is_err());
        assert_eq!(lease.token, renewed);
        assert_eq!(lease.expires, expiry);
    }
}
