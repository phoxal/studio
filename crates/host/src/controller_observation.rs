//! Bounded observation of a single hardware test's public Controller outputs.

use std::{
    collections::{BTreeSet, VecDeque},
    num::NonZeroU64,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicU64, Ordering},
    },
    time::Instant,
};

use phoxal::port::{Delivery, Epoch, LocalPortCapture, LocalPortTransfer, MAX_PACKET_BYTES};

use crate::{
    SCHEMA,
    management::hardware::{ControllerFreshness, ControllerObservation, ControllerSample},
    resources::protocol::{ControllerPort, ControllerPortKind},
};

const RECENT_EVENTS: usize = 8;

pub(crate) struct ControllerObservations {
    outputs: Vec<Option<Output>>,
    slots: BTreeSet<u32>,
    started: OnceLock<Instant>,
    ended: OnceLock<Instant>,
    omitted: AtomicU64,
}

struct Output {
    name: String,
    slot: u32,
    kind: ControllerPortKind,
    history: Mutex<History>,
}

#[derive(Default)]
struct History {
    sequence: u64,
    evicted: u64,
    recent: VecDeque<(u64, Arc<LocalPortTransfer>)>,
}

impl ControllerObservations {
    pub(crate) fn new(ports: &[ControllerPort]) -> Self {
        Self {
            outputs: ports
                .iter()
                .map(|port| {
                    (port.kind != ControllerPortKind::Command).then(|| Output {
                        name: port.name.clone(),
                        slot: port.slot,
                        kind: port.kind,
                        history: Mutex::default(),
                    })
                })
                .collect(),
            slots: ports
                .iter()
                .filter(|port| port.kind != ControllerPortKind::Command)
                .map(|port| port.slot)
                .collect(),
            started: OnceLock::new(),
            ended: OnceLock::new(),
            omitted: AtomicU64::default(),
        }
    }

    pub(crate) fn start(&self, at: Instant) {
        let _ = self.started.set(at);
    }

    pub(crate) fn end(&self, at: Instant) {
        let _ = self.ended.set(at);
    }

    pub(crate) fn captures(&self, slot: u32) -> bool {
        self.slots.contains(&slot)
    }

    pub(crate) fn record(
        &self,
        slot: u32,
        generation: NonZeroU64,
        time_ns: u64,
        capture: LocalPortCapture,
    ) {
        let mut omitted = u64::from(capture.omitted);
        for transfer in capture.transfers {
            if !self.record_transfer(slot, generation, time_ns, transfer) {
                omitted += 1;
            }
        }
        if omitted != 0 {
            let _ = self
                .omitted
                .try_update(Ordering::Relaxed, Ordering::Relaxed, |count| {
                    Some(count.saturating_add(omitted))
                });
        }
    }

    fn record_transfer(
        &self,
        slot: u32,
        generation: NonZeroU64,
        time_ns: u64,
        transfer: LocalPortTransfer,
    ) -> bool {
        let Some(Some(output)) = self.outputs.get(usize::from(transfer.link)) else {
            return false;
        };
        let delivery = match output.kind {
            ControllerPortKind::State => Delivery::State,
            ControllerPortKind::Event => Delivery::Event,
            ControllerPortKind::Command => return false,
        };
        if slot != output.slot
            || transfer.delivery != delivery
            || transfer.payload.len() > MAX_PACKET_BYTES
            || transfer
                .stamp
                .admit(
                    time_ns,
                    Epoch {
                        run: generation.get(),
                        host: Some(1),
                    },
                )
                .is_err()
        {
            return false;
        }
        // A concurrent reader may miss a publication. It cannot stall a hardware callback.
        let Ok(mut history) = output.history.try_lock() else {
            return false;
        };
        if delivery == Delivery::State {
            history.recent.clear();
        } else if history.recent.len() == RECENT_EVENTS {
            history.recent.pop_front();
            history.evicted = history.evicted.saturating_add(1);
        }
        history.sequence = history.sequence.saturating_add(1);
        let sequence = history.sequence;
        history.recent.push_back((sequence, Arc::new(transfer)));
        true
    }

    pub(crate) fn snapshot(
        &self,
        test: &str,
        port: &str,
        now: impl FnOnce() -> Instant,
    ) -> Result<ControllerObservation, String> {
        let output = self
            .outputs
            .iter()
            .flatten()
            .find(|output| output.name == port)
            .ok_or("Choose a public State or Event output from this test's Controller catalog.")?;
        let (recent, evicted) = {
            let history = output
                .history
                .lock()
                .map_err(|_| "Controller observation is unavailable.")?;
            (history.recent.clone(), history.evicted)
        };
        let started = self.started.get();
        let ended = self.ended.get().copied();
        let live = started.is_some() && ended.is_none();
        let observed_at_ns = started.map(|start| {
            let elapsed = ended.unwrap_or_else(now).saturating_duration_since(*start);
            u64::try_from(elapsed.as_nanos()).unwrap_or(u64::MAX)
        });
        let samples = recent
            .into_iter()
            .map(|(sequence, transfer)| {
                let freshness = if output.kind == ControllerPortKind::Event {
                    ControllerFreshness::Recorded
                } else if live && observed_at_ns.is_some_and(|now| transfer.stamp.live_at(now)) {
                    ControllerFreshness::Fresh
                } else {
                    ControllerFreshness::Stale
                };
                Ok(ControllerSample {
                    sequence,
                    stamp: transfer.stamp,
                    freshness,
                    payload: serde_json::from_slice(&transfer.payload)
                        .map_err(|_| "The Controller observation contains an invalid payload.")?,
                })
            })
            .collect::<Result<_, String>>()?;
        Ok(ControllerObservation {
            schema: SCHEMA,
            test: test.into(),
            port: port.into(),
            kind: output.kind,
            live,
            observed_at_ns,
            evicted,
            capture_omitted: self.omitted.load(Ordering::Relaxed),
            samples,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use phoxal::port::Stamp;

    use super::*;

    fn port(name: &str, kind: ControllerPortKind) -> ControllerPort {
        ControllerPort {
            name: name.into(),
            path: name.into(),
            slot: 2,
            kind,
            delivery: (kind == ControllerPortKind::Command)
                .then_some(crate::resources::protocol::ControllerDelivery::Discrete),
            payload: serde_json::Value::Null,
        }
    }

    fn transfer(link: u8, delivery: Delivery, at: u64) -> LocalPortTransfer {
        LocalPortTransfer {
            link,
            delivery,
            stamp: Stamp {
                epoch: Epoch {
                    run: 1,
                    host: Some(1),
                },
                published_at_ns: at,
                valid_until_ns: (delivery == Delivery::State).then_some(at + 5),
            },
            payload: at.to_string().into_bytes(),
        }
    }

    #[test]
    fn snapshots_keep_latest_state_and_bounded_events_without_consuming_them() {
        let observations = ControllerObservations::new(&[
            port("set", ControllerPortKind::Command),
            port("requested", ControllerPortKind::State),
            port("changed", ControllerPortKind::Event),
        ]);
        let start = Instant::now();
        let at = |ns| start + Duration::from_nanos(ns);
        let initial = observations
            .snapshot("test", "requested", || start)
            .unwrap();
        assert!(initial.samples.is_empty() && initial.observed_at_ns.is_none());
        assert!(observations.snapshot("test", "set", || start).is_err());
        assert!(observations.captures(2) && !observations.captures(1));

        observations.start(start);
        for index in 1..=12 {
            observations.record(
                2,
                NonZeroU64::MIN,
                index,
                LocalPortCapture {
                    transfers: vec![
                        transfer(1, Delivery::State, index),
                        transfer(2, Delivery::Event, index),
                    ],
                    omitted: 0,
                },
            );
        }
        let current = observations
            .snapshot("test", "requested", || at(16))
            .unwrap();
        assert!(current.live && current.evicted == 0 && current.samples.len() == 1);
        assert_eq!(current.samples[0].freshness, ControllerFreshness::Fresh);
        assert_eq!(current.samples[0].payload.get(), "12");
        let expired = observations
            .snapshot("test", "requested", || at(17))
            .unwrap();
        assert_eq!(expired.samples[0].freshness, ControllerFreshness::Stale);

        observations.end(at(18));
        for _ in 0..2 {
            let events = observations.snapshot("test", "changed", || at(25)).unwrap();
            assert!(!events.live);
            assert_eq!(events.observed_at_ns, Some(18));
            assert_eq!(events.evicted, 4);
            assert_eq!(
                events
                    .samples
                    .iter()
                    .map(|sample| sample.sequence)
                    .collect::<Vec<_>>(),
                (5..=12).collect::<Vec<_>>()
            );
            assert!(
                events
                    .samples
                    .iter()
                    .all(|sample| sample.freshness == ControllerFreshness::Recorded)
            );
        }
    }

    #[test]
    fn contention_and_invalid_transfers_are_reported_without_waiting_or_affecting_other_outputs() {
        let observations = ControllerObservations::new(&[
            port("snapshot", ControllerPortKind::State),
            port("changed", ControllerPortKind::Event),
        ]);
        let start = Instant::now();
        let locked = observations.outputs[0]
            .as_ref()
            .unwrap()
            .history
            .lock()
            .unwrap();
        observations.record(
            2,
            NonZeroU64::MIN,
            1,
            LocalPortCapture {
                transfers: vec![
                    transfer(0, Delivery::State, 1),
                    transfer(1, Delivery::Command, 1),
                    transfer(1, Delivery::Event, 1),
                ],
                omitted: 2,
            },
        );
        drop(locked);
        let state = observations.snapshot("test", "snapshot", || start).unwrap();
        assert!(state.samples.is_empty());
        let events = observations.snapshot("test", "changed", || start).unwrap();
        assert_eq!(events.samples.len(), 1);
        assert_eq!(events.capture_omitted, 4);
    }
}
