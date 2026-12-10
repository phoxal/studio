//! Initialize an isolated hardware process and make device authority explicit.

mod launch;
mod resources;
mod schedule;

pub use launch::prepare_candidate;
pub(crate) use launch::verify_sandbox;
pub use schedule::{RunEnd, RunReport};

#[derive(Default)]
pub struct Bindings {
    pub gpio: Option<crate::gpio_review::Bindings>,
    pub serial: Option<crate::serial_review::Bindings>,
    pub usb: Option<crate::usb_bindings::Bindings>,
}

use std::{
    fs::File,
    num::NonZeroU64,
    ops::Range,
    os::unix::net::UnixStream,
    thread::{self, Thread},
    time::{Duration, Instant},
};

use phoxal::driver::{Action, Effects, Log, Metadata, Outcome, Request};
use phoxal::port::{Epoch, Stamp, WireCommand};
use phoxal_runtime::native::{Host, RunInterrupt};

use crate::resources::{
    ReleaseFailure, ResourceBroker,
    protocol::{Cadence, ControllerPort},
};

use resources::{Command, Worker};

const STARTUP_LIMIT: Duration = Duration::from_secs(10);
const CALLBACK_LIMIT: Duration = Duration::from_secs(1);
const MAX_LOGICAL_WINDOW_NS: u64 = 1_000_000_000;

pub struct Application {
    process: Host,
    callbacks: RunInterrupt,
    resources: Option<Worker>,
    phase: Phase,
    generation: NonZeroU64,
    last_time_ns: u64,
    slots: Vec<Slot>,
    cadences: Vec<Cadence>,
    controller: Vec<ControllerPort>,
    admission: Option<File>,
}

#[derive(PartialEq, Eq)]
enum Phase {
    Initializing,
    Ready,
    Active,
    Stopped,
}

pub struct Slot {
    pub metadata: Metadata,
    pub boot_logs: Vec<Log>,
    sequence: u64,
}

pub(crate) struct PortDelivery {
    pub slot: u32,
    pub port: String,
    pub payload: Vec<u8>,
    pub continuous: bool,
    pub deadline: Instant,
    pub answer: tokio::sync::oneshot::Sender<Result<(), String>>,
}

/// A management-side Stop can wake an outstanding callback without borrowing the application.
pub struct Interrupt {
    resources: resources::Interrupt,
    callbacks: RunInterrupt,
    owner: Thread,
}

impl Interrupt {
    pub fn stop(&self) {
        self.resources.stop();
        self.callbacks.interrupt();
        self.owner.unpark();
    }
}

#[derive(Debug, Default)]
pub struct StopReport {
    pub resource_fault: Option<String>,
    pub release_failures: Vec<ReleaseFailure>,
    pub serial_release_failures: Vec<String>,
    pub ddsm115_brake_acknowledgements: Option<usize>,
}

impl StopReport {
    pub fn require_clean(self) -> Result<(), String> {
        self.finish(Ok(()))
    }

    pub(crate) fn finish<T>(self, result: Result<T, String>) -> Result<T, String> {
        let mut failures = Vec::new();
        if let Some(fault) = self.resource_fault {
            failures.push(format!("Resource supervision: {fault}"));
        }
        for failure in self.release_failures {
            failures.push(format!(
                "Could not restore the safe GPIO value at {}: {}",
                failure.endpoint, failure.error
            ));
        }
        failures.extend(self.serial_release_failures);
        if failures.is_empty() {
            return result;
        }
        if let Err(error) = result {
            failures.insert(0, error);
        }
        Err(failures.join(" "))
    }
}

impl Application {
    /// Prepare a cold application on an already authenticated local resource stream.
    /// The caller launches the verified candidate with operating system confinement,
    /// hands over its exclusive resource connection, and owns the admission generation.
    fn prepare(
        process: Host,
        resource_socket: UnixStream,
        reserve: impl FnOnce() -> Result<ResourceBroker, String> + Send + 'static,
        generation: NonZeroU64,
        admission: File,
    ) -> Result<Self, String> {
        let deadline = Instant::now() + STARTUP_LIMIT;
        let resources = Worker::start(resource_socket, reserve)?;
        let callbacks = RunInterrupt::default();
        callbacks.track(&process);
        let mut application = Self {
            process,
            callbacks,
            resources: Some(resources),
            phase: Phase::Initializing,
            generation,
            last_time_ns: 0,
            slots: Vec::new(),
            cadences: Vec::new(),
            controller: Vec::new(),
            admission: Some(admission),
        };
        if let Err(error) = application.initialize(deadline) {
            return Err(application.retire_with(error));
        }
        application.phase = Phase::Ready;
        Ok(application)
    }

    pub fn slots(&self) -> &[Slot] {
        &self.slots
    }

    pub(crate) fn controller(&self) -> &[ControllerPort] {
        &self.controller
    }

    pub(crate) fn cold_health(&self) -> Result<(), String> {
        if self.phase != Phase::Ready || self.resources.as_ref().is_none_or(Worker::is_finished) {
            return Err(
                "The hardware application lost its resource connection before activation.".into(),
            );
        }
        Ok(())
    }

    fn stop_requested(&self) -> bool {
        self.callbacks.is_interrupted() || self.resources.as_ref().is_some_and(Worker::is_stopping)
    }

    /// Obtain the Stop handle on the thread that will own the active run.
    pub fn interrupt_handle(&self) -> Result<Interrupt, String> {
        let resources = self
            .resources
            .as_ref()
            .ok_or("The hardware application is stopped.")?;
        Ok(Interrupt {
            resources: resources.interrupt_handle()?,
            callbacks: self.callbacks.clone(),
            owner: thread::current(),
        })
    }

    fn initialize(&mut self, deadline: Instant) -> Result<(), String> {
        let layout = self.resource_worker()?.bound_layout(remaining(deadline)?)?;
        self.cadences = layout.cadences;
        self.controller = layout.controller;
        let count = self.cadences.len() as u32;
        for index in 0..count {
            let metadata = match self.invoke(
                index,
                1,
                0..MAX_LOGICAL_WINDOW_NS,
                Action::Describe,
                deadline,
                false,
            )? {
                Outcome::Metadata(metadata) => metadata,
                Outcome::SetupFailed(detail) => return Err(detail),
                _ => {
                    return Err(format!(
                        "Hardware slot {} did not describe itself.",
                        index + 1
                    ));
                }
            };
            if metadata.sdk_revision != phoxal::SOURCE_REVISION || !metadata.resources.is_empty() {
                return Err(format!(
                    "Hardware slot {} is incompatible with this Host.",
                    index + 1
                ));
            }
            self.slots.push(Slot {
                metadata,
                boot_logs: Vec::new(),
                sequence: 1,
            });
        }
        for index in 0..count {
            let boot = Action::Boot {
                configuration: None,
            };
            let outcome = self.invoke(index, 2, 0..MAX_LOGICAL_WINDOW_NS, boot, deadline, false)?;
            let effects = admit_effects(outcome, false)?;
            let slot = &mut self.slots[index as usize];
            slot.sequence = 2;
            slot.boot_logs = effects.logs;
        }
        self.resource_worker()?
            .command(Command::CheckCold, remaining(deadline)?)
    }

    /// Grant device authority once, after all slots have initialized cold.
    fn activate(&mut self) -> Result<(), String> {
        if self.phase != Phase::Ready {
            return Err("Activate a hardware application that is ready to run.".into());
        }
        self.resource_worker()?
            .command(Command::Activate, CALLBACK_LIMIT)?;
        self.phase = Phase::Active;
        Ok(())
    }

    /// Run one scheduled slot against the caller's logical time and wall-clock budget.
    /// An admitted callback failure revokes the entire application's resource authority.
    fn tick(
        &mut self,
        slot: u32,
        time_ns: u64,
        deadline_ns: u64,
        budget: Duration,
        capture_ports: bool,
    ) -> Result<Effects, String> {
        if self.phase != Phase::Active {
            return Err("Activate the hardware application before running its slots.".into());
        }
        let Some(entry) = self.slots.get(slot as usize) else {
            return Err("Choose a slot from this hardware application's description.".into());
        };
        if time_ns < self.last_time_ns
            || deadline_ns <= time_ns
            || deadline_ns - time_ns > MAX_LOGICAL_WINDOW_NS
        {
            return Err("Hardware callback time is outside the current execution.".into());
        }
        if budget.is_zero() || budget > CALLBACK_LIMIT {
            return Err("Hardware callback budget must be positive and at most one second.".into());
        }
        let sequence = entry
            .sequence
            .checked_add(1)
            .ok_or("Hardware callback sequence exhausted.")?;
        let outcome = if self.resource_worker()?.is_finished() {
            Err("The hardware resource service stopped.".into())
        } else {
            self.invoke(
                slot,
                sequence,
                time_ns..deadline_ns,
                Action::Tick,
                Instant::now() + budget,
                capture_ports,
            )
            .and_then(|outcome| admit_effects(outcome, capture_ports))
        };
        let effects = outcome?;
        self.slots[slot as usize].sequence = sequence;
        self.last_time_ns = time_ns;
        Ok(effects)
    }

    fn stage_controller(
        &mut self,
        delivery: PortDelivery,
        started: Instant,
        time_ns: u64,
        callback_budget_ns: u64,
        wall_deadline: Instant,
    ) -> Result<(), String> {
        let deadline = delivery.deadline.min(wall_deadline);
        if self.stop_requested() || delivery.answer.is_closed() {
            return Ok(());
        }
        // A scheduled callback can run until its wall deadline. Retire the stamp
        // early enough that any consumer which sees it has that entire budget.
        let expires_ns = u64::try_from(
            delivery
                .deadline
                .saturating_duration_since(started)
                .as_nanos(),
        )
        .map_err(|_| "Controller command deadline exceeds the execution time range.")?
        .saturating_sub(callback_budget_ns);
        if Instant::now() >= deadline || time_ns >= expires_ns {
            let _ = delivery
                .answer
                .send(Err("The Controller command expired before staging.".into()));
            return Ok(());
        }
        let slot = self
            .slots
            .get(delivery.slot as usize)
            .ok_or("The Controller command has no physical slot.")?;
        let sequence = slot
            .sequence
            .checked_add(1)
            .ok_or("Hardware callback sequence exhausted.")?;
        let command = WireCommand {
            path: delivery.port,
            stamp: Stamp {
                epoch: Epoch {
                    run: self.generation.get(),
                    host: Some(1),
                },
                published_at_ns: time_ns,
                valid_until_ns: Some(expires_ns),
            },
            continuous: delivery.continuous,
            payload: delivery.payload,
        };
        let outcome = self.invoke(
            delivery.slot,
            sequence,
            time_ns..expires_ns.min(time_ns.saturating_add(MAX_LOGICAL_WINDOW_NS)),
            Action::PortCommand(command),
            deadline,
            false,
        )?;
        let Outcome::PortCommand(result) = outcome else {
            return Err(
                "The hardware application returned an invalid Controller command outcome.".into(),
            );
        };
        self.slots[delivery.slot as usize].sequence = sequence;
        self.last_time_ns = time_ns;
        let _ = delivery.answer.send(result.map_err(|error| {
            use phoxal::api::Error;
            match error {
                Error::InvalidFrame => {
                    "This command does not match the compiled Controller input contract.".into()
                }
                Error::Expired => "The Controller command expired before staging.".into(),
                Error::Capacity => "The Controller command queue is full.".into(),
                error => format!("The Controller rejected the command ({error:?})."),
            }
        }));
        Ok(())
    }

    fn invoke(
        &mut self,
        slot: u32,
        sequence: u64,
        window: Range<u64>,
        action: Action,
        deadline: Instant,
        capture_ports: bool,
    ) -> Result<Outcome, String> {
        let timeout = remaining(deadline)?.min(CALLBACK_LIMIT);
        let request = Request {
            slot,
            run_generation: self.generation.get(),
            host_generation: 1,
            sequence,
            time_ns: window.start,
            deadline_ns: window.end,
            capture_ports,
            action,
            samples: Vec::new(),
        };
        self.process
            .call_driver(&request, timeout)
            .map(|reply| reply.outcome)
            .map_err(|error| {
                let detail = match error {
                    phoxal_runtime::Error::Trap(detail) => detail,
                    error => error.to_string(),
                };
                format!("Hardware slot {}: {detail}", slot + 1)
            })
    }

    fn resource_worker(&mut self) -> Result<&mut Worker, String> {
        self.resources
            .as_mut()
            .ok_or_else(|| "The hardware application is stopped.".into())
    }

    /// Revoke GPIO authority, collect failures applying safe values, and reap the process.
    pub fn stop(&mut self) -> StopReport {
        self.phase = Phase::Stopped;
        let worker = self.resources.take();
        if let Some(worker) = &worker {
            worker.revoke();
        }
        // The sandbox owns its received USB descriptors. Retire it while the
        // resource supervisor releases GPIO and serial and still owns the locks.
        self.process.retire();
        let report = worker.map_or_else(StopReport::default, Worker::join);
        self.admission = None;
        report
    }

    fn retire_with(&mut self, mut diagnostic: String) -> String {
        if self.callbacks.is_interrupted() {
            diagnostic = "Hardware test stopped.".into();
        }
        self.stop().finish::<()>(Err(diagnostic)).unwrap_err()
    }
}

impl Drop for Application {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

fn remaining(deadline: Instant) -> Result<Duration, String> {
    deadline
        .checked_duration_since(Instant::now())
        .filter(|left| !left.is_zero())
        .ok_or_else(|| "Hardware application deadline expired.".into())
}

fn admit_effects(outcome: Outcome, capture_ports: bool) -> Result<Effects, String> {
    match outcome {
        Outcome::Applied(effects)
            if effects.efforts.is_empty() && (capture_ports || effects.port_capture.is_none()) =>
        {
            Ok(effects)
        }
        _ => Err(
            "The hardware application returned effects outside its native GPIO contract.".into(),
        ),
    }
}
