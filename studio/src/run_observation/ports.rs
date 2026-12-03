//! Bounded observation of typed application traffic in simulation.
use super::{Diagnostic, Entry, MAX_RECENT_EVENTS, MAX_RECENT_PORT_BYTES, scope_wire};
use phoxal::{
    model::identity::InstanceId,
    port::{Delivery, Epoch, MAX_PACKET_BYTES, Stamp},
};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use std::{collections::VecDeque, sync::Arc};

const MAX_PER_BOUNDARY: usize = 32;
const MAX_BYTES_PER_BOUNDARY: usize = 16 * 1024;
const MAX_REPORT_BYTES: usize = 64 * 1024;

fn entry_bytes(entry: &Entry) -> usize {
    let payload = match &entry.diagnostic {
        Some(Diagnostic::PortTransfer(transfer)) => transfer.payload.get().len(),
        _ => 0,
    };
    std::mem::size_of::<Entry>() + entry.message.len() + payload
}

#[derive(Default)]
pub(crate) struct Recent {
    entries: VecDeque<Arc<Entry>>,
    bytes: usize,
    expired: u64,
}

impl Recent {
    pub(crate) fn push(&mut self, entry: Entry) {
        let size = entry_bytes(&entry);
        while self.entries.len() >= MAX_RECENT_EVENTS || self.bytes + size > MAX_RECENT_PORT_BYTES {
            let Some(oldest) = self.entries.pop_front() else {
                self.expired = self.expired.saturating_add(1);
                return;
            };
            self.bytes -= entry_bytes(&oldest);
            self.expired = self.expired.saturating_add(1);
        }
        self.bytes += size;
        self.entries.push_back(Arc::new(entry));
    }

    pub(super) fn entries(&self) -> impl Iterator<Item = &Arc<Entry>> {
        self.entries.iter()
    }

    pub(super) fn expired(&self) -> u64 {
        self.expired
    }

    pub(crate) fn report(&self) -> (Vec<Entry>, u64) {
        let mut bytes = 0;
        let mut entries: Vec<_> = self
            .entries
            .iter()
            .rev()
            .take_while(|entry| {
                bytes += entry_bytes(entry);
                bytes <= MAX_REPORT_BYTES
            })
            .map(|entry| entry.as_ref().clone())
            .collect();
        let expired = self
            .expired
            .saturating_add((self.entries.len() - entries.len()) as u64);
        entries.reverse();
        entries.sort_by_key(|entry| entry.time_ns);
        (entries, expired)
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) enum Endpoint {
    Program {
        #[serde(with = "scope_wire")]
        scope: Vec<InstanceId>,
        port: String,
        host: String,
    },
    Scenario {
        port: String,
    },
    Controller {
        address: String,
    },
}

impl Endpoint {
    pub(super) fn matches(&self, address: &str) -> bool {
        let mut segments = address.rsplit('/');
        match self {
            Self::Program { scope, port, .. } => {
                segments.next() == Some(port)
                    && scope
                        .iter()
                        .rev()
                        .all(|instance| segments.next() == Some(instance.as_str()))
                    && segments.next().is_none()
            }
            Self::Scenario { port } => {
                segments.next() == Some(port)
                    && segments.next() == Some("Scenario")
                    && segments.next().is_none()
            }
            Self::Controller { address: public } => address == public,
        }
    }

    pub(super) fn host(&self) -> Option<&str> {
        match self {
            Self::Program { host, .. } => Some(host),
            Self::Scenario { .. } | Self::Controller { .. } => None,
        }
    }

    fn scope(&self) -> &[InstanceId] {
        match self {
            Self::Program { scope, .. } => scope,
            Self::Scenario { .. } | Self::Controller { .. } => &[],
        }
    }

    pub(super) fn label(&self) -> String {
        match self {
            Self::Program { scope, port, .. } => {
                let path = scope
                    .iter()
                    .map(InstanceId::as_str)
                    .collect::<Vec<_>>()
                    .join("/");
                if path.is_empty() {
                    port.clone()
                } else {
                    format!("{path}/{port}")
                }
            }
            Self::Scenario { port } => format!("Scenario/{port}"),
            Self::Controller { address } => address.clone(),
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Transfer {
    pub from: Endpoint,
    pub to: Endpoint,
    pub delivery: Delivery,
    pub epoch: Epoch,
    pub published_at_ns: u64,
    pub valid_until_ns: Option<u64>,
    pub payload: Box<RawValue>,
}

#[derive(Default)]
pub(crate) struct Capture {
    entries: Vec<Entry>,
    bytes: usize,
    gap: Option<Gap>,
}

struct Gap {
    time_ns: u64,
    dropped: u64,
    unknown_size: bool,
}

impl Capture {
    pub(crate) fn omit(&mut self, time_ns: u64, count: u64) {
        if count != 0 {
            let gap = self.gap_at(time_ns);
            gap.dropped = gap.dropped.saturating_add(count);
        }
    }

    pub(crate) fn unknown_gap(&mut self, time_ns: u64) {
        self.gap_at(time_ns).unknown_size = true;
    }

    fn gap_at(&mut self, time_ns: u64) -> &mut Gap {
        let gap = self.gap.get_or_insert(Gap {
            time_ns,
            dropped: 0,
            unknown_size: false,
        });
        gap.time_ns = gap.time_ns.min(time_ns);
        gap
    }

    pub(crate) fn push(
        &mut self,
        time_ns: u64,
        delivery: Delivery,
        stamp: Stamp,
        payload: &[u8],
        endpoints: impl FnOnce() -> (Endpoint, Endpoint),
    ) {
        if self.entries.len() == MAX_PER_BOUNDARY
            || payload.len() > MAX_PACKET_BYTES
            || self.bytes + payload.len() > MAX_BYTES_PER_BOUNDARY
        {
            self.omit(time_ns, 1);
            return;
        }
        let Ok(payload) = serde_json::from_slice::<Box<RawValue>>(payload) else {
            self.omit(time_ns, 1);
            return;
        };
        self.bytes += payload.get().len();
        let (from, to) = endpoints();
        self.entries.push(Entry {
            time_ns,
            scope: from.scope().to_vec(),
            target_scope: to.scope().to_vec(),
            message: format!("{delivery:?} · {} to {}", from.label(), to.label()),
            level: "INFO".into(),
            log: false,
            diagnostic: Some(Diagnostic::PortTransfer(Transfer {
                from,
                to,
                delivery,
                epoch: stamp.epoch,
                published_at_ns: stamp.published_at_ns,
                valid_until_ns: stamp.valid_until_ns,
                payload,
            })),
        });
    }

    pub(crate) fn drain(&mut self) -> Vec<Entry> {
        self.bytes = 0;
        let mut entries = std::mem::take(&mut self.entries);
        if let Some(gap) = self.gap.take() {
            let message = match (gap.dropped, gap.unknown_size) {
                (0, true) => "Port capture has a gap of unknown size".into(),
                (count, true) => format!("At least {count} port transfers omitted"),
                (count, false) => format!("{count} port transfers omitted"),
            };
            entries.push(Entry {
                time_ns: gap.time_ns,
                scope: Vec::new(),
                target_scope: Vec::new(),
                message,
                level: "WARN".into(),
                log: false,
                diagnostic: Some(Diagnostic::PortTrafficDropped {
                    count: gap.dropped,
                    unknown_gap: gap.unknown_size,
                }),
            });
        }
        entries
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn current_report_preserves_the_latest_entries_and_distinguishes_aged_out_history() {
        let endpoint = || Endpoint::Scenario { port: "out".into() };
        let payload = format!("\"{}\"", "a".repeat(MAX_PACKET_BYTES - 2));
        let mut recent = Recent::default();
        let mut capture = Capture::default();
        for time in 1..=40 {
            capture.push(
                time,
                Delivery::Event,
                Stamp {
                    epoch: Epoch { run: 1, host: None },
                    published_at_ns: time,
                    valid_until_ns: None,
                },
                payload.as_bytes(),
                || (endpoint(), endpoint()),
            );
            if time == 40 {
                capture.omit(time - 1, 3);
            }
            for entry in capture.drain() {
                recent.push(entry);
            }
        }
        let (entries, expired) = recent.report();
        assert!(expired > 0);
        assert_eq!(entries.len() as u64 + expired, 41);
        assert!(entries.iter().map(entry_bytes).sum::<usize>() <= MAX_REPORT_BYTES);
        assert!(
            entries
                .windows(2)
                .all(|pair| pair[0].time_ns <= pair[1].time_ns)
        );
        assert_eq!(entries.last().unwrap().time_ns, 40);
        assert!(entries.iter().any(|entry| {
            entry.time_ns == 39
                && matches!(
                    entry.diagnostic,
                    Some(Diagnostic::PortTrafficDropped {
                        count: 3,
                        unknown_gap: false
                    })
                )
        }));
    }

    #[test]
    fn port_observation_caps_raw_payload_and_reports_each_omission() {
        let endpoint = || Endpoint::Scenario { port: "out".into() };
        let stamp = Stamp {
            epoch: Epoch { run: 1, host: None },
            published_at_ns: 2,
            valid_until_ns: None,
        };
        let payload = format!("\"{}\"", "a".repeat(MAX_PACKET_BYTES - 2));
        let mut capture = Capture::default();
        for _ in 0..5 {
            capture.push(4, Delivery::Event, stamp, payload.as_bytes(), || {
                (endpoint(), endpoint())
            });
        }
        capture.push(4, Delivery::Event, stamp, b"invalid", || {
            (endpoint(), endpoint())
        });
        let entries = capture.drain();
        assert_eq!(entries.len(), 5);
        assert!(matches!(
            entries[4].diagnostic,
            Some(Diagnostic::PortTrafficDropped {
                count: 2,
                unknown_gap: false
            })
        ));

        for _ in 0..=MAX_PER_BOUNDARY {
            capture.push(6, Delivery::Event, stamp, b"null", || {
                (endpoint(), endpoint())
            });
        }
        let entries = capture.drain();
        assert_eq!(entries.len(), MAX_PER_BOUNDARY + 1);
        assert!(matches!(
            entries[MAX_PER_BOUNDARY].diagnostic,
            Some(Diagnostic::PortTrafficDropped {
                count: 1,
                unknown_gap: false
            })
        ));
        assert!(capture.drain().is_empty());

        capture.unknown_gap(10);
        let entries = capture.drain();
        assert_eq!(entries[0].time_ns, 10);
        assert!(matches!(
            entries[0].diagnostic,
            Some(Diagnostic::PortTrafficDropped {
                count: 0,
                unknown_gap: true,
            })
        ));
    }
}
