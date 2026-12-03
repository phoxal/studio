//! Edit a Scenario's owned subject, Scene reference, and Rust test package.

use std::{
    path::{Component, Path, PathBuf},
    sync::Arc,
};

use phoxal::model::identity::{InstanceId, ObjectId};
use phoxal_tooling::resolution::{self, Overlay, ResolvedRoot};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::assembly::{Graph, MountFrames};
use crate::source::{
    Anchor, AnchorTarget, Definition, Edit, Include, Kind, Placement, PortPath, PortReference,
    Pose, Reference, ScenarioConnection, SceneReference, SourceDocument, SourceLink, TestProgram,
};

const MAX_DEADLINE_NS: u64 = 3_600_000_000_000;

#[derive(Deserialize, JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub(in crate::studio_session) struct SubjectPlacement {
    /// ID of the Scenario-owned System occurrence, such as subject.
    id: String,
    /// Absolute position of the subject in the Scenario's world, in metres.
    position_m: [f64; 3],
    /// Absolute orientation as a unit quaternion in XYZW order.
    rotation_xyzw: [f64; 4],
    /// Free motion, or a world anchor at the subject's primary Solid origin.
    placement: SubjectMode,
}

#[derive(Deserialize, JsonSchema, Serialize)]
#[serde(rename_all = "snake_case")]
enum SubjectMode {
    Free,
    FixedPrimary,
}

impl SubjectPlacement {
    pub(in crate::studio_session) fn into_edit(
        self,
        owner: &SourceDocument,
    ) -> Result<Edit, String> {
        let Definition::Scenario(scenario) = owner.definition() else {
            return Err("Select the declared Scenario to edit its owned System placement.".into());
        };
        let id = InstanceId::new(self.id).map_err(|error| error.to_string())?;
        let mut subject = scenario
            .local_system
            .as_ref()
            .filter(|include| include.id == id && matches!(include.reference, Reference::Owned(_)))
            .cloned()
            .ok_or_else(|| format!("'{id}' is not the Scenario's owned System occurrence."))?;
        subject.pose = Pose {
            position: self.position_m,
            rotation: self.rotation_xyzw,
        };
        subject.placement = match self.placement {
            SubjectMode::Free => Placement::Free,
            SubjectMode::FixedPrimary => Placement::Fixed(Anchor {
                endpoint: AnchorTarget::Primary,
                pose: Pose::default(),
            }),
        };
        Ok(Edit::ReplaceInclude(subject))
    }
}

pub(super) fn fixed_subject(
    root: &ResolvedRoot,
    subject: &Include,
    anchor: &Anchor,
    overlay: &Overlay,
    frames: Option<&MountFrames>,
) -> Result<ResolvedRoot, String> {
    let occurrence = root
        .occurrences
        .iter()
        .find(|occurrence| {
            occurrence.path.instances.as_slice() == std::slice::from_ref(&subject.id)
        })
        .ok_or("The Scenario's owned System could not be resolved.")?;
    // Resolve just the owned mechanism in its package. The subject anchor cannot use Scene bodies.
    let system = resolution::resolve_with(&occurrence.source, overlay)?;
    system.require_valid()?;
    let graph = match frames {
        Some(frames) => Graph::build_for_exchange_with_mount_frames(&system, frames),
        None => Graph::build_for_exchange(&system),
    };
    graph.require_valid()?;
    let target = graph
        .anchor(&[], &anchor.endpoint)
        .map_err(|error| format!("Cannot fix Scenario subject {}: {error}", subject.id))?;
    graph.world(&target)?;
    Ok(system)
}

#[derive(Deserialize, JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub(in crate::studio_session) struct Scene {
    /// Scene alias in the Project's exact installed Library snapshot.
    alias: String,
}

impl Scene {
    pub(in crate::studio_session) fn into_edit(
        self,
        owner: &SourceDocument,
        pinned: impl FnOnce(&InstanceId) -> Result<(PathBuf, Arc<SourceDocument>), String>,
    ) -> Result<Edit, String> {
        let Definition::Scenario(scenario) = owner.definition() else {
            return Err("Use a declared Scenario to select its Scene.".into());
        };
        let alias = InstanceId::new(self.alias).map_err(|error| error.to_string())?;
        let (_, source) = pinned(&alias)?;
        if source.kind() != Kind::Scene {
            return Err(format!("The Library alias {alias} must identify a Scene."));
        }
        let uid = source
            .header()
            .uid
            .clone()
            .ok_or("The Scene is missing its definition UID.")?;
        Ok(Edit::SetTemplate(SourceLink {
            reference: SceneReference::Library(alias),
            uid,
            step_ns: scenario.template.as_ref().and_then(|link| link.step_ns),
        }))
    }
}

#[derive(Deserialize, JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub(in crate::studio_session) struct Connection {
    /// Stable local Scenario connection ID.
    id: String,
    /// Port path relative to the Scenario's Rust program.
    scenario_port: String,
    /// Target System occurrence and public Controller port, such as subject.drive.
    controller: String,
    /// Direction relative to the Scenario program.
    direction: Direction,
}

#[derive(Deserialize, JsonSchema, Serialize)]
#[serde(rename_all = "snake_case")]
enum Direction {
    Command,
    Observe,
}

impl Connection {
    pub(in crate::studio_session) fn into_edit(self) -> Result<Edit, String> {
        let id = ObjectId::new(self.id).map_err(|error| error.to_string())?;
        let scenario_port = PortPath::new(&self.scenario_port)
            .ok_or("Use a Rust port path relative to the Scenario program.")?;
        let (owner, port) = self.controller.split_once('.').ok_or(
            "Use the System occurrence and public Controller port, such as subject.drive.",
        )?;
        let owner = InstanceId::new(owner).map_err(|error| error.to_string())?;
        let port = PortPath::new(port).ok_or("Use a public Controller port path.")?;
        Ok(Edit::AddScenarioConnection(ScenarioConnection {
            id,
            scenario_port,
            controller: PortReference { owner, port },
            observes: matches!(self.direction, Direction::Observe),
        }))
    }
}

#[derive(Deserialize, JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub(in crate::studio_session) struct Program {
    /// Stable local test program ID.
    id: String,
    /// Existing Cargo.toml relative to the Scenario's directory.
    manifest: PathBuf,
    /// Logical test deadline in nanoseconds.
    #[schemars(range(min = 1, max = MAX_DEADLINE_NS))]
    timeout_ns: u64,
}

impl Program {
    pub(in crate::studio_session) fn into_edit(self) -> Result<Edit, String> {
        if !(1..=MAX_DEADLINE_NS).contains(&self.timeout_ns) {
            return Err("The logical deadline must be positive and at most 3600 s.".into());
        }
        let manifest = manifest_name(&self.manifest)?;
        let id = ObjectId::new(self.id).map_err(|error| error.to_string())?;
        Ok(Edit::SetProgram(TestProgram {
            id,
            manifest: manifest.into(),
            timeout_ns: self.timeout_ns,
        }))
    }
}

pub(in crate::studio_session) fn require_package(
    entry: &Path,
    program: &TestProgram,
) -> Result<(), String> {
    let owner = entry
        .parent()
        .ok_or("The Scenario has no owning directory.")?;
    let manifest = owner.join(manifest_name(Path::new(&program.manifest))?);
    let resolved = manifest.canonicalize().map_err(|error| {
        format!(
            "Could not open Scenario Cargo package {}: {error}",
            manifest.display()
        )
    })?;
    if !resolved.is_file() || !resolved.starts_with(owner) {
        return Err("Choose a Cargo.toml file inside the Scenario's own package.".into());
    }
    let manifest = crate::powered::build::read_manifest(&resolved)?;
    if manifest
        .get("package")
        .and_then(|item| item.as_table_like())
        .is_none()
    {
        return Err("The Scenario Cargo manifest needs a [package] table.".into());
    }
    Ok(())
}

fn manifest_name(path: &Path) -> Result<&str, String> {
    if path.file_name().is_none_or(|name| name != "Cargo.toml")
        || path
            .components()
            .any(|part| !matches!(part, Component::Normal(_)))
    {
        return Err("Choose an existing Scenario-relative Cargo.toml path.".into());
    }
    path.to_str()
        .ok_or_else(|| "Use a UTF-8 manifest path.".into())
}
