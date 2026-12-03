//! Dispatch independent native callbacks without admitting effects out of order.
use super::{Action, Origin, Outcome, Request, Scope, Slot, State, application::Running, driver};
use crate::runtime::Error;
use bevy::tasks::TaskPoolBuilder;
#[cfg(test)]
use std::sync::atomic::Ordering;

const MAX_PARALLEL_HOSTS: usize = 4;
type Due = (Scope, Origin, usize);

struct Callback {
    origin: Origin,
    slot: Slot,
    request: Request,
}

impl Callback {
    fn fuel(&self) -> u64 {
        self.slot.driver.configuration.fuel_per_callback
    }
}

type Reply = Result<driver::Reply, Error>;

struct InFlight {
    call: Callback,
    application: Option<Running>,
    reply: Option<Reply>,
}

impl State {
    pub(super) fn periodic_callbacks(
        &mut self,
        due: Vec<Due>,
        now: u64,
        generation: u64,
    ) -> Result<(), String> {
        let mut due = due.into_iter().peekable();
        while let Some((_, origin, index)) = due.next() {
            if self.is_interrupted() {
                return Err("Run stopped".into());
            }
            if self.hosts[&origin].application.is_none() {
                continue;
            }

            let first = self.periodic_request(origin, index, now, generation)?;
            if let Some((_, next, _)) = due.peek()
                && *next != first.origin
                && self.hosts[next].application.is_some()
            {
                let mut calls = Vec::with_capacity(MAX_PARALLEL_HOSTS);
                calls.push(first);
                while calls.len() < MAX_PARALLEL_HOSTS
                    && let Some((_, next, _)) = due.peek()
                    && self.hosts[next].application.is_some()
                    && calls.iter().all(|call| &call.origin != next)
                {
                    let (_, origin, index) = due.next().unwrap();
                    calls.push(self.periodic_request(origin, index, now, generation)?);
                }
                self.invoke_parallel(calls)?;
            } else {
                let reply = self.invoke_application(&first.origin, &first.request, first.fuel());
                self.admit_periodic(first, reply)?;
            }
        }
        if self.is_interrupted() {
            return Err("Run stopped".into());
        }
        Ok(())
    }

    fn invoke_parallel(&mut self, calls: Vec<Callback>) -> Result<(), String> {
        let mut flights = Vec::with_capacity(calls.len());
        for call in calls {
            let (application, reply) = match self.reserve_invocation(&call.origin, call.fuel()) {
                Ok(()) => (
                    self.hosts.get_mut(&call.origin).unwrap().application.take(),
                    None,
                ),
                Err(error) => (None, Some(Err(error))),
            };
            flights.push(InFlight {
                call,
                application,
                reply,
            });
        }
        let pool = self.periodic_pool.get_or_insert_with(|| {
            TaskPoolBuilder::new()
                .num_threads(MAX_PARALLEL_HOSTS)
                .thread_name("phoxal-host".into())
                .build()
        });
        #[cfg(test)]
        let calls_in_progress = self.parallel_calls_in_progress.as_deref();
        #[cfg(test)]
        if let Some(probe) = &self.call_in_progress {
            probe.store(true, Ordering::Release);
        }
        pool.scope(|scope| {
            for InFlight {
                call,
                application,
                reply,
            } in &mut flights
            {
                if let Some(application) = application {
                    scope.spawn(async move {
                        #[cfg(test)]
                        if let Some(probe) = calls_in_progress {
                            probe.fetch_add(1, Ordering::AcqRel);
                        }
                        let result = application.call_driver(&call.request);
                        #[cfg(test)]
                        if let Some(probe) = calls_in_progress {
                            probe.fetch_sub(1, Ordering::AcqRel);
                        }
                        *reply = Some(result);
                    });
                }
            }
        });
        #[cfg(test)]
        if let Some(probe) = &self.call_in_progress {
            probe.store(false, Ordering::Release);
        }

        // Restore ownership before retiring a fault or observing Stop.
        for flight in &mut flights {
            if let Some(application) = flight.application.take() {
                self.hosts.get_mut(&flight.call.origin).unwrap().application = Some(application);
            }
        }
        for flight in flights {
            self.admit_periodic(flight.call, flight.reply.expect("periodic Host reply"))?;
        }
        Ok(())
    }

    fn periodic_request(
        &mut self,
        origin: Origin,
        index: usize,
        now: u64,
        generation: u64,
    ) -> Result<Callback, String> {
        let slot = self.prepared.hosts[&origin].slots[index].clone();
        let sequence = self.hosts[&origin].sequence[index]
            .checked_add(1)
            .ok_or("Host sequence overflow")?;
        let booted = self.hosts[&origin].booted[index];
        let deadline = now
            .checked_add(slot.driver.configuration.tick_ns.min(1_000_000_000))
            .ok_or("Callback deadline overflow")?;
        let samples = self.samples_for(&slot, now);
        let mut request = Request {
            slot: index as u32,
            run_generation: generation,
            host_generation: 1,
            sequence,
            time_ns: now,
            deadline_ns: deadline,
            action: if booted {
                Action::Tick
            } else {
                Action::Boot {
                    configuration: slot.configuration.clone(),
                }
            },
            samples,
            capture_ports: false,
        };
        if !self.hosts[&origin]
            .application
            .as_ref()
            .unwrap()
            .request_fits(&request)
        {
            return Err(
                "Captured callback input is invalid or exceeds the portable message bound".into(),
            );
        }
        let host = self.hosts.get_mut(&origin).unwrap();
        host.sequence[index] = sequence;
        self.arm_port_capture(&origin, &mut request);
        Ok(Callback {
            origin,
            slot,
            request,
        })
    }

    fn admit_periodic(&mut self, call: Callback, reply: Reply) -> Result<(), String> {
        if self.is_interrupted() {
            return Err("Run stopped".into());
        }
        let Callback {
            origin,
            slot,
            request,
        } = call;
        match self.collect_host_activity(&origin, request.capture_ports, reply) {
            Ok(reply) => match reply.outcome {
                Outcome::Applied(effects) => {
                    self.apply_effects(&origin, &slot, &request, effects)?
                }
                Outcome::Fault(error) => {
                    let name = slot
                        .driver
                        .scope
                        .iter()
                        .map(|id| id.as_str())
                        .collect::<Vec<_>>()
                        .join("/");
                    self.fault(&origin, format!("{name} callback failed: {error:?}"));
                }
                _ => self.fault(&origin, "Unexpected callback outcome".into()),
            },
            Err(error) => self.fault(&origin, error.to_string()),
        }
        Ok(())
    }
}
