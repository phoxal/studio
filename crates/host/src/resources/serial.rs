//! Own the request order and expiry of one addressed DDSM115 bus.

use std::{
    collections::VecDeque,
    thread,
    time::{Duration, Instant},
};

use crate::{serial_inventory::Reservation, serial_review::Station as Selection};

const FRAME_BYTES: usize = 10;
const STATUS_QUERY: u8 = 0x74;
const VELOCITY_COMMAND: u8 = 0x64;
const VELOCITY_MODE: u8 = 2;
const STATUS_WINDOW: Duration = Duration::from_millis(40);
const MOTION_WINDOW: Duration = Duration::from_millis(12);
const MIN_SEND_INTERVAL: Duration = Duration::from_millis(2);
const POLL_INTERVAL: Duration = Duration::from_millis(1);

pub(super) struct StatusBus {
    stations: Vec<Station>,
    queue: VecDeque<usize>,
    pending: Option<Pending>,
    next_send: Option<Instant>,
    response_window: Duration,
    brake_lead: Duration,
}

struct Station {
    address: u8,
    max_rpm: Option<u16>,
    response: Option<Sample>,
    velocity_mode_at: Option<Instant>,
    queued: bool,
    demand: Option<Demand>,
    brake_at: Option<Instant>,
    holding_rpm: Option<i16>,
    brake_acknowledged: bool,
}

impl Station {
    fn brake_by(&mut self, time: Instant) {
        if let Some(at) = &mut self.brake_at {
            *at = (*at).min(time);
        }
    }

    fn has_fresh_velocity_mode(&self, now: Instant) -> bool {
        self.velocity_mode_at
            .is_some_and(|observed| now.duration_since(observed) < STATUS_WINDOW)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Demand {
    rpm: i16,
    until: Instant,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Operation {
    Status,
    Velocity(Demand),
    Brake,
}

pub(super) struct Sample {
    pub(super) bytes: [u8; FRAME_BYTES],
    pub(super) requested_at: Instant,
    pub(super) kind: phoxal::hardware::SerialFeedback,
}

struct Pending {
    station: usize,
    operation: Operation,
    response: Sample,
    deadline: Instant,
    received: usize,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum DemandResult {
    Accepted,
    Denied,
    Expired,
    OutOfRange,
}

impl StatusBus {
    pub(super) fn new(selections: &[Selection], reply_timeout: Option<Duration>) -> Self {
        let motion = selections
            .iter()
            .filter(|station| station.max_rpm.is_some())
            .count() as u32;
        let response_window = if motion == 0 {
            STATUS_WINDOW
        } else {
            reply_timeout.unwrap_or(MOTION_WINDOW)
        };
        // Reserve one response slot per possible braking command, including serial spacing.
        Self {
            stations: selections
                .iter()
                .map(|selection| Station {
                    address: selection.address,
                    max_rpm: selection.max_rpm,
                    response: None,
                    velocity_mode_at: None,
                    queued: false,
                    demand: None,
                    brake_at: None,
                    holding_rpm: None,
                    brake_acknowledged: false,
                })
                .collect(),
            queue: VecDeque::new(),
            pending: None,
            next_send: None,
            response_window,
            brake_lead: (response_window + MIN_SEND_INTERVAL + POLL_INTERVAL) * motion,
        }
    }

    pub(super) fn poll(&mut self, station: usize, now: Instant) -> Option<Sample> {
        let request = &mut self.stations[station];
        let result = request
            .response
            .take()
            .filter(|sample| now.duration_since(sample.requested_at) < STATUS_WINDOW);
        if (request.max_rpm.is_some() || result.is_none())
            && self
                .pending
                .as_ref()
                .is_none_or(|pending| pending.station != station)
        {
            self.enqueue(station);
        }
        result
    }

    pub(super) fn drive(
        &mut self,
        station: usize,
        rpm: i16,
        now: Instant,
        until: Instant,
    ) -> DemandResult {
        let minimum_lifetime = self.minimum_validity();
        let target = &mut self.stations[station];
        let Some(limit) = target.max_rpm else {
            return DemandResult::Denied;
        };
        if rpm.unsigned_abs() > limit {
            return DemandResult::OutOfRange;
        }
        if rpm == 0 {
            target.demand = None;
            target.brake_by(now);
            return DemandResult::Accepted;
        }
        if target.brake_at.is_some_and(|time| time <= now) {
            return DemandResult::Expired;
        }
        let renewed = target.holding_rpm == Some(rpm);
        let lifetime = if renewed {
            self.brake_lead
        } else {
            minimum_lifetime
        };
        if !has_time(now, until, lifetime) {
            return DemandResult::Expired;
        }
        if !target.has_fresh_velocity_mode(now) {
            return DemandResult::Denied;
        }
        if renewed {
            target.demand = None;
            target.brake_at = Some(until - self.brake_lead);
            return DemandResult::Accepted;
        }
        // A queued replacement cannot extend authority for the already transmitted speed.
        // With a shorter replacement deadline, reserve time to brake the preceding speed too.
        target.brake_by(until - self.brake_lead);
        target.demand = Some(Demand { rpm, until });
        self.enqueue(station);
        DemandResult::Accepted
    }

    pub(super) fn minimum_validity(&self) -> Duration {
        self.brake_lead + self.slot_duration()
    }

    fn enqueue(&mut self, station: usize) {
        if !self.stations[station].queued {
            self.stations[station].queued = true;
            self.queue.push_back(station);
        }
    }

    pub(super) fn next_work(&self, now: Instant) -> Option<Instant> {
        if let Some(request) = &self.pending {
            return Some(request.deadline.min(now + POLL_INTERVAL));
        }
        let due = [
            self.first_brake().map(|(time, _)| time.max(now)),
            (!self.queue.is_empty()).then_some(now + POLL_INTERVAL),
        ]
        .into_iter()
        .flatten()
        .min()?;
        Some(self.next_send.map_or(due, |next| next.max(due)))
    }

    pub(super) fn service(&mut self, port: &mut Reservation, end: Instant) -> Result<(), String> {
        if Instant::now() >= end {
            return Ok(());
        }
        self.collect(port)?;
        let now = Instant::now();
        if self.pending.is_some() || self.next_send.is_some_and(|next| next > now) {
            return Ok(());
        }
        let can_run_until = self.first_brake().map_or(end, |(time, _)| time.min(end));
        if let Some((at, index)) = self.first_brake()
            && at <= now
        {
            self.stations[index].demand = None;
            if now >= at + self.brake_lead {
                return Err(format!(
                    "DDSM115 station {} could not be braked within the reserved window.",
                    self.stations[index].address
                ));
            }
            self.send(port, index, Operation::Brake)?;
        } else if has_time(now, can_run_until, self.slot_duration())
            && let Some(&next) = self.queue.front()
        {
            if let Some(operation) = self.queued_operation(next, now)
                && self.send(port, next, operation)?
            {
                self.queue.pop_front();
                self.stations[next].queued = false;
                self.stations[next].demand = None;
            }
        }
        Ok(())
    }

    fn queued_operation(&mut self, index: usize, now: Instant) -> Option<Operation> {
        let minimum_lifetime = self.minimum_validity();
        let station = &mut self.stations[index];
        let Some(demand) = station.demand else {
            return Some(Operation::Status);
        };
        if has_time(now, demand.until, minimum_lifetime) && station.has_fresh_velocity_mode(now) {
            return Some(Operation::Velocity(demand));
        }
        station.demand = None;
        if station.brake_at.is_some() {
            // A replacement that lost its send window must retire the preceding motion.
            station.brake_by(now);
            return None;
        }
        Some(Operation::Status)
    }

    fn first_brake(&self) -> Option<(Instant, usize)> {
        self.stations
            .iter()
            .enumerate()
            .filter_map(|(index, station)| station.brake_at.map(|time| (time, index)))
            .min()
    }

    fn slot_duration(&self) -> Duration {
        self.response_window + MIN_SEND_INTERVAL + POLL_INTERVAL
    }

    fn send(
        &mut self,
        port: &mut Reservation,
        station: usize,
        operation: Operation,
    ) -> Result<bool, String> {
        let started = Instant::now();
        if let Operation::Velocity(demand) = operation
            && !has_time(
                started,
                demand.until,
                self.brake_lead + self.slot_duration(),
            )
        {
            // The send window may close between queue selection and the write.
            self.stations[station].brake_by(started);
            return Ok(true);
        }
        let address = self.stations[station].address;
        let result = port.send_frame(&command_frame(address, operation));
        // Even a partial write can leave hardware state uncertain.
        if let Operation::Velocity(demand) = operation
            && !matches!(result, Ok(false))
        {
            self.stations[station].brake_at = Some(demand.until - self.brake_lead);
            self.stations[station].holding_rpm = None;
            self.stations[station].brake_acknowledged = false;
        }
        let sent = result.map_err(|error| {
            format!("Cannot send a DDSM115 request to station {address}: {error}")
        })?;
        if sent {
            self.next_send = Some(started + MIN_SEND_INTERVAL);
            self.pending = Some(Pending {
                station,
                operation,
                response: Sample {
                    bytes: [0; FRAME_BYTES],
                    requested_at: started,
                    kind: if operation == Operation::Status {
                        phoxal::hardware::SerialFeedback::Status
                    } else {
                        phoxal::hardware::SerialFeedback::Drive
                    },
                },
                deadline: started + self.response_window,
                received: 0,
            });
        } else {
            self.next_send = Some(started + POLL_INTERVAL);
        }
        Ok(sent)
    }

    fn collect(&mut self, port: &mut Reservation) -> Result<(), String> {
        let Some(pending) = &mut self.pending else {
            return Ok(());
        };
        let address = self.stations[pending.station].address;
        if Instant::now() >= pending.deadline {
            return Err(format!(
                "DDSM115 station {address} did not return status before the reply deadline."
            ));
        }
        let bytes = &mut pending.response.bytes;
        pending.received += port
            .receive(&mut bytes[pending.received..])
            .map_err(|error| {
                format!("Cannot read status from DDSM115 station {address}: {error}")
            })?;
        if Instant::now() >= pending.deadline {
            return Err(format!(
                "DDSM115 station {address} did not return status before the reply deadline."
            ));
        }
        if pending.received == bytes.len() {
            self.complete_reply()?;
        }
        Ok(())
    }

    fn complete_reply(&mut self) -> Result<(), String> {
        let pending = self.pending.as_ref().expect("the response is pending");
        let station = &mut self.stations[pending.station];
        let bytes = &pending.response.bytes;
        validate_reply(station.address, bytes)?;
        let healthy_velocity_mode = bytes[1] == VELOCITY_MODE && bytes[8] == 0;
        if station.brake_at.is_some() && !healthy_velocity_mode {
            return Err(format!(
                "DDSM115 station {} did not confirm healthy velocity mode.",
                station.address
            ));
        }
        let completed = self.pending.take().expect("the response is pending");
        station.velocity_mode_at = healthy_velocity_mode.then_some(completed.response.requested_at);
        let refresh_status = matches!(completed.operation, Operation::Velocity(_));
        match completed.operation {
            Operation::Brake => {
                station.brake_at = None;
                station.holding_rpm = None;
                station.brake_acknowledged = true;
            }
            Operation::Velocity(demand) => station.holding_rpm = Some(demand.rpm),
            Operation::Status => {}
        }
        station.response = Some(completed.response);
        if refresh_status {
            self.enqueue(completed.station);
        }
        Ok(())
    }

    /// Count stations with a confirmed brake after their last transmitted motion request.
    pub(super) fn brake_acknowledgements(&self) -> Option<usize> {
        self.stations
            .iter()
            .any(|station| station.max_rpm.is_some())
            .then(|| {
                self.stations
                    .iter()
                    .filter(|station| station.brake_acknowledged)
                    .count()
            })
    }

    /// Retire in-flight traffic and attempt an acknowledged brake for every station that may be moving.
    pub(super) fn stop(&mut self, port: &mut Reservation) -> Vec<String> {
        if self.first_brake().is_none() {
            return Vec::new();
        }
        let _ = self.finish_response(port);
        let mut errors = Vec::new();
        for station in 0..self.stations.len() {
            if self.stations[station].brake_at.is_none() {
                continue;
            }
            let address = self.stations[station].address;
            if let Err(error) = self.final_brake(port, station) {
                errors.push(format!(
                    "DDSM115 station {address} did not confirm braking: {error}"
                ));
            }
        }
        errors
    }

    fn final_brake(&mut self, port: &mut Reservation, station: usize) -> Result<(), String> {
        port.discard_input().map_err(|error| error.to_string())?;
        let limit = Instant::now() + self.slot_duration();
        while Instant::now() < limit {
            if self.next_send.is_none_or(|time| time <= Instant::now())
                && self.send(port, station, Operation::Brake)?
            {
                return self.finish_response(port);
            }
            thread::sleep(POLL_INTERVAL);
        }
        Err("the tty did not accept the brake request".into())
    }

    fn finish_response(&mut self, port: &mut Reservation) -> Result<(), String> {
        while let Some(pending) = &self.pending {
            let deadline = pending.deadline;
            if let Err(error) = self.collect(port) {
                // A failed or partial reply still owns its response slot.
                thread::sleep(deadline.saturating_duration_since(Instant::now()));
                self.pending = None;
                return Err(error);
            }
            if self.pending.is_some() {
                thread::sleep(POLL_INTERVAL);
            }
        }
        Ok(())
    }
}

fn has_time(now: Instant, end: Instant, amount: Duration) -> bool {
    end.saturating_duration_since(now) > amount
}

fn command_frame(address: u8, operation: Operation) -> [u8; FRAME_BYTES] {
    let mut frame = [0; FRAME_BYTES];
    frame[0] = address;
    match operation {
        Operation::Status => frame[1] = STATUS_QUERY,
        Operation::Velocity(demand) => {
            frame[1] = VELOCITY_COMMAND;
            frame[2..4].copy_from_slice(&demand.rpm.to_be_bytes());
        }
        Operation::Brake => {
            frame[1] = VELOCITY_COMMAND;
            frame[7] = 0xff;
        }
    }
    frame[9] = crc8(&frame[..9]);
    frame
}

fn validate_reply(address: u8, frame: &[u8; FRAME_BYTES]) -> Result<(), String> {
    if frame[0] != address || !matches!(frame[1], 1..=3) || frame[9] != crc8(&frame[..9]) {
        return Err(format!(
            "Invalid DDSM115 status from station {address}. Check the address, mode, wiring and checksum."
        ));
    }
    Ok(())
}

fn crc8(bytes: &[u8]) -> u8 {
    let mut state = 0_u8;
    for &byte in bytes {
        state ^= byte;
        for _ in 0..8 {
            let polynomial = if state & 1 == 0 { 0 } else { 0x8c };
            state = (state >> 1) ^ polynomial;
        }
    }
    state
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn movement_requires_fresh_healthy_mode_and_enough_time_to_brake() {
        let selection = |address, max_rpm| Selection {
            occurrence: Vec::new(),
            requirement: "serial".into(),
            address,
            max_rpm,
        };
        let mut bus = StatusBus::new(&[selection(1, Some(40)), selection(2, None)], None);
        let now = Instant::now();
        let later = now + Duration::from_millis(150);
        assert_eq!(bus.drive(1, 20, now, later), DemandResult::Denied);
        assert_eq!(bus.drive(0, 20, now, later), DemandResult::Denied);
        bus.stations[0].velocity_mode_at = Some(now);
        assert_eq!(bus.drive(0, -41, now, later), DemandResult::OutOfRange);
        assert_eq!(
            bus.drive(0, 20, now, now + Duration::from_millis(12)),
            DemandResult::Expired
        );
        assert_eq!(bus.drive(0, -20, now, later), DemandResult::Accepted);
        assert_eq!(bus.queue.len(), 1);
        assert_eq!(bus.drive(0, 0, now, now), DemandResult::Accepted);
        assert!(bus.stations[0].demand.is_none());
    }

    #[test]
    fn acknowledged_speed_can_extend_its_deadline_without_another_write() {
        let selection = |address| Selection {
            occurrence: Vec::new(),
            requirement: "serial".into(),
            address,
            max_rpm: Some(40),
        };
        let mut bus = StatusBus::new(
            &[selection(1), selection(2)],
            Some(Duration::from_millis(3)),
        );
        assert_eq!(bus.minimum_validity(), Duration::from_millis(18));
        let start = Instant::now();
        let initial_brake = start + Duration::from_millis(10);
        bus.stations[0].velocity_mode_at = Some(start);
        bus.stations[0].brake_at = Some(initial_brake);
        bus.stations[0].holding_rpm = Some(-20);

        let now = start + Duration::from_millis(8);
        let deadline = now + Duration::from_millis(15);
        assert_eq!(bus.drive(0, 20, now, deadline), DemandResult::Expired);
        assert_eq!(bus.first_brake(), Some((initial_brake, 0)));
        assert_eq!(bus.drive(0, -20, now, deadline), DemandResult::Accepted);
        assert!(bus.queue.is_empty());
        let brake = deadline - Duration::from_millis(12);
        assert_eq!(bus.first_brake(), Some((brake, 0)));
        assert_eq!(
            bus.drive(0, -20, brake, brake + Duration::from_millis(30)),
            DemandResult::Expired
        );
        assert_eq!(bus.first_brake(), Some((brake, 0)));
    }

    #[test]
    fn queued_reversal_shortens_previous_authority_and_brakes_if_its_send_window_closes() {
        let selection = |address| Selection {
            occurrence: Vec::new(),
            requirement: "serial".into(),
            address,
            max_rpm: Some(40),
        };
        let mut bus = StatusBus::new(
            &[selection(1), selection(2)],
            Some(Duration::from_millis(3)),
        );
        let now = Instant::now();
        let replacement_deadline = now + Duration::from_millis(31);
        let old_brake = now + Duration::from_millis(80);
        bus.stations[0].velocity_mode_at = Some(now);
        bus.stations[0].holding_rpm = Some(20);
        bus.stations[0].brake_at = Some(old_brake);
        bus.enqueue(1);

        assert_eq!(
            bus.drive(0, -20, now, replacement_deadline),
            DemandResult::Accepted
        );
        assert_eq!(
            bus.first_brake(),
            Some((replacement_deadline - bus.brake_lead, 0))
        );
        assert!(matches!(
            bus.queued_operation(0, now),
            Some(Operation::Velocity(Demand { rpm: -20, .. }))
        ));

        let delayed = replacement_deadline - bus.minimum_validity();
        assert!(bus.queued_operation(0, delayed).is_none());
        assert_eq!(bus.first_brake(), Some((delayed, 0)));
        assert!(bus.stations[0].demand.is_none());
        assert_eq!(bus.stations[0].holding_rpm, Some(20));
        assert_eq!(bus.queue.front(), Some(&1));
    }

    #[test]
    fn unsent_demand_with_stale_mode_never_moves_or_brakes_an_idle_station() {
        let mut bus = StatusBus::new(
            &[Selection {
                occurrence: Vec::new(),
                requirement: "serial".into(),
                address: 1,
                max_rpm: Some(40),
            }],
            Some(Duration::from_millis(3)),
        );
        let now = Instant::now();
        bus.stations[0].velocity_mode_at = Some(now);
        assert_eq!(
            bus.drive(0, 20, now, now + Duration::from_millis(200)),
            DemandResult::Accepted
        );
        assert!(matches!(
            bus.queued_operation(0, now + STATUS_WINDOW),
            Some(Operation::Status)
        ));
        assert!(bus.first_brake().is_none());
        assert!(bus.stations[0].demand.is_none());
    }

    #[test]
    fn status_speed_and_brake_match_vendor_vectors() {
        const QUERY: [u8; 10] = [1, 0x74, 0, 0, 0, 0, 0, 0, 0, 0x04];
        assert_eq!(command_frame(1, Operation::Status), QUERY);
        assert_eq!(
            command_frame(1, Operation::Brake),
            [1, 0x64, 0, 0, 0, 0, 0, 0xff, 0, 0xd1]
        );
        let demand = Demand {
            rpm: -50,
            until: Instant::now(),
        };
        assert_eq!(
            command_frame(1, Operation::Velocity(demand)),
            [1, 0x64, 0xff, 0xce, 0, 0, 0, 0, 0, 0xda]
        );
        let mut reply = [1, 2, 0, 10, 0, 50, 24, 80, 0, 0];
        reply[9] = crc8(&reply[..9]);
        assert!(validate_reply(1, &reply).is_ok());
        assert!(validate_reply(2, &reply).is_err());
        assert!(validate_reply(1, &QUERY).is_err());
        reply[5] ^= 0x20;
        assert!(validate_reply(1, &reply).is_err());
    }

    #[test]
    fn only_a_valid_brake_reply_counts_even_while_the_station_reports_motion() {
        let mut bus = StatusBus::new(
            &[Selection {
                occurrence: Vec::new(),
                requirement: "serial".into(),
                address: 1,
                max_rpm: Some(40),
            }],
            None,
        );
        let now = Instant::now();
        bus.stations[0].brake_at = Some(now);
        let mut bytes = [1, VELOCITY_MODE, 0, 0, 0, 20, 0, 0, 0, 0];
        bytes[9] = crc8(&bytes[..9]);
        let make_reply = |operation, bytes| Pending {
            station: 0,
            operation,
            response: Sample {
                bytes,
                requested_at: now,
                kind: phoxal::hardware::SerialFeedback::Drive,
            },
            deadline: now + MOTION_WINDOW,
            received: FRAME_BYTES,
        };

        bus.pending = Some(make_reply(Operation::Status, bytes));
        bus.complete_reply().unwrap();
        assert_eq!(bus.brake_acknowledgements(), Some(0));

        let mut corrupt = bytes;
        corrupt[9] ^= 0xff;
        bus.pending = Some(make_reply(Operation::Brake, corrupt));
        assert!(bus.complete_reply().is_err());
        assert_eq!(bus.brake_acknowledgements(), Some(0));

        bus.pending = Some(make_reply(Operation::Brake, bytes));
        bus.complete_reply().unwrap();
        assert_eq!(bus.brake_acknowledgements(), Some(1));
        assert!(bus.first_brake().is_none());
    }
}
