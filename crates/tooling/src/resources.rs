//! Power, charging storage and virtual Computing allocation for captured occurrences.
//! This inert plan neither creates Hosts nor builds or executes Driver code.
use crate::{
    model::identity::{InstanceId, ObjectId},
    resolution::ResolvedRoot,
    source::{
        BATTERY_CAPACITY_PARAMETER, BATTERY_CHARGE_PARAMETER, Battery, CameraKind, ChargeStorage,
        Computing, Definition, Driver, Kind, PowerSource, RelativeOccurrencePath, ResourceTarget,
    },
};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
};
pub mod physical;
pub type Scope = Vec<InstanceId>;
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Origin {
    pub scope: Scope,
    pub capability: ObjectId,
}
impl core::fmt::Display for Origin {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        for i in &self.scope {
            write!(f, "{i}/")?;
        }
        write!(f, "{}", self.capability)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Consumer {
    Physical(Scope),
    Computing(Origin),
    Driver(Scope),
    ChargingStorage(Origin),
}

impl Consumer {
    pub fn simulation_scope(&self) -> Option<&Scope> {
        match self {
            Self::Physical(scope) => Some(scope),
            Self::Computing(origin) => Some(&origin.scope),
            Self::Driver(_) | Self::ChargingStorage(_) => None,
        }
    }
}
#[derive(Clone, Copy, Debug)]
pub struct VirtualProfile {
    pub memory_bytes: u64,
    pub stack_bytes: u64,
    pub maximum_drivers: usize,
    pub maximum_callback_fuel: u64,
    pub maximum_tick_fuel: u64,
    pub maximum_callbacks_per_tick: usize,
    pub idle_w: f64,
    /// Conservative virtual energy estimate per fuel unit reserved for an invocation.
    pub joules_per_reserved_fuel: f64,
}
/// An explicit virtual Board model, not a fallback for an unqualified physical Board.
pub fn virtual_profile(name: &str) -> Result<VirtualProfile, String> {
    if name != "phoxal.virtual.v1" {
        return Err(format!(
            "Unsupported virtual Board Profile {name}; select phoxal.virtual.v1 explicitly"
        ));
    }
    Ok(VirtualProfile {
        memory_bytes: 16 * 1024 * 1024,
        stack_bytes: 64 * 1024,
        maximum_drivers: 128,
        maximum_callback_fuel: 10_000_000,
        maximum_tick_fuel: 50_000_000,
        maximum_callbacks_per_tick: 32,
        idle_w: 0.25,
        joules_per_reserved_fuel: 1e-10,
    })
}
#[derive(Clone, Debug)]
pub struct DriverInstance {
    pub scope: Scope,
    pub source: PathBuf,
    pub configuration: Driver,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SamplingTarget {
    Capability(ObjectId),
    Encoder(ObjectId),
}

impl SamplingTarget {
    pub fn id(&self) -> &ObjectId {
        match self {
            Self::Capability(id) | Self::Encoder(id) => id,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SamplingTiming {
    pub period_ns: u64,
    pub delay_ns: Option<u64>,
    pub step_ns: u64,
}
impl SamplingTiming {
    pub fn period_aligned(self) -> bool {
        self.step_ns > 0
            && self.period_ns >= self.step_ns
            && self.period_ns.is_multiple_of(self.step_ns)
    }

    pub fn delay_aligned(self) -> bool {
        self.delay_ns
            .is_none_or(|delay| self.step_ns > 0 && delay.is_multiple_of(self.step_ns))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IssueKind {
    Assignment,
    PhysicalPower,
    PowerSelection,
    PowerBaseline(ObjectId),
    DriverPeriod,
    Sampling(SamplingTarget, Box<SamplingTiming>),
    PerceptionBudget(ObjectId),
    LightEnergy(ObjectId),
    VacuumEnergy(ObjectId),
    Execution,
    RequiredExecution,
    ComputingCapacity(ObjectId),
    ComputingPower(ObjectId),
    BatteryCapacity(ObjectId),
    ChargingStorage(ObjectId),
}
#[derive(Clone, Debug)]
pub struct Issue {
    pub scope: Scope,
    pub source: PathBuf,
    pub message: String,
    pub kind: IssueKind,
}
impl Issue {
    pub fn warning_in_scenario(&self) -> bool {
        self.kind == IssueKind::Execution
    }
}
impl core::fmt::Display for Issue {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(
            f,
            "{}: {}: {}",
            self.source.display(),
            self.scope
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("/"),
            self.message
        )
    }
}
#[derive(Clone, Debug, Default)]
pub struct Plan {
    pub drivers: Vec<DriverInstance>,
    pub batteries: BTreeMap<Origin, Battery>,
    pub computing: BTreeMap<Origin, Computing>,
    pub power: BTreeMap<Consumer, Origin>,
    /// Canonical modeled supply by assembly scope, shared by all scopes in an owning System.
    pub system_power: BTreeMap<Scope, Origin>,
    /// Assembly scopes supplied externally in simulation, with no modeled storage.
    pub external_power: BTreeSet<Scope>,
    pub warnings: Vec<Issue>,
    pub execution: BTreeMap<Scope, Origin>,
    /// Logical task scopes are allocated with the same Host slot and fuel limits as Drivers.
    pub programs: BTreeMap<Scope, crate::source::Program>,
    /// Built-in dock endpoint to actual Battery; no read/write handle is granted to Rust.
    pub charging_storage: BTreeMap<Origin, Origin>,
    pub demand_w: BTreeMap<Consumer, f64>,
    pub used_w: BTreeMap<Origin, f64>,
    pub used_memory: BTreeMap<Origin, u64>,
    pub issues: Vec<Issue>,
}
fn child(scope: &[InstanceId], id: &InstanceId) -> Scope {
    let mut result = scope.to_vec();
    result.push(id.clone());
    result
}
struct Resolver<'a> {
    definitions: BTreeMap<Scope, &'a Definition>,
    paths: &'a BTreeMap<Scope, PathBuf>,
}
impl Resolver<'_> {
    fn definition(&self, scope: &[InstanceId]) -> Result<&Definition, String> {
        self.definitions
            .get(scope)
            .copied()
            .ok_or_else(|| "Unresolved resource occurrence".into())
    }
    fn resource_scope(
        &self,
        owner: &[InstanceId],
        path: &RelativeOccurrencePath,
    ) -> Result<Scope, String> {
        if let Some(direct) = path.direct() {
            return Ok(child(owner, direct));
        }
        if self.definition(owner)?.kind() != Kind::System {
            return Err("Qualified Component resource paths belong to a System".into());
        }
        let mut scope = owner.to_vec();
        let mut instances = path.instances().peekable();
        while let Some(id) = instances.next() {
            scope.push(id.clone());
            let expected_composite = instances.peek().is_some();
            match self.definition(&scope)? {
                Definition::Assembly(component)
                    if component.kind() == Kind::Component
                        && component.integration.children.is_empty() != expected_composite => {}
                _ => {
                    return Err(format!(
                        "{path} must traverse composite Components and end at an integrated Component"
                    ));
                }
            }
        }
        Ok(scope)
    }
    fn issue(&self, scope: &[InstanceId], message: impl Into<String>) -> Issue {
        let source = (0..=scope.len())
            .rev()
            .find_map(|len| self.paths.get(&scope[..len]))
            .cloned()
            .unwrap_or_default();
        Issue {
            scope: scope.to_vec(),
            source,
            message: message.into(),
            kind: IssueKind::Assignment,
        }
    }
    fn charging_requirement(
        &self,
        scope: &[InstanceId],
        target: &ResourceTarget,
    ) -> Result<Origin, Issue> {
        let fail = |message| self.issue(scope, message);
        match target {
            ResourceTarget::Local { object, member } => {
                let Definition::Assembly(c) = self.definition(scope).map_err(fail)? else {
                    return Err(fail(
                        "Local capability requirements belong to a System".into(),
                    ));
                };
                if member == "storage"
                    && let Some(port) = c.charge_ports.iter().find(|p| &p.id == object)
                {
                    if port.storage != ChargeStorage::Integrated {
                        return Err(fail("Dock port uses a local Battery; select integrated storage before assigning its endpoint".into()));
                    }
                    return Ok(Origin {
                        scope: scope.to_vec(),
                        capability: object.clone(),
                    });
                }
                Err(fail(format!(
                    "Unsupported local requirement {object}.{member}"
                )))
            }
            ResourceTarget::Child { child: id, member } => {
                let child_scope = self.resource_scope(scope, id).map_err(fail)?;
                let boundary = self
                    .definition(&child_scope)
                    .map_err(fail)?
                    .integration()
                    .and_then(|i| i.requirements.iter().find(|r| &r.id == member))
                    .ok_or_else(|| {
                        fail(format!(
                            "{id}.{member} is not an exposed Component requirement"
                        ))
                    })?;
                self.charging_requirement(&child_scope, &boundary.target)
            }
        }
    }
    fn charging_provider(
        &self,
        scope: &[InstanceId],
        target: &ResourceTarget,
    ) -> Result<Origin, String> {
        match target {
            ResourceTarget::Local { object, member } => {
                let Definition::Assembly(c) = self.definition(scope)? else {
                    return Err("Real resource providers belong to a System".into());
                };
                if member == "storage" && c.batteries.iter().any(|b| &b.id == object) {
                    return Ok(Origin {
                        scope: scope.to_vec(),
                        capability: object.clone(),
                    });
                }
                Err(format!(
                    "Unsupported or missing real resource provider {object}.{member}"
                ))
            }
            ResourceTarget::Child { child: id, member } => {
                let scope = self.resource_scope(scope, id)?;
                let boundary = self
                    .definition(&scope)?
                    .integration()
                    .and_then(|i| i.providers.iter().find(|p| &p.id == member))
                    .ok_or_else(|| format!("{id}.{member} is not an exposed Component provider"))?;
                self.charging_provider(&scope, &boundary.target)
            }
        }
    }
}
fn standalone_battery(
    scope: &Scope,
    component: &crate::source::Assembly,
) -> Result<Option<Origin>, String> {
    let battery = match &component.power.source {
        PowerSource::Battery(id) => component.batteries.iter().find(|battery| &battery.id == id),
        PowerSource::Inherit => None,
        PowerSource::Automatic => match component.batteries.as_slice() {
            [] => None,
            [battery] => Some(battery),
            _ => {
                return Err(
                    "Multiple supplies available. Choose the primary battery in Power settings."
                        .into(),
                );
            }
        },
    };
    Ok(battery.map(|battery| Origin {
        scope: scope.clone(),
        capability: battery.id.clone(),
    }))
}

// Manual rooms can contain a robot built directly from Components. Use the
// participant as its own electrical boundary, including any modeled battery.
// This grants no program, driver or hardware authority.
fn power_owner<'a>(
    root: &'a ResolvedRoot,
    resolver: &'a Resolver<'_>,
    scope: &Scope,
    programs: bool,
) -> Option<&'a Scope> {
    if !programs && root.root().kind().is_world() {
        return resolver
            .definitions
            .get_key_value(scope.get(..1)?)
            .map(|(owner, _)| owner);
    }
    root.system_owner(scope).map(|owner| &owner.path.instances)
}

fn resolve_power(root: &ResolvedRoot, resolver: &Resolver<'_>, plan: &mut Plan, programs: bool) {
    // A standalone part can carry an explicit local battery choice. Only
    // assemblies pool their children's batteries into a shared supply.
    let shared_supply = |scope: &Scope| {
        power_owner(root, resolver, scope, programs).filter(|owner| {
            !matches!(resolver.definitions.get(*owner), Some(Definition::Assembly(part))
            if part.kind() == Kind::Component && part.integration.children.is_empty())
        })
    };
    let mut systems = BTreeMap::<&Scope, Vec<&Origin>>::new();
    for origin in plan.batteries.keys() {
        if let Some(owner) = shared_supply(&origin.scope) {
            systems.entry(owner).or_default().push(origin);
        }
    }
    for (scope, batteries) in &systems {
        if batteries.len() > 1 {
            plan.issues.push(Issue {
                kind: IssueKind::PowerSelection,
                ..resolver.issue(scope, format!(
                    "One robot can use only one modeled Battery. Found {} batteries. Remove the extra batteries or place them on separate robots.",
                    batteries.len()
                ))
            });
        }
    }

    for (scope, definition) in &resolver.definitions {
        let Definition::Assembly(component) = definition else {
            continue;
        };
        let supply = if let Some(owner) = shared_supply(scope) {
            match systems.get(owner).map(Vec::as_slice) {
                Some([battery]) => Some((*battery).clone()),
                _ => None,
            }
        } else if component.kind() == Kind::Component && component.integration.children.is_empty() {
            match standalone_battery(scope, component) {
                Ok(supply) => supply,
                Err(message) => {
                    plan.issues.push(Issue {
                        kind: IssueKind::PowerSelection,
                        ..resolver.issue(scope, message)
                    });
                    None
                }
            }
        } else {
            None
        };
        if let Some(supply) = supply {
            plan.system_power.insert(scope.clone(), supply);
        }
    }

    let mut baseline_w = BTreeMap::<Origin, f64>::new();
    for (consumer, watts) in &plan.demand_w {
        let (scope, baseline) = match consumer {
            Consumer::Computing(origin) => (&origin.scope, *watts),
            Consumer::Physical(scope) => {
                let Definition::Assembly(system) = resolver.definitions[scope] else {
                    continue;
                };
                let motor_activity = system
                    .joints
                    .iter()
                    .filter_map(|joint| joint.actuation.as_ref())
                    .map(|motor| motor.maximum_w - motor.idle_w)
                    .sum::<f64>();
                (
                    scope,
                    (*watts
                        - motor_activity
                        - system.lights.iter().map(|light| light.power_w).sum::<f64>()
                        - system
                            .vacuums
                            .iter()
                            .map(|vacuum| vacuum.power_w)
                            .sum::<f64>())
                    .max(0.),
                )
            }
            _ => continue,
        };
        if let Some(supply) = plan.system_power.get(scope) {
            plan.power.insert(consumer.clone(), supply.clone());
            *plan.used_w.entry(supply.clone()).or_default() += watts;
            *baseline_w.entry(supply.clone()).or_default() += baseline;
        }
    }
    for (supply, watts) in baseline_w {
        if watts > plan.batteries[&supply].maximum_w {
            plan.issues.push(Issue {
                kind: IssueKind::PowerBaseline(supply.capability.clone()),
                ..resolver.issue(&supply.scope, format!(
                    "The battery supplies {:.2} W but the always-on loads need {watts:.2} W. Increase maximum output or reduce idle consumption.",
                    plan.batteries[&supply].maximum_w
                ))
            });
        }
    }
}

fn resolve_external_power(
    root: &ResolvedRoot,
    resolver: &Resolver<'_>,
    plan: &mut Plan,
    programs: bool,
) {
    let owner_scope = |scope: &Scope| power_owner(root, resolver, scope, programs);
    let invalid_sources = root
        .diagnostics
        .iter()
        .map(|diagnostic| &diagnostic.path)
        .collect::<BTreeSet<_>>();
    let blocked = plan
        .batteries
        .keys()
        .map(|origin| &origin.scope)
        .chain(
            resolver
                .paths
                .iter()
                .filter(|(_, source)| invalid_sources.contains(source))
                .map(|(scope, _)| scope),
        )
        .filter_map(owner_scope)
        .collect::<BTreeSet<_>>();
    let systems = plan
        .demand_w
        .keys()
        .filter_map(Consumer::simulation_scope)
        .filter_map(owner_scope)
        .filter(|scope| !blocked.contains(scope))
        .collect::<BTreeSet<_>>();
    if systems.is_empty() {
        return;
    }
    for (scope, definition) in &resolver.definitions {
        if matches!(definition, Definition::Assembly(_))
            && owner_scope(scope).is_some_and(|owner| systems.contains(owner))
        {
            plan.external_power.insert(scope.clone());
        }
    }
}

impl Plan {
    /// Classify an allocated simulation load independently of Battery charge.
    pub fn has_simulation_power(&self, consumer: &Consumer) -> bool {
        consumer.simulation_scope().is_some()
            && (self.power.contains_key(consumer) || self.has_external_power(consumer))
    }

    pub fn has_external_power(&self, consumer: &Consumer) -> bool {
        consumer
            .simulation_scope()
            .is_some_and(|scope| self.external_power.contains(scope))
            && self.demand_w.contains_key(consumer)
    }

    pub fn has_modeled_power(&self, system: &[InstanceId]) -> bool {
        self.system_power.contains_key(system)
    }

    pub fn resolve(root: &ResolvedRoot, step_ns: u64) -> Self {
        Self::collect(root, step_ns, true)
    }

    /// Retain the physical loads, limits, sampling and power assignments for a manual
    /// simulation. No executable can claim an actuator or require a Computing Host.
    pub fn devices(root: &ResolvedRoot, step_ns: u64) -> Self {
        Self::collect(root, step_ns, false)
    }

    fn collect(root: &ResolvedRoot, step_ns: u64, programs: bool) -> Self {
        const RANGE_RAY_BUDGET: usize = 8192;
        const CAMERA_RAY_BUDGET: usize = 6 * phoxal::physical::MAX_NATIVE_CAMERA_PIXELS;

        let mut plan = Self::default();
        let mut definitions = BTreeMap::new();
        let mut paths = BTreeMap::new();
        let mut range_rays = 0usize;
        let mut camera_rays = 0usize;
        for occurrence in &root.occurrences {
            let scope = &occurrence.path.instances;
            let source = &root.definitions[&occurrence.source];
            let definition = source.document.definition();
            definitions.insert(scope.clone(), definition);
            paths.insert(scope.clone(), occurrence.source.clone());
            if programs
                && let Some(mut driver) = definition.integration().and_then(|i| i.driver.clone())
            {
                driver.configuration = root.driver_configuration(scope, &driver).cloned();
                plan.drivers.push(DriverInstance {
                    scope: scope.clone(),
                    source: occurrence.source.clone(),
                    configuration: driver,
                });
            }
            if let Definition::Assembly(c) = definition {
                for light in &c.lights {
                    let interval_j = light.power_w * (step_ns as f64 / 1e9);
                    if !interval_j.is_finite() || interval_j <= 0. {
                        plan.issues.push(Issue {scope:scope.clone(),source:occurrence.source.clone(),message:format!("Indicator {} activity energy cannot be represented at the captured step",light.id),kind:IssueKind::LightEnergy(light.id.clone())});
                    }
                }
                for vacuum in &c.vacuums {
                    let interval_j = vacuum.power_w * (step_ns as f64 / 1e9);
                    if !interval_j.is_finite() || interval_j <= 0. {
                        plan.issues.push(Issue {
                            scope: scope.clone(),
                            source: occurrence.source.clone(),
                            message: format!(
                                "Vacuum {} activity energy cannot be represented at the captured step",
                                vacuum.id,
                            ),
                            kind: IssueKind::VacuumEnergy(vacuum.id.clone()),
                        });
                    }
                }
                let sampling = |kind: &str, target: SamplingTarget, period_ns, delay_ns| {
                    let timing = SamplingTiming {
                        period_ns,
                        delay_ns,
                        step_ns,
                    };
                    if timing.period_aligned() && timing.delay_aligned() {
                        return None;
                    }
                    let name = format!("{kind} {}", target.id());
                    let mut problems = Vec::new();
                    if !timing.period_aligned() {
                        problems.push(format!("{name} period must be a positive multiple of the {step_ns} ns physics step. Current period is {period_ns} ns."));
                    }
                    if let Some(delay) = delay_ns.filter(|_| !timing.delay_aligned()) {
                        problems.push(format!("{name} delivery delay must use whole {step_ns} ns physics steps. Current delay is {delay} ns."));
                    }
                    Some(Issue {
                        scope: scope.clone(),
                        source: occurrence.source.clone(),
                        message: problems.join(" "),
                        kind: IssueKind::Sampling(target, Box::new(timing)),
                    })
                };
                for joint in &c.joints {
                    if let Some(encoder) = &joint.encoder {
                        plan.issues.extend(sampling(
                            "Encoder",
                            SamplingTarget::Encoder(joint.id.clone()),
                            encoder.period_ns,
                            Some(encoder.measurement.delay_ns),
                        ));
                    }
                }
                for sensor in &c.contact_sensors {
                    plan.issues.extend(sampling(
                        "ContactSensor",
                        SamplingTarget::Capability(sensor.id.clone()),
                        sensor.period_ns,
                        None,
                    ));
                }
                for sensor in &c.perception_sensors {
                    if let Some(camera) = sensor.camera {
                        let pixels = camera.pixel_count();
                        camera_rays += pixels * if camera.kind == CameraKind::Rgb { 6 } else { 1 };
                    } else {
                        range_rays += usize::from(sensor.rays);
                    }
                    plan.issues.extend(sampling(
                        "Sensor",
                        SamplingTarget::Capability(sensor.id.clone()),
                        sensor.period_ns,
                        Some(sensor.delay_ns),
                    ));
                    let message = match sensor.camera.is_some() {
                        true if camera_rays > CAMERA_RAY_BUDGET => Some(format!(
                            "Captured cameras exceed the {CAMERA_RAY_BUDGET}-ray world budget."
                        )),
                        false if range_rays > RANGE_RAY_BUDGET => Some(format!(
                            "Captured range sensors exceed the {RANGE_RAY_BUDGET}-ray world budget."
                        )),
                        _ => None,
                    };
                    if let Some(message) = message {
                        plan.issues.push(Issue {
                            scope: scope.clone(),
                            source: occurrence.source.clone(),
                            message,
                            kind: IssueKind::PerceptionBudget(sensor.id.clone()),
                        });
                    }
                }
                for sensor in &c.imus {
                    plan.issues.extend(sampling(
                        "IMU",
                        SamplingTarget::Capability(sensor.id.clone()),
                        sensor.period_ns,
                        Some(sensor.measurement.delay_ns),
                    ));
                }
                let demand = c
                    .joints
                    .iter()
                    .map(|j| {
                        j.actuation.as_ref().map_or(0., |a| a.maximum_w)
                            + j.encoder.as_ref().map_or(0., |e| e.power_w)
                    })
                    .sum::<f64>()
                    + c.contact_sensors.iter().map(|s| s.power_w).sum::<f64>()
                    + c.perception_sensors.iter().map(|s| s.power_w).sum::<f64>()
                    + c.imus.iter().map(|s| s.power_w).sum::<f64>()
                    + c.lights.iter().map(|s| s.power_w).sum::<f64>()
                    + c.vacuums.iter().map(|s| s.power_w).sum::<f64>();
                if !c.contact_sensors.is_empty()
                    || !c.perception_sensors.is_empty()
                    || !c.imus.is_empty()
                    || !c.lights.is_empty()
                    || !c.vacuums.is_empty()
                    || c.joints
                        .iter()
                        .any(|joint| joint.actuation.is_some() || joint.encoder.is_some())
                {
                    plan.demand_w
                        .insert(Consumer::Physical(scope.clone()), demand);
                }
                for port in &c.charge_ports {
                    if let ChargeStorage::Local(battery) = &port.storage {
                        plan.charging_storage.insert(
                            Origin {
                                scope: scope.clone(),
                                capability: port.id.clone(),
                            },
                            Origin {
                                scope: scope.clone(),
                                capability: battery.clone(),
                            },
                        );
                    }
                }
                let configurable = c.configurable_battery();
                for battery in &c.batteries {
                    let mut modeled = battery.clone();
                    if configurable == Some(battery) {
                        let charge = occurrence
                            .parameters
                            .get(BATTERY_CHARGE_PARAMETER)
                            .copied()
                            .unwrap_or(battery.initial_j / battery.capacity_j);
                        if let Some(capacity) =
                            occurrence.parameters.get(BATTERY_CAPACITY_PARAMETER)
                        {
                            modeled.capacity_j = *capacity;
                        }
                        if occurrence.parameters.contains_key(BATTERY_CHARGE_PARAMETER)
                            || modeled.capacity_j != battery.capacity_j
                        {
                            modeled.initial_j = modeled.capacity_j * charge;
                        }
                    }
                    plan.batteries.insert(
                        Origin {
                            scope: scope.clone(),
                            capability: battery.id.clone(),
                        },
                        modeled,
                    );
                }
                for computer in &c.computing {
                    let origin = Origin {
                        scope: scope.clone(),
                        capability: computer.id.clone(),
                    };
                    match virtual_profile(&computer.profile) {
                        Ok(profile) => {
                            plan.demand_w
                                .insert(Consumer::Computing(origin.clone()), profile.idle_w);
                        }
                        Err(message) => plan.issues.push(Issue {
                            scope: scope.clone(),
                            source: occurrence.source.clone(),
                            message,
                            kind: IssueKind::ComputingCapacity(computer.id.clone()),
                        }),
                    }
                    plan.computing.insert(origin, computer.clone());
                }
            }
        }
        let resolver = Resolver {
            definitions,
            paths: &paths,
        };
        resolve_power(root, &resolver, &mut plan, programs);
        resolve_external_power(root, &resolver, &mut plan, programs);
        let system_host = |scope: &[InstanceId]| {
            root.system_host(scope).filter(|origin| {
                plan.computing
                    .get(*origin)
                    .is_some_and(|computing| virtual_profile(&computing.profile).is_ok())
            })
        };
        let mut missing_hosts = BTreeSet::new();
        for driver in &plan.drivers {
            if let Some(system) = root.system_owner(&driver.scope) {
                let scope = &system.path.instances;
                if let Some(host) = system_host(scope) {
                    plan.execution.insert(driver.scope.clone(), host.clone());
                } else {
                    missing_hosts.insert(scope.clone());
                }
            }
        }
        for (scope, definition) in &resolver.definitions {
            let Some(integration) = definition.integration() else {
                continue;
            };
            for program in integration.programs().filter(|_| programs) {
                let task = child(scope, &InstanceId::new(program.id.as_str()).unwrap());
                let Some(host) = system_host(scope) else {
                    missing_hosts.insert(scope.clone());
                    continue;
                };
                let manifest = match &program.code {
                    crate::source::ProgramCode::Controller(_) => "controller/Cargo.toml".into(),
                    crate::source::ProgramCode::Behavior(_) => {
                        match root.program_code(&paths[scope], program) {
                            Ok((manifest, _)) => manifest.to_string_lossy().into_owned(),
                            Err(error) => {
                                plan.issues.push(resolver.issue(scope, error));
                                continue;
                            }
                        }
                    }
                };
                plan.execution.insert(task.clone(), host.clone());
                plan.programs.insert(task.clone(), program.clone());
                plan.drivers.push(DriverInstance {
                    scope: task,
                    source: paths[scope].clone(),
                    configuration: Driver {
                        manifest,
                        tick_ns: step_ns,
                        memory_bytes: program.memory_bytes,
                        fuel_per_callback: program.fuel_per_callback,
                        configuration: None,
                        hardware_requirements: Vec::new(),
                    },
                });
            }
            for assignment in &integration.assignments {
                let result = (|| {
                    let port = resolver.charging_requirement(scope, &assignment.requirement)?;
                    let battery = resolver
                        .charging_provider(scope, &assignment.provider)
                        .map_err(|error| resolver.issue(scope, error))?;
                    if plan.charging_storage.contains_key(&port) {
                        return Err(resolver.issue(
                            scope,
                            "Requirement is already allocated, including through a forwarded alias",
                        ));
                    }
                    plan.charging_storage.insert(port, battery);
                    Ok::<_, Issue>(())
                })();
                if let Err(issue) = result {
                    plan.issues.push(issue);
                }
            }
        }
        for scope in missing_hosts {
            plan.issues.push(Issue {
                scope: scope.clone(),
                source: paths[&scope].clone(),
                kind: IssueKind::RequiredExecution,
                message: "Choose a Computing Host for this executable System.".into(),
            });
        }
        let mut storage_ports = BTreeMap::<Origin, Origin>::new();
        for (scope, definition) in &resolver.definitions {
            let Definition::Assembly(component) = definition else {
                continue;
            };
            for port in &component.charge_ports {
                let endpoint = Origin {
                    scope: scope.clone(),
                    capability: port.id.clone(),
                };
                if port.storage == ChargeStorage::SystemPower {
                    if let Some(battery) = plan.system_power.get(scope) {
                        plan.charging_storage
                            .insert(endpoint.clone(), battery.clone());
                    } else {
                        plan.issues.push(Issue {
                            scope: scope.clone(),
                            source: paths[scope].clone(),
                            kind: IssueKind::PowerSelection,
                            message: format!(
                                "Dock {} needs a modeled Battery for charging storage.",
                                port.id
                            ),
                        });
                        continue;
                    }
                }
                let issue = |message: String| Issue {
                    scope: scope.clone(),
                    source: paths[scope].clone(),
                    message,
                    kind: IssueKind::ChargingStorage(port.id.clone()),
                };
                match plan.charging_storage.get(&endpoint) {
                    None => plan.issues.push(issue(format!(
                        "Choose a battery for charging port {} in its containing assembly.",
                        port.id
                    ))),
                    Some(battery) if !plan.batteries.contains_key(battery) => {
                        plan.issues.push(issue(format!(
                            "Charging port {} cannot find the connected battery. Choose a replacement.",
                            port.id
                        )));
                    }
                    Some(battery) => {
                        if let Some(previous) =
                            storage_ports.insert(battery.clone(), endpoint.clone())
                        {
                            plan.issues.push(issue(format!(
                                "Charging port {previous} already uses battery {battery}. Choose a different battery for {}.",
                                port.id
                            )));
                        }
                    }
                }
            }
        }
        let mut host_drivers = BTreeMap::<Origin, Vec<DriverInstance>>::new();
        for driver in plan.drivers.clone() {
            let consumer = Consumer::Physical(driver.scope.clone());
            if plan.demand_w.contains_key(&consumer) && !plan.has_simulation_power(&consumer) {
                plan.issues.push(Issue {
                    scope: driver.scope.clone(),
                    source: driver.source.clone(),
                    message: "Driver capabilities need a simulation power supply.".into(),
                    kind: IssueKind::PhysicalPower,
                });
            }
            if step_ns == 0
                || driver.configuration.tick_ns < step_ns
                || driver.configuration.tick_ns % step_ns != 0
            {
                plan.issues.push(Issue {
                    scope: driver.scope.clone(),
                    source: driver.source.clone(),
                    message: format!(
                        "Driver callback period is {} ms. It must be a positive multiple of the physics step ({} ms).",
                        driver.configuration.tick_ns as f64 / 1e6,
                        step_ns as f64 / 1e6,
                    ),
                    kind: IssueKind::DriverPeriod,
                });
            }
            let Some(host) = plan.execution.get(&driver.scope).cloned() else {
                if root.system_owner(&driver.scope).is_none() {
                    plan.issues.push(Issue {
                        scope: driver.scope.clone(),
                        source: driver.source.clone(),
                        kind: IssueKind::Execution,
                        message: "Run this Driver inside a System with a selected Computing Host."
                            .into(),
                    });
                }
                continue;
            };
            host_drivers.entry(host).or_default().push(driver);
        }
        for (host, drivers) in host_drivers {
            let computer = &plan.computing[&host];
            let profile = virtual_profile(&computer.profile).unwrap();
            let memory = drivers.iter().try_fold(256 * 1024u64, |sum, d| {
                sum.checked_add(d.configuration.memory_bytes)
            });
            let fuel = drivers.iter().try_fold(0u64, |sum, d| {
                sum.checked_add(d.configuration.fuel_per_callback)
            });
            if drivers.len() > profile.maximum_drivers
                || drivers.len() > profile.maximum_callbacks_per_tick
                || memory.is_none_or(|v| v > profile.memory_bytes)
                || fuel.is_none_or(|v| v > profile.maximum_tick_fuel)
                || drivers.iter().any(|d| {
                    d.configuration.fuel_per_callback == 0
                        || d.configuration.fuel_per_callback > profile.maximum_callback_fuel
                        || i32::try_from(d.configuration.fuel_per_callback).is_err()
                })
            {
                plan.issues.push(Issue{scope:host.scope.clone(),source:paths[&host.scope].clone(),kind:IssueKind::ComputingCapacity(host.capability.clone()),message:"Computing capacity exceeded: check Driver slots, reserved memory and positive representable callback/tick fuel".into()});
            }
            if let Some(memory) = memory {
                plan.used_memory.insert(host.clone(), memory);
            }
            let consumer = Consumer::Computing(host.clone());
            if step_ns > 0 {
                let maximum_activity_w = profile.maximum_tick_fuel as f64
                    * profile.joules_per_reserved_fuel
                    / (step_ns as f64 / 1e9);
                plan.demand_w
                    .insert(consumer.clone(), profile.idle_w + maximum_activity_w);
                if let Some(supply) = plan.power.get(&consumer) {
                    *plan.used_w.entry(supply.clone()).or_default() += maximum_activity_w;
                }
            }
            if !plan.has_simulation_power(&consumer) {
                plan.issues.push(Issue {
                    scope: host.scope.clone(),
                    source: paths[&host.scope].clone(),
                    message: "Computing needs a simulation power supply.".into(),
                    kind: IssueKind::ComputingPower(host.capability.clone()),
                });
            }
        }
        for (origin, used) in &plan.used_w {
            let battery = &plan.batteries[origin];
            if *used > battery.maximum_w {
                plan.warnings.push(Issue {
                    scope: origin.scope.clone(),
                    source: paths[&origin.scope].clone(),
                    kind: IssueKind::BatteryCapacity(origin.capability.clone()),
                    message: format!("Peak demand is {used:.2} W with {:.2} W available. Motors share the available output during simulation.", battery.maximum_w),
                });
            }
        }
        plan
    }
    pub fn allow_unassigned_drivers(&mut self) {
        self.warnings.extend(
            self.issues
                .extract_if(.., |issue| issue.warning_in_scenario()),
        );
    }

    pub fn require_valid(&self) -> Result<(), String> {
        if self.issues.is_empty() {
            Ok(())
        } else {
            Err(self
                .issues
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("\n"))
        }
    }
}
