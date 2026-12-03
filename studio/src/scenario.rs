//! Independent test sessions advance the existing Scene core, never the user's free Run.
mod build;
mod camera_trace;
mod program;
pub(crate) use build::manifest as program_manifest;
#[cfg(test)]
pub(crate) mod qualification;

pub mod task;
use crate::{
    assembly::Address,
    run::{Prepared as Scene, Simulation},
};
use crate::{
    powered::{Artifact, HostMode, build::CheckedInputs},
    resolution::Occurrence,
    resources::Origin,
    runtime::native::RunInterrupt,
    source::Definition,
};
use phoxal::{
    model::identity::{DefinitionUid, ExecutionIdentity, InstanceId, ObjectId, RunGeneration},
    scenario as contract,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, VecDeque},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|v| format!("{v:02x}")).collect()
}

pub(crate) const PROGRAM_FILENAME: &str = "scenario";

/// Both front ends export the selected immutable report through an adjacent temporary file.
pub fn export(report: &BatchReport, path: &Path) -> Result<(), String> {
    export_bytes(&report_bytes(report)?, path)
}

pub(crate) fn report_bytes(report: &BatchReport) -> Result<Vec<u8>, String> {
    #[derive(Serialize)]
    struct Export<'a> {
        #[serde(flatten)]
        batch: &'a BatchReport,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        sweep_summary: Vec<SweepSummary<'a>>,
    }
    serde_json::to_vec_pretty(&Export {
        batch: report,
        sweep_summary: sweep_summary(&report.results),
    })
    .map_err(|error| error.to_string())
}

pub(crate) fn export_bytes(bytes: &[u8], path: &Path) -> Result<(), String> {
    use std::io::Write as _;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut output = tempfile::NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
    output.write_all(bytes).map_err(|e| e.to_string())?;
    output.as_file().sync_all().map_err(|e| e.to_string())?;
    output.persist(path).map_err(|e| e.to_string())?;
    Ok(())
}

#[derive(Clone)]
pub struct Prepared {
    scene: Arc<Scene>,
    id: String,
    timeout_ns: u64,
    rust_toolchain: String,
    sdk_version: String,
    source_revision: [u8; 32],
    bytes: Arc<Vec<u8>>,
    image: program::Image,
    rust_target: String,
    program_inputs: Arc<ProgramInputs>,
}

/// Local source paths and fingerprint captured for the compiled Scenario program.
pub(crate) struct ProgramInputs {
    rust: CheckedInputs,
    cargo_lock: Vec<u8>,
    compiler_inputs: Result<(), Arc<str>>,
}

impl ProgramInputs {
    pub(crate) fn sources_changed(&self) -> bool {
        self.rust.changed()
    }
}

/// The single admitted executable capture shared by all cases in a passing Scenario batch.
pub(crate) struct ExecutedCapture {
    pub(crate) scene: Arc<Scene>,
    pub(crate) program: Arc<Vec<u8>>,
    pub(crate) program_source_revision: [u8; 32],
    rust_target: String,
    inputs: Arc<ProgramInputs>,
}

impl ExecutedCapture {
    pub(crate) fn program_transport(&self) -> HostMode {
        self.scene.host_mode
    }

    pub(crate) fn program_rust_target(&self) -> &str {
        &self.rust_target
    }

    pub(crate) fn program_rust_inputs(&self) -> &CheckedInputs {
        &self.inputs.rust
    }

    pub(crate) fn program_cargo_lock(&self) -> &[u8] {
        &self.inputs.cargo_lock
    }

    pub(crate) fn require_program_compiler_inputs(&self) -> Result<(), String> {
        self.inputs
            .compiler_inputs
            .as_ref()
            .map(|_| ())
            .map_err(|error| error.to_string())
    }

    pub(crate) fn require_report(&self, report: &BatchReport) -> Result<(), String> {
        if !report.passed() {
            return Err("The Scenario batch must finish with every case passing.".into());
        }
        let scene = &self.scene;
        let program_binary = hex(&Sha256::digest(&*self.program));
        let program_source = hex(&self.program_source_revision);
        let definitions = source_revisions(scene);
        let assets = asset_revisions(scene);
        let (binaries, locks) = host_revisions(scene);
        let transport = (!binaries.is_empty()).then_some(scene.host_mode);
        if !report.results.iter().all(|case| {
            case.run.is_some()
                && Path::new(&case.scenario_source) == scene.root.entry
                && case.step_ns == scene.powered.step_ns
                && case.host_transport == transport
                && case.program_binary.as_deref() == Some(program_binary.as_str())
                && case.program_source.as_deref() == Some(program_source.as_str())
                && case.program_transport == Some(self.program_transport())
                && case.program_rust_target.as_deref() == Some(self.program_rust_target())
                && case.source_revisions == definitions
                && case.asset_revisions == assets
                && case.driver_binaries == binaries
                && case.driver_cargo_lock_digests == locks
        }) {
            return Err(
                "The Scenario results do not match the captured application and world.".into(),
            );
        }
        Ok(())
    }

    pub(crate) fn subject_artifact(&self) -> Result<(&Occurrence, &Origin, &Artifact), String> {
        let root = &self.scene.root;
        let Definition::Scenario(scenario) = root.root().definition() else {
            return Err("A Scenario capture is required to export Scenario artifacts.".into());
        };
        let subject = scenario
            .local_system
            .as_ref()
            .ok_or("Choose a System subject in the Scenario before exporting artifacts.")?;
        let scope = std::slice::from_ref(&subject.id);
        let occurrence = root
            .system_owner(scope)
            .filter(|occurrence| subject.expected_uid.as_ref() == Some(&occurrence.definition))
            .ok_or("The captured Scenario subject does not match the selected System UID.")?;
        let host = root
            .system_host(scope)
            .ok_or("The captured Scenario subject has no selected Computing Host.")?;
        let artifact = self
            .scene
            .powered
            .hosts
            .get(host)
            .ok_or("The selected subject Host has no executable in this Scenario capture.")?;
        Ok((occurrence, host, artifact))
    }

    /// Check a canonical destination against every local Rust input recorded in the report.
    pub(crate) fn tracks_output(&self, path: &Path) -> Result<bool, String> {
        if self.program_rust_inputs().tracks_output(path)? {
            return Ok(true);
        }
        for artifact in self.scene.powered.hosts.values() {
            if artifact.tracks_build_output(path)? {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

fn source_revisions(scene: &Scene) -> BTreeMap<String, String> {
    scene
        .root
        .definitions
        .values()
        .map(|source| {
            (
                source.document.header().uid.as_ref().unwrap().to_string(),
                hex(source.document.digest().as_bytes()),
            )
        })
        .collect()
}

fn asset_revisions(scene: &Scene) -> BTreeMap<String, String> {
    scene
        .assets
        .iter()
        .flat_map(|(key, asset)| {
            let name = match key {
                crate::assets::Key::File(path, ..) => path.display().to_string(),
                crate::assets::Key::Cad { source, model, .. } => {
                    format!("{}#cad:{}", source.display(), hex(model))
                }
            };
            let base_revision = match key {
                crate::assets::Key::Cad {
                    base: Some(path), ..
                } => Some((path.display().to_string(), hex(&asset.input_digest()))),
                _ => None,
            };
            std::iter::once((name, hex(&asset.source_digest))).chain(base_revision)
        })
        .collect()
}

fn host_revisions(scene: &Scene) -> (BTreeMap<String, String>, BTreeMap<String, String>) {
    scene
        .powered
        .hosts
        .iter()
        .map(|(origin, artifact)| {
            let origin = origin.to_string();
            (
                (origin.clone(), hex(&artifact.executable_digest)),
                (origin, hex(&Sha256::digest(artifact.cargo_lock()))),
            )
        })
        .unzip()
}

fn describe(
    vm: &mut program::Running,
    prepared: &Prepared,
    session: &str,
    generation: RunGeneration,
    seed: u64,
) -> Result<[u8; 32], String> {
    if prepared.timeout_ns == 0 || prepared.timeout_ns > 3_600_000_000_000 {
        return Err("Scenario deadline must be positive and at most one logical hour".into());
    }
    let request = contract::Request {
        session: session.into(),
        run_generation: generation.get(),
        sequence: 1,
        time_ns: 0,
        step_ns: prepared.scene.environment.step_ns,
        seed,
        action: contract::Action::Describe,
        observations: Vec::new(),
        runtime_objects: Vec::new(),
        light_observations: Vec::new(),
        public_responses: Vec::new(),
    };
    let contract::Outcome::Metadata(metadata) = vm.call(&request)?.outcome else {
        return Err("Scenario did not describe its program contract".into());
    };
    if metadata.world_revision != crate::bindings::scenario_revision(&prepared.scene.root)? {
        return Err(
            "Scenario bindings are stale. Prepare the Scenario again against the current source."
                .into(),
        );
    }
    Ok(metadata.sdk_revision)
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Status {
    Passed,
    Failed,
    TimedOut,
    Cancelled,
    Faulted,
    Unfinished,
    PreparationFailed,
}
impl Status {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Passed => "Passed",
            Self::Failed => "Failed",
            Self::TimedOut => "Timed out",
            Self::Cancelled => "Cancelled",
            Self::Faulted => "Faulted",
            Self::Unfinished => "Unfinished",
            Self::PreparationFailed => "Preparation failed",
        }
    }
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Assertion {
    pub time_ns: u64,
    pub assertion: contract::Assertion,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct PublicRequest {
    pub time_ns: u64,
    pub call: contract::ControllerRequest,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct PhysicalInput {
    pub time_ns: u64,
    pub stimulus: contract::Stimulus,
    pub detail: String,
}
/// Driver diagnostics belong to the enclosing immutable case Run/configuration.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SessionLog {
    pub record: u64,
    pub scope: Vec<String>,
    pub definition: String,
    pub source: PathBuf,
    pub host_scope: Vec<String>,
    pub host_capability: String,
    pub host_generation: u64,
    pub driver_slot: u32,
    pub sequence: u64,
    pub time_ns: u64,
    pub level: phoxal::driver::Level,
    pub message: String,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Report {
    pub scenario: String,
    pub scenario_source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scenario_name: Option<String>,
    pub status: Status,
    pub detail: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub setup_warnings: Vec<String>,
    pub run: Option<String>,
    pub run_generation: Option<u64>,
    pub seed: u64,
    #[serde(default, skip_serializing_if = "CaseParameters::is_default")]
    pub parameters: CaseParameters,
    pub step_ns: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub solver: Option<String>,
    pub logical_duration_ns: u64,
    pub initialization_ms: f64,
    pub execution_ms: f64,
    pub configuration: Option<String>,
    pub program_binary: Option<String>,
    pub program_source: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program_transport: Option<HostMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program_rust_target: Option<String>,
    pub source_revisions: BTreeMap<String, String>,
    pub asset_revisions: BTreeMap<String, String>,
    pub driver_binaries: BTreeMap<String, String>,
    /// SHA-256 of each captured Host application's generated Cargo.lock, keyed like driver_binaries.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub driver_cargo_lock_digests: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) host_transport: Option<crate::powered::HostMode>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) host_faults: BTreeMap<String, crate::powered::HostFault>,
    pub joint_trace: Option<String>,
    pub sensor_trace: Option<String>,
    pub rust_toolchain: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sdk_version: Option<String>,
    pub sdk_revision: String,
    pub executor_revision: String,
    pub platform: String,
    pub physics: String,
    pub runtime: String,
    pub assertions: Vec<Assertion>,
    pub truth_time_ns: Option<u64>,
    pub truth: Vec<contract::Observation>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub light_truth: Vec<contract::LightObservation>,
    pub public_requests: Vec<PublicRequest>,
    pub public_responses: Vec<contract::ControllerResponse>,
    pub unresolved_public_tickets: std::collections::BTreeSet<u64>,
    pub physical_inputs: Vec<PhysicalInput>,
    pub logs: VecDeque<SessionLog>,
    /// Includes native observation gaps and evictions from this bounded case history.
    pub dropped_logs: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) recent_port_activity: Vec<crate::run_observation::Entry>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub(crate) expired_port_entries: u64,
}
fn is_zero(value: &u64) -> bool {
    *value == 0
}

impl Report {
    pub(crate) fn matches_execution(&self, identity: &ExecutionIdentity) -> bool {
        self.run.as_deref() == Some(identity.run.as_str())
            && self.run_generation == Some(identity.generation.get())
            && self.configuration.as_deref()
                == Some(hex(identity.configuration.as_bytes()).as_str())
    }

    fn preparation_failed(id: &str, source: &Path, seed: u64, error: String) -> Self {
        Self {
            scenario: id.into(),
            scenario_source: source.display().to_string(),
            scenario_name: None,
            status: Status::PreparationFailed,
            detail: error,
            setup_warnings: Vec::new(),
            run: None,
            run_generation: None,
            seed,
            parameters: CaseParameters::default(),
            step_ns: 0,
            solver: None,
            logical_duration_ns: 0,
            initialization_ms: 0.,
            execution_ms: 0.,
            configuration: None,
            program_binary: None,
            program_source: None,
            program_transport: None,
            program_rust_target: None,
            source_revisions: BTreeMap::new(),
            asset_revisions: BTreeMap::new(),
            driver_binaries: BTreeMap::new(),
            driver_cargo_lock_digests: BTreeMap::new(),
            host_transport: None,
            host_faults: BTreeMap::new(),
            joint_trace: None,
            sensor_trace: None,
            rust_toolchain: None,
            sdk_version: None,
            sdk_revision: String::new(),
            executor_revision: hex(&crate::run::EXECUTOR_REVISION),
            platform: format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH),
            physics: "rapier3d-f64 0.36.1".into(),
            runtime: "Scenario ABI 2".into(),
            assertions: Vec::new(),
            truth_time_ns: None,
            truth: Vec::new(),
            light_truth: Vec::new(),
            public_requests: Vec::new(),
            public_responses: Vec::new(),
            unresolved_public_tickets: Default::default(),
            physical_inputs: Vec::new(),
            logs: VecDeque::new(),
            dropped_logs: 0,
            recent_port_activity: Vec::new(),
            expired_port_entries: 0,
        }
    }
}
/// One callback and one physical Step per advance. Visual pacing will call this same operation.
struct Session {
    simulation: Option<Simulation>,
    vm: program::Running,
    report: Report,
    last: Option<Arc<crate::run::Observation>>,
    observe: Vec<(contract::ObjectTarget, Address)>,
    light_probes: Vec<AdmittedLightProbe>,
    sequence: u64,
    last_log_record: u64,
    ports: Option<crate::run_observation::ports::Recent>,
    joint_trace: Sha256,
    sensor_trace: Sha256,
    camera_trace: camera_trace::CameraTrace,
    timeout_ns: u64,
    started: Instant,
}
impl Session {
    #[cfg(test)]
    fn new(prepared: &Prepared, seed: u64) -> Result<Self, String> {
        Self::start(prepared, seed, &RunInterrupt::default())
    }

    fn start(prepared: &Prepared, seed: u64, interrupt: &RunInterrupt) -> Result<Self, String> {
        let start = Instant::now();
        let simulation = Simulation::build(
            prepared.scene.clone(),
            RunGeneration::INITIAL,
            seed,
            interrupt.clone(),
        )
        .map_err(|error| format!("Could not start the test world. {error}"))?;
        let mut vm = prepared
            .image
            .start(interrupt)
            .map_err(|error| format!("Could not start the test program. {error}"))?;
        let sdk_revision = describe(
            &mut vm,
            prepared,
            simulation.identity.run.as_str(),
            simulation.identity.generation,
            seed,
        )
        .map_err(|error| format!("Could not read the test program’s metadata. {error}"))?;
        let mut report = Report::preparation_failed(
            &prepared.id,
            &prepared.scene.root.entry,
            seed,
            String::new(),
        );
        report.status = Status::Unfinished;
        report.setup_warnings = prepared
            .scene
            .powered
            .plan
            .warnings
            .iter()
            .filter(|issue| issue.warning_in_scenario())
            .map(|issue| {
                format!(
                    "The Driver on {} stayed inactive because it has no assigned Computing Host.",
                    prepared.scene.graph.scope_name(&issue.scope)
                )
            })
            .chain(prepared.scene.setup_warnings.iter().cloned())
            .collect();
        report.run = Some(simulation.identity.run.to_string());
        report.run_generation = Some(simulation.identity.generation.get());
        report.step_ns = prepared.scene.environment.step_ns;
        report.solver = Some(prepared.scene.environment.solver.label().into());
        report.configuration = Some(hex(simulation.identity.configuration.as_bytes()));
        report.program_binary = Some(hex(&Sha256::digest(&*prepared.bytes)));
        report.program_source = Some(hex(&prepared.source_revision));
        report.program_transport = Some(prepared.scene.host_mode);
        report.program_rust_target = Some(prepared.rust_target.clone());
        report.runtime = "Managed Linux process / Scenario ABI 2".into();
        report.source_revisions = source_revisions(&prepared.scene);
        report.asset_revisions = asset_revisions(&prepared.scene);
        report.rust_toolchain = Some(prepared.rust_toolchain.clone());
        report.sdk_version = Some(prepared.sdk_version.clone());
        report.sdk_revision = hex(&sdk_revision);
        (report.driver_binaries, report.driver_cargo_lock_digests) =
            host_revisions(&prepared.scene);
        report.host_transport =
            (!report.driver_binaries.is_empty()).then_some(prepared.scene.host_mode);
        report.initialization_ms = start.elapsed().as_secs_f64() * 1000.;
        Ok(Self {
            simulation: Some(simulation),
            vm,
            report,
            last: None,
            observe: Vec::new(),
            light_probes: Vec::new(),
            sequence: 1,
            last_log_record: 0,
            ports: None,
            joint_trace: Sha256::new(),
            sensor_trace: Sha256::new(),
            camera_trace: camera_trace::CameraTrace::default(),
            timeout_ns: prepared.timeout_ns,
            started: Instant::now(),
        })
    }
    fn observe_live(&mut self) {
        if let Some(simulation) = &mut self.simulation {
            simulation.observe();
        }
    }

    fn observe_port_activity(&mut self) {
        if let Some(simulation) = &mut self.simulation {
            simulation.observe_port_activity();
            self.ports = Some(Default::default());
        }
    }

    fn collect_port_activity(&mut self) {
        if let (Some(ports), Some(simulation)) = (&mut self.ports, &mut self.simulation) {
            for entry in simulation.take_port_activity() {
                ports.push(entry);
            }
        }
    }

    fn collect_host_diagnostics(&mut self) {
        let Some(simulation) = &self.simulation else {
            return;
        };
        let observation = simulation.powered_observation();
        for (host, fault) in &observation.host_faults {
            if self.report.host_faults.len() == 1024 {
                break;
            }
            self.report
                .host_faults
                .entry(host.to_string())
                .or_insert_with(|| fault.clone());
        }
        let logs = &observation.logs;
        let first = logs.partition_point(|log| log.record <= self.last_log_record);
        for log in logs.range(first..) {
            self.report.dropped_logs = self
                .report
                .dropped_logs
                .saturating_add(log.record - self.last_log_record - 1);
            self.last_log_record = log.record;
            if self.report.logs.len() == 1024 {
                self.report.logs.pop_front();
                self.report.dropped_logs = self.report.dropped_logs.saturating_add(1);
            }
            self.report.logs.push_back(SessionLog {
                record: log.record,
                scope: log.scope.iter().map(ToString::to_string).collect(),
                definition: simulation.prepared.root.definitions[&log.source]
                    .document
                    .header()
                    .uid
                    .as_ref()
                    .expect("captured definition UID")
                    .to_string(),
                source: log.source.clone(),
                host_scope: log.host.scope.iter().map(ToString::to_string).collect(),
                host_capability: log.host.capability.to_string(),
                host_generation: log.host_generation,
                driver_slot: log.driver_slot,
                sequence: log.sequence,
                time_ns: log.time_ns,
                level: log.level,
                message: log.message.clone(),
            });
        }
    }
    fn finish(&mut self, status: Status, detail: impl Into<String>) {
        let detail = detail.into();
        // Dropping the independent world and guests retires all its authority. Retain diagnostics only.
        if let Some(simulation) = &mut self.simulation {
            for response in simulation.take_scenario_responses() {
                if response.request.action.is_port_read() {
                    continue;
                }
                record_test_call(simulation, &response);
                self.report
                    .unresolved_public_tickets
                    .remove(&response.request.ticket);
                self.report.public_responses.push(response);
            }
        }
        self.collect_host_diagnostics();
        if let Some(simulation) = &mut self.simulation {
            simulation.record_entry(crate::run_observation::Entry {
                time_ns: simulation.time_ns(),
                scope: Vec::new(),
                target_scope: Vec::new(),
                level: match status {
                    Status::Passed => "INFO",
                    Status::Faulted => "ERROR",
                    _ => "WARN",
                }
                .into(),
                message: format!("Scenario {status:?} · {detail}"),
                log: false,
                diagnostic: None,
            });
            simulation.record_boundary(false);
        }
        self.last = self
            .simulation
            .as_ref()
            .map(|simulation| Arc::new(simulation.visual_observation()));
        self.collect_port_activity();
        if let Some(ports) = &self.ports {
            (
                self.report.recent_port_activity,
                self.report.expired_port_entries,
            ) = ports.report();
        } else if let Some(trace) = self.last.as_ref().and_then(|last| last.trace.as_ref()) {
            (
                self.report.recent_port_activity,
                self.report.expired_port_entries,
            ) = trace
                .recent
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .ports
                .report();
        }
        self.simulation.take();
        self.vm.retire();
        self.report.status = status;
        self.report.joint_trace = Some(hex(&self.joint_trace.clone().finalize()));
        self.report.sensor_trace = Some(hex(&self.sensor_trace.clone().finalize()));
        self.report.detail = detail;
        self.report.execution_ms = self.started.elapsed().as_secs_f64() * 1000.;
    }
    fn advance(&mut self, cancel: &AtomicBool) {
        if self.simulation.is_none() {
            return;
        }
        if cancel.load(Ordering::Acquire) {
            self.finish(Status::Cancelled, "Cancelled before the next test boundary");
            return;
        }
        if self.report.logical_duration_ns >= self.timeout_ns {
            self.finish(Status::TimedOut, "Logical Scenario deadline reached");
            return;
        }
        let result = self.callback(cancel);
        self.collect_port_activity();
        if let Err(error) = result {
            if cancel.load(Ordering::Acquire) {
                self.finish(Status::Cancelled, "Cancelled during bounded test execution");
            } else {
                self.finish(Status::Faulted, error);
            }
        }
    }
    // The guest reads committed truth at t and previously delivered responses.
    // Only a continuing callback admits ordered effects and advances once to t + dt.
    fn callback(&mut self, cancel: &AtomicBool) -> Result<(), String> {
        self.collect_host_diagnostics();
        let simulation = self.simulation.as_mut().ok_or("Scenario has finished")?;
        let time_ns = simulation.time_ns();
        self.joint_trace.update(time_ns.to_le_bytes());
        for (joint, coordinate) in simulation.coordinates() {
            self.joint_trace.update(joint.to_string().as_bytes());
            self.joint_trace.update(coordinate.to_bits().to_le_bytes());
        }
        self.sensor_trace.update(time_ns.to_le_bytes());
        let powered = simulation.powered_observation();
        self.sensor_trace
            .update((powered.encoders.len() as u64).to_le_bytes());
        for (sensor, sample) in &powered.encoders {
            self.sensor_trace.update(sensor.to_string().as_bytes());
            self.sensor_trace.update(sample.sampled_at_ns.to_le_bytes());
            self.sensor_trace
                .update(sample.delivered_at_ns.to_le_bytes());
            self.sensor_trace
                .update(sample.valid_until_ns.to_le_bytes());
            self.sensor_trace
                .update([sample.validity as u8, u8::from(sample.value.is_some())]);
            if let Some(value) = sample.value {
                self.sensor_trace
                    .update(value.position.to_bits().to_le_bytes());
                self.sensor_trace
                    .update(value.velocity.to_bits().to_le_bytes());
            }
        }
        self.sensor_trace
            .update((powered.contacts.len() as u64).to_le_bytes());
        for (sensor, sample) in &powered.contacts {
            self.sensor_trace.update(sensor.to_string().as_bytes());
            self.sensor_trace.update(sample.sampled_at_ns.to_le_bytes());
            self.sensor_trace
                .update(sample.delivered_at_ns.to_le_bytes());
            self.sensor_trace
                .update(sample.valid_until_ns.to_le_bytes());
            self.sensor_trace
                .update([sample.validity as u8, u8::from(sample.value.is_some())]);
            if let Some(value) = sample.value {
                self.sensor_trace.update(value.to_bits().to_le_bytes());
            }
        }
        for (sensor, sample) in &powered.imus {
            self.sensor_trace.update(sensor.to_string().as_bytes());
            self.sensor_trace.update(sample.sampled_at_ns.to_le_bytes());
            self.sensor_trace
                .update(sample.delivered_at_ns.to_le_bytes());
            self.sensor_trace
                .update(sample.valid_until_ns.to_le_bytes());
            self.sensor_trace
                .update([sample.validity as u8, u8::from(sample.value.is_some())]);
            if let Some(value) = sample.value {
                for number in value
                    .angular_velocity
                    .map(|value| value.0)
                    .into_iter()
                    .chain(value.specific_force.map(|value| value.0))
                {
                    self.sensor_trace.update(number.to_bits().to_le_bytes());
                }
            }
        }
        self.sensor_trace
            .update((powered.perception.len() as u64).to_le_bytes());
        self.camera_trace.retain(powered);
        for (sensor, sample) in &powered.perception {
            self.sensor_trace.update(sensor.to_string().as_bytes());
            self.sensor_trace.update(sample.sampled_at_ns.to_le_bytes());
            self.sensor_trace
                .update(sample.delivered_at_ns.to_le_bytes());
            self.sensor_trace
                .update(sample.valid_until_ns.to_le_bytes());
            self.sensor_trace
                .update([sample.validity as u8, u8::from(sample.value.is_some())]);
            if let Some(phoxal::driver::SampleValue::Camera(frame)) = &sample.value {
                let digest = self.camera_trace.digest(sensor, frame);
                self.sensor_trace
                    .update((digest.len() as u64).to_le_bytes());
                self.sensor_trace.update(digest);
            } else if let Some(value) = &sample.value {
                let encoded = serde_json::to_vec(value).map_err(|error| error.to_string())?;
                self.sensor_trace
                    .update((encoded.len() as u64).to_le_bytes());
                self.sensor_trace.update(encoded);
            }
        }
        let observations = self
            .observe
            .iter()
            .map(|(target, address)| {
                let touching = self
                    .observe
                    .iter()
                    .filter(|(_, other)| {
                        address != other && simulation.bodies_touch(address, other)
                    })
                    .map(|(other, _)| other.clone())
                    .collect();
                body_truth(simulation, address, target, touching)
            })
            .collect::<Result<Vec<_>, _>>()?;
        let light_observations = self
            .light_probes
            .iter()
            .map(|probe| {
                Ok(contract::LightObservation {
                    probe: probe.source.clone(),
                    truth: simulation.direct_light_at(
                        &probe.light,
                        &probe.receiver,
                        &probe.source,
                    )?,
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        self.report.truth_time_ns =
            (!observations.is_empty() || !light_observations.is_empty()).then_some(time_ns);
        self.report.truth = observations.clone();
        self.report.light_truth = light_observations.clone();
        self.sequence = self
            .sequence
            .checked_add(1)
            .ok_or("Scenario callback sequence exhausted")?;
        let public_responses = simulation.take_scenario_responses();
        for response in &public_responses {
            if response.request.action.is_port_read() {
                continue;
            }
            record_test_call(simulation, response);
            if !self
                .report
                .unresolved_public_tickets
                .remove(&response.request.ticket)
            {
                return Err("Scenario public response has no outstanding request".into());
            }
        }
        self.report.public_responses.extend(
            public_responses
                .iter()
                .filter(|response| !response.request.action.is_port_read())
                .cloned(),
        );
        let request = contract::Request {
            session: simulation.identity.run.to_string(),
            run_generation: simulation.identity.generation.get(),
            sequence: self.sequence,
            time_ns,
            step_ns: self.report.step_ns,
            seed: self.report.seed,
            action: contract::Action::Step,
            observations,
            runtime_objects: simulation.runtime_observations(),
            light_observations,
            public_responses,
        };
        let contract::Outcome::Applied(output) = self.vm.call(&request)?.outcome else {
            return Err("Scenario callback did not return effects".into());
        };
        if cancel.load(Ordering::Acquire) {
            self.finish(
                Status::Cancelled,
                "Cancelled during the bounded test callback",
            );
            return Ok(());
        }
        let observed = output
            .observe
            .into_iter()
            .map(|target| {
                let address = validate_body(&simulation.prepared, &target)?;
                Ok((target, address))
            })
            .collect::<Result<_, String>>()?;
        let probes = output
            .light_probes
            .into_iter()
            .map(|probe| AdmittedLightProbe::new(&simulation.prepared, probe))
            .collect::<Result<_, _>>()?;
        for (index, call) in output.public_calls.iter().enumerate() {
            let expected = self
                .sequence
                .checked_mul(contract::MAX_PUBLIC_CALLS as u64)
                .and_then(|n| n.checked_add(index as u64 + 1))
                .ok_or("Scenario ticket overflow")?;
            if call.ticket != expected {
                return Err("Scenario public request reuses or forges a callback ticket".into());
            }
        }
        if (!output.public_calls.is_empty() || !output.stimuli.is_empty())
            && output.progress != contract::Progress::Continue
        {
            return Err("Public requests and physical inputs require Continue so they can cross a physical boundary before finishing".into());
        }
        if self.report.assertions.len() + output.assertions.len() > 1024 {
            return Err("Scenario exceeds 1024 retained assertions".into());
        }
        for assertion in &output.assertions {
            for body in &assertion.bodies {
                validate_body(&simulation.prepared, body)?;
            }
        }
        let failed = output.assertions.iter().any(|assertion| !assertion.passed);
        self.report.assertions.extend(
            output
                .assertions
                .into_iter()
                .map(|assertion| Assertion { time_ns, assertion }),
        );
        if failed {
            self.finish(Status::Failed, "Scenario assertion failed");
            return Ok(());
        }
        match output.progress {
            contract::Progress::Finished => {
                if !self.report.unresolved_public_tickets.is_empty() {
                    self.finish(
                        Status::Unfinished,
                        "Wait for outstanding public request results before finishing the test",
                    );
                } else {
                    let detail = if self.report.assertions.is_empty() {
                        "Scenario program finished without assertions"
                    } else {
                        "All recorded assertions passed"
                    };
                    self.finish(Status::Passed, detail);
                }
            }
            contract::Progress::Unfinished(reason) => self.finish(Status::Unfinished, reason),
            contract::Progress::Continue => {
                self.observe = observed;
                self.light_probes = probes;
                let next = time_ns
                    .checked_add(self.report.step_ns)
                    .ok_or("Scenario logical time overflow")?;
                if next > self.timeout_ns {
                    self.finish(
                        Status::TimedOut,
                        "The next physical Step would exceed the logical deadline",
                    );
                    return Ok(());
                }
                let reported = output
                    .public_calls
                    .iter()
                    .filter(|call| !call.action.is_port_read())
                    .count();
                if self.report.public_requests.len() + reported > 4096 {
                    return Err("Scenario exceeds 4096 retained public requests".into());
                }
                if self.report.physical_inputs.len() + output.stimuli.len() > 4096 {
                    return Err("Scenario exceeds 4096 retained physical inputs".into());
                }
                let details =
                    simulation.admit_scenario_stimuli(self.sequence, &output.stimuli, time_ns)?;
                self.report
                    .physical_inputs
                    .extend(
                        output
                            .stimuli
                            .into_iter()
                            .zip(details)
                            .map(|(stimulus, detail)| PhysicalInput {
                                time_ns,
                                stimulus,
                                detail,
                            }),
                    );
                simulation.stage_scenario(output.public_calls.clone(), time_ns)?;
                for call in output.public_calls {
                    if call.action.is_port_read() {
                        continue;
                    }
                    self.report.unresolved_public_tickets.insert(call.ticket);
                    self.report
                        .public_requests
                        .push(PublicRequest { time_ns, call });
                }
                if let Err(error) = simulation.step() {
                    self.report.logical_duration_ns = simulation.observation().time_ns;
                    return Err(format!("Physics step failed: {error}"));
                }
                self.report.logical_duration_ns = next;
            }
        }
        Ok(())
    }
}

fn record_test_call(simulation: &mut Simulation, response: &contract::ControllerResponse) {
    simulation.record_entry(crate::run_observation::Entry {
        time_ns: response.resolved_at_ns,
        scope: Vec::new(),
        level: crate::run_observation::call_level(response).into(),
        message: format!(
            "Scenario → {} / {} · {} · {:.3} ms · ticket {}",
            response.request.occurrence,
            crate::run_observation::call_action(&response.request),
            crate::run_observation::call_outcome(response),
            response
                .resolved_at_ns
                .saturating_sub(response.requested_at_ns) as f64
                / 1e6,
            response.request.ticket,
        ),
        log: false,
        target_scope: Vec::new(),
        diagnostic: None,
    });
}
pub(crate) fn validate_body(
    scene: &Scene,
    target: &contract::ObjectTarget,
) -> Result<Address, String> {
    let address = validate_target(scene, target)?;
    if !scene.graph.bodies.contains_key(&address) {
        return Err("Scenario target is not a captured Solid".into());
    }
    Ok(address)
}

fn validate_target(scene: &Scene, target: &contract::ObjectTarget) -> Result<Address, String> {
    target
        .validate()
        .map_err(|e| format!("Invalid Scenario target: {e:?}"))?;
    let scope = target
        .scope
        .iter()
        .map(|part| InstanceId::new(part.clone()).map_err(|e| e.to_string()))
        .collect::<Result<Vec<_>, _>>()?;
    let occurrence = scene
        .root
        .occurrences
        .iter()
        .find(|occurrence| occurrence.path.instances == scope)
        .ok_or("Scenario target occurrence is absent from the capture")?;
    let uid = DefinitionUid::new(target.definition.clone()).map_err(|e| e.to_string())?;
    if scene.root.definitions[&occurrence.source]
        .document
        .header()
        .uid
        .as_ref()
        != Some(&uid)
    {
        return Err("Scenario target definition UID does not match its captured occurrence".into());
    }
    Ok(Address {
        scope,
        object: ObjectId::new(target.object.clone()).map_err(|e| e.to_string())?,
    })
}

struct AdmittedLightProbe {
    source: contract::LightProbe,
    light: Address,
    receiver: Address,
}
impl AdmittedLightProbe {
    fn new(scene: &Scene, source: contract::LightProbe) -> Result<Self, String> {
        let light = validate_target(scene, &source.light)?;
        if !scene.graph.assembly(&light.scope).is_some_and(|system| {
            system
                .lights
                .iter()
                .any(|l| l.id == light.object && l.beam.is_some())
        }) {
            return Err("Scenario light target needs a captured beam model".into());
        }
        let receiver = validate_body(scene, &source.receiver)?;
        Ok(Self {
            source,
            light,
            receiver,
        })
    }
}
fn body_truth(
    simulation: &Simulation,
    address: &Address,
    target: &contract::ObjectTarget,
    touching: Vec<contract::ObjectTarget>,
) -> Result<contract::Observation, String> {
    let (pose, body) = simulation
        .body_pose_and_state(address)
        .ok_or("Scenario body has no physical state")?;
    Ok(contract::Observation {
        body: target.clone(),
        touching,
        truth: contract::BodyTruth {
            position_m: pose.position,
            rotation_xyzw: pose.rotation,
            linear_velocity_m_s: body.linear_velocity,
            angular_velocity_rad_s: body.angular_velocity,
            contacts: u32::try_from(body.contacts)
                .map_err(|_| "Scenario contact count overflow")?,
            contact_normal_force_n: simulation.contact_normal_force(address),
        },
    })
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Case {
    pub scenario: String,
    pub scenario_source: String,
    pub seed: u64,
    #[serde(default, skip_serializing_if = "CaseParameters::is_default")]
    pub parameters: CaseParameters,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CaseParameters {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gravity_scale: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ground_friction: Option<f64>,
}
impl CaseParameters {
    fn is_default(&self) -> bool {
        self.gravity_scale.is_none() && self.ground_friction.is_none()
    }

    fn bind(self, base: &Prepared) -> Result<Prepared, String> {
        if self.is_default() {
            return Ok(base.clone());
        }
        let mut scene = (*base.scene).clone();
        if let Some(scale) = self.gravity_scale {
            scene.environment.gravity =
                scene.environment.gravity.map(|component| component * scale);
            if !scene
                .environment
                .gravity
                .iter()
                .all(|component| component.is_finite())
            {
                return Err("Scaled gravity is outside the simulation range".into());
            }
        }
        if let Some(friction) = self.ground_friction {
            if !scene.environment.ground {
                return Err("Ground friction sweeps require the built-in ground".into());
            }
            let mut ground = scene.ground_material.properties;
            ground.friction = friction;
            if !ground.is_valid() {
                return Err("Ground friction is outside the physical material range".into());
            }
            scene.ground_material = scene.ground_material.with_friction(ground.friction);
        }
        let mut hash = Sha256::new();
        hash.update(b"phoxal.scenario.case.environment.v1\0");
        hash.update(scene.configuration.as_bytes());
        for value in [self.gravity_scale, self.ground_friction] {
            hash.update([u8::from(value.is_some())]);
            hash.update(value.unwrap_or(0.).to_le_bytes());
        }
        scene.configuration =
            phoxal::model::identity::ConfigurationDigest::capture(&hash.finalize());
        Ok(Prepared {
            scene: Arc::new(scene),
            ..base.clone()
        })
    }
}

#[derive(Serialize)]
struct SweepSummary<'a> {
    scenario_source: &'a str,
    parameters: CaseParameters,
    seeds: Vec<u64>,
    passed: usize,
    final_positions: Vec<PositionSpread<'a>>,
}

#[derive(Serialize)]
struct PositionSpread<'a> {
    body: &'a contract::ObjectTarget,
    seed_samples: usize,
    minimum_m: [f64; 3],
    maximum_m: [f64; 3],
}

fn sweep_summary(results: &[Report]) -> Vec<SweepSummary<'_>> {
    let mut summary: Vec<SweepSummary<'_>> = Vec::new();
    for result in results
        .iter()
        .filter(|entry| !entry.parameters.is_default())
    {
        let index = summary
            .iter()
            .position(|group| {
                group.scenario_source == result.scenario_source
                    && group.parameters == result.parameters
            })
            .unwrap_or_else(|| {
                summary.push(SweepSummary {
                    scenario_source: &result.scenario_source,
                    parameters: result.parameters,
                    seeds: Vec::new(),
                    passed: 0,
                    final_positions: Vec::new(),
                });
                summary.len() - 1
            });
        let group = &mut summary[index];
        group.seeds.push(result.seed);
        if result.status == Status::Passed {
            group.passed += 1;
        }
        if !matches!(result.status, Status::Passed | Status::Failed) {
            continue;
        }
        for sample in &result.truth {
            let pos = sample.truth.position_m;
            if let Some(range) = group
                .final_positions
                .iter_mut()
                .find(|range| range.body == &sample.body)
            {
                range.seed_samples += 1;
                for (axis, value) in pos.into_iter().enumerate() {
                    range.minimum_m[axis] = range.minimum_m[axis].min(value);
                    range.maximum_m[axis] = range.maximum_m[axis].max(value);
                }
            } else {
                group.final_positions.push(PositionSpread {
                    body: &sample.body,
                    seed_samples: 1,
                    minimum_m: pos,
                    maximum_m: pos,
                });
            }
        }
    }
    summary
}
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct PreparationBuilds {
    /// Unavailable if common Scene preparation failed before its complete Driver capture.
    pub drivers: Option<crate::powered::build::CargoBuilds>,
    pub scenarios: crate::powered::build::CargoBuilds,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct BatchReport {
    #[serde(deserialize_with = "report_schema")]
    pub schema: u32,
    pub preparation_error: Option<String>,
    pub preparation_ms: f64,
    pub builds: PreparationBuilds,
    pub cancelled: bool,
    pub not_run: Vec<Case>,
    pub results: Vec<Report>,
}
impl Default for BatchReport {
    fn default() -> Self {
        Self {
            schema: 1,
            preparation_error: None,
            preparation_ms: 0.,
            builds: PreparationBuilds::default(),
            cancelled: false,
            not_run: Vec::new(),
            results: Vec::new(),
        }
    }
}

fn report_schema<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<u32, D::Error> {
    match u32::deserialize(deserializer)? {
        1 => Ok(1),
        _ => Err(serde::de::Error::custom(
            "expected Scenario report schema 1",
        )),
    }
}

impl BatchReport {
    pub(crate) fn outcome(&self) -> Option<Status> {
        if self.preparation_error.is_some() {
            return Some(Status::PreparationFailed);
        }
        if self.cancelled {
            return Some(Status::Cancelled);
        }
        if let Some(first) = self.results.first().filter(|_| self.not_run.is_empty()) {
            return self
                .results
                .iter()
                .all(|case| case.status == first.status)
                .then_some(first.status);
        }
        Some(Status::Unfinished)
    }

    pub fn passed(&self) -> bool {
        self.preparation_error.is_none()
            && !self.cancelled
            && self.not_run.is_empty()
            && !self.results.is_empty()
            && self
                .results
                .iter()
                .all(|result| result.status == Status::Passed)
    }
}
struct Execution<'a> {
    cancel: &'a AtomicBool,
    progress: &'a dyn Fn(crate::run::PreparationStage),
}

pub fn run_matrix(
    paths: &[PathBuf],
    seeds: &[u64],
    parameters: &[CaseParameters],
    cancel: &AtomicBool,
    progress: impl Fn(crate::run::PreparationStage),
) -> BatchReport {
    let execution = Execution {
        cancel,
        progress: &progress,
    };
    execute(paths, seeds, parameters, execution, |session, _| {
        advance_headless(session, cancel);
    })
}

pub(crate) fn run_matrix_captured(
    path: &Path,
    seeds: &[u64],
    parameters: &[CaseParameters],
    cancel: &AtomicBool,
    progress: impl Fn(crate::run::PreparationStage),
) -> (BatchReport, Option<ExecutedCapture>) {
    let execution = Execution {
        cancel,
        progress: &progress,
    };
    execute_captured(path, seeds, parameters, execution, |session, _| {
        advance_headless(session, cancel);
    })
}

fn execute_captured(
    path: &Path,
    seeds: &[u64],
    parameters: &[CaseParameters],
    execution: Execution<'_>,
    drive: impl FnMut(&mut Session, &Prepared),
) -> (BatchReport, Option<ExecutedCapture>) {
    let mut capture = None;
    let report = execute_prepared(
        &[path.to_path_buf()],
        seeds,
        parameters,
        execution,
        drive,
        |prepared| {
            capture = Some(ExecutedCapture {
                scene: prepared.scene,
                program: prepared.bytes,
                program_source_revision: prepared.source_revision,
                rust_target: prepared.rust_target,
                inputs: prepared.program_inputs,
            });
        },
    );
    let capture = capture.filter(|_| report.passed());
    (report, capture)
}

fn advance_headless(session: &mut Session, cancel: &AtomicBool) {
    session.observe_port_activity();
    while session.simulation.is_some() {
        session.advance(cancel);
    }
}

/// Discover stand-alone Scenario packages under a caller-selected folder.
pub fn discover(folder: &Path) -> Result<Vec<PathBuf>, String> {
    let folder = folder.canonicalize().map_err(|error| error.to_string())?;
    if !folder.is_dir() {
        return Err("A Scenario suite requires a folder".into());
    }
    let mut pending = vec![(folder, 0)];
    let mut paths = Vec::new();
    let mut entries = 0;
    while let Some((folder, depth)) = pending.pop() {
        for entry in std::fs::read_dir(&folder).map_err(|error| error.to_string())? {
            let entry = entry.map_err(|error| error.to_string())?;
            entries += 1;
            if entries > 20_000 || paths.len() >= 256 {
                return Err("Scenario discovery exceeded its local workspace limit".into());
            }
            let kind = entry.file_type().map_err(|error| error.to_string())?;
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if kind.is_file() && (name == "scenario.xml" || name.ends_with(".scenario.xml")) {
                paths.push(entry.path());
            } else if kind.is_dir() && depth < 16 && !name.starts_with('.') && name != "target" {
                pending.push((entry.path(), depth + 1));
            }
        }
    }
    paths.sort();
    Ok(paths)
}

pub fn discover_tests(folder: &Path) -> Result<Vec<PathBuf>, String> {
    let mut paths = discover(folder)?;
    paths.retain(|path| {
        crate::resolution::read_source(path)
            .map_or(true, |document| !matches!(document.definition(), Definition::Scenario(scenario) if scenario.program.is_none() && document.is_valid()))
    });
    Ok(paths)
}

fn execute(
    paths: &[PathBuf],
    requested_seeds: &[u64],
    parameters: &[CaseParameters],
    execution: Execution<'_>,
    drive: impl FnMut(&mut Session, &Prepared),
) -> BatchReport {
    execute_prepared(paths, requested_seeds, parameters, execution, drive, |_| {})
}

fn execute_prepared(
    paths: &[PathBuf],
    requested_seeds: &[u64],
    parameters: &[CaseParameters],
    execution: Execution<'_>,
    drive: impl FnMut(&mut Session, &Prepared),
    retain: impl FnMut(Prepared),
) -> BatchReport {
    program::interruptible(execution.cancel, |interrupt| {
        execute_prepared_inner(
            paths,
            requested_seeds,
            parameters,
            execution,
            interrupt,
            drive,
            retain,
        )
    })
}

fn execute_prepared_inner(
    paths: &[PathBuf],
    requested_seeds: &[u64],
    parameters: &[CaseParameters],
    execution: Execution<'_>,
    interrupt: &RunInterrupt,
    mut drive: impl FnMut(&mut Session, &Prepared),
    mut retain: impl FnMut(Prepared),
) -> BatchReport {
    let Execution { cancel, progress } = execution;
    use crate::run::PreparationStage;

    let mut report = BatchReport::default();
    if paths.is_empty()
        || parameters.is_empty()
        || paths
            .len()
            .saturating_mul(requested_seeds.len().max(1))
            .saturating_mul(parameters.len())
            > 256
    {
        report.preparation_error = Some("A Scenario batch must contain 1 to 256 cases across Scenarios, seeds and parameter combinations".into());
        return report;
    }
    for (index, values) in parameters.iter().enumerate() {
        if values
            .gravity_scale
            .is_some_and(|scale| !(0. ..=4.).contains(&scale))
            || values
                .ground_friction
                .is_some_and(|friction| !(0. ..=4.).contains(&friction))
            || parameters[..index].contains(values)
        {
            report.preparation_error = Some(
                "Use distinct sweep cases with gravity scales and ground friction from 0 to 4"
                    .into(),
            );
            return report;
        }
    }
    for path in paths {
        let started = Instant::now();
        progress(PreparationStage::Source);
        let source_path = path.canonicalize().unwrap_or_else(|_| path.clone());
        let source = crate::resolution::resolve(path);
        let scenario_name = source
            .as_ref()
            .ok()
            .map(|root| root.root().header().name.clone());
        let id = source
            .as_ref()
            .ok()
            .and_then(|root| match root.root().definition() {
                Definition::Scenario(scenario) => {
                    scenario.program.as_ref().map(|program| program.id.as_str())
                }
                _ => None,
            })
            .unwrap_or_else(|| {
                path.parent()
                    .and_then(Path::file_name)
                    .and_then(|name| name.to_str())
                    .unwrap_or("scenario")
            })
            .to_owned();
        let default_seed = source
            .as_ref()
            .ok()
            .and_then(|root| root.world.as_ref())
            .map_or(1, |world| world.environment.seed);
        let seeds = if requested_seeds.is_empty() {
            &[default_seed][..]
        } else {
            requested_seeds
        };
        let prepared = if cancel.load(Ordering::Acquire) {
            Err("Scenario cancelled".into())
        } else {
            source.and_then(|source| {
                source.require_valid()?;
                let Definition::Scenario(scenario) = source.root().definition() else {
                    return Err("Open a standalone Scenario to run assertions".into());
                };
                let program = scenario
                    .program
                    .as_ref()
                    .ok_or("This Scenario has no Rust test program")?;
                if !(1..=3_600_000_000_000).contains(&program.timeout_ns) {
                    return Err(
                        "Scenario deadline must be positive and at most one logical hour".into(),
                    );
                }
                program_manifest(&source, program)?;
                let world = Scene::capture_scenario_test(path, cancel, progress)?;
                for artifact in world.powered.hosts.values() {
                    report
                        .builds
                        .drivers
                        .get_or_insert_with(Default::default)
                        .add(&artifact.builds);
                }
                if world.root.root().digest() != source.root().digest() {
                    return Err("Scenario source changed during capture; prepare it again".into());
                }
                progress(PreparationStage::TestProgram);
                let prepared = build::compile(
                    world.clone(),
                    program,
                    cancel,
                    &mut report.builds.scenarios,
                    interrupt,
                )?;
                if prepared.program_inputs.sources_changed()
                    || world.powered.sources_changed()
                    || world.root.definitions.values().any(|source| {
                        crate::resolution::read_source(&source.path)
                            .map_or(true, |current| current.digest() != source.document.digest())
                    })
                {
                    return Err(
                        "Scenario inputs changed during preparation; prepare them again".into(),
                    );
                }
                Ok(prepared)
            })
        };
        report.preparation_ms += started.elapsed().as_secs_f64() * 1000.;
        for &parameters in parameters {
            let configured = prepared
                .as_ref()
                .map_err(Clone::clone)
                .and_then(|base| parameters.bind(base));
            for &seed in seeds {
                if cancel.load(Ordering::Acquire) {
                    report.cancelled = true;
                    report.not_run.push(Case {
                        scenario: id.clone(),
                        scenario_source: source_path.display().to_string(),
                        seed,
                        parameters,
                    });
                    continue;
                }
                let mut result =
                    match configured
                        .as_ref()
                        .map_err(Clone::clone)
                        .and_then(|config| {
                            progress(PreparationStage::Simulation);
                            Session::start(config, seed, interrupt)
                        }) {
                        Err(error) if cancel.load(Ordering::Acquire) => {
                            report.cancelled = true;
                            let mut cancelled =
                                Report::preparation_failed(&id, &source_path, seed, error);
                            cancelled.status = Status::Cancelled;
                            cancelled
                        }
                        Err(error) => Report::preparation_failed(&id, &source_path, seed, error),
                        Ok(mut session) => {
                            progress(PreparationStage::TestExecution);
                            drive(
                                &mut session,
                                configured.as_ref().expect("configured session"),
                            );
                            report.cancelled |= session.report.status == Status::Cancelled;
                            session.report
                        }
                    };
                result.scenario_name = scenario_name.clone();
                result.parameters = parameters;
                report.results.push(result);
            }
        }
        if let Ok(prepared) = prepared {
            retain(prepared);
        }
    }
    report
}
