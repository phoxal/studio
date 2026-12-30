//! Bounded recent observations and diagnostics for the current Run.
pub(crate) mod camera;
pub(crate) mod ports;
use std::collections::{BTreeSet, VecDeque};
use std::sync::{Arc, Mutex};

use phoxal::model::identity::InstanceId;
use serde::{Deserialize, Serialize};

const MAX_RECENT_EVENTS: usize = 1024;
const MAX_RECENT_PORT_BYTES: usize = 4 * 1024 * 1024;

pub(crate) fn actuation_report(
    address: &crate::assembly::Address,
    step: &crate::run::ActuationStep,
) -> serde_json::Value {
    serde_json::json!({
        "occurrence": address.to_string(),
        "started_at_ns": step.started_at_ns,
        "duration_ns": step.duration_ns,
        "target": step.target.map(|(mode, value)| serde_json::json!({"mode": mode, "value": value})),
        "requested_effort": step.requested_effort,
        "modeled_effort": step.modeled_effort,
        "applied_effort": step.applied_effort,
        "work_j": step.work_j,
        "electrical_j": step.electrical_j,
        "impulse_speeds": step.impulse_speeds,
        "limit": step.limit.map(|limit| format!("{limit:?}")),
    })
}

pub(crate) fn battery_time_remaining_s(
    stored_j: f64,
    step: &crate::powered::BatteryStep,
) -> Option<f64> {
    (stored_j > 0. && step.received_j == 0. && step.average_net_w > 0.)
        .then(|| stored_j / step.average_net_w)
        .filter(|seconds| seconds.is_finite())
}

pub(crate) fn battery_report(
    plan: &crate::resources::Plan,
    observation: &crate::powered::Observation,
    origin: &crate::resources::Origin,
) -> Option<serde_json::Value> {
    let battery = plan.batteries.get(origin)?;
    let stored_j = *observation.batteries.get(origin)?;
    let step = observation.battery_steps.get(origin);
    Some(serde_json::json!({
        "occurrence": origin.to_string(),
        "capacity_j": battery.capacity_j,
        "stored_j": stored_j,
        "charge_fraction": (stored_j / battery.capacity_j).clamp(0., 1.),
        "nominal_voltage_v": battery.voltage,
        "output_limit_w": battery.maximum_w,
        "quality": "estimated",
        "estimated_time_remaining_s": step.and_then(|step| battery_time_remaining_s(stored_j, step)),
        "interval": step.map(|step| serde_json::json!({
            "started_at_ns": step.started_at_ns,
            "duration_ns": step.duration_ns,
            "stored_before_j": step.stored_before_j,
            "consumed_j": step.consumed_j,
            "received_j": step.received_j,
            "draw_w": step.consumed_j / (step.duration_ns as f64 / 1e9),
            "average_net_w": step.average_net_w,
        })),
    }))
}

pub(crate) fn system_power_report(
    plan: &crate::resources::Plan,
    observation: &crate::powered::Observation,
    scope: &[InstanceId],
) -> serde_json::Value {
    let supply = if plan.has_modeled_power(scope) {
        "modeled_battery"
    } else if plan.external_power.contains(scope) {
        "external"
    } else {
        "unavailable"
    };
    let step = observation.system_consumption.get(scope);
    let draw_w = step
        .and_then(|step| step.draw_w)
        .filter(|value| value.is_finite());
    let energy_consumed_j = step
        .and_then(|step| step.energy_consumed_j)
        .filter(|value| value.is_finite());
    serde_json::json!({
        "scope": scope.iter().map(InstanceId::as_str).collect::<Vec<_>>(),
        "started_at_ns": step.map(|step| step.started_at_ns),
        "duration_ns": step.map(|step| step.duration_ns),
        "draw_w": draw_w,
        "energy_consumed_j": energy_consumed_j,
        "quality": if draw_w.is_some() || energy_consumed_j.is_some() { "estimated" } else { "unavailable" },
        "supply": supply,
    })
}

mod scope_wire {
    use super::*;

    pub fn serialize<S: serde::Serializer>(
        scope: &[InstanceId],
        result: S,
    ) -> Result<S::Ok, S::Error> {
        result.collect_seq(scope.iter().map(InstanceId::as_str))
    }

    pub fn deserialize<'de, D: serde::Deserializer<'de>>(
        input: D,
    ) -> Result<Vec<InstanceId>, D::Error> {
        Vec::<String>::deserialize(input)?
            .into_iter()
            .map(|item| InstanceId::new(&item).map_err(serde::de::Error::custom))
            .collect()
    }
}

pub(crate) struct Signal {
    pub entity: String,
    pub group: SignalGroup,
    pub label: String,
    pub value: f64,
    pub reading: Option<Reading>,
}

#[derive(Serialize)]
pub(crate) struct Reading {
    pub time_ns: u64,
    pub validity: phoxal::physical::Validity,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub(crate) enum SignalGroup {
    Motion,
    Actuation,
    Power,
    Computing,
    InputsAndOutputs,
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Entry {
    pub time_ns: u64,
    #[serde(with = "scope_wire")]
    pub scope: Vec<InstanceId>,
    pub level: String,
    pub message: String,
    pub log: bool,
    #[serde(default, with = "scope_wire")]
    pub target_scope: Vec<InstanceId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diagnostic: Option<Diagnostic>,
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) enum Diagnostic {
    HostFault {
        host: String,
        drivers: Vec<FaultDriver>,
    },
    DriverLog {
        host: String,
    },
    PortTransfer(ports::Transfer),
    PortTrafficDropped {
        count: u64,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        unknown_gap: bool,
    },
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct FaultDriver {
    #[serde(with = "scope_wire")]
    pub scope: Vec<InstanceId>,
    pub name: String,
}

impl Diagnostic {
    pub(crate) fn matches_port(&self, address: &str) -> bool {
        matches!(self, Self::PortTransfer(transfer)
            if transfer.from.matches(address) || transfer.to.matches(address))
    }

    pub(crate) fn matches_host(&self, selected: &str) -> bool {
        match self {
            Self::HostFault { host, .. } | Self::DriverLog { host } => host == selected,
            Self::PortTransfer(transfer) => {
                [transfer.from.host(), transfer.to.host()].contains(&Some(selected))
            }
            Self::PortTrafficDropped { .. } => false,
        }
    }

    pub(crate) fn context(&self) -> String {
        match self {
            Self::HostFault { host, drivers } => {
                let names = drivers
                    .iter()
                    .map(|driver| driver.name.as_str())
                    .collect::<Vec<_>>();
                if names.is_empty() {
                    format!("Host {host}")
                } else {
                    format!("Host {host}\nDrivers: {}", names.join(", "))
                }
            }
            Self::DriverLog { host } => format!("Host {host}"),
            Self::PortTransfer(transfer) => transfer.payload.get().to_owned(),
            Self::PortTrafficDropped { .. } => "Port capture reached its boundary limit".into(),
        }
    }
}

impl Entry {
    pub(crate) fn matches_diagnostics(&self, host: Option<&str>, port: Option<&str>) -> bool {
        host.is_none_or(|host| {
            self.diagnostic
                .as_ref()
                .is_some_and(|diagnostic| diagnostic.matches_host(host))
        }) && port.is_none_or(|port| {
            self.diagnostic
                .as_ref()
                .is_some_and(|diagnostic| diagnostic.matches_port(port))
        })
    }

    pub(crate) fn display_text(&self) -> String {
        let Some(diagnostic) = &self.diagnostic else {
            return self.message.clone();
        };
        format!("{}\n{}", self.message, diagnostic.context())
    }
}

#[derive(Default)]
pub(crate) struct Frame {
    pub time_ns: u64,
    pub step: Option<u64>,
    pub signals: Vec<Signal>,
    pub entries: Vec<Entry>,
}

#[derive(Default)]
pub(crate) struct Recent {
    pub frames: VecDeque<Arc<Frame>>,
    entries: VecDeque<Arc<Entry>>,
    pub(crate) ports: ports::Recent,
    evicted_entries: u64,
    signals: usize,
}

impl Recent {
    // A replay observation shares the recording with the live run.
    pub(crate) fn through(&self, time_ns: u64) -> impl DoubleEndedIterator<Item = &Arc<Frame>> {
        let end = self
            .frames
            .partition_point(|frame| frame.time_ns <= time_ns);
        self.frames.range(..end)
    }

    pub(crate) fn signals_at(&self, time_ns: u64) -> Option<Arc<Frame>> {
        self.through(time_ns)
            .rfind(|frame| !frame.signals.is_empty())
            .cloned()
    }

    fn push_entry(&mut self, entry: &Entry) {
        if matches!(
            entry.diagnostic,
            Some(Diagnostic::PortTransfer(_) | Diagnostic::PortTrafficDropped { .. })
        ) {
            self.ports.push(entry.clone());
            return;
        }
        if self.entries.len() == MAX_RECENT_EVENTS {
            self.entries.pop_front();
            self.evicted_entries = self.evicted_entries.saturating_add(1);
        }
        self.entries.push_back(Arc::new(entry.clone()));
    }

    pub(crate) fn entries(&self) -> Vec<Arc<Entry>> {
        self.entries
            .iter()
            .chain(self.ports.entries())
            .cloned()
            .collect()
    }

    pub(crate) fn evicted_entries(&self) -> u64 {
        self.evicted_entries.saturating_add(self.ports.expired())
    }

    pub(crate) fn evicted_ports(&self) -> u64 {
        self.ports.expired()
    }
}

#[cfg(test)]
#[test]
fn recent_port_history_preserves_driver_diagnostics_under_load() {
    let mut recent = Recent::default();
    recent.push_entry(&Entry {
        time_ns: 0,
        scope: Vec::new(),
        target_scope: Vec::new(),
        level: "ERROR".into(),
        message: "Driver diagnostic".into(),
        log: true,
        diagnostic: Some(Diagnostic::DriverLog {
            host: "host".into(),
        }),
    });
    for index in 0..=MAX_RECENT_EVENTS {
        recent.push_entry(&Entry {
            time_ns: index as u64 + 1,
            scope: Vec::new(),
            target_scope: Vec::new(),
            level: "WARN".into(),
            message: "Omitted port transfers".into(),
            log: false,
            diagnostic: Some(Diagnostic::PortTrafficDropped {
                count: 1,
                unknown_gap: false,
            }),
        });
    }
    assert_eq!(recent.evicted_entries(), 1);
    assert_eq!(recent.evicted_ports(), 1);
    let entries = recent.entries();
    assert_eq!(entries.len(), MAX_RECENT_EVENTS + 1);
    assert_eq!(entries[0].message, "Driver diagnostic");
    assert_eq!(entries[1].time_ns, 2);
}

#[derive(Default)]
pub(crate) struct Trace {
    pub recent: Mutex<Recent>,
}

#[derive(Default)]
pub(crate) struct Recorder {
    pub trace: Arc<Trace>,
    pub last_sample: Option<u64>,
    pub logs: u64,
    pub faults: BTreeSet<crate::resources::Origin>,
}

impl Recorder {
    pub fn push(&mut self, mut frame: Frame) {
        let mut recent = self
            .trace
            .recent
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        for entry in std::mem::take(&mut frame.entries) {
            recent.push_entry(&entry);
        }
        if frame.step.is_some() {
            recent.signals += frame.signals.len();
            recent.frames.push_back(Arc::new(frame));
            while recent.frames.len() > 1
                && (recent.frames.len() > 12_000 || recent.signals > 400_000)
            {
                if let Some(old) = recent.frames.pop_front() {
                    recent.signals -= old.signals.len();
                }
            }
        }
    }
}

pub(crate) fn call_action(request: &phoxal::scenario::ControllerRequest) -> String {
    use phoxal::scenario::ControllerAction;
    match &request.action {
        ControllerAction::PortCommand { command, .. } => format!("Send {}", command.path),
        ControllerAction::PortRead { read, .. } => format!("Read {}", read.path),
    }
}

pub(crate) fn call_outcome(response: &phoxal::scenario::ControllerResponse) -> String {
    use phoxal::scenario::ControllerValue;
    match &response.result {
        Ok(ControllerValue::PortStaged) => "Command staged".into(),
        Ok(ControllerValue::PortSample(Some(sample))) => {
            format!(
                "Published at {:.3} s",
                sample.stamp.published_at_ns as f64 / 1e9
            )
        }
        Ok(ControllerValue::PortSample(None)) => "No publication".into(),
        Err(phoxal::api::Error::Faulted) => "Provider faulted".into(),
        Err(error) => format!("Rejected · {error:?}"),
    }
}

pub(crate) fn call_level(response: &phoxal::scenario::ControllerResponse) -> &'static str {
    match response.result {
        Ok(_) => "INFO",
        Err(phoxal::api::Error::Faulted) => "ERROR",
        Err(_) => "WARN",
    }
}
