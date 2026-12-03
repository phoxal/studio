//! Values and accounting published from a completed powered simulation boundary.
use phoxal::driver;
use phoxal::model::identity::ExecutionIdentity;
use phoxal::physical::{ImuSample, Validity};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::PathBuf;

use crate::assembly::Address;
use crate::resources::{Consumer, Origin, Scope};

#[derive(Clone, Debug, PartialEq)]
pub struct DriverLog {
    /// Monotonic within this Run, including multiple logs from one callback.
    pub record: u64,
    pub scope: Scope,
    pub source: PathBuf,
    pub execution: ExecutionIdentity,
    pub host: Origin,
    pub host_generation: u64,
    pub driver_slot: u32,
    pub sequence: u64,
    pub time_ns: u64,
    pub level: driver::Level,
    pub message: String,
}
/// Measurements captured from the one Scene physics boundary, before Driver callbacks.
pub struct PhysicalSamples {
    pub joints: BTreeMap<Address, EncoderSample>,
    pub contacts: BTreeMap<Address, f64>,
    pub imus: BTreeMap<Address, ImuSample>,
    pub perception: BTreeMap<Address, driver::SampleValue>,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EncoderSample {
    pub position: f64,
    pub velocity: f64,
}
#[derive(Clone, Default)]
pub struct LightOutput {
    pub requested_on: Option<bool>,
    pub request_active: bool,
    /// Output at the completed boundary, subject to current power and retirement.
    pub current_on: bool,
    pub powered: bool,
    pub valid_until_ns: u64,
    pub started_at_ns: u64,
    pub duration_ns: u64,
    pub mean_output: f64,
    pub energy_j: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct VacuumStep {
    pub state: phoxal::capabilities::vacuum::GripState,
    pub powered: bool,
    pub requested: bool,
    pub force_n: f64,
    pub energy_j: f64,
}
#[derive(Clone)]
pub struct Reading<T = f64> {
    pub value: Option<T>,
    pub sampled_at_ns: u64,
    pub delivered_at_ns: u64,
    pub valid_until_ns: u64,
    pub validity: Validity,
}
impl<T> Reading<T> {
    pub(super) fn invalidate(&mut self, validity: Validity) {
        self.value = None;
        self.validity = validity;
    }

    pub(super) fn expire_at(&mut self, now_ns: u64) {
        if self.validity == Validity::Fresh && now_ns >= self.valid_until_ns {
            self.invalidate(Validity::Expired);
        }
    }
}
#[derive(Clone)]
pub struct DriverEvent {
    pub scope: Scope,
    pub host: Origin,
    pub run_generation: u64,
    pub host_generation: u64,
    pub emitted_at_ns: u64,
    pub available_at_ns: u64,
    pub sequence: u64,
    pub event: driver::Event,
}
#[derive(Clone, Default)]
pub struct ComputingStep {
    pub started_at_ns: u64,
    pub duration_ns: u64,
    pub callbacks: u64,
    pub reserved_fuel: u64,
    pub activity_j: f64,
}
/// Canonical storage debit from the existing energy boundary, before physical dock transfers.
#[derive(Clone, Debug, PartialEq)]
pub struct BatteryStep {
    pub started_at_ns: u64,
    pub duration_ns: u64,
    pub stored_before_j: f64,
    pub consumed_j: f64,
    pub load_w: BTreeMap<Consumer, f64>,
    pub received_j: f64,
    pub average_net_w: f64,
}

/// Estimated consumption at a completed simulation interval, grouped by owning System.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SystemPowerStep {
    pub started_at_ns: u64,
    pub duration_ns: u64,
    pub draw_w: Option<f64>,
    pub energy_consumed_j: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct HostFault {
    pub time_ns: u64,
    pub message: String,
}

#[derive(Clone, Default)]
pub struct Observation {
    pub efforts: BTreeMap<Address, f64>,
    pub lights: BTreeMap<Address, LightOutput>,
    pub vacuums: BTreeMap<Address, VacuumStep>,
    pub computing: BTreeMap<Origin, ComputingStep>,
    pub encoders: BTreeMap<Address, Reading<EncoderSample>>,
    pub contacts: BTreeMap<Address, Reading>,
    pub perception: BTreeMap<Address, Reading<driver::SampleValue>>,
    pub imus: BTreeMap<Address, Reading<ImuSample>>,
    pub batteries: BTreeMap<Origin, f64>,
    pub battery_steps: BTreeMap<Origin, BatteryStep>,
    pub system_consumption: BTreeMap<Scope, SystemPowerStep>,
    pub host_faults: BTreeMap<Origin, HostFault>,
    /// Physical supply loss latches Driver retirement until deliberate Run recovery.
    pub power_retired_drivers: BTreeSet<Scope>,
    pub logs: VecDeque<DriverLog>,
    pub dropped_logs: BTreeMap<Scope, u64>,
    pub events: VecDeque<DriverEvent>,
    pub dropped_events: u64,
}
