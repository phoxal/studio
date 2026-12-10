//! The Host retains device authority while an isolated application uses scoped proxies.

use std::{
    collections::BTreeSet,
    time::{Duration, Instant},
};

use phoxal::driver::MAX_DRIVERS;

#[cfg(target_os = "linux")]
use super::serial::{DemandResult, StatusBus};
use super::{
    AccessError, GpioInput, GpioLease, GpioOutput, ReleaseFailure,
    protocol::{
        ApplicationLayout, Cadence, ControllerPortKind, Direction, MAX_CONTROLLER_PORTS,
        MAX_REQUEST_BYTES, Reply, Request,
    },
};
use crate::gpio_review::{Mode, Selection};
#[cfg(target_os = "linux")]
use crate::{
    serial_inventory::Reservation,
    serial_review::{ClaimedBus, SerialMode},
    usb_bindings,
};

pub struct ResourceBroker {
    lease: GpioLease,
    grants: Vec<Grant>,
    state: State,
    layout: Option<ApplicationLayout>,
    cold_io_requested: bool,
    #[cfg(target_os = "linux")]
    serial_ports: Vec<SerialPort>,
    #[cfg(target_os = "linux")]
    usb_ports: Vec<UsbPort>,
}

#[derive(Clone, Copy)]
enum State {
    Binding,
    Bound,
    Active,
    Stopped,
}

struct Grant {
    occurrence: Vec<String>,
    requirement: String,
    endpoint: Endpoint,
    bound: bool,
}

enum Endpoint {
    Input(GpioInput),
    Output(GpioOutput),
    #[cfg(target_os = "linux")]
    SerialInput(usize),
    #[cfg(target_os = "linux")]
    SerialQuery {
        bus: usize,
        station: usize,
        motion: bool,
    },
    #[cfg(target_os = "linux")]
    Usb(usize),
}

#[cfg(target_os = "linux")]
struct SerialPort {
    alias: String,
    baud: u32,
    port: Reservation,
    status: Option<StatusBus>,
}

#[cfg(target_os = "linux")]
struct UsbPort {
    host_interface: String,
    selection: crate::usb_inventory::Selection,
    claim: Option<crate::usb_inventory::Claim>,
}

impl Endpoint {
    fn direction(&self) -> Direction {
        match self {
            Self::Input(_) => Direction::Input,
            Self::Output(_) => Direction::Output,
            #[cfg(target_os = "linux")]
            Self::SerialInput(_) => Direction::SerialInput,
            #[cfg(target_os = "linux")]
            Self::SerialQuery { motion: true, .. } => Direction::Ddsm115Drive,
            #[cfg(target_os = "linux")]
            Self::SerialQuery { .. } => Direction::SerialQuery,
            #[cfg(target_os = "linux")]
            Self::Usb(_) => Direction::Usb,
        }
    }
}

/// GPIO demands share the scheduler's monotonic clock and cannot outlive the run.
#[derive(Clone, Copy)]
pub(crate) struct RunWindow {
    pub(crate) start: Instant,
    pub(crate) end: Instant,
}

impl RunWindow {
    fn deadline(self, valid_until_ns: u64) -> Instant {
        self.start + Duration::from_nanos(valid_until_ns).min(self.end - self.start)
    }
}

impl ResourceBroker {
    /// Build the complete grant table from the selections that produced the lease.
    pub fn new(lease: GpioLease, selections: &[Selection]) -> Result<Self, String> {
        let scopes = selections
            .iter()
            .map(|selection| {
                selection
                    .occurrence
                    .iter()
                    .map(String::as_str)
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>();
        let declarations = scopes
            .iter()
            .zip(selections)
            .map(|(scope, selection)| (scope.as_slice(), selection.requirement.as_str()))
            .collect::<Vec<_>>();
        let (grants, lease) = lease.prepare(&declarations, |mut access| {
            scopes
                .iter()
                .zip(selections)
                .map(|(scope, selection)| {
                    let id = selection.requirement.as_str();
                    let endpoint = match selection.mode {
                        Mode::Input {} => Endpoint::Input(access.gpio_input(scope, id)?),
                        Mode::Output { .. } => Endpoint::Output(access.gpio_output(scope, id)?),
                    };
                    Ok(Grant {
                        occurrence: selection.occurrence.clone(),
                        requirement: selection.requirement.clone(),
                        endpoint,
                        bound: false,
                    })
                })
                .collect::<Result<Vec<_>, String>>()
        })?;
        Ok(Self {
            lease,
            grants,
            state: State::Binding,
            layout: None,
            cold_io_requested: false,
            #[cfg(target_os = "linux")]
            serial_ports: Vec::new(),
            #[cfg(target_os = "linux")]
            usb_ports: Vec::new(),
        })
    }

    pub(crate) fn take_layout(&mut self) -> Option<ApplicationLayout> {
        self.layout.take()
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn add_serial_buses(&mut self, serial: Vec<ClaimedBus>) -> Result<(), String> {
        let serial_grants = serial
            .iter()
            .map(|bus| match &bus.mode {
                SerialMode::Input(_) => 1,
                SerialMode::Ddsm115 { stations, .. } => stations.len(),
            })
            .sum::<usize>();
        if self.grants.len() + serial_grants > super::protocol::MAX_GRANTS {
            return Err("The hardware candidate exceeds its resource grant limit.".into());
        }
        for ClaimedBus {
            alias,
            baud,
            mode,
            port,
        } in serial
        {
            let bus = self.serial_ports.len();
            let status = match mode {
                SerialMode::Input(requirement) => {
                    self.grants.push(Grant {
                        occurrence: requirement.occurrence,
                        requirement: requirement.id,
                        endpoint: Endpoint::SerialInput(bus),
                        bound: false,
                    });
                    None
                }
                SerialMode::Ddsm115 {
                    stations,
                    reply_timeout,
                } => {
                    let status = StatusBus::new(&stations, reply_timeout);
                    self.grants.extend(stations.into_iter().enumerate().map(
                        |(station, selection)| Grant {
                            occurrence: selection.occurrence,
                            requirement: selection.requirement,
                            endpoint: Endpoint::SerialQuery {
                                bus,
                                station,
                                motion: selection.max_rpm.is_some(),
                            },
                            bound: false,
                        },
                    ));
                    Some(status)
                }
            };
            self.serial_ports.push(SerialPort {
                alias,
                baud,
                port,
                status,
            });
        }
        Ok(())
    }

    pub(crate) fn require_cold_initialization(&self) -> Result<(), String> {
        if self.cold_io_requested {
            return Err(
                "The hardware application requested device I/O during initialization.".into(),
            );
        }
        match self.state {
            State::Bound => Ok(()),
            _ => Err("The hardware application has no cold resource bindings.".into()),
        }
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn add_usb_ports(&mut self, usb: Vec<usb_bindings::Resolved>) -> Result<(), String> {
        if self.grants.len() + usb.len() > super::protocol::MAX_GRANTS {
            return Err("The hardware candidate exceeds its resource grant limit.".into());
        }
        for port in usb {
            self.grants.push(Grant {
                occurrence: port.occurrence,
                requirement: port.requirement,
                endpoint: Endpoint::Usb(self.usb_ports.len()),
                bound: false,
            });
            self.usb_ports.push(UsbPort {
                host_interface: port.host_interface,
                selection: port.selection,
                claim: None,
            });
        }
        Ok(())
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn usb_file(&self, grant: u16) -> Option<&std::fs::File> {
        let endpoint = self.grants.get(usize::from(grant))?;
        let Endpoint::Usb(index) = endpoint.endpoint else {
            return None;
        };
        self.usb_ports[index]
            .claim
            .as_ref()
            .map(|claim| &claim.file)
    }

    #[cfg(target_os = "linux")]
    fn open_usb(&mut self, grant: u16, window: Option<RunWindow>) -> Reply {
        let Some(window) = window else {
            return Reply::Denied;
        };
        if Instant::now() >= window.end {
            return Reply::Expired;
        }
        let Some(Grant {
            endpoint: Endpoint::Usb(index),
            ..
        }) = self.grants.get(usize::from(grant))
        else {
            return Reply::Denied;
        };
        let port = &mut self.usb_ports[*index];
        let Some(claim) = &mut port.claim else {
            return Reply::Denied;
        };
        match port.selection.refresh(claim) {
            Ok(true) => Reply::UsbOpened { grant },
            Ok(false) => Reply::Pending,
            Err(error) => {
                tracing::warn!(interface = %port.host_interface, %error, "USB attachment review failed during execution");
                Reply::Failed
            }
        }
    }

    /// The supervisor calls this after successful application initialization.
    pub(crate) fn activate(&mut self) -> Result<(), String> {
        self.require_cold_initialization()?;
        #[cfg(target_os = "linux")]
        for port in &mut self.usb_ports {
            let claim = port
                .selection
                .claim()
                .map_err(|error| format!("USB interface {}: {error}", port.host_interface))?;
            port.claim = Some(claim);
        }
        #[cfg(target_os = "linux")]
        for binding in &mut self.serial_ports {
            binding.port.activate(binding.baud).map_err(|error| {
                format!("Cannot activate serial device {}: {error}", binding.alias)
            })?;
        }
        self.lease.activate()?;
        self.state = State::Active;
        Ok(())
    }

    pub(crate) fn stop(&mut self) -> Vec<ReleaseFailure> {
        self.state = State::Stopped;
        self.lease.release()
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn release_serial_buses(&mut self) -> (Vec<String>, Option<usize>) {
        let mut failures = Vec::new();
        let mut brake_acknowledgements = None;
        for mut binding in self.serial_ports.drain(..) {
            if let Some(status) = &mut binding.status {
                failures.extend(
                    status
                        .stop(&mut binding.port)
                        .into_iter()
                        .map(|error| format!("{}: {error}", binding.alias)),
                );
                if let Some(count) = status.brake_acknowledgements() {
                    *brake_acknowledgements.get_or_insert(0) += count;
                }
            }
            if let Err(error) = binding.port.release() {
                failures.push(format!(
                    "Cannot release serial device {}: {error}",
                    binding.alias
                ));
            }
        }
        (failures, brake_acknowledgements)
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn next_expiry(&self, now: Instant, window: Option<RunWindow>) -> Option<Instant> {
        let gpio = self.lease.next_output_expiry();
        if !window.is_some_and(|window| now < window.end) {
            return gpio;
        }
        self.serial_ports
            .iter()
            .filter_map(|binding| binding.status.as_ref()?.next_work(now))
            .chain(gpio)
            .min()
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn service_resources(
        &mut self,
        now: Instant,
        window: Option<RunWindow>,
    ) -> Result<(), String> {
        self.lease.expire_outputs(now)?;
        if let Some(window) = window {
            for binding in &mut self.serial_ports {
                if let Some(status) = &mut binding.status {
                    status
                        .service(&mut binding.port, window.end)
                        .map_err(|error| format!("{}: {error}", binding.alias))?;
                }
            }
        }
        Ok(())
    }

    pub(crate) fn handle(
        &mut self,
        frame: &[u8],
        window: Option<RunWindow>,
    ) -> Result<Reply, String> {
        if frame.len() > MAX_REQUEST_BYTES {
            return Err("Hardware resource request exceeds its byte limit.".into());
        }
        let request = serde_json::from_slice(frame)
            .map_err(|error| format!("Invalid hardware resource request: {error}"))?;
        #[cfg(target_os = "linux")]
        if let Request::Query { grant } = &request
            && matches!(self.state, State::Active)
        {
            return self.poll_status(*grant, window);
        }
        #[cfg(target_os = "linux")]
        if let Request::Drive {
            grant,
            rpm,
            valid_until_ns,
        } = &request
            && matches!(self.state, State::Active)
        {
            return Ok(self.drive_serial(*grant, *rpm, *valid_until_ns, window));
        }
        Ok(self.dispatch(request, window))
    }

    #[cfg(target_os = "linux")]
    fn poll_status(&mut self, grant: u16, window: Option<RunWindow>) -> Result<Reply, String> {
        let Some(window) = window else {
            return Ok(Reply::Denied);
        };
        if Instant::now() >= window.end {
            return Ok(Reply::Expired);
        }
        let Some(Grant {
            endpoint: Endpoint::SerialQuery { bus, station, .. },
            ..
        }) = self.grants.get(usize::from(grant))
        else {
            return Ok(Reply::Denied);
        };
        let binding = &mut self.serial_ports[*bus];
        let status = binding
            .status
            .as_mut()
            .expect("query grants refer to an addressed bus");
        let result = status.poll(*station, Instant::now());
        let Some(sample) = result else {
            return Ok(Reply::Pending);
        };
        let requested_at_ns =
            u64::try_from(sample.requested_at.duration_since(window.start).as_nanos())
                .map_err(|_| "The serial sample timestamp exceeds the hardware clock range.")?;
        Ok(Reply::Sample {
            bytes: sample.bytes.to_vec(),
            requested_at_ns,
            kind: sample.kind,
        })
    }

    #[cfg(target_os = "linux")]
    fn drive_serial(
        &mut self,
        grant: u16,
        rpm: i16,
        valid_until_ns: u64,
        window: Option<RunWindow>,
    ) -> Reply {
        let Some(window) = window else {
            return Reply::Denied;
        };
        let Some(Grant {
            endpoint:
                Endpoint::SerialQuery {
                    bus,
                    station,
                    motion: true,
                },
            ..
        }) = self.grants.get(usize::from(grant))
        else {
            return Reply::Denied;
        };
        let status = self.serial_ports[*bus]
            .status
            .as_mut()
            .expect("motion grants refer to an addressed bus");
        let now = Instant::now();
        let until = window.deadline(valid_until_ns);
        match status.drive(*station, rpm, now, until) {
            DemandResult::Accepted => Reply::Accepted,
            DemandResult::Denied => Reply::Denied,
            DemandResult::Expired => Reply::Expired,
            DemandResult::OutOfRange => Reply::OutOfRange,
        }
    }

    fn dispatch(&mut self, request: Request, window: Option<RunWindow>) -> Reply {
        if matches!(self.state, State::Stopped) {
            return Reply::Denied;
        }
        match request {
            Request::Read { .. }
            | Request::Write { .. }
            | Request::Receive { .. }
            | Request::OpenUsb { .. }
            | Request::Query { .. }
            | Request::Drive { .. }
                if !matches!(self.state, State::Active) =>
            {
                self.cold_io_requested = true;
                Reply::Denied
            }
            Request::Bind {
                occurrence,
                requirement,
                direction,
            } if matches!(self.state, State::Binding) => {
                let grant = self.grants.iter_mut().enumerate().find(|(_, grant)| {
                    !grant.bound
                        && grant.occurrence == occurrence
                        && grant.requirement == requirement
                        && grant.endpoint.direction() == direction
                });
                match grant {
                    Some((index, grant)) => {
                        grant.bound = true;
                        #[cfg(target_os = "linux")]
                        if let Endpoint::SerialQuery {
                            bus, motion: true, ..
                        } = grant.endpoint
                        {
                            let status = self.serial_ports[bus]
                                .status
                                .as_ref()
                                .expect("motion grants refer to an addressed bus");
                            return Reply::DriveBound {
                                grant: index as u16,
                                minimum_valid_ns: status.minimum_validity().as_nanos() as u64,
                            };
                        }
                        Reply::Bound {
                            grant: index as u16,
                        }
                    }
                    None => Reply::Denied,
                }
            }
            Request::Ready(layout)
                if matches!(self.state, State::Binding)
                    && valid_layout(&layout)
                    && self.grants.iter().all(|grant| grant.bound) =>
            {
                self.layout = Some(layout);
                self.state = State::Bound;
                Reply::Accepted
            }
            Request::Read { grant } => match self.grants.get_mut(usize::from(grant)) {
                Some(Grant {
                    endpoint: Endpoint::Input(input),
                    ..
                }) => input
                    .read()
                    .map_or_else(resource_error, |value| Reply::Value { value }),
                _ => Reply::Denied,
            },
            #[cfg(target_os = "linux")]
            Request::OpenUsb { grant } => self.open_usb(grant, window),
            #[cfg(target_os = "linux")]
            Request::Receive { grant, limit } => {
                let Some(window) = window else {
                    return Reply::Denied;
                };
                if Instant::now() >= window.end {
                    return Reply::Expired;
                }
                let limit = usize::from(limit);
                let Some(Grant {
                    endpoint: Endpoint::SerialInput(bus),
                    ..
                }) = self.grants.get_mut(usize::from(grant))
                else {
                    return Reply::Denied;
                };
                if !(1..=phoxal::hardware::SERIAL_READ_LIMIT).contains(&limit) {
                    return Reply::Denied;
                }
                let mut bytes = vec![0; limit];
                self.serial_ports[*bus]
                    .port
                    .receive(&mut bytes)
                    .map_or(Reply::Failed, |length| {
                        bytes.truncate(length);
                        Reply::Data { bytes }
                    })
            }
            Request::Write {
                grant,
                value,
                valid_until_ns,
            } => match (window, self.grants.get_mut(usize::from(grant))) {
                (
                    Some(window),
                    Some(Grant {
                        endpoint: Endpoint::Output(output),
                        ..
                    }),
                ) => output
                    .write_until(value, window.deadline(valid_until_ns))
                    .map_or_else(resource_error, |()| Reply::Accepted),
                _ => Reply::Denied,
            },
            _ => Reply::Denied,
        }
    }
}

fn valid_layout(layout: &ApplicationLayout) -> bool {
    let mut names = BTreeSet::new();
    let mut writers = BTreeSet::new();
    valid_cadences(&layout.cadences)
        && layout.controller.len() <= MAX_CONTROLLER_PORTS
        && layout.controller.iter().all(|port| {
            (port.slot as usize) < layout.cadences.len()
                && phoxal::port::valid_path(&port.name)
                && phoxal::port::valid_path(&port.path)
                && names.insert(port.name.as_str())
                && (port.delivery.is_some() == (port.kind == ControllerPortKind::Command))
                && (port.kind != ControllerPortKind::Command
                    || writers.insert((port.slot, port.path.as_str())))
                && port.payload.is_object()
        })
}

fn valid_cadences(cadences: &[Cadence]) -> bool {
    cadences.len() <= MAX_DRIVERS
        && cadences
            .iter()
            .any(|cadence| matches!(cadence, Cadence::Driver { .. }))
        && cadences.iter().all(|cadence| match cadence {
            Cadence::Driver { period_ns } => *period_ns != 0,
            Cadence::Program { rates_hz } => {
                rates_hz.iter().all(|hz| (1..=1_000_000_000).contains(hz))
            }
        })
}

fn resource_error(error: AccessError) -> Reply {
    match error {
        AccessError::Inactive => Reply::Denied,
        AccessError::Expired => Reply::Expired,
        AccessError::Backend(_) => Reply::Failed,
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::RefCell, rc::Rc};

    use super::*;
    use crate::resources::{Binding, Gpio, GpioOwner, Requirement, protocol::ControllerPort};

    #[test]
    fn public_catalog_cannot_claim_missing_slots_or_multiple_command_writers() {
        let command = ControllerPort {
            name: "set".into(),
            slot: 0,
            path: "light.set".into(),
            kind: ControllerPortKind::Command,
            delivery: Some(crate::resources::protocol::ControllerDelivery::Discrete),
            payload: serde_json::json!({"type": "boolean"}),
        };
        let mut layout = ApplicationLayout {
            cadences: vec![Cadence::Driver {
                period_ns: 10_000_000,
            }],
            controller: vec![command.clone()],
        };
        assert!(valid_layout(&layout));
        layout.controller[0].delivery = None;
        assert!(!valid_layout(&layout));
        layout.controller[0] = command.clone();
        layout.controller[0].slot = 1;
        assert!(!valid_layout(&layout));
        layout.controller[0] = command.clone();
        layout.controller.push(ControllerPort {
            name: "alternate".into(),
            ..command
        });
        assert!(!valid_layout(&layout));
    }
    #[test]
    fn exact_application_bindings_precede_activation_and_old_handles_lose_authority() {
        let written = Rc::new(RefCell::new(Vec::new()));
        let mut owner = GpioOwner::default();
        let lease = owner
            .admit([Binding {
                requirement: Requirement {
                    occurrence: vec!["indicator".into()],
                    id: "output".into(),
                },
                endpoint: "fixture".into(),
                gpio: Gpio::Output {
                    safe: false,
                    write: Box::new({
                        let written = Rc::clone(&written);
                        move |value| {
                            written.borrow_mut().push(value);
                            Ok(())
                        }
                    }),
                },
            }])
            .unwrap();
        let mut broker = ResourceBroker::new(
            lease,
            &[Selection {
                occurrence: vec!["indicator".into()],
                requirement: "output".into(),
                interface: "computer/gpio".into(),
                chip: "fixture".into(),
                offset: 0,
                line_name: None,
                mode: Mode::Output { safe: false },
            }],
        )
        .unwrap();
        let start = Instant::now();
        let window = RunWindow {
            start,
            end: start + Duration::from_secs(30),
        };
        let transmit = |broker: &mut ResourceBroker, request: Request| -> Reply {
            let frame = serde_json::to_vec(&request).unwrap();
            broker.handle(&frame, Some(window)).unwrap()
        };
        let bind = |occurrence: &str, direction| Request::Bind {
            occurrence: vec![occurrence.into()],
            requirement: "output".into(),
            direction,
        };
        let ready = || {
            Request::Ready(ApplicationLayout {
                cadences: vec![
                    Cadence::Driver {
                        period_ns: 10_000_000,
                    },
                    Cadence::Program { rates_hz: vec![30] },
                ],
                controller: Vec::new(),
            })
        };
        assert_eq!(transmit(&mut broker, ready()), Reply::Denied);
        assert!(broker.activate().is_err());
        assert_eq!(
            transmit(&mut broker, bind("other", Direction::Output)),
            Reply::Denied
        );
        assert_eq!(
            transmit(&mut broker, bind("indicator", Direction::Input)),
            Reply::Denied
        );
        assert_eq!(
            transmit(&mut broker, bind("indicator", Direction::Output)),
            Reply::Bound { grant: 0 }
        );
        assert_eq!(
            transmit(&mut broker, bind("indicator", Direction::Output)),
            Reply::Denied
        );
        assert_eq!(
            transmit(
                &mut broker,
                Request::Ready(ApplicationLayout {
                    cadences: Vec::new(),
                    controller: Vec::new(),
                })
            ),
            Reply::Denied
        );
        assert_eq!(transmit(&mut broker, ready()), Reply::Accepted);
        assert_eq!(broker.take_layout().unwrap().cadences.len(), 2);
        let write = || Request::Write {
            grant: 0,
            value: true,
            valid_until_ns: 30_000_000_000,
        };
        assert!(written.borrow().is_empty());
        broker.activate().unwrap();
        assert_eq!(
            transmit(&mut broker, Request::Read { grant: 0 }),
            Reply::Denied
        );
        assert_eq!(transmit(&mut broker, write()), Reply::Accepted);
        assert!(broker.stop().is_empty());
        assert_eq!(transmit(&mut broker, write()), Reply::Denied);
        assert_eq!(&*written.borrow(), &[true, false]);
    }

    #[test]
    fn a_denied_cold_read_prevents_activation_even_if_the_application_ignores_it() {
        let mut owner = GpioOwner::default();
        let mut broker = ResourceBroker::new(owner.admit([]).unwrap(), &[]).unwrap();
        broker
            .handle(
                br#"{"op":"ready","cadences":[{"kind":"driver","period_ns":10000000}]}"#,
                None,
            )
            .unwrap();
        let reply = broker.handle(br#"{"op":"read","grant":0}"#, None).unwrap();
        assert_eq!(reply, Reply::Denied);
        assert!(
            broker
                .activate()
                .unwrap_err()
                .contains("during initialization")
        );
        assert!(broker.stop().is_empty());
    }
}
