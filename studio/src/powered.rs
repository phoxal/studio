//! Captured resource allocation and one bounded portable application per Computing occurrence.
use crate::assembly::Address;
use crate::{
    resolution::ResolvedRoot,
    resources::{Consumer, DriverInstance, Origin, Plan, Scope, VirtualProfile},
    runtime::native::RunInterrupt,
    source::Definition,
};
use phoxal::{
    driver::{self, Action, Metadata, Outcome, Request, ResourceKind, Sample},
    physical::Validity,
};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
mod application;
pub(crate) mod build;
pub(crate) mod live;
mod measurement;
mod observation;
mod packages;
mod periodic;
pub(crate) mod raspbian_packages;
pub use observation::{
    BatteryStep, ComputingStep, DriverEvent, DriverLog, EncoderSample, HostFault, LightOutput,
    Observation, PhysicalSamples, Reading, SystemPowerStep, VacuumStep,
};
use std::time::Instant;
pub(crate) mod scenario;
pub use build::BuildFailure;

pub(crate) use application::Mode as HostMode;
pub use build::CompilerDiagnostic;
#[derive(Clone)]
pub struct Slot {
    pub driver: DriverInstance,
    pub metadata: Metadata,
    pub configuration: Option<driver::ConfigurationInput>,
}
#[derive(Clone)]
pub struct MetadataUpdate {
    pub source: PathBuf,
    pub metadata: Metadata,
}
/// Advisory metadata and one terminal failure share this existing preparation channel.
pub const PREPARATION_REPORT_CAPACITY: usize = 128;
pub enum PreparationUpdate {
    Metadata(MetadataUpdate),
    BuildFailed(BuildFailure),
}
#[derive(Clone, Copy)]
pub(crate) struct ArtifactProvenance {
    pub(crate) profile: &'static str,
    pub(crate) rust_target: &'static str,
}

#[derive(Clone)]
pub struct Artifact {
    image: application::Image,
    local_links: Arc<[build::composition::Link]>,
    live_ports: Arc<BTreeMap<Scope, Vec<build::composition::CheckedPort>>>,
    pub(crate) provenance: ArtifactProvenance,
    pub executable_digest: [u8; 32],
    pub executable_size: usize,
    pub source_revision: [u8; 32],
    cargo_lock: Arc<[u8]>,
    pub(crate) raspbian_packages: Option<raspbian_packages::Selection>,
    compiler_inputs: Result<(), Arc<str>>,
    pub slots: Vec<Slot>,
    pub profile: VirtualProfile,
    inputs: build::CheckedInputs,
    pub builds: build::CargoBuilds,
}

impl Artifact {
    pub(crate) fn rust_inputs(&self) -> build::CheckedInputs {
        self.inputs.clone()
    }

    pub(crate) fn tracks_build_output(&self, path: &Path) -> Result<bool, String> {
        self.inputs.tracks_output(path)
    }

    pub(crate) fn require_compiler_inputs(&self) -> Result<(), String> {
        self.compiler_inputs
            .as_ref()
            .map(|_| ())
            .map_err(|error| error.to_string())
    }

    pub(crate) fn cargo_lock(&self) -> &[u8] {
        &self.cargo_lock
    }

    pub(crate) fn captured_executable(&self) -> Result<Arc<[u8]>, String> {
        let bytes = self
            .image
            .read_executable()
            .map_err(|error| format!("Cannot read the captured Host executable: {error}"))?;
        if bytes.len() != self.executable_size
            || <[u8; 32]>::from(Sha256::digest(&*bytes)) != self.executable_digest
        {
            return Err(
                "The captured Host executable does not match its recorded size and SHA-256.".into(),
            );
        }
        Ok(bytes)
    }
}

#[derive(Clone)]
pub struct Prepared {
    pub plan: Plan,
    pub hosts: BTreeMap<Origin, Artifact>,
    pub step_ns: u64,
    pub(crate) live_catalog: Arc<Vec<build::composition::LivePort>>,
    scenario_ports: BTreeMap<phoxal::model::identity::ObjectId, ScenarioPort>,
    power_systems: BTreeMap<Consumer, Scope>,
}

#[derive(Clone)]
struct ScenarioPort {
    scope: Scope,
    path: crate::source::PortPath,
    definition: phoxal::model::identity::DefinitionUid,
}
impl Prepared {
    fn power_systems(root: &ResolvedRoot, plan: &Plan) -> BTreeMap<Consumer, Scope> {
        plan.demand_w
            .keys()
            .filter(|consumer| plan.has_simulation_power(consumer))
            .filter_map(|consumer| {
                let system = root.system_owner(consumer.simulation_scope()?)?;
                Some((consumer.clone(), system.path.instances.clone()))
            })
            .collect()
    }

    pub(crate) fn devices(root: &ResolvedRoot, plan: Plan, step_ns: u64) -> Result<Self, String> {
        if !plan.drivers.is_empty() || !plan.programs.is_empty() || !plan.execution.is_empty() {
            return Err("Manual simulation cannot run device software.".into());
        }
        let power_systems = Self::power_systems(root, &plan);
        Ok(Self {
            plan,
            step_ns,
            power_systems,
            hosts: BTreeMap::new(),
            live_catalog: Arc::default(),
            scenario_ports: BTreeMap::new(),
        })
    }

    fn from_hosts(
        root: &ResolvedRoot,
        plan: Plan,
        hosts: BTreeMap<Origin, Artifact>,
        step_ns: u64,
    ) -> Result<Self, String> {
        root.require_valid()?;
        let power_systems = Self::power_systems(root, &plan);
        let prepared = Self {
            plan,
            live_catalog: Arc::new(build::composition::live_catalog(root, &hosts)),
            hosts,
            step_ns,
            scenario_ports: build::composition::scenario_ports(root)?,
            power_systems,
        };
        let mut metadata = BTreeMap::new();
        for slot in prepared.driver_slots() {
            if metadata
                .insert(&slot.driver.scope, &slot.metadata)
                .is_some()
            {
                return Err(format!(
                    "{}: multiple captured Rust Driver descriptions for one occurrence",
                    slot.driver.source.display()
                ));
            }
        }
        let inactive_drivers = prepared
            .plan
            .warnings
            .iter()
            .filter(|issue| issue.warning_in_scenario())
            .map(|issue| &issue.scope)
            .collect::<BTreeSet<_>>();
        for occurrence in &root.occurrences {
            let document = &root.definitions[&occurrence.source].document;
            if !document
                .definition()
                .integration()
                .is_some_and(|integration| integration.driver.is_some())
            {
                continue;
            }
            let scope = &occurrence.path.instances;
            let Some(description) = metadata.remove(scope) else {
                if inactive_drivers.contains(scope) {
                    continue;
                }
                return Err(format!(
                    "{}: current Rust Driver metadata is unavailable",
                    occurrence.source.display()
                ));
            };
            description.validate().map_err(|error| {
                format!(
                    "{}: invalid Rust Driver metadata: {error:?}",
                    occurrence.source.display()
                )
            })?;
            if description.revision != *document.digest().as_bytes() {
                return Err(format!(
                    "{}: Rust Driver metadata is stale",
                    occurrence.source.display()
                ));
            }
        }
        if !metadata.is_empty() {
            return Err("Rust Driver metadata names an occurrence without an owning Driver".into());
        }
        Ok(prepared)
    }

    fn locations(&self) -> BTreeMap<Scope, (Origin, usize)> {
        self.hosts
            .iter()
            .flat_map(|(origin, artifact)| {
                artifact
                    .slots
                    .iter()
                    .enumerate()
                    .map(|(index, slot)| (slot.driver.scope.clone(), (origin.clone(), index)))
            })
            .collect()
    }

    pub fn driver_slots(&self) -> impl Iterator<Item = &Slot> {
        self.hosts
            .values()
            .flat_map(|host| host.slots.iter())
            .filter(|slot| !self.plan.programs.contains_key(&slot.driver.scope))
    }

    pub fn sources_changed(&self) -> bool {
        self.hosts
            .values()
            .any(|artifact| artifact.inputs.changed())
    }
}
struct Host {
    application: Option<application::Running>,
    sequence: Vec<u64>,
    booted: Vec<bool>,
}

impl Host {
    fn start(
        artifact: &Artifact,
        root: &ResolvedRoot,
        interrupt: &RunInterrupt,
    ) -> Result<Self, String> {
        let cameras = application::cameras(artifact, root)?;
        let application = artifact
            .image
            .start(&cameras)
            .map_err(|error| error.to_string())?;
        interrupt.track(&application.host);
        Ok(Self {
            application: Some(application),
            sequence: vec![0; artifact.slots.len()],
            booted: vec![false; artifact.slots.len()],
        })
    }
}
struct Held {
    kind: ResourceKind,
    mode: driver::MotorMode,
    value: f64,
    valid_until_ns: u64,
    host: Origin,
}

fn is_motor(kind: ResourceKind) -> bool {
    matches!(
        kind,
        ResourceKind::RotationalActuation | ResourceKind::LinearActuation
    )
}
#[derive(Clone, Copy)]
struct ServoBounds {
    speed: f64,
    position: Option<[f64; 2]>,
}

fn has_power(plan: &Plan, batteries: &BTreeMap<Origin, f64>, consumer: &Consumer) -> bool {
    match plan.power.get(consumer) {
        Some(supply) => batteries.get(supply).is_some_and(|energy| *energy > 0.),
        None => plan.has_external_power(consumer),
    }
}

pub struct State {
    #[cfg(test)]
    pub(crate) call_in_progress: Option<Arc<AtomicBool>>,
    #[cfg(test)]
    pub(crate) parallel_calls_in_progress: Option<Arc<std::sync::atomic::AtomicUsize>>,
    prepared: Prepared,
    execution: phoxal::model::identity::ExecutionIdentity,
    sensor_seed: u64,
    pub(crate) direct: Option<crate::run::live_inspector::Lease>,
    pub(crate) live_tuning: crate::run::live_inspector::Tuning,
    pending_encoders: measurement::Pending<EncoderSample>,
    pending_imus: measurement::Pending<phoxal::physical::ImuSample>,
    pending_perception: measurement::Pending<driver::SampleValue>,
    hosts: BTreeMap<Origin, Host>,
    periodic_pool: Option<bevy::tasks::TaskPool>,
    interrupt: RunInterrupt,
    computing_available_j: BTreeMap<Origin, f64>,
    held: BTreeMap<Address, Held>,
    servo_bounds: BTreeMap<Address, ServoBounds>,
    pending_events: Vec<DriverEvent>,
    scenario_calls: VecDeque<scenario::Pending>,
    live_authority: live::Authority,
    live_calls: VecDeque<live::Pending>,
    scenario_responses: Vec<phoxal::scenario::ControllerResponse>,
    next_log_record: u64,
    now_ns: u64,
    next_boundary_ns: u64,
    locations: BTreeMap<Scope, (Origin, usize)>,
    pub(crate) port_capture: Option<crate::run_observation::ports::Capture>,
    pub observation: Observation,
}
impl State {
    pub(crate) fn interrupt_handle(&self) -> RunInterrupt {
        self.interrupt.clone()
    }

    pub(crate) fn is_interrupted(&self) -> bool {
        self.interrupt.is_interrupted()
    }

    /// Worker admission seals the actual Run ID/generation before any callbacks execute.
    pub(crate) fn seal_execution_identity(
        &mut self,
        identity: &phoxal::model::identity::ExecutionIdentity,
    ) {
        debug_assert!(self.observation.logs.is_empty());
        self.execution = identity.clone();
    }

    /// Charge the full reserved fuel budget as a conservative virtual activity estimate.
    fn reserve_invocation(
        &mut self,
        origin: &Origin,
        fuel: u64,
    ) -> Result<(), crate::runtime::Error> {
        let profile = self.prepared.hosts[origin].profile;
        let activity_j = fuel as f64 * profile.joules_per_reserved_fuel;
        let consumer = Consumer::Computing(origin.clone());
        if let Some(supply) = self.prepared.plan.power.get(&consumer) {
            let available = self
                .computing_available_j
                .get_mut(supply)
                .expect("captured Computing supply");
            if *available < activity_j {
                // Removing fixed loads can accumulate roundoff at the scale of the
                // original interval budget. A depleted budget carries no credit.
                let seconds = self.prepared.step_ns as f64 / 1e9;
                let maximum_j = self.prepared.plan.batteries[supply].maximum_w * seconds;
                let boundary_j = self.observation.batteries[supply].min(maximum_j);
                let roundoff = boundary_j * (8. * f64::EPSILON);
                if *available == 0. || activity_j - *available > roundoff {
                    return Err(crate::runtime::Error::Trap(
                        "Computing power budget cannot fund the reserved invocation".into(),
                    ));
                }
            }
            *available = (*available - activity_j).max(0.);
        } else if !self.prepared.plan.has_external_power(&consumer) {
            return Err(crate::runtime::Error::Trap(
                "Computing has no captured simulation power supply".into(),
            ));
        }
        let step = self
            .observation
            .computing
            .get_mut(origin)
            .expect("current Computing boundary");
        step.callbacks += 1;
        step.reserved_fuel += fuel;
        step.activity_j += activity_j;
        Ok(())
    }

    fn invoke_application(
        &mut self,
        origin: &Origin,
        request: &Request,
        fuel: u64,
    ) -> Result<driver::Reply, crate::runtime::Error> {
        self.reserve_invocation(origin, fuel)?;
        #[cfg(test)]
        if let Some(probe) = &self.call_in_progress {
            probe.store(true, Ordering::Release);
        }
        let result = self
            .hosts
            .get_mut(origin)
            .unwrap()
            .application
            .as_mut()
            .unwrap()
            .call_driver(request);
        #[cfg(test)]
        if let Some(probe) = &self.call_in_progress {
            probe.store(false, Ordering::Release);
        }
        result
    }

    fn arm_port_capture(&mut self, origin: &Origin, request: &mut Request) {
        if let Some(capture) = &mut self.port_capture
            && !self.prepared.hosts[origin].local_links.is_empty()
            && matches!(request.action, Action::Boot { .. } | Action::Tick)
        {
            request.capture_ports = true;
            if !self.hosts[origin]
                .application
                .as_ref()
                .unwrap()
                .request_fits(request)
            {
                request.capture_ports = false;
                capture.unknown_gap(request.time_ns);
            }
        }
    }

    fn collect_host_activity(
        &mut self,
        origin: &Origin,
        capture_requested: bool,
        mut result: Result<driver::Reply, crate::runtime::Error>,
    ) -> Result<driver::Reply, crate::runtime::Error> {
        if let Ok(reply) = &mut result
            && let Outcome::Applied(effects) = &mut reply.outcome
            && capture_requested
            && let Some(capture) = &mut self.port_capture
        {
            if let Some(observed) = effects.port_capture.take() {
                use crate::run_observation::ports::Endpoint;
                use phoxal::port::Epoch;
                capture.omit(reply.time_ns, u64::from(observed.omitted));
                let artifact = &self.prepared.hosts[origin];
                let epoch = Epoch {
                    run: reply.run_generation,
                    host: Some(reply.host_generation),
                };
                for transfer in observed.transfers {
                    let Some(link) = artifact
                        .local_links
                        .get(usize::from(transfer.link))
                        .filter(|link| link.from == reply.slot as usize)
                    else {
                        capture.omit(reply.time_ns, 1);
                        continue;
                    };
                    if transfer.stamp.admit(reply.time_ns, epoch).is_err() {
                        capture.omit(reply.time_ns, 1);
                        continue;
                    }
                    let endpoint =
                        |slot: usize, port: &crate::source::PortPath| Endpoint::Program {
                            scope: artifact.slots[slot].driver.scope.clone(),
                            port: port.to_string(),
                            host: origin.to_string(),
                        };
                    capture.push(
                        reply.time_ns,
                        transfer.delivery,
                        transfer.stamp,
                        &transfer.payload,
                        || {
                            (
                                endpoint(link.from, &link.output),
                                endpoint(link.to, &link.input),
                            )
                        },
                    );
                }
            } else {
                capture.unknown_gap(reply.time_ns);
            }
        }
        result
    }
    fn samples_for(&self, slot: &Slot, now: u64) -> Vec<Sample> {
        slot.metadata
            .resources
            .iter()
            .enumerate()
            .filter_map(|(resource, descriptor)| {
                if descriptor.kind == ResourceKind::BatteryMonitor {
                    let value =
                        self.prepared
                            .plan
                            .system_power
                            .get(&slot.driver.scope)
                            .map(|origin| {
                                let remaining_j = self.observation.batteries[origin];
                                let capacity_j = self.prepared.plan.batteries[origin].capacity_j;
                                let step = self.observation.battery_steps.get(origin);
                                driver::SampleValue::Battery(phoxal::physical::BatteryState {
                                    remaining_j,
                                    capacity_j,
                                    charge_fraction: remaining_j / capacity_j,
                                    consumption_w: step.map_or(0., |step| {
                                        step.consumed_j / (step.duration_ns as f64 / 1e9)
                                    }),
                                    charging: step.is_some_and(|step| step.received_j > 0.),
                                })
                            });
                    return Some(Sample {
                        resource: resource as u16,
                        validity: if value.is_some() {
                            Validity::Fresh
                        } else {
                            Validity::Unavailable
                        },
                        value,
                        sampled_at_ns: now,
                        valid_until_ns: now
                            .saturating_add(slot.driver.configuration.tick_ns)
                            .saturating_add(self.prepared.step_ns),
                    });
                }
                if descriptor.kind == ResourceKind::Vacuum {
                    let powered = self.physical_power(&slot.driver.scope);
                    let address = Address {
                        scope: slot.driver.scope.clone(),
                        object: phoxal::model::identity::ObjectId::new(&descriptor.joint).ok()?,
                    };
                    let state = self
                        .observation
                        .vacuums
                        .get(&address)
                        .map_or(phoxal::capabilities::vacuum::GripState::Released, |step| {
                            step.state
                        });
                    return Some(Sample {
                        resource: resource as u16,
                        validity: if powered {
                            Validity::Fresh
                        } else {
                            Validity::Unpowered
                        },
                        value: powered.then_some(driver::SampleValue::Vacuum(state)),
                        sampled_at_ns: now,
                        valid_until_ns: now
                            .saturating_add(slot.driver.configuration.tick_ns)
                            .saturating_add(self.prepared.step_ns),
                    });
                }
                if !matches!(
                    descriptor.kind,
                    ResourceKind::RotationalEncoder
                        | ResourceKind::LinearEncoder
                        | ResourceKind::ContactSensor
                        | ResourceKind::ContactForceSensor
                        | ResourceKind::Imu
                        | ResourceKind::DistanceSensor
                        | ResourceKind::Lidar
                        | ResourceKind::DepthCamera
                        | ResourceKind::RgbCamera
                ) {
                    return None;
                }
                let address = Address {
                    scope: slot.driver.scope.clone(),
                    object: phoxal::model::identity::ObjectId::new(&descriptor.joint).ok()?,
                };
                if descriptor.kind == ResourceKind::Imu {
                    let r = self.observation.imus.get(&address);
                    return Some(Sample {
                        resource: resource as u16,
                        value: r.and_then(|r| r.value).map(driver::SampleValue::Imu),
                        sampled_at_ns: r.map_or(now, |r| r.sampled_at_ns),
                        valid_until_ns: r.map_or(now, |r| r.valid_until_ns),
                        validity: r.map_or(Validity::Unavailable, |r| r.validity),
                    });
                }
                if matches!(
                    descriptor.kind,
                    ResourceKind::DistanceSensor
                        | ResourceKind::Lidar
                        | ResourceKind::DepthCamera
                        | ResourceKind::RgbCamera
                ) {
                    let reading = self.observation.perception.get(&address);
                    return Some(Sample {
                        resource: resource as u16,
                        value: reading.and_then(|value| value.value.clone()),
                        sampled_at_ns: reading.map_or(now, |value| value.sampled_at_ns),
                        valid_until_ns: reading.map_or(now, |value| value.valid_until_ns),
                        validity: reading.map_or(Validity::Unavailable, |value| value.validity),
                    });
                }
                if matches!(
                    descriptor.kind,
                    ResourceKind::RotationalEncoder | ResourceKind::LinearEncoder
                ) {
                    let reading = self.observation.encoders.get(&address);
                    let value = reading.and_then(|r| r.value).map(|sample| {
                        if descriptor.kind == ResourceKind::RotationalEncoder {
                            driver::SampleValue::Encoder(
                                phoxal::capabilities::rotation::EncoderState {
                                    position: phoxal::api::Angle(sample.position),
                                    velocity: phoxal::api::AngularVelocity(sample.velocity),
                                },
                            )
                        } else {
                            driver::SampleValue::Scalar(sample.position)
                        }
                    });
                    return Some(Sample {
                        resource: resource as u16,
                        value,
                        sampled_at_ns: reading.map_or(now, |r| r.sampled_at_ns),
                        valid_until_ns: reading.map_or(now, |r| r.valid_until_ns),
                        validity: reading.map_or(Validity::Unavailable, |r| r.validity),
                    });
                }
                let r = self.observation.contacts.get(&address);
                Some(Sample {
                    resource: resource as u16,
                    value: r.and_then(|r| r.value).map(driver::SampleValue::Scalar),
                    sampled_at_ns: r.map_or(now, |r| r.sampled_at_ns),
                    valid_until_ns: r.map_or(now, |r| r.valid_until_ns),
                    validity: r.map_or(Validity::Unavailable, |r| r.validity),
                })
            })
            .collect()
    }
    fn invoke_external_port(
        &mut self,
        controller: &Scope,
        action: Action,
        (now, generation): (u64, u64),
        budget: &mut BTreeMap<Origin, (u64, usize)>,
    ) -> Result<(Origin, Outcome), phoxal::api::Error> {
        use phoxal::api::Error;
        if self.observation.power_retired_drivers.contains(controller) {
            return Err(Error::Unavailable);
        }
        let (origin, index) = self
            .locations
            .get(controller)
            .cloned()
            .ok_or(Error::Unavailable)?;
        if self.hosts[&origin].application.is_none() {
            return Err(Error::Faulted);
        }
        let slot = self.prepared.hosts[&origin].slots[index].clone();
        let cost = slot.driver.configuration.fuel_per_callback;
        let (fuel, callbacks) = budget.get_mut(&origin).ok_or(Error::Unavailable)?;
        if *fuel < cost
            || *callbacks
                >= self.prepared.hosts[&origin]
                    .profile
                    .maximum_callbacks_per_tick
        {
            return Err(Error::Capacity);
        }
        *fuel -= cost;
        *callbacks += 1;
        let samples = self.samples_for(&slot, now);
        let host = self.hosts.get_mut(&origin).unwrap();
        let sequence = host.sequence[index].checked_add(1).ok_or(Error::Capacity)?;
        host.sequence[index] = sequence;
        let request = Request {
            slot: index as u32,
            run_generation: generation,
            host_generation: 1,
            sequence,
            time_ns: now,
            deadline_ns: now
                .checked_add(slot.driver.configuration.tick_ns.min(1_000_000_000))
                .ok_or(Error::Capacity)?,
            action,
            samples,
            capture_ports: false,
        };
        match self.invoke_application(
            &origin,
            &request,
            slot.driver.configuration.fuel_per_callback,
        ) {
            Ok(reply) => Ok((origin, reply.outcome)),
            Err(error) => {
                self.fault(&origin, error.to_string());
                Err(Error::Faulted)
            }
        }
    }
    pub fn new(
        prepared: &Prepared,
        root: &ResolvedRoot,
        execution: &phoxal::model::identity::ExecutionIdentity,
        sensor_seed: u64,
        interrupt: RunInterrupt,
    ) -> Result<Self, String> {
        let mut hosts = BTreeMap::new();
        for (origin, artifact) in &prepared.hosts {
            if interrupt.is_interrupted() {
                return Err("Run stopped".into());
            }
            hosts.insert(origin.clone(), Host::start(artifact, root, &interrupt)?);
        }
        if interrupt.is_interrupted() {
            return Err("Run stopped".into());
        }
        let servo_bounds = Self::servo_bounds(root);
        Ok(Self {
            #[cfg(test)]
            call_in_progress: None,
            #[cfg(test)]
            parallel_calls_in_progress: None,
            prepared: prepared.clone(),
            execution: execution.clone(),
            sensor_seed,
            direct: None,
            live_tuning: Default::default(),
            pending_encoders: Default::default(),
            pending_imus: Default::default(),
            pending_perception: Default::default(),
            hosts,
            periodic_pool: None,
            interrupt,
            computing_available_j: BTreeMap::new(),
            held: BTreeMap::new(),
            servo_bounds,
            pending_events: Vec::new(),
            scenario_calls: VecDeque::new(),
            live_authority: live::Authority::default(),
            live_calls: VecDeque::new(),
            scenario_responses: Vec::new(),
            next_log_record: 0,
            now_ns: 0,
            next_boundary_ns: prepared.step_ns,
            locations: prepared.locations(),
            port_capture: None,
            observation: Observation {
                batteries: prepared
                    .plan
                    .batteries
                    .iter()
                    .map(|(o, b)| (o.clone(), b.initial_j))
                    .collect(),
                ..Default::default()
            },
        })
    }
    fn servo_bounds(root: &ResolvedRoot) -> BTreeMap<Address, ServoBounds> {
        let mut servo_bounds = BTreeMap::new();
        for occurrence in &root.occurrences {
            let Definition::Assembly(system) =
                root.definitions[&occurrence.source].document.definition()
            else {
                continue;
            };
            for joint in &system.joints {
                if let Some(actuation) = &joint.actuation
                    && actuation.servo.is_some()
                {
                    servo_bounds.insert(
                        Address {
                            scope: occurrence.path.instances.clone(),
                            object: joint.id.clone(),
                        },
                        ServoBounds {
                            speed: actuation.maximum_speed,
                            position: joint.position_target_limits(),
                        },
                    );
                }
            }
        }
        servo_bounds
    }

    /// A native startup reply proves the loader and streams are ready at time zero.
    pub(crate) fn wait_for_reset_hosts(&mut self, generation: u64) -> Result<(), String> {
        for (origin, host) in &mut self.hosts {
            if self.interrupt.is_interrupted() {
                return Err("Run stopped".into());
            }
            let Some(application) = &mut host.application else {
                continue;
            };
            let request = Request {
                slot: 0,
                run_generation: generation,
                host_generation: 1,
                sequence: 1,
                time_ns: 0,
                deadline_ns: self.prepared.step_ns,
                action: Action::Describe,
                samples: Vec::new(),
                capture_ports: false,
            };
            application
                .call_driver(&request)
                .map_err(|error| format!("Cannot start reset Host {origin}: {error}"))?;
            host.sequence[0] = request.sequence;
        }
        Ok(())
    }

    pub(crate) fn plan(&self) -> &Plan {
        &self.prepared.plan
    }
    fn powered(&self, consumer: &Consumer) -> bool {
        has_power(&self.prepared.plan, &self.observation.batteries, consumer)
    }
    pub fn physical_power(&self, scope: &Scope) -> bool {
        self.powered(&Consumer::Physical(scope.clone()))
    }
    fn retire_unpowered(&mut self, now: u64) {
        let unpowered = self
            .prepared
            .plan
            .drivers
            .iter()
            .filter(|driver| {
                self.prepared
                    .plan
                    .demand_w
                    .contains_key(&Consumer::Physical(driver.scope.clone()))
                    && !self.physical_power(&driver.scope)
                    && !self
                        .observation
                        .power_retired_drivers
                        .contains(&driver.scope)
            })
            .map(|driver| driver.scope.clone())
            .collect::<BTreeSet<_>>();
        self.observation
            .power_retired_drivers
            .extend(unpowered.iter().cloned());
        self.pending_events
            .retain(|event| !unpowered.contains(&event.scope));
        let plan = &self.prepared.plan;
        let batteries = &self.observation.batteries;
        let physical_powered = |address: &Address| {
            has_power(plan, batteries, &Consumer::Physical(address.scope.clone()))
        };
        measurement::retire_unpowered(
            &mut self.pending_encoders,
            &mut self.observation.encoders,
            now,
            physical_powered,
        );
        for (address, reading) in &mut self.observation.perception {
            if !physical_powered(address) {
                reading.value = None;
                reading.validity = Validity::Unpowered;
                reading.valid_until_ns = reading.valid_until_ns.min(now);
            }
        }
        measurement::retire_unpowered(
            &mut self.pending_imus,
            &mut self.observation.imus,
            now,
            physical_powered,
        );
        let retired = &self.observation.power_retired_drivers;
        self.held
            .retain(|address, _| !retired.contains(&address.scope) && physical_powered(address));
        measurement::invalidate_unpowered(&mut self.observation.encoders, now, physical_powered);
        measurement::invalidate_unpowered(&mut self.observation.contacts, now, physical_powered);
        for (address, reading) in &mut self.observation.imus {
            if !physical_powered(address) {
                reading.value = None;
                reading.validity = Validity::Unpowered;
                reading.valid_until_ns = reading.valid_until_ns.min(now);
            }
        }
        let hosts = self
            .hosts
            .keys()
            .filter(|origin| !self.powered(&Consumer::Computing((*origin).clone())))
            .cloned()
            .collect::<Vec<_>>();
        for origin in hosts {
            self.fault(
                &origin,
                "Computing power is unavailable; explicitly Reset or Restart after restoring power"
                    .into(),
            );
        }
        self.refresh_outputs(now);
        for (address, effort) in &mut self.observation.efforts {
            if !self.held.contains_key(address) {
                *effort = 0.;
            }
        }
    }
    fn direct_command(
        &self,
        address: &Address,
        command: crate::run::live_inspector::Direct,
    ) -> bool {
        self.direct.as_ref().is_some_and(|lease| {
            lease.commands.get(address) == Some(&command) && Instant::now() < lease.until
        })
    }

    pub(crate) fn cancel_direct(&mut self) {
        self.direct = None;
        self.refresh_outputs(self.now_ns);
    }

    pub fn light_request(&self, address: &Address) -> Option<(bool, u64)> {
        if self.direct_command(address, crate::run::live_inspector::Direct::Illuminate) {
            return Some((true, self.now_ns.saturating_add(self.prepared.step_ns)));
        }
        self.held
            .get(address)
            .filter(|v| v.kind == ResourceKind::Light && self.now_ns < v.valid_until_ns)
            .map(|v| (v.value == 1., v.valid_until_ns))
    }
    pub fn motor_target(&self, address: &Address) -> Option<(driver::MotorMode, f64)> {
        self.held
            .get(address)
            .filter(|v| {
                is_motor(v.kind)
                    && self.now_ns.saturating_add(self.prepared.step_ns) <= v.valid_until_ns
            })
            .map(|v| (v.mode, v.value))
    }
    pub fn vacuum_requested(&self, address: &Address, end_ns: u64) -> bool {
        self.direct_command(address, crate::run::live_inspector::Direct::Grip)
            || self.held.get(address).is_some_and(|request| {
                request.kind == ResourceKind::Vacuum
                    && request.value == 1.
                    && end_ns <= request.valid_until_ns
            })
    }

    fn refresh_outputs(&mut self, now: u64) {
        let plan = &self.prepared.plan;
        let batteries = &self.observation.batteries;
        let direct = self
            .direct
            .as_ref()
            .filter(|lease| Instant::now() < lease.until);
        for (address, output) in &mut self.observation.lights {
            output.powered = has_power(plan, batteries, &Consumer::Physical(address.scope.clone()));
            let request = self
                .held
                .get(address)
                .filter(|r| r.kind == ResourceKind::Light);
            output.request_active = direct.is_some_and(|lease| {
                lease.commands.get(address) == Some(&crate::run::live_inspector::Direct::Illuminate)
            }) || request.is_some_and(|r| now < r.valid_until_ns);
            // A request ending at this boundary still funded the completed interval.
            // The next step needs its own strictly current request before emitting.
            let completed_at_deadline = output.valid_until_ns == now
                && output.started_at_ns.checked_add(output.duration_ns) == Some(now)
                && request.is_some_and(|r| r.valid_until_ns == now);
            output.current_on &= output.powered && (output.request_active || completed_at_deadline);
        }
        for (address, output) in &mut self.observation.vacuums {
            output.powered = has_power(plan, batteries, &Consumer::Physical(address.scope.clone()));
            let manual = direct.is_some_and(|lease| {
                lease.commands.get(address) == Some(&crate::run::live_inspector::Direct::Grip)
            });
            output.requested = output.powered
                && (manual
                    || self.held.get(address).is_some_and(|request| {
                        request.kind == ResourceKind::Vacuum
                        && request.value == 1.
                        // This is the last solved interval. A contiguous callback can
                        // renew at its boundary before another impulse is admitted.
                        && now <= request.valid_until_ns
                    }));
            if !output.requested {
                output.state = phoxal::capabilities::vacuum::GripState::Released;
            }
        }
    }
    /// Retire binary output authority while retaining completed interval work.
    pub fn retire_outputs(&mut self) {
        self.direct = None;
        self.held.retain(|_, v| is_motor(v.kind));
        self.refresh_outputs(self.now_ns);
    }
    pub fn retire(&mut self, reason: &str) {
        self.direct = None;
        let hosts = self.hosts.keys().cloned().collect::<Vec<_>>();
        for host in hosts {
            self.fault(&host, reason.into());
        }
        self.held.clear();
        self.refresh_outputs(self.now_ns);
        self.scenario_calls.clear();
        self.retire_live();
        self.scenario_responses.clear();
        self.pending_events.clear();
        self.pending_encoders.clear();
        self.pending_imus.clear();
        self.pending_perception.clear();
        self.observation
            .efforts
            .values_mut()
            .for_each(|effort| *effort = 0.);
        for sample in self.observation.encoders.values_mut() {
            sample.invalidate(Validity::Expired);
        }
        for sample in self.observation.contacts.values_mut() {
            sample.value = None;
            sample.validity = Validity::Expired;
        }
        for sample in self.observation.imus.values_mut() {
            sample.value = None;
            sample.validity = Validity::Expired;
        }
        for sample in self.observation.perception.values_mut() {
            sample.value = None;
            sample.validity = Validity::Expired;
        }
    }
    fn fault(&mut self, origin: &Origin, message: String) {
        if self.is_interrupted() {
            return;
        }
        if self
            .hosts
            .get(origin)
            .is_none_or(|host| host.application.is_none())
        {
            return;
        }
        if let Some(host) = self.hosts.get_mut(origin) {
            host.application = None;
        }
        self.held.retain(|_, value| &value.host != origin);
        self.refresh_outputs(self.now_ns);
        self.pending_events.retain(|event| &event.host != origin);
        self.observation
            .host_faults
            .entry(origin.clone())
            .or_insert(observation::HostFault {
                time_ns: self.now_ns,
                message,
            });
    }
    /// Samples come from the preceding physics boundary. Effects never expose a physics handle.
    pub fn boundary(
        &mut self,
        root: &ResolvedRoot,
        samples: &PhysicalSamples,
        baseline_w: &BTreeMap<Scope, f64>,
        now: u64,
        generation: u64,
    ) -> Result<(), String> {
        if self.is_interrupted() {
            return Err("Run stopped".into());
        }
        self.now_ns = now;
        self.next_boundary_ns = now
            .checked_add(self.prepared.step_ns)
            .ok_or("Deferred delivery time overflow")?;
        self.retire_unpowered(now);
        self.observation.computing = self
            .prepared
            .plan
            .computing
            .keys()
            .map(|origin| {
                (
                    origin.clone(),
                    ComputingStep {
                        started_at_ns: now,
                        duration_ns: self.prepared.step_ns,
                        ..Default::default()
                    },
                )
            })
            .collect();
        self.computing_available_j =
            self.activity_budgets(baseline_w, self.prepared.step_ns as f64 / 1e9);
        self.pending_events.sort_by(|a, b| {
            a.scope
                .cmp(&b.scope)
                .then_with(|| a.sequence.cmp(&b.sequence))
        });
        let pending = std::mem::take(&mut self.pending_events);
        let (ready, future): (Vec<_>, Vec<_>) = pending
            .into_iter()
            .partition(|event| event.available_at_ns <= now);
        self.pending_events = future;
        for event in ready {
            if self.hosts[&event.host].application.is_none() {
                continue;
            }
            if self.observation.events.len() >= 256 {
                self.observation.events.pop_front();
                self.observation.dropped_events = self.observation.dropped_events.saturating_add(1);
            }
            self.observation.events.push_back(event);
        }
        for occurrence in &root.occurrences {
            let scope = &occurrence.path.instances;
            let Definition::Assembly(c) =
                root.definitions[&occurrence.source].document.definition()
            else {
                continue;
            };
            for sensor in &c.imus {
                let address = Address {
                    scope: scope.clone(),
                    object: sensor.id.clone(),
                };
                let powered = self.physical_power(scope);
                let sample = (powered && now.is_multiple_of(sensor.period_ns)).then(|| {
                    let sample = samples.imus.get(&address)?;
                    let [gx, gy, gz] = sample.angular_velocity.map(|value| value.0);
                    let [ax, ay, az] = sample.specific_force.map(|value| value.0);
                    let bias_and_noise = measurement::model(
                        &sensor.measurement,
                        &address,
                        self.sensor_seed,
                        now / sensor.period_ns,
                        [gx, gy, gz, ax, ay, az],
                    );
                    let [gx, gy, gz, ax, ay, az] =
                        measurement::saturate(bias_and_noise, sensor.measurement.range);
                    let result = phoxal::physical::ImuSample {
                        angular_velocity: [gx, gy, gz].map(phoxal::api::AngularVelocity),
                        specific_force: [ax, ay, az].map(phoxal::api::Acceleration),
                    };
                    result.is_finite().then_some(result)
                });
                measurement::update(
                    &mut self.observation.imus,
                    &mut self.pending_imus,
                    address,
                    measurement::Acquisition {
                        powered,
                        now_ns: now,
                        freshness_ns: sensor.freshness_ns,
                        delay_ns: sensor.measurement.delay_ns,
                        sample,
                    },
                )?;
            }
            for sensor in &c.perception_sensors {
                let address = Address {
                    scope: scope.clone(),
                    object: sensor.id.clone(),
                };
                let powered = self.physical_power(scope);
                let sample = now.is_multiple_of(sensor.period_ns).then(|| {
                    let mut sample = samples.perception.get(&address).cloned()?;
                    if let phoxal::driver::SampleValue::Range(scan) = &mut sample {
                        measurement::range(
                            sensor,
                            &address,
                            self.sensor_seed,
                            now / sensor.period_ns,
                            scan,
                        );
                    }
                    Some(sample)
                });
                measurement::update(
                    &mut self.observation.perception,
                    &mut self.pending_perception,
                    address,
                    measurement::Acquisition {
                        powered,
                        now_ns: now,
                        freshness_ns: sensor.freshness_ns,
                        delay_ns: sensor.delay_ns,
                        sample,
                    },
                )?;
            }
            for sensor in &c.contact_sensors {
                let address = Address {
                    scope: scope.clone(),
                    object: sensor.id.clone(),
                };
                if !self.physical_power(scope) {
                    let reading = self.observation.contacts.entry(address).or_insert(Reading {
                        value: None,
                        sampled_at_ns: now,
                        delivered_at_ns: now,
                        valid_until_ns: now,
                        validity: Validity::Unpowered,
                    });
                    reading.value = None;
                    reading.validity = Validity::Unpowered;
                    reading.valid_until_ns = reading.valid_until_ns.min(now);
                } else if now.is_multiple_of(sensor.period_ns) {
                    let value = samples.contacts.get(&address).copied();
                    self.observation.contacts.insert(
                        address,
                        Reading {
                            value,
                            sampled_at_ns: now,
                            delivered_at_ns: now,
                            valid_until_ns: now
                                .checked_add(sensor.freshness_ns)
                                .ok_or("ContactSensor time overflow")?,
                            validity: if value.is_some() {
                                Validity::Fresh
                            } else {
                                Validity::Unavailable
                            },
                        },
                    );
                } else if let Some(reading) = self.observation.contacts.get_mut(&address)
                    && now >= reading.valid_until_ns
                {
                    reading.value = None;
                    reading.validity = Validity::Expired;
                }
            }
            for joint in &c.joints {
                let Some(encoder) = &joint.encoder else {
                    continue;
                };
                let address = Address {
                    scope: scope.clone(),
                    object: joint.id.clone(),
                };
                let powered = self.physical_power(scope);
                use crate::run::live_inspector::Setting;
                let period = self
                    .live_tuning
                    .values
                    .get(&address)
                    .and_then(|values| values.get(&Setting::EncoderPeriod))
                    .map_or(encoder.period_ns, |value| {
                        (value * 1e6).round().max(1.) as u64
                    });
                let resolution =
                    self.live_tuning
                        .get(&address, Setting::EncoderResolution, encoder.resolution);
                let sample = (powered
                    && (now == 0
                        || now / period > now.saturating_sub(self.prepared.step_ns) / period))
                    .then(|| {
                        let truth = samples.joints.get(&address)?;
                        let [value] = measurement::model(
                            &encoder.measurement,
                            &address,
                            self.sensor_seed,
                            now / period,
                            [truth.position],
                        );
                        let quantized = if resolution > 0. {
                            (value / resolution).round() * resolution
                        } else {
                            value
                        };
                        let [value] = measurement::saturate([quantized], encoder.measurement.range);
                        (value.is_finite() && truth.velocity.is_finite()).then_some(EncoderSample {
                            position: value,
                            velocity: truth.velocity,
                        })
                    });
                measurement::update(
                    &mut self.observation.encoders,
                    &mut self.pending_encoders,
                    address,
                    measurement::Acquisition {
                        powered,
                        now_ns: now,
                        freshness_ns: encoder.freshness_ns,
                        delay_ns: encoder.measurement.delay_ns,
                        sample,
                    },
                )?;
            }
        }
        // Placement on a Computing provider cannot select Driver execution order.
        // Capture every due slot before invoking code, then order by the complete occurrence.
        let retired = &self.observation.power_retired_drivers;
        let mut due = self
            .prepared
            .hosts
            .iter()
            .flat_map(|(origin, artifact)| {
                artifact
                    .slots
                    .iter()
                    .enumerate()
                    .filter(|(_, slot)| {
                        now.is_multiple_of(slot.driver.configuration.tick_ns)
                            && !retired.contains(&slot.driver.scope)
                    })
                    .map(|(index, slot)| (slot.driver.scope.clone(), origin.clone(), index))
            })
            .collect::<Vec<_>>();
        due.sort_by(|a, b| a.0.cmp(&b.0));
        // Reserve every due periodic callback before accepting external port requests.
        // Extra traffic cannot starve the declared periodic schedule or exceed Board fuel.
        let mut budget = self
            .prepared
            .hosts
            .iter()
            .map(|(origin, artifact)| {
                let scheduled = due
                    .iter()
                    .filter(|(_, host, _)| host == origin)
                    .collect::<Vec<_>>();
                let reserved = scheduled
                    .iter()
                    .map(|(_, _, index)| {
                        artifact.slots[*index]
                            .driver
                            .configuration
                            .fuel_per_callback
                    })
                    .sum::<u64>();
                (
                    origin.clone(),
                    (
                        artifact.profile.maximum_tick_fuel.saturating_sub(reserved),
                        scheduled.len(),
                    ),
                )
            })
            .collect::<BTreeMap<_, _>>();
        self.scenario_boundary(root, now, generation, &mut budget);
        self.live_boundary(now, generation, &mut budget);
        self.periodic_callbacks(due, now, generation)?;
        self.held.retain(|_, v| now < v.valid_until_ns);
        self.observation.efforts = self
            .held
            .iter()
            .filter(|(a, v)| {
                is_motor(v.kind)
                    && v.mode == driver::MotorMode::Effort
                    && self.physical_power(&a.scope)
            })
            .map(|(a, v)| (a.clone(), v.value))
            .collect();
        Ok(())
    }
    fn apply_effects(
        &mut self,
        origin: &Origin,
        slot: &Slot,
        request: &Request,
        effects: driver::Effects,
    ) -> Result<(), String> {
        let index = request.slot as usize;
        let sequence = request.sequence;
        let deadline = request.deadline_ns;
        let now = request.time_ns;
        let generation = request.run_generation;
        let pending_events = self
            .pending_events
            .iter()
            .filter(|event| &event.host == origin)
            .count();
        if pending_events.saturating_add(effects.events.len()) > 64 {
            self.fault(
                origin,
                "Deferred event queue exceeded 64 deliveries per Host".into(),
            );
            return Ok(());
        }
        if effects.events.iter().any(|event| {
            slot.metadata
                .events
                .iter()
                .find(|d| d.id == event.id)
                .is_none_or(|d| d.validate_values(&event.values).is_err())
        }) {
            self.fault(
                origin,
                "Driver emitted an undeclared or invalid public event".into(),
            );
            return Ok(());
        }
        // Validate the entire raw effect batch against native captured authority before applying any.
        let checked = effects
            .efforts
            .iter()
            .map(|effect| {
                let resource = slot
                    .metadata
                    .resources
                    .get(effect.resource as usize)
                    .ok_or("Driver requested a foreign resource index")?;
                let object = phoxal::model::identity::ObjectId::new(&resource.joint)
                    .map_err(|_| "Driver resource identity is invalid")?;
                let address = Address {
                    scope: slot.driver.scope.clone(),
                    object,
                };
                let is_actuator = is_motor(resource.kind);
                let range_ok = match effect.mode {
                    driver::MotorMode::Effort
                        if matches!(resource.kind, ResourceKind::Light | ResourceKind::Vacuum) =>
                    {
                        effect.value == 0. || effect.value == 1.
                    }
                    driver::MotorMode::Effort => {
                        is_actuator && effect.value.abs() <= resource.maximum
                    }
                    driver::MotorMode::Velocity => {
                        is_actuator
                            && self
                                .servo_bounds
                                .get(&address)
                                .is_some_and(|bounds| effect.value.abs() <= bounds.speed)
                    }
                    driver::MotorMode::Position => {
                        is_actuator
                            && self
                                .servo_bounds
                                .get(&address)
                                .and_then(|bounds| bounds.position)
                                .is_some_and(|[low, high]| (low..=high).contains(&effect.value))
                    }
                };
                if !range_ok {
                    return Err("Driver requested an unauthorized actuator mode or target");
                }
                let valid_until_ns = effect.valid_until_ns.unwrap_or(deadline);
                if !(now < valid_until_ns && valid_until_ns <= deadline) {
                    return Err("Driver requested an actuator deadline outside callback authority");
                }
                if !self.physical_power(&slot.driver.scope) {
                    return Err("Driver requested effort without available physical power");
                }
                Ok((
                    address,
                    effect.value,
                    resource.kind,
                    effect.mode,
                    valid_until_ns,
                ))
            })
            .collect::<Result<Vec<_>, &str>>();
        let checked = match checked {
            Ok(v) => v,
            Err(e) => {
                self.fault(origin, e.into());
                return Ok(());
            }
        };
        self.hosts.get_mut(origin).unwrap().booted[index] = true;
        for (ordinal, event) in effects.events.into_iter().enumerate() {
            self.pending_events.push(DriverEvent {
                scope: slot.driver.scope.clone(),
                host: origin.clone(),
                run_generation: generation,
                host_generation: 1,
                emitted_at_ns: now,
                available_at_ns: now
                    .checked_add(self.prepared.step_ns)
                    .ok_or("Event time overflow")?,
                sequence: sequence
                    .checked_mul(64)
                    .and_then(|s| s.checked_add(ordinal as u64))
                    .ok_or("Event sequence overflow")?,
                event,
            });
        }
        for (address, value, kind, mode, valid_until_ns) in checked {
            self.held.insert(
                address,
                Held {
                    kind,
                    value,
                    mode,
                    valid_until_ns,
                    host: origin.clone(),
                },
            );
        }
        for log in effects.logs {
            self.next_log_record = self
                .next_log_record
                .checked_add(1)
                .ok_or("Run log record sequence exhausted")?;
            if self.observation.logs.len() >= 256
                && let Some(evicted) = self.observation.logs.pop_front()
            {
                let dropped = self
                    .observation
                    .dropped_logs
                    .entry(evicted.scope)
                    .or_default();
                *dropped = dropped.saturating_add(1);
            }
            self.observation.logs.push_back(DriverLog {
                record: self.next_log_record,
                scope: slot.driver.scope.clone(),
                source: slot.driver.source.clone(),
                execution: self.execution.clone(),
                host: origin.clone(),
                host_generation: request.host_generation,
                driver_slot: request.slot,
                sequence: request.sequence,
                time_ns: now,
                level: log.level,
                message: log.message,
            });
        }
        Ok(())
    }
    fn consumer_draw(&self, consumer: &Consumer, physical_w: &BTreeMap<Scope, f64>) -> f64 {
        match consumer {
            Consumer::Physical(scope) => physical_w.get(scope).copied().unwrap_or(0.),
            Consumer::Computing(origin) => {
                let idle_w = crate::resources::virtual_profile(
                    &self.prepared.plan.computing[origin].profile,
                )
                .expect("captured qualified profile")
                .idle_w;
                let activity_j = self
                    .observation
                    .computing
                    .get(origin)
                    .map_or(0., |step| step.activity_j);
                idle_w + activity_j / (self.prepared.step_ns as f64 / 1e9)
            }
            _ => 0.,
        }
    }
    fn power_draw(&self, physical_w: &BTreeMap<Scope, f64>) -> BTreeMap<Origin, f64> {
        let mut draw = BTreeMap::<Origin, f64>::new();
        for (consumer, supply) in &self.prepared.plan.power {
            *draw.entry(supply.clone()).or_default() += self.consumer_draw(consumer, physical_w);
        }
        draw
    }
    /// Canonical remaining energy after all idle/sampling loads, bounded by source output.
    pub fn activity_budgets(
        &self,
        baseline_w: &BTreeMap<Scope, f64>,
        step_s: f64,
    ) -> BTreeMap<Origin, f64> {
        let draw = self.power_draw(baseline_w);
        self.prepared
            .plan
            .batteries
            .iter()
            .map(|(origin, battery)| {
                let available = self.observation.batteries[origin].min(battery.maximum_w * step_s);
                (
                    origin.clone(),
                    (available - draw.get(origin).copied().unwrap_or(0.) * step_s).max(0.),
                )
            })
            .collect()
    }
    /// Residual output after this completed step's own loads, using storage before any dock receipts.
    pub fn charging_budgets(
        &self,
        physical_w: &BTreeMap<Scope, f64>,
        step_s: f64,
    ) -> BTreeMap<Origin, f64> {
        let draw = self.power_draw(physical_w);
        self.prepared
            .plan
            .batteries
            .iter()
            .map(|(origin, battery)| {
                (
                    origin.clone(),
                    self.observation.batteries[origin].min(
                        (battery.maximum_w - draw.get(origin).copied().unwrap_or(0.)).max(0.)
                            * step_s,
                    ),
                )
            })
            .collect()
    }
    /// Trusted built-in dock effect. No Driver receives access to authoritative storage.
    /// Round toward retained storage so transfer cannot create energy or exceed admitted output.
    pub fn transfer_charge(
        &mut self,
        source: &Origin,
        receiver: &Origin,
        limit_j: f64,
    ) -> (f64, f64) {
        if source == receiver || !limit_j.is_finite() || limit_j <= 0. {
            return (0., 0.);
        }
        let from = self.observation.batteries[source];
        let to = self.observation.batteries[receiver];
        let capacity = self.prepared.plan.batteries[receiver].capacity_j;
        let requested = limit_j.min(from).min((capacity - to).max(0.));
        if requested <= 0. {
            return (0., 0.);
        }
        let mut retained = (from - requested).max(0.);
        if from - retained > requested {
            retained = retained.next_up().min(from);
        }
        let drawn = from - retained;
        let mut filled = (to + drawn).min(capacity);
        if filled - to > drawn {
            filled = filled.next_down().max(to);
        }
        let received = filled - to;
        if drawn <= 0. || received <= 0. {
            return (0., 0.);
        }
        self.observation.batteries.insert(source.clone(), retained);
        self.observation.batteries.insert(receiver.clone(), filled);
        if let Some(step) = self.observation.battery_steps.get_mut(receiver) {
            step.received_j += received;
        }
        (drawn, received)
    }
    /// Power is debited once at its canonical Battery, independent of exported aliases.
    pub fn finish_power_step(&mut self) {
        for (origin, step) in &mut self.observation.battery_steps {
            let seconds = step.duration_ns as f64 / 1e9;
            let net_w = (step.stored_before_j - self.observation.batteries[origin]) / seconds;
            // Exponential average with a two-second time constant in simulation time.
            let weight = if step.started_at_ns == 0 {
                1.
            } else {
                -(-seconds / 2.).exp_m1()
            };
            step.average_net_w += weight * (net_w - step.average_net_w);
        }
    }

    pub fn record_system_power(
        &mut self,
        physical_w: &BTreeMap<Scope, f64>,
        started_at_ns: u64,
        duration_ns: u64,
    ) {
        let mut system_draw = BTreeMap::<&Scope, f64>::new();
        let modeled = self.observation.battery_steps.values().flat_map(|step| {
            step.load_w
                .iter()
                .map(|(consumer, watts)| (consumer, *watts))
        });
        let external = self
            .prepared
            .power_systems
            .keys()
            .filter(|consumer| self.prepared.plan.has_external_power(consumer))
            .map(|consumer| (consumer, self.consumer_draw(consumer, physical_w)));
        for (consumer, watts) in modeled.chain(external) {
            if let Some(owner) = self.prepared.power_systems.get(consumer) {
                *system_draw.entry(owner).or_default() += watts;
            }
        }
        let seconds = duration_ns as f64 / 1e9;
        for (owner, watts) in system_draw {
            let draw_w = (watts.is_finite() && watts >= 0.).then_some(watts);
            let previous = self
                .observation
                .system_consumption
                .get(owner)
                .map_or(Some(0.), |step| step.energy_consumed_j);
            let energy_consumed_j = previous.zip(draw_w).and_then(|(total, watts)| {
                let energy = total + watts * seconds;
                energy.is_finite().then_some(energy)
            });
            self.observation.system_consumption.insert(
                owner.clone(),
                SystemPowerStep {
                    started_at_ns,
                    duration_ns,
                    draw_w,
                    energy_consumed_j,
                },
            );
        }
    }

    pub fn debit(&mut self, physical_w: &BTreeMap<Scope, f64>, step_ns: u64) {
        let mut loads = BTreeMap::<Origin, BTreeMap<Consumer, f64>>::new();
        for (consumer, supply) in &self.prepared.plan.power {
            let watts = self.consumer_draw(consumer, physical_w);
            loads
                .entry(supply.clone())
                .or_default()
                .insert(consumer.clone(), watts);
        }
        let seconds = step_ns as f64 / 1e9;
        for (supply, j) in &mut self.observation.batteries {
            let before = *j;
            let mut load_w = loads.remove(supply).unwrap_or_default();
            let requested_w = load_w.values().sum::<f64>();
            let admitted_j = (requested_w.min(self.prepared.plan.batteries[supply].maximum_w)
                * seconds)
                .min(before);
            *j = (before - admitted_j).max(0.);
            let consumed_j = before - *j;
            if requested_w > 0. {
                let fraction = (consumed_j / seconds / requested_w).clamp(0., 1.);
                load_w.values_mut().for_each(|watts| *watts *= fraction);
            }
            let average_net_w = self
                .observation
                .battery_steps
                .get(supply)
                .map_or(0., |step| step.average_net_w);
            self.observation.battery_steps.insert(
                supply.clone(),
                BatteryStep {
                    started_at_ns: self.now_ns,
                    duration_ns: step_ns,
                    stored_before_j: before,
                    consumed_j,
                    load_w,
                    received_j: 0.,
                    average_net_w,
                },
            );
        }
        self.now_ns = self.next_boundary_ns;
        self.retire_unpowered(self.now_ns);
        for sample in self.observation.encoders.values_mut() {
            sample.expire_at(self.now_ns);
        }
        for sample in self.observation.contacts.values_mut() {
            if sample.validity == Validity::Fresh && self.now_ns >= sample.valid_until_ns {
                sample.value = None;
                sample.validity = Validity::Expired;
            }
        }
        for sample in self.observation.imus.values_mut() {
            if sample.validity == Validity::Fresh && self.now_ns >= sample.valid_until_ns {
                sample.value = None;
                sample.validity = Validity::Expired;
            }
        }
        for sample in self.observation.perception.values_mut() {
            if sample.validity == Validity::Fresh && self.now_ns >= sample.valid_until_ns {
                sample.value = None;
                sample.validity = Validity::Expired;
            }
        }
    }
}
