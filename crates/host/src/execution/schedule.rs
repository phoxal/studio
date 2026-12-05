//! Execute admitted hardware callbacks against a monotonic wall clock.

use std::{
    collections::BTreeSet,
    sync::mpsc::Receiver,
    thread,
    time::{Duration, Instant},
};

use serde::Serialize;

use crate::{
    controller_observation::ControllerObservations,
    resources::{RunWindow, protocol::Cadence},
};

use super::{Application, MAX_LOGICAL_WINDOW_NS, PortDelivery};

const SECOND_NS: u128 = 1_000_000_000;
const SUPERVISION_INTERVAL: Duration = Duration::from_millis(100);

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RunEnd {
    DurationElapsed,
    StopRequested,
}

#[derive(Debug, Serialize)]
pub struct RunReport {
    pub reason: RunEnd,
    pub boundaries: u64,
    pub callbacks: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ddsm115_brake_acknowledgements: Option<usize>,
}

struct Schedule {
    drivers: Vec<(u32, u64)>,
    programs: Vec<u32>,
    rates: BTreeSet<u32>,
    budget_ns: u64,
}

impl Application {
    /// Activate this prepared candidate for a bounded local hardware test.
    /// The caller must have explicit execution authority and a Stop handle on this thread.
    pub fn run_for(self, duration: Duration) -> Result<RunReport, String> {
        self.run_for_observed(duration, None, None, |_| Ok(()))
    }

    pub(crate) fn run_for_observed(
        mut self,
        duration: Duration,
        deliveries: Option<&Receiver<PortDelivery>>,
        observations: Option<&ControllerObservations>,
        activated: impl FnOnce(Instant) -> Result<(), String>,
    ) -> Result<RunReport, String> {
        let duration_ns = u64::try_from(duration.as_nanos())
            .ok()
            .filter(|&ns| ns > 0)
            .ok_or("Choose a positive hardware test duration representable in nanoseconds.")?;
        let schedule = Schedule::new(&self.cadences);
        let result = if self.stop_requested() {
            Ok(report(RunEnd::StopRequested, 0, 0))
        } else {
            match self.activate() {
                Ok(()) => {
                    schedule.drive(&mut self, duration_ns, deliveries, observations, activated)
                }
                Err(_) if self.stop_requested() => Ok(report(RunEnd::StopRequested, 0, 0)),
                Err(error) => Err(error),
            }
        };
        if let Some(observations) = observations {
            observations.end(Instant::now());
        }
        let released = self.stop();
        let acknowledgements = released.ddsm115_brake_acknowledgements;
        released.finish(result).map(|mut report| {
            report.ddsm115_brake_acknowledgements = acknowledgements;
            report
        })
    }
}

impl Schedule {
    fn new(cadences: &[Cadence]) -> Self {
        let mut schedule = Self {
            drivers: Vec::new(),
            programs: Vec::new(),
            rates: BTreeSet::new(),
            budget_ns: MAX_LOGICAL_WINDOW_NS,
        };
        for (index, cadence) in cadences.iter().enumerate() {
            match cadence {
                Cadence::Driver { period_ns } => {
                    schedule.drivers.push((index as u32, *period_ns));
                    schedule.budget_ns = schedule.budget_ns.min(*period_ns);
                }
                Cadence::Program { rates_hz } => {
                    schedule.programs.push(index as u32);
                    schedule.rates.extend(rates_hz);
                }
            }
        }
        if let Some(rate) = schedule.rates.last() {
            schedule.budget_ns = schedule.budget_ns.min(SECOND_NS as u64 / u64::from(*rate));
        }
        schedule
    }

    fn next_boundary(&self, after_ns: u64) -> Option<u64> {
        let after_ns = u128::from(after_ns);
        let driver_wakes = self.drivers.iter().map(|(_, ns)| {
            let ns = u128::from(*ns);
            (after_ns / ns + 1) * ns
        });
        // The SDK counts periodic occurrences with floor(now * hz / 1s).
        // Round each boundary up once, from time zero, to match it without drift.
        let program_wakes = self.rates.iter().map(|hz| {
            let hz = u128::from(*hz);
            let occurrence = after_ns * hz / SECOND_NS + 1;
            (occurrence * SECOND_NS).div_ceil(hz)
        });
        u64::try_from(driver_wakes.chain(program_wakes).min()?).ok()
    }

    fn due(&self, at_ns: u64) -> impl Iterator<Item = u32> + '_ {
        let drivers = self
            .drivers
            .iter()
            .filter_map(move |&(slot, period_ns)| at_ns.is_multiple_of(period_ns).then_some(slot));
        self.programs.iter().copied().chain(drivers)
    }

    fn drive(
        &self,
        application: &mut Application,
        duration_ns: u64,
        deliveries: Option<&Receiver<PortDelivery>>,
        observations: Option<&ControllerObservations>,
        activated: impl FnOnce(Instant) -> Result<(), String>,
    ) -> Result<RunReport, String> {
        let started = Instant::now();
        let expiry = started
            .checked_add(Duration::from_nanos(duration_ns))
            .ok_or("Hardware test duration exceeds the system clock range.")?;
        application.resource_worker()?.start_clock(RunWindow {
            start: started,
            end: expiry,
        })?;
        activated(expiry)?;
        if let Some(observations) = observations {
            observations.start(started);
        }
        let mut time_ns = 0;
        let mut boundaries: u64 = 0;
        let mut callbacks: u64 = 0;
        loop {
            let next = self.next_boundary(time_ns).unwrap_or(duration_ns);
            let wake = started + Duration::from_nanos(next.min(duration_ns));
            while !application.stop_requested() {
                if application.resource_worker()?.is_finished() {
                    // Revocation closes the resource channel before interrupting the callback socket.
                    if application.stop_requested() {
                        break;
                    }
                    return Err("The hardware resource service stopped.".into());
                }
                let delay = wake.saturating_duration_since(Instant::now());
                if delay.is_zero() {
                    break;
                }
                thread::park_timeout(delay.min(SUPERVISION_INTERVAL));
            }
            if application.stop_requested() {
                return Ok(report(RunEnd::StopRequested, boundaries, callbacks));
            }
            if Instant::now() >= expiry {
                return Ok(report(RunEnd::DurationElapsed, boundaries, callbacks));
            }

            let logical_deadline = next.saturating_add(self.budget_ns);
            let wall_deadline = started + Duration::from_nanos(logical_deadline.min(duration_ns));
            // A late boundary is a fault. Never send a burst of expired callbacks to hardware.
            for slot in self.due(next) {
                if application.stop_requested() {
                    return Ok(report(RunEnd::StopRequested, boundaries, callbacks));
                }
                let wall_budget = wall_deadline.saturating_duration_since(Instant::now());
                if wall_budget.is_zero() {
                    return Err(format!(
                        "Hardware slot {} missed its callback deadline at {next} ns.",
                        slot + 1
                    ));
                }
                let capture = observations.filter(|observations| observations.captures(slot));
                match application.tick(slot, next, logical_deadline, wall_budget, capture.is_some())
                {
                    Ok(effects) => {
                        if let (Some(observations), Some(capture)) = (capture, effects.port_capture)
                        {
                            observations.record(slot, application.generation, next, capture);
                        }
                        callbacks = callbacks.saturating_add(1);
                    }
                    Err(_) if application.stop_requested() => {
                        return Ok(report(RunEnd::StopRequested, boundaries, callbacks));
                    }
                    Err(error) => return Err(error),
                }
            }
            if let Some(deliveries) = deliveries
                && let Ok(delivery) = deliveries.try_recv()
            {
                match application.stage_controller(
                    delivery,
                    started,
                    next,
                    self.budget_ns,
                    wall_deadline,
                ) {
                    Ok(()) => (),
                    Err(_) if application.stop_requested() => {
                        return Ok(report(RunEnd::StopRequested, boundaries, callbacks));
                    }
                    Err(error) => return Err(error),
                }
            }
            boundaries = boundaries.saturating_add(1);
            time_ns = next;
        }
    }
}

fn report(reason: RunEnd, boundaries: u64, callbacks: u64) -> RunReport {
    RunReport {
        reason,
        boundaries,
        callbacks,
        ddsm115_brake_acknowledgements: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nonintegral_program_steps_have_no_drift_and_programs_precede_due_drivers() {
        let schedule = Schedule::new(&[
            Cadence::Driver {
                period_ns: 20_000_000,
            },
            Cadence::Program {
                rates_hz: vec![30, 50],
            },
            Cadence::Program {
                rates_hz: Vec::new(),
            },
            Cadence::Driver {
                period_ns: 50_000_000,
            },
        ]);
        assert_eq!(schedule.next_boundary(0), Some(20_000_000));
        assert_eq!(schedule.next_boundary(20_000_000), Some(33_333_334));
        assert_eq!(schedule.next_boundary(33_333_334), Some(40_000_000));
        assert_eq!(schedule.next_boundary(60_000_000), Some(66_666_667));
        assert_eq!(schedule.next_boundary(990_000_000), Some(1_000_000_000));
        assert_eq!(schedule.next_boundary(u64::MAX), None);
        assert_eq!(schedule.due(100_000_000).collect::<Vec<_>>(), [1, 2, 0, 3]);
        assert_eq!(schedule.due(33_333_334).collect::<Vec<_>>(), [1, 2]);
    }
}
