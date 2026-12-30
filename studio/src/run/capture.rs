//! Freeze authored source and prepared assets before the simulation thread admits a Run.
use phoxal::model::identity::{ConfigurationDigest, InstanceId, SourceDigest};
use sha2::{Digest, Sha256};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::SyncSender;

use crate::assembly::{Address, Graph};
use crate::assets;
use crate::file_io;
use crate::imported;
use crate::linux_setup;
use crate::mechanics;
use crate::powered::{HostMode, build::LinuxHosts};
use crate::resolution::{self, ResolvedRoot};
use crate::source::{Collider, Environment, Kind, Placement, Pose, ResolvedMaterial};

use super::{charging, occurrence, vacuum};

/// Execution identity excludes desktop presentation and authoring session state.
pub(crate) const EXECUTOR_REVISION: [u8; 32] =
    include!(concat!(env!("OUT_DIR"), "/executor_identity.rs"));

#[derive(Clone, Copy)]
pub(crate) enum PreparationStage {
    Source,
    Environment(linux_setup::Stage),
    Application,
    Geometry,
    TestProgram,
    Simulation,
    CachedSimulation,
    TestExecution,
}

impl PreparationStage {
    pub(crate) fn label(self) -> Cow<'static, str> {
        match self {
            Self::Source => "Checking saved source and resolving references…",
            Self::Environment(stage) => return stage.label(),
            Self::Application => "Checking simulation code and building if needed…",
            Self::Geometry => "Preparing physics geometry…",
            Self::TestProgram => "Preparing the Rust test program…",
            Self::Simulation => "Initializing the simulation…",
            Self::CachedSimulation => "Reusing the existing build. Starting simulation hosts…",
            Self::TestExecution => "Running the Scenario test program…",
        }
        .into()
    }
}

#[derive(Clone)]
pub(super) struct WorldAnchor {
    pub(super) support: Address,
    pub(super) local: Pose,
    pub(super) world: Pose,
    pub(super) lone_solid: bool,
}

fn world_anchors(root: &ResolvedRoot, graph: &Graph) -> Result<Vec<WorldAnchor>, String> {
    let mut anchors = Vec::new();
    for occurrence in &root.occurrences {
        if let Placement::Fixed(anchor) = &occurrence.placement {
            let scope = &occurrence.path.instances;
            let interface = graph.anchor(scope, &anchor.endpoint)?;
            let world_pose = graph.world(&interface)?;
            let local = mechanics::compose(interface.frame, anchor.pose);
            let world_frame = mechanics::compose(world_pose, anchor.pose);
            let lone_solid = graph
                .bodies
                .keys()
                .filter(|address| address.scope.starts_with(scope))
                .nth(1)
                .is_none();
            anchors.push(WorldAnchor {
                support: interface.body,
                local,
                world: world_frame,
                lone_solid,
            });
        }
    }
    Ok(anchors)
}

fn fixed_solids(graph: &Graph, anchors: &[WorldAnchor]) -> BTreeSet<Address> {
    let mut neighbors = BTreeMap::<_, Vec<_>>::new();
    for constraint in graph
        .constraints
        .iter()
        .filter(|constraint| super::physics::is_rigid(constraint))
    {
        neighbors
            .entry(&constraint.a)
            .or_default()
            .push(&constraint.b);
        neighbors
            .entry(&constraint.b)
            .or_default()
            .push(&constraint.a);
    }
    let mut pending = anchors
        .iter()
        .map(|anchor| &anchor.support)
        .collect::<Vec<_>>();
    let mut fixed = BTreeSet::new();
    while let Some(address) = pending.pop() {
        if fixed.insert(address.clone())
            && let Some(neighbors) = neighbors.get(address)
        {
            pending.extend(neighbors);
        }
    }
    fixed
}
/// Applied source captured from one authoring session, with the disk versions it was based on.
pub(super) struct Sources {
    root: ResolvedRoot,
    drafts: BTreeMap<PathBuf, Option<SourceDigest>>,
}

impl From<ResolvedRoot> for Sources {
    fn from(root: ResolvedRoot) -> Self {
        Self {
            root,
            drafts: BTreeMap::new(),
        }
    }
}

impl Sources {
    pub(super) fn from_session(
        mut session: crate::documents::DocumentSession,
    ) -> Result<Self, String> {
        let root = session.resolve()?;
        let drafts = session
            .files()
            .iter()
            .filter(|(_, state)| state.is_dirty())
            .map(|(path, state)| {
                let baseline = state
                    .baseline_source()
                    .map(|text| SourceDigest::capture(text.as_bytes()));
                (path.clone(), baseline)
            })
            .collect();
        Ok(Self { root, drafts })
    }
}

/// Only an explicit program or test request may load executable packages.
/// Both readiness checks and final capture resolve this policy against their own inputs.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Purpose {
    #[default]
    Manual,
    Programs,
    Test,
}

impl Purpose {
    pub(crate) fn plan(self, root: &ResolvedRoot, step_ns: u64) -> crate::resources::Plan {
        use crate::resources::Plan;
        match self {
            Self::Manual => Plan::devices(root, step_ns),
            Self::Programs => Plan::resolve(root, step_ns),
            Self::Test => {
                let mut plan = Plan::resolve(root, step_ns);
                plan.allow_unassigned_drivers();
                plan
            }
        }
    }

    pub(crate) fn hosts(
        self,
        plan: &crate::resources::Plan,
        mode: HostMode,
    ) -> Result<LinuxHosts, String> {
        if self == Self::Manual || mode != HostMode::LinuxVm {
            return Ok(LinuxHosts::default());
        }
        let hosts = LinuxHosts::from_plan(plan)?;
        Ok(if self == Self::Test {
            hosts.with_scenario()
        } else {
            hosts
        })
    }
}

#[derive(Clone)]
pub struct Prepared {
    pub(crate) purpose: Purpose,
    /// Top-level participants with direct commands or sensor checks in this capture.
    pub(crate) subjects: Vec<InstanceId>,
    pub root: ResolvedRoot,
    pub graph: Graph,
    pub assets: assets::Prepared,
    pub asset_bindings: BTreeMap<Address, assets::Key>,
    pub(super) spawn_templates: BTreeMap<InstanceId, occurrence::Template>,
    pub environment: Environment,
    pub ground_material: ResolvedMaterial,
    pub configuration: ConfigurationDigest,
    pub(crate) host_mode: HostMode,
    pub powered: crate::powered::Prepared,
    pub(crate) setup_warnings: Vec<String>,
    pub(super) anchors: Vec<WorldAnchor>,
    pub(crate) fixed_solids: BTreeSet<Address>,
    pub(super) charging: Vec<charging::Port>,
    pub(super) vacuums: Vec<vacuum::Model>,
}
#[derive(Default)]
pub(crate) struct Equipment {
    pub solids: usize,
    pub actuators: usize,
    pub lights: usize,
    pub grippers: usize,
    pub cameras: bool,
    pub range: bool,
}

impl Equipment {
    pub fn interactive(&self) -> bool {
        self.actuators + self.lights + self.grippers != 0 || self.cameras || self.range
    }
}

/// Aggregate nested devices by the participant that can actually command them.
/// A camera's color and depth streams belong to the same participant.
pub(crate) fn equipment(root: &ResolvedRoot) -> BTreeMap<&InstanceId, Equipment> {
    let mut objects = BTreeMap::<_, Equipment>::new();
    for occurrence in &root.occurrences {
        let Some(id) = occurrence.path.instances.first() else {
            continue;
        };
        let crate::source::Definition::Assembly(part) =
            root.definitions[&occurrence.source].document.definition()
        else {
            continue;
        };
        let counts = objects.entry(id).or_default();
        counts.solids += part.solids.len();
        counts.actuators += part.joints.iter().filter(|j| j.actuation.is_some()).count();
        counts.lights += part.lights.len();
        counts.grippers += part.vacuums.len();
        for sensor in &part.perception_sensors {
            if sensor.camera.is_some() {
                counts.cameras = true;
            } else {
                counts.range = true;
            }
        }
    }
    objects
}

pub(crate) fn manual_subjects(root: &ResolvedRoot) -> Vec<InstanceId> {
    equipment(root)
        .into_iter()
        .filter(|(_, counts)| counts.interactive())
        .map(|(id, _)| id.clone())
        .collect()
}

impl Prepared {
    pub(crate) fn startup_stage(&self) -> PreparationStage {
        let hosts = &self.powered.hosts;
        if !hosts.is_empty() && hosts.values().all(|host| host.builds.rustc_commands == 0) {
            PreparationStage::CachedSimulation
        } else {
            PreparationStage::Simulation
        }
    }

    pub fn object_name(&self, id: &Address) -> String {
        if id.scope.is_empty() {
            return self.root.root().object_name(&id.object);
        }
        self.root
            .occurrences
            .iter()
            .find(|occurrence| occurrence.path.instances == id.scope)
            .and_then(|occurrence| self.root.definitions.get(&occurrence.source))
            .map(|source| source.document.object_name(&id.object))
            .unwrap_or_else(|| "Unavailable object".into())
    }

    pub(crate) fn spawned_body(&self, body: &super::RuntimeBody) -> Option<&crate::assembly::Body> {
        self.spawn_templates
            .get(&body.captured.scope[0])?
            .graph
            .bodies
            .get(&body.captured)
    }

    pub(crate) fn spawned_body_name(&self, body: &super::RuntimeBody) -> String {
        self.spawned_body(body)
            .map(|body| {
                self.root.definitions[&body.source]
                    .document
                    .object_name(&body.address.object)
            })
            .unwrap_or_else(|| "Unavailable body".into())
    }

    #[cfg(test)]
    pub fn capture(path: &Path, cancel: &AtomicBool) -> Result<Arc<Self>, String> {
        Self::capture_for_play(path, cancel, None, HostMode::LinuxVm, |_| {})
    }

    #[cfg(test)]
    pub(crate) fn capture_for_play(
        path: &Path,
        cancel: &AtomicBool,
        report: Option<&SyncSender<crate::powered::PreparationUpdate>>,
        host_mode: HostMode,
        progress: impl Fn(PreparationStage),
    ) -> Result<Arc<Self>, String> {
        Self::capture_world(
            resolution::resolve(path)?.into(),
            cancel,
            report,
            host_mode,
            Purpose::Programs,
            progress,
        )
    }

    pub(crate) fn capture_scenario_test(
        path: &Path,
        cancel: &AtomicBool,
        progress: impl Fn(PreparationStage),
    ) -> Result<Arc<Self>, String> {
        Self::capture_saved(resolution::resolve(path)?, Purpose::Test, cancel, progress)
    }

    pub(crate) fn capture_saved(
        root: ResolvedRoot,
        purpose: Purpose,
        cancel: &AtomicBool,
        progress: impl Fn(PreparationStage),
    ) -> Result<Arc<Self>, String> {
        Self::capture_world(
            root.into(),
            cancel,
            None,
            HostMode::LinuxVm,
            purpose,
            progress,
        )
    }

    pub(super) fn capture_world(
        sources: Sources,
        cancel: &AtomicBool,
        report: Option<&SyncSender<crate::powered::PreparationUpdate>>,
        host_mode: HostMode,
        purpose: Purpose,
        progress: impl Fn(PreparationStage),
    ) -> Result<Arc<Self>, String> {
        let Sources { root, drafts } = sources;
        root.require_valid()?;
        let Some(scene) = &root.world else {
            return Err("Open a Scene or Scenario world to run physics".into());
        };
        let environment = scene.environment.clone();
        let ground_material = environment
            .ground_material
            .resolve(
                root.definitions[&scene.environment_source]
                    .document
                    .materials(),
            )
            .ok_or("Ground references a missing physical material")?;
        if !Environment::STEP_NS_RANGE.contains(&environment.step_ns) {
            return Err("Physics step must be 0.1 to 100 ms".into());
        }
        let mut graph = Graph::build(&root);
        graph.require_valid()?;
        graph.constraints.sort_by(|a, b| a.address.cmp(&b.address));
        if graph.bodies.len() > 4096 || graph.constraints.len() > 16384 {
            return Err("Scene exceeds 4096 bodies / 16384 constraints".into());
        }
        let anchors = world_anchors(&root, &graph)?;
        let fixed_solids = fixed_solids(&graph, &anchors);
        let fixed = anchors
            .iter()
            .filter(|anchor| anchor.lone_solid)
            .map(|anchor| &anchor.support)
            .collect::<std::collections::BTreeSet<_>>();
        for body in graph.bodies.values() {
            if body.solid.collider == Collider::StaticMesh && !fixed.contains(&body.address) {
                return Err(format!(
                    "{} uses a fixed triangle mesh. Place it in the room on its own and keep it fixed during play.",
                    graph.names[&body.address]
                ));
            }
        }
        let vacuums = vacuum::capture(&root, &graph)?;
        let plan = purpose.plan(&root, environment.step_ns);
        plan.require_valid()?;
        purpose
            .hosts(&plan, host_mode)?
            .readiness()?
            .prepare(cancel, |stage| {
                progress(PreparationStage::Environment(stage))
            })?;
        if !plan.drivers.is_empty() {
            progress(PreparationStage::Application);
        }
        let powered = if purpose == Purpose::Manual {
            crate::powered::Prepared::devices(&root, plan, environment.step_ns)?
        } else {
            crate::powered::build::prepare(
                &root,
                &graph,
                plan,
                environment.step_ns,
                cancel,
                report,
                purpose != Purpose::Test,
            )?
        };
        progress(PreparationStage::Geometry);
        let charging = charging::capture(&root, &graph, &powered.plan)?;
        let (assets, errors) = assets::prepare(assets::requests(&root), cancel)?;
        if !errors.is_empty() {
            return Err(errors.join("\n"));
        }
        let spawn_templates = occurrence::capture_templates(&root, &assets)?;
        let mut collider_parts = usize::from(environment.ground);
        let mut terrain_triangles = 0;
        for body in graph.bodies.values() {
            if cancel.load(Ordering::Acquire) {
                return Err("Preparation cancelled".into());
            }
            if body.solid.collider == Collider::StaticMesh {
                let asset = assets::key(&body.source, &body.solid.geometry)
                    .and_then(|key| assets.get(&key))
                    .ok_or("Fixed triangle mesh is not prepared")?;
                let triangles = mechanics::terrain_triangle_count(asset);
                if triangles > mechanics::MAX_TERRAIN_TRIANGLES {
                    return Err(format!(
                        "{}: fixed triangle mesh exceeds {} triangles",
                        body.address,
                        mechanics::MAX_TERRAIN_TRIANGLES
                    ));
                }
                terrain_triangles += triangles;
                if terrain_triangles > 1_000_000 {
                    return Err("Scene exceeds one million fixed terrain triangles".into());
                }
            }
            collider_parts += if body.solid.collider == Collider::Cylinders {
                body.solid.regions.len()
            } else if body.solid.geometry.requires_preparation()
                && body.solid.collider == Collider::Compound
            {
                let asset = assets::key(&body.source, &body.solid.geometry)
                    .and_then(|key| assets.get(&key))
                    .ok_or("Compound asset is not prepared")?;
                asset.volumes.as_ref().map_err(Clone::clone)?.len()
            } else {
                1
            };
            if collider_parts > 16384 {
                return Err("Scene exceeds 16384 collider parts; reduce compound parts or Scene occurrences before preparing a Run".into());
            }
        }
        let mut setup_warnings = assets::setup_warnings(&graph, &assets).collect::<Vec<_>>();
        for occurrence in &root.occurrences {
            let scope = &occurrence.path.instances;
            if powered.plan.external_power.contains(scope)
                && root.definitions[&occurrence.source].document.kind() == Kind::System
            {
                setup_warnings.push(format!(
                    "{} uses unmodeled external simulation power. Battery telemetry is unavailable.",
                    graph.scope_name(scope)
                ));
            }
        }
        for (id, template) in &spawn_templates {
            setup_warnings.extend(
                assets::setup_warnings(&template.graph, &assets)
                    .map(|warning| format!("Spawn template {id} · {warning}")),
            );
        }
        let mut hash = Sha256::new();
        hash.update(b"phoxal.schema1.world.rapier-f64-0.36.1.material-defaults-v1.compounds\0");
        hash.update(std::env::consts::OS);
        hash.update(std::env::consts::ARCH);
        if purpose == Purpose::Manual {
            hash.update(b"manual devices");
        } else {
            hash.update(host_mode.transport().as_bytes());
        }
        hash.update([0]);
        hash.update(phoxal::SOURCE_REVISION);
        hash.update(EXECUTOR_REVISION);
        for artifact in powered.hosts.values() {
            hash.update(artifact.source_revision);
            hash.update(artifact.executable_digest);
        }
        for source in root.definitions.values() {
            if cancel.load(Ordering::Acquire) {
                return Err("Preparation cancelled".into());
            }
            let disk = if drafts.get(&source.path) == Some(&None)
                && resolution::absent_component_path(&source.path)
            {
                None
            } else {
                let text = resolution::read_text(&source.path, phoxal_tooling::format::MAX_BYTES)?;
                Some(SourceDigest::capture(text.as_bytes()))
            };
            if disk != Some(source.document.digest()) && drafts.get(&source.path) != Some(&disk) {
                return Err("Source changed during capture; retry preparation".into());
            }
            hash.update(source.document.header().uid.as_ref().unwrap().as_str());
            hash.update(source.document.digest().as_bytes());
        }
        for (path, revision) in &root.project_manifests {
            if phoxal_tooling::project::revision(path)? != *revision {
                return Err(
                    "Project dependencies changed during capture; retry preparation".into(),
                );
            }
            hash.update(revision.as_bytes());
        }
        for (key, asset) in &assets {
            let path = &key.path;
            let check =
                file_io::read(path, imported::MAX_SOURCE_BYTES).map_err(|e| e.to_string())?;
            if <[u8; 32]>::from(Sha256::digest(check)) != asset.source_digest {
                return Err("Asset changed during capture; retry preparation".into());
            }
            hash.update(asset.cache_key);
            hash.update(asset.settings.unit_scale.to_le_bytes());
        }
        let configuration = ConfigurationDigest::capture(&hash.finalize());
        let asset_bindings = graph
            .bodies
            .iter()
            .filter_map(|(id, body)| {
                Some((id.clone(), assets::key(&body.source, &body.solid.geometry)?))
            })
            .collect();
        let subjects = if purpose == Purpose::Manual {
            manual_subjects(&root)
        } else {
            Vec::new()
        };
        Ok(Arc::new(Self {
            purpose,
            subjects,
            root,
            graph,
            assets,
            asset_bindings,
            spawn_templates,
            environment,
            ground_material,
            configuration,
            host_mode,
            powered,
            setup_warnings,
            anchors,
            fixed_solids,
            charging,
            vacuums,
        }))
    }
}
