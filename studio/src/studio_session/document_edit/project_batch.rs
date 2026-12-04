//! One revision-checked transaction over existing Project definitions.
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Component, Path, PathBuf},
    sync::{
        Arc, Weak,
        atomic::{AtomicBool, Ordering},
    },
};

use phoxal::model::identity::{InstanceId, SourceDigest};
use phoxal_project::{ProjectEditPreview, ProjectEdits, ownership::WriteLease};
use phoxal_tooling::{
    project::Project,
    resolution::{self, Overlay},
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{
    Change, DocumentSession, Editor, assembly, behavior, cad, cad_proof, hex, host, physics,
    scenario,
};
use crate::studio_session::project_save;
use crate::{
    assembly::Graph,
    component_replacement,
    preparation::Job,
    source::{Definition, Edit, SourceDocument},
    state::Recovery,
};
use assembly::{
    joint::travel,
    motion::{Motion, plane},
    rigid,
};
use cad_proof::stock;

const MAX_GROUP_FILE_BYTES: usize = 1024 * 1024;
pub(in crate::studio_session) const MAX_GROUP_BYTES: usize = 256 * 1024;
const MAX_GROUP_EDITS: usize = 128;
const MAX_DEFINITIONS: usize = 32;

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(in crate::studio_session) struct Group {
    #[schemars(length(min = 1, max = MAX_DEFINITIONS))]
    documents: Vec<DefinitionEdits>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct DefinitionEdits {
    definition: PathBuf,
    #[schemars(length(min = 64, max = 64))]
    if_revision: String,
    #[schemars(length(min = 1, max = MAX_GROUP_EDITS))]
    edits: Vec<GroupChange>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
enum GroupChange {
    Basic(Change),
    Cad(CadChange),
    Physics(physics::Change),
    Mount(assembly::mount::SetMount),
    Assembly(AssemblyChange),
    Software(SoftwareChange),
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum CadChange {
    SetCadParameter(cad::Parameter),
    SetComponentCadParameter(cad::ComponentParameter),
    UpsertCadSketch(cad::sketch::Sketch),
    CreateCadProfileFromPaths(cad::paths::Create),
    AddCadSweep(cad::sweep::NewSolid),
    AddCadBooleanSweep(cad::sweep::Boolean),
    SetCadSweepOperation(cad::sweep::SetOperation),
    AddCadHole(cad::Hole),
    AddCadExtrusion(cad::extrusion::Extrusion),
    AddCadRepetition(cad::repetition::Repetition),
    AddCadEdgeTreatment(cad::finishing::EdgeTreatment),
    AddCadShell(cad::finishing::Shell),
    SetCadFeatureSuppressed(cad::history::Suppression),
    RemoveCadFeature(cad::history::Feature),
    SetCadFeatureLengths(cad::history::Lengths),
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum AssemblyChange {
    PlaceComponent(assembly::Placement),
    PlaceLibraryComponent(assembly::LibraryPlacement),
    ReplaceComponent(assembly::Replacement),
    ReplaceLibraryComponent(assembly::LibraryReplacement),
    MoveComponent(assembly::motion::Move),
    AlignOrigins(assembly::motion::Align),
    AlignToPlane(plane::AlignPlane),
    SetScenarioSubjectPlacement(scenario::SubjectPlacement),
    ExposeMount(assembly::mount::ExposeMount),
    /// Connect two local Solids with their current authored poses at zero travel.
    AddJointAtCurrentPose(assembly::joint::LocalJoint),
    SetJointTravel(travel::SetTravel),
    SetJointActuation(assembly::joint::SetActuation),
    SetJointMechanics(assembly::joint::SetMechanics),
    SetContactSensor(assembly::contact::Sensor),
    AttachRigidAtCurrentPose(rigid::RigidAttachment),
    AlignAndAttachMounts(rigid::AlignMounts),
    /// Disconnect a rigid attachment while keeping its occurrences at their authored poses.
    DetachAttachment {
        /// Existing attachment ID local to the definition being edited.
        id: String,
    },
    /// Edit offsets of an existing attachment, moving the attached group and keeping the parent fixed.
    SetAttachmentOffsets(rigid::Offsets),
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum SoftwareChange {
    SetButtonContactMapping(assembly::contact::ButtonMapping),
    AttachBehavior(behavior::reuse::AttachBehavior),
    ConnectPorts(behavior::reuse::ConnectPorts),
    ExportControllerPort(behavior::reuse::ExportControllerPort),
    SetSystemHost(host::Selection),
    SetCable(host::Cable),
    RemoveCable { id: String },
    SetScenarioProgram(scenario::Program),
    ConnectScenarioPort(scenario::Connection),
    SetScenarioScene(scenario::Scene),
}

enum ConvertedEdits {
    Source(Vec<Edit>),
    Replacement(Box<Edit>, component_replacement::Target),
    Motion(Motion),
    Attachment(rigid::Change),
}

impl GroupChange {
    fn into_edits(
        self,
        project: &Project,
        entry: &Path,
        document: &SourceDocument,
        target: impl FnOnce(&Path) -> Result<(PathBuf, Arc<SourceDocument>), String>,
    ) -> Result<ConvertedEdits, String> {
        let pinned = |alias: &InstanceId| {
            let pin = project
                .library_pin(alias)
                .ok_or_else(|| format!("The Project has no Library dependency named {alias}."))?;
            let owner = project
                .manifest
                .parent()
                .ok_or("Project has no directory.")?;
            let source = pin.project_source(owner)?;
            let document = resolution::read_source(&source)?;
            Ok((source, document))
        };
        let edits = match self {
            Self::Basic(change) => vec![change.into_edit(document)?],
            Self::Physics(change) => vec![change.into_edit(document)?],
            Self::Mount(mount) => vec![mount.into_edit()?],
            Self::Cad(CadChange::SetCadParameter(parameter)) => {
                vec![parameter.into_edit(document)?]
            }
            Self::Cad(CadChange::SetComponentCadParameter(parameter)) => {
                vec![parameter.into_edit(document)?]
            }
            Self::Cad(CadChange::UpsertCadSketch(sketch)) => vec![sketch.into_edit(document)?],
            Self::Cad(CadChange::CreateCadProfileFromPaths(paths)) => {
                vec![paths.into_edit(document)?]
            }
            Self::Cad(CadChange::AddCadSweep(sweep)) => sweep.into_edits(document)?,
            Self::Cad(CadChange::AddCadBooleanSweep(sweep)) => vec![sweep.into_edit(document)?],
            Self::Cad(CadChange::SetCadSweepOperation(sweep)) => vec![sweep.into_edit(document)?],
            Self::Cad(CadChange::AddCadHole(hole)) => vec![hole.into_edit(document)?],
            Self::Cad(CadChange::AddCadExtrusion(extrusion)) => extrusion.into_edits(document)?,
            Self::Cad(CadChange::AddCadRepetition(repetition)) => {
                vec![repetition.into_edit(document)?]
            }
            Self::Cad(CadChange::AddCadEdgeTreatment(treatment)) => {
                vec![treatment.into_edit(document)?]
            }
            Self::Cad(CadChange::AddCadShell(shell)) => vec![shell.into_edit(document)?],
            Self::Cad(CadChange::SetCadFeatureSuppressed(change)) => vec![change.into_edit()?],
            Self::Cad(CadChange::RemoveCadFeature(feature)) => vec![feature.remove()?],
            Self::Cad(CadChange::SetCadFeatureLengths(lengths)) => vec![lengths.into_edit()?],
            Self::Assembly(AssemblyChange::PlaceComponent(placement)) => {
                placement.into_edits(entry, document, target)?
            }
            Self::Assembly(AssemblyChange::PlaceLibraryComponent(placement)) => {
                placement.into_edits(document, pinned)?
            }
            Self::Assembly(AssemblyChange::ReplaceComponent(replacement)) => {
                let (edit, source) = replacement.into_edit(entry, document, target)?;
                return Ok(ConvertedEdits::Replacement(Box::new(edit), source));
            }
            Self::Assembly(AssemblyChange::ReplaceLibraryComponent(replacement)) => {
                let (edit, source) = replacement.into_edit(document, pinned)?;
                return Ok(ConvertedEdits::Replacement(Box::new(edit), source));
            }
            Self::Assembly(AssemblyChange::MoveComponent(move_to)) => {
                return Ok(ConvertedEdits::Motion(Motion::Move(move_to)));
            }
            Self::Assembly(AssemblyChange::AlignOrigins(align)) => {
                return Ok(ConvertedEdits::Motion(Motion::Align(align)));
            }
            Self::Assembly(AssemblyChange::AlignToPlane(align)) => {
                return Ok(ConvertedEdits::Motion(Motion::Plane(align)));
            }
            Self::Assembly(AssemblyChange::SetScenarioSubjectPlacement(placement)) => {
                vec![placement.into_edit(document)?]
            }
            Self::Assembly(AssemblyChange::ExposeMount(export)) => vec![export.into_edit()?],
            Self::Assembly(AssemblyChange::AddJointAtCurrentPose(joint)) => {
                vec![joint.into_edit(document)?]
            }
            Self::Assembly(AssemblyChange::SetJointTravel(travel)) => {
                vec![travel.into_edit(document)?]
            }
            Self::Assembly(AssemblyChange::SetJointActuation(actuation)) => {
                vec![actuation.into_edit(document)?]
            }
            Self::Assembly(AssemblyChange::SetJointMechanics(mechanics)) => {
                vec![mechanics.into_edit(document)?]
            }
            Self::Assembly(AssemblyChange::SetContactSensor(sensor)) => vec![sensor.into_edit()?],
            Self::Assembly(AssemblyChange::AttachRigidAtCurrentPose(attachment)) => {
                return Ok(ConvertedEdits::Attachment(rigid::Change::Upsert(
                    rigid::Upsert::Attach(attachment),
                )));
            }
            Self::Assembly(AssemblyChange::AlignAndAttachMounts(attachment)) => {
                return Ok(ConvertedEdits::Attachment(rigid::Change::Upsert(
                    rigid::Upsert::AlignMounts(attachment),
                )));
            }
            Self::Assembly(AssemblyChange::DetachAttachment { id }) => {
                return Ok(ConvertedEdits::Attachment(rigid::Change::Detach(id)));
            }
            Self::Assembly(AssemblyChange::SetAttachmentOffsets(offsets)) => {
                return Ok(ConvertedEdits::Attachment(rigid::Change::Upsert(
                    rigid::Upsert::SetOffsets(offsets),
                )));
            }
            Self::Software(SoftwareChange::AttachBehavior(behavior)) => {
                vec![behavior.into_edit(entry, document, target, pinned)?]
            }
            Self::Software(SoftwareChange::SetButtonContactMapping(mapping)) => {
                vec![mapping.into_edit()?]
            }
            Self::Software(SoftwareChange::ConnectPorts(connection)) => {
                vec![connection.into_edit(document)?]
            }
            Self::Software(SoftwareChange::ExportControllerPort(export)) => {
                vec![export.into_edit()?]
            }
            Self::Software(SoftwareChange::SetCable(cable)) => vec![cable.into_edit()?],
            Self::Software(SoftwareChange::RemoveCable { id }) => {
                let id = phoxal::model::identity::ObjectId::new(id).map_err(|e| e.to_string())?;
                if !matches!(document.definition(), Definition::Assembly(a) if a.physical_wires().iter().any(|wire| wire.id == id))
                {
                    return Err(format!("No cable named {id} exists in this System."));
                }
                vec![Edit::Remove(id)]
            }
            Self::Software(SoftwareChange::SetSystemHost(host)) => vec![host.into_edit()?],
            Self::Software(SoftwareChange::SetScenarioProgram(program)) => {
                vec![program.into_edit()?]
            }
            Self::Software(SoftwareChange::ConnectScenarioPort(connection)) => {
                vec![connection.into_edit()?]
            }
            Self::Software(SoftwareChange::SetScenarioScene(scene)) => {
                vec![scene.into_edit(document, pinned)?]
            }
        };
        Ok(ConvertedEdits::Source(edits))
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::studio_session) struct Target {
    manifest: PathBuf,
    revision: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::studio_session) struct Request {
    pub(in crate::studio_session) target: Target,
    pub(in crate::studio_session) dry_run: bool,
    pub(in crate::studio_session) group: Group,
}

pub(crate) struct ComponentReplacementRequest {
    pub(crate) manifest: PathBuf,
    pub(crate) manifest_revision: SourceDigest,
    pub(crate) owner: PathBuf,
    pub(crate) owner_revision: SourceDigest,
    pub(crate) id: InstanceId,
    pub(crate) target: PathBuf,
    pub(crate) target_revision: SourceDigest,
    pub(crate) alias: Option<InstanceId>,
}

pub(crate) struct ReviewedComponentReplacement {
    intent: Intent,
    proof: PreparedCad,
    pub(crate) measurements: Vec<component_replacement::DesignMeasurement>,
    pub(crate) software_checked: bool,
}

pub(crate) fn review_component_replacement(
    session: DocumentSession,
    selection: ComponentReplacementRequest,
    cancel: &AtomicBool,
) -> Result<ReviewedComponentReplacement, String> {
    let target = Target {
        manifest: selection.manifest,
        revision: hex(selection.manifest_revision.as_bytes()),
    };
    let project = target.current_project()?;
    let directory = directory(&project);
    let definition = selection
        .owner
        .strip_prefix(directory)
        .map_err(|_| "The editable System is outside its Project.")?
        .to_path_buf();
    let id = selection.id.to_string();
    let component_if_revision = hex(selection.target_revision.as_bytes());
    let operation = match selection.alias {
        Some(alias) => AssemblyChange::ReplaceLibraryComponent(assembly::LibraryReplacement {
            id,
            alias: alias.to_string(),
            component_if_revision,
        }),
        None => {
            let component = selection
                .target
                .strip_prefix(directory)
                .map_err(|_| "Choose a saved Project Component or an exact Library pin.")?
                .to_path_buf();
            AssemblyChange::ReplaceComponent(assembly::Replacement {
                id,
                component,
                component_if_revision,
            })
        }
    };
    let request = Request {
        target,
        dry_run: false,
        group: Group {
            documents: vec![DefinitionEdits {
                definition,
                if_revision: hex(selection.owner_revision.as_bytes()),
                edits: vec![GroupChange::Assembly(operation)],
            }],
        },
    };
    let intent = request.intent(&project, &session)?;
    if intent.replacements[&selection.owner][&selection.id].path != selection.target {
        return Err("The replacement no longer resolves to the selected Component.".into());
    }
    let mounts = intent.mount_inputs(&session)?.prepare(cancel)?;
    let mut measurements = Vec::new();
    let (_, plan) = intent.preview_with_replacement_settings(
        &session,
        &mounts,
        None,
        None,
        Some(&mut measurements),
    )?;
    let proof = intent.prepare_proof(&session, plan, mounts, None, cancel)?;
    Ok(ReviewedComponentReplacement {
        software_checked: proof.geometry.checked_software(),
        proof,
        intent,
        measurements,
    })
}

impl ReviewedComponentReplacement {
    pub(crate) fn apply(self, editor: &mut Editor) -> Result<(), String> {
        let project = self.intent.target.current_project()?;
        let session = live_session(editor)?;
        let (preview, current) = self.intent.preview_prepared(session, &self.proof)?;
        self.intent
            .admit_live(editor, &project, preview, current, Some(self.proof), || {
                true
            })
            .map(|_| ())
    }
}

struct Intent {
    target: Target,
    dry_run: bool,
    edits: Vec<ProjectEdits>,
    references: BTreeMap<PathBuf, SourceDigest>,
    motions: BTreeMap<PathBuf, Vec<Motion>>,
    joint_travel: travel::Changes,
    attachments: BTreeMap<PathBuf, Vec<rigid::Change>>,
    replacements: BTreeMap<PathBuf, BTreeMap<InstanceId, component_replacement::Target>>,
}

pub(in crate::studio_session) enum Live {
    Applied(Report),
    Preparing(PendingCad),
}

pub(in crate::studio_session) struct PendingCad {
    owner: Weak<WriteLease>,
    job: Job<(Intent, PreparedCad)>,
}

struct PreparedCad {
    geometry: cad_proof::Proof,
    planes: Option<plane::Prepared>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::studio_session) struct Inspect {
    pub(in crate::studio_session) target: Target,
    pub(in crate::studio_session) definitions: Vec<PathBuf>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::studio_session) struct Revisions {
    project: PathBuf,
    source: Source,
    documents: Vec<CurrentRevision>,
    #[serde(skip_serializing_if = "Option::is_none")]
    save: Option<project_save::State>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct CurrentRevision {
    definition: PathBuf,
    document_revision: String,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(in crate::studio_session) enum Source {
    Live,
    Saved,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::studio_session) struct Report {
    project: PathBuf,
    source: Source,
    dry_run: bool,
    changed: bool,
    documents: Vec<DefinitionRevision>,
    #[serde(skip_serializing_if = "Option::is_none")]
    save: Option<project_save::State>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct DefinitionRevision {
    definition: PathBuf,
    current_revision: String,
    candidate_revision: String,
    would_change: bool,
}

impl Group {
    pub(in crate::studio_session) fn load(path: &Path) -> Result<Self, String> {
        let bytes = crate::file_io::read(path, MAX_GROUP_FILE_BYTES).map_err(|error| {
            if error.kind() == std::io::ErrorKind::InvalidData {
                format!(
                    "{}: Grouped edit files may contain up to 1 MiB. Split this request into smaller batches.",
                    path.display()
                )
            } else {
                format!("{}: {error}", path.display())
            }
        })?;
        let group: Self = serde_json::from_slice(&bytes)
            .map_err(|error| format!("{}: {error}", path.display()))?;
        group.validate_size()?;
        Ok(group)
    }

    fn validate_size(&self) -> Result<(), String> {
        if !(1..=MAX_DEFINITIONS).contains(&self.documents.len()) {
            return Err(format!("Provide 1 to {MAX_DEFINITIONS} owned definitions."));
        }
        let edits = self
            .documents
            .iter()
            .map(|definition| definition.edits.len())
            .sum::<usize>();
        if edits > MAX_GROUP_EDITS
            || self
                .documents
                .iter()
                .any(|definition| definition.edits.is_empty())
        {
            return Err(format!(
                "Provide 1 to {MAX_GROUP_EDITS} edits total, with at least one edit per definition."
            ));
        }
        if serde_json::to_vec(self)
            .map_err(|error| error.to_string())?
            .len()
            > MAX_GROUP_BYTES
        {
            return Err(
                "The parsed edit batch exceeds 256 KiB. Split this request into smaller batches."
                    .into(),
            );
        }
        Ok(())
    }

    pub(in crate::studio_session) fn needs_geometry(&self) -> bool {
        self.documents
            .iter()
            .flat_map(|document| &document.edits)
            .any(|edit| {
                matches!(
                    edit,
                    GroupChange::Physics(_)
                        | GroupChange::Cad(_)
                        | GroupChange::Mount(_)
                        | GroupChange::Assembly(_)
                        | GroupChange::Basic(Change::BindBehaviorSetting { .. })
                )
            })
    }

    pub(in crate::studio_session) fn needs_replacement_review(&self) -> bool {
        self.documents
            .iter()
            .flat_map(|document| &document.edits)
            .any(|edit| {
                matches!(
                    edit,
                    GroupChange::Assembly(
                        AssemblyChange::ReplaceComponent(_)
                            | AssemblyChange::ReplaceLibraryComponent(_)
                    )
                )
            })
    }
}

impl Target {
    pub(in crate::studio_session) fn new(project: &Project) -> Self {
        Self {
            manifest: project.manifest.clone(),
            revision: hex(project.revision.as_bytes()),
        }
    }

    pub(in crate::studio_session) fn current_project(&self) -> Result<Project, String> {
        let project = Project::open(&self.manifest)?;
        if project.manifest != self.manifest || hex(project.revision.as_bytes()) != self.revision {
            return Err(
                "The Project manifest changed. Inspect the Project before retrying.".into(),
            );
        }
        Ok(project)
    }
}

impl Request {
    fn intent(self, project: &Project, session: &DocumentSession) -> Result<Intent, String> {
        if session.journal_owner() != directory(project) {
            return Err("The selected Studio session no longer owns this Project.".into());
        }
        self.group.validate_size()?;
        let mut seen = BTreeSet::new();
        let mut edits = Vec::with_capacity(self.group.documents.len());
        let mut references = BTreeMap::new();
        let mut motions = BTreeMap::<_, Vec<_>>::new();
        let mut joint_travel = travel::Changes::new();
        let mut attachments = BTreeMap::<_, Vec<_>>::new();
        let mut replacements = BTreeMap::<_, BTreeMap<_, _>>::new();
        for DefinitionEdits {
            definition,
            if_revision,
            edits: changes,
        } in self.group.documents
        {
            let entry = owned_entry(project, &definition)?;
            if !seen.insert(entry.clone()) {
                return Err(format!(
                    "{} appears more than once in the batch.",
                    definition.display()
                ));
            }
            let document = session.project_document(&entry)?;
            let expected = parse_revision(&if_revision)?;
            if document.digest() != expected {
                return Err(revision_conflict(&definition, document.digest()));
            }
            let mut candidate = document.as_ref().clone();
            let mut edits_for_definition = Vec::with_capacity(changes.len());
            for (index, change) in changes.into_iter().enumerate() {
                let error = |error| format!("{} edit {}: {error}", definition.display(), index + 1);
                let target = |relative: &Path| {
                    let entry = owned_entry(project, relative)?;
                    let document = session.project_document(&entry)?;
                    let expected = references.entry(entry.clone()).or_insert(document.digest());
                    if *expected != document.digest() {
                        return Err(revision_conflict(relative, document.digest()));
                    }
                    Ok((entry, document))
                };
                match change
                    .into_edits(project, &entry, &candidate, target)
                    .map_err(error)?
                {
                    ConvertedEdits::Source(source) => {
                        for edit in source {
                            candidate = candidate
                                .apply(&edit)
                                .map_err(|issue| error(issue.to_string()))?;
                            edits_for_definition.push(edit);
                        }
                    }
                    ConvertedEdits::Replacement(edit, source) => {
                        let edit = *edit;
                        let Edit::ReplaceInclude(include) = &edit else {
                            unreachable!("replacement carries a Component occurrence")
                        };
                        if replacements
                            .entry(entry.clone())
                            .or_default()
                            .insert(include.id.clone(), source)
                            .is_some()
                        {
                            return Err(error(format!(
                                "{} has more than one replacement.",
                                include.id
                            )));
                        }
                        candidate = candidate
                            .apply(&edit)
                            .map_err(|issue| error(issue.to_string()))?;
                        edits_for_definition.push(edit);
                    }
                    ConvertedEdits::Motion(motion) => {
                        motions.entry(entry.clone()).or_default().push(motion);
                    }
                    ConvertedEdits::Attachment(attachment) => {
                        attachments
                            .entry(entry.clone())
                            .or_default()
                            .push(attachment);
                    }
                }
            }
            if edits_for_definition
                .iter()
                .any(|edit| matches!(edit, Edit::ReplaceJoint(_)))
            {
                let changed = travel::changed(&document, &candidate);
                if !changed.is_empty() {
                    joint_travel.insert(entry.clone(), changed);
                }
            }
            edits.push(ProjectEdits {
                entry,
                expected,
                edits: edits_for_definition,
            });
        }
        Ok(Intent {
            target: self.target,
            dry_run: self.dry_run,
            edits,
            references,
            motions,
            joint_travel,
            attachments,
            replacements,
        })
    }
}

impl Intent {
    fn uses_planes(&self) -> bool {
        self.motions.values().flatten().any(Motion::uses_plane)
    }

    fn prepare_planes(
        &self,
        session: &DocumentSession,
        mounts: &stock::Prepared,
        cancel: &AtomicBool,
    ) -> Result<Option<plane::Prepared>, String> {
        if !self.uses_planes() {
            return Ok(None);
        }
        let mut prepared = None;
        session.preview_project_edits(&self.edits, &self.references, |overlay| {
            let inputs = plane::Inputs::capture(overlay, &self.motions, mounts)?;
            prepared = Some(inputs.prepare(cancel)?);
            Ok(())
        })?;
        Ok(prepared)
    }

    fn prepare_proof(
        &self,
        session: &DocumentSession,
        plan: cad_proof::Plan,
        mounts: stock::Prepared,
        planes: Option<plane::Prepared>,
        cancel: &AtomicBool,
    ) -> Result<PreparedCad, String> {
        let checks_software = plan.checks_software();
        let mut proof = PreparedCad {
            geometry: plan.prepare(mounts, cancel)?,
            planes,
        };
        if checks_software {
            // Compile the final candidate after geometry acknowledgements enter its source.
            let (_, reviewed) = self.preview_prepared(session, &proof)?;
            proof.geometry.prepare_software(&reviewed, cancel)?;
        }
        Ok(proof)
    }

    fn mount_inputs(&self, session: &DocumentSession) -> Result<stock::Inputs, String> {
        let affected = self.edits.iter().filter(|edit| {
            stock::interested(&edit.edits)
                || self.motions.contains_key(&edit.entry)
                || self.attachments.contains_key(&edit.entry)
        });
        let mut affected = affected.peekable();
        let mut inputs = stock::Inputs::default();
        if affected.peek().is_some() || !self.joint_travel.is_empty() {
            session.preview_project_edits(&self.edits, &self.references, |overlay| {
                for edit in affected {
                    inputs.capture(resolution::resolve_with(&edit.entry, overlay)?);
                }
                for root in travel::affected_roots(session, overlay, &self.joint_travel)? {
                    inputs.capture(root);
                }
                Ok(())
            })?;
        }
        Ok(inputs)
    }

    fn preview(
        &self,
        session: &DocumentSession,
        mounts: &stock::Prepared,
        proof: Option<&cad_proof::Proof>,
        planes: Option<&plane::Prepared>,
    ) -> Result<(ProjectEditPreview, cad_proof::Plan), String> {
        self.preview_with_replacement_settings(session, mounts, proof, planes, None)
    }

    fn preview_prepared(
        &self,
        session: &DocumentSession,
        proof: &PreparedCad,
    ) -> Result<(ProjectEditPreview, cad_proof::Plan), String> {
        self.preview(
            session,
            &proof.geometry.stock,
            Some(&proof.geometry),
            proof.planes.as_ref(),
        )
    }

    fn preview_with_replacement_settings(
        &self,
        session: &DocumentSession,
        mounts: &stock::Prepared,
        proof: Option<&cad_proof::Proof>,
        planes: Option<&plane::Prepared>,
        mut measurements: Option<&mut Vec<component_replacement::DesignMeasurement>>,
    ) -> Result<(ProjectEditPreview, cad_proof::Plan), String> {
        let mut plan = cad_proof::Plan::default();
        let originals = self
            .replacements
            .keys()
            .map(|entry| {
                session
                    .resolve_project_document(entry)
                    .map(|root| (entry, root))
            })
            .collect::<Result<BTreeMap<_, _>, _>>()?;
        let preview = session.preview_project_edits(&self.edits, &self.references, |overlay| {
            if let Some(planes) = planes {
                let current = plane::Inputs::capture(overlay, &self.motions, mounts)?;
                planes.verify(&current)?;
            }
            for (entry, operations) in &self.motions {
                assembly::motion::stage(overlay, entry, operations, &mut plan, mounts, planes)?;
            }
            rigid::stage(overlay, &self.attachments, &mut plan, mounts, proof)?;
            for root in travel::affected_roots(session, overlay, &self.joint_travel)? {
                travel::validate(&root, &self.joint_travel, mounts, &mut plan)?;
            }
            validate(&self.edits, session, overlay, mounts, &mut plan)?;
            for (entry, replacements) in &self.replacements {
                let original = &originals[entry];
                let current = resolution::resolve_with(entry, overlay)?;
                let graph = match mounts.frames(&current)? {
                    Some(frames) => Graph::build_for_exchange_with_mount_frames(&current, frames),
                    None => Graph::build_for_exchange(&current),
                };
                let mut check_software = false;
                for (id, target) in replacements {
                    check_software |= component_replacement::validate(
                        original,
                        &current,
                        &graph,
                        id,
                        target,
                        measurements.as_deref_mut(),
                    )?;
                    plan.retain_replacement_endpoints(original, &current, &graph, id)?;
                }
                let children = replacements.keys().cloned().collect::<Vec<_>>();
                plan.include_replacement(
                    original,
                    &current,
                    &graph,
                    &children,
                    check_software,
                    self.attachments.keys(),
                )?;
            }
            Ok(())
        })?;
        plan.include_edits(session, &preview.session, &self.edits)?;
        Ok((preview, plan))
    }

    fn admit_live(
        &self,
        editor: &mut Editor,
        project: &Project,
        mut preview: ProjectEditPreview,
        current: cad_proof::Plan,
        proof: Option<PreparedCad>,
        live: impl Fn() -> bool,
    ) -> Result<Report, String> {
        let report = Report::new(project, Source::Live, self.dry_run, &preview);
        let visible = report
            .changed
            .then(|| preview.session.resolve())
            .transpose()?;
        let check = || {
            editor.verify_write_owner()?;
            preview.verify_disk()?;
            if let Some(proof) = &proof {
                proof.geometry.verify_current(&current)?;
                if let Some(planes) = &proof.planes {
                    planes.verify_inputs(false)?;
                }
            } else {
                current.verify_sources()?;
            }
            if !live() {
                return Err("The requesting command expired or disconnected.".into());
            }
            Ok(())
        };
        if let Some(visible) = visible {
            Recovery::persist_checked(&preview.session, check)?;
            editor.session = Some(preview.session);
            editor.adopt_resolution(visible);
        } else {
            check()?;
        }
        Ok(report)
    }
}

impl PendingCad {
    pub(in crate::studio_session) fn poll(
        &mut self,
        editor: &mut Editor,
        live: impl Fn() -> bool,
    ) -> Option<Result<Report, String>> {
        let Some(original_owner) = self.owner.upgrade() else {
            return Some(Err(
                "Studio closed the Project during CAD preparation.".into()
            ));
        };
        self.job.poll().map(|prepared| {
            let (intent, proof) = prepared?;
            let session = live_session(editor)?;
            let owner = editor.authoring_lease(session.journal_owner())?;
            if !Arc::ptr_eq(&original_owner, &owner) {
                return Err("Studio closed or replaced the Project during CAD preparation.".into());
            }
            let project = intent.target.current_project()?;
            let (preview, current) = intent.preview_prepared(session, &proof)?;
            intent.admit_live(editor, &project, preview, current, Some(proof), live)
        })
    }
}

impl Inspect {
    pub(in crate::studio_session) fn saved(self) -> Result<Revisions, String> {
        let project = self.target.current_project()?;
        let session = DocumentSession::open(&project.manifest)?;
        self.inspect(&project, &session, Source::Saved)
    }

    pub(in crate::studio_session) fn live(
        self,
        editor: &Editor,
        id: uuid::Uuid,
    ) -> Result<Revisions, String> {
        let project = self.target.current_project()?;
        let session = editor
            .live_authoring_session()
            .filter(|_| !editor.quit && !crate::try_system::owns_session(editor))
            .ok_or("Studio no longer has the Project open.")?;
        let mut report = self.inspect(&project, session, Source::Live)?;
        report.save = project_save::State::capture(editor, id, &project);
        Ok(report)
    }

    fn inspect(
        self,
        project: &Project,
        session: &DocumentSession,
        source: Source,
    ) -> Result<Revisions, String> {
        if session.journal_owner() != directory(project) {
            return Err("The selected Studio session no longer owns this Project.".into());
        }
        if !(1..=MAX_DEFINITIONS).contains(&self.definitions.len()) {
            return Err(format!("Choose 1 to {MAX_DEFINITIONS} owned definitions."));
        }
        let mut seen = BTreeSet::new();
        let mut documents = Vec::with_capacity(self.definitions.len());
        for definition in self.definitions {
            let entry = owned_entry(project, &definition)?;
            if !seen.insert(entry.clone()) {
                return Err(format!("{} appears more than once.", definition.display()));
            }
            let document = session.project_document(&entry)?;
            documents.push(CurrentRevision {
                definition,
                document_revision: super::revision(&document),
            });
        }
        Ok(Revisions {
            project: project.manifest.clone(),
            source,
            documents,
            save: None,
        })
    }
}

fn directory(project: &Project) -> &Path {
    project
        .manifest
        .parent()
        .expect("Project manifest has a parent")
}

fn owned_entry(project: &Project, definition: &Path) -> Result<PathBuf, String> {
    if definition.as_os_str().is_empty()
        || definition
            .components()
            .any(|part| !matches!(part, Component::Normal(_)))
    {
        return Err(format!(
            "Use the declared Project-relative path for {}.",
            definition.display()
        ));
    }
    let entry = directory(project).join(definition);
    if !project.definitions.contains(&entry)
        || !entry
            .canonicalize()
            .is_ok_and(|canonical| canonical == entry)
    {
        return Err(format!(
            "{} is outside the Project's owned definition list.",
            definition.display()
        ));
    }
    Ok(entry)
}

pub(super) fn parse_revision(value: &str) -> Result<SourceDigest, String> {
    super::require_revision(value)?;
    let mut bytes = [0; 32];
    for (index, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&value[index * 2..index * 2 + 2], 16)
            .expect("a checked revision contains hexadecimal ASCII");
    }
    Ok(SourceDigest::from_bytes(bytes))
}

fn revision_conflict(definition: &Path, revision: SourceDigest) -> String {
    format!(
        "revision_conflict: {} changed. Current document revision is {}.",
        definition.display(),
        hex(revision.as_bytes()),
    )
}

fn validate(
    edits: &[ProjectEdits],
    session: &DocumentSession,
    overlay: &Overlay,
    mounts: &stock::Prepared,
    plan: &mut cad_proof::Plan,
) -> Result<(), String> {
    for edit in edits {
        let document = overlay
            .get(&edit.entry)
            .ok_or("A batch definition was not staged.")?;
        super::validate(document).map_err(|error| format!("{}: {error}", edit.entry.display()))?;
        if edit
            .edits
            .iter()
            .any(|edit| matches!(edit, Edit::SetProgram(_)))
        {
            let Definition::Scenario(scenario) = document.definition() else {
                return Err("A test program belongs to a Scenario.".into());
            };
            let program = scenario
                .program
                .as_ref()
                .ok_or("The staged Scenario program is unavailable.")?;
            scenario::require_package(&edit.entry, program)?;
        }
        let semantic = edit.edits.iter().any(|edit| {
            matches!(
                edit,
                Edit::AddInclude(_)
                    | Edit::SetMount(_)
                    | Edit::SetMountExport(_)
                    | Edit::AddBehavior { .. }
                    | Edit::SetConnection(_)
                    | Edit::SetButtonContactMapping { .. }
                    | Edit::SetWire(_)
                    | Edit::AddControllerExport(_)
                    | Edit::SetSystemHost(_)
                    | Edit::SetProgram(_)
                    | Edit::AddScenarioConnection(_)
                    | Edit::SetTemplate(_)
            )
        });
        let linked = stock::interested(&edit.edits);
        let local_joint = edit
            .edits
            .iter()
            .any(|edit| matches!(edit, Edit::AddJoint(_)));
        let subject = match document.definition() {
            Definition::Scenario(scenario) => scenario.local_system.as_ref().filter(|subject| {
                edit.edits.iter().any(|edit| {
                    matches!(edit, Edit::ReplaceInclude(include) if include.id == subject.id)
                })
            }),
            _ => None,
        };
        if semantic || linked || subject.is_some() {
            let root = resolution::resolve_with(&edit.entry, overlay)?;
            if semantic || subject.is_some() {
                root.require_valid()?;
            }
            if linked {
                let previous = stock::needs_shared_cad_baseline(&edit.edits)
                    .then(|| session.project_document(&edit.entry))
                    .transpose()?;
                if mounts.validate(&root, &edit.edits, previous.as_deref())? {
                    plan.include_stock_mounts(&root)?;
                }
            }
            if local_joint {
                assembly::authoring_graph(&root, mounts)?;
            }
            if let Some(subject) = subject
                && let crate::source::Placement::Fixed(anchor) = &subject.placement
            {
                let system = scenario::fixed_subject(
                    &root,
                    subject,
                    anchor,
                    overlay,
                    mounts.frames(&root)?,
                )?;
                plan.include_motion(&system)?;
            }
        }
    }
    Ok(())
}

impl Report {
    fn new(project: &Project, source: Source, dry_run: bool, preview: &ProjectEditPreview) -> Self {
        let documents = preview
            .documents
            .iter()
            .map(|document| DefinitionRevision {
                definition: document
                    .entry
                    .strip_prefix(directory(project))
                    .expect("prepared definition belongs to the Project")
                    .to_path_buf(),
                current_revision: hex(document.current.as_bytes()),
                candidate_revision: hex(document.candidate.as_bytes()),
                would_change: document.current != document.candidate,
            })
            .collect::<Vec<_>>();
        Self {
            project: project.manifest.clone(),
            source,
            dry_run,
            changed: !dry_run && documents.iter().any(|document| document.would_change),
            documents,
            save: None,
        }
    }

    pub(in crate::studio_session) fn with_save(mut self, editor: &Editor, id: uuid::Uuid) -> Self {
        if !self.dry_run
            && let Ok(project) = Project::open(&self.project)
        {
            self.save = project_save::State::capture(editor, id, &project);
        }
        self
    }
}

pub(in crate::studio_session) fn apply_saved(
    request: Request,
    ensure_closed: impl FnOnce(&Path) -> Result<(), String>,
    cancel: &AtomicBool,
) -> Result<Report, String> {
    let project = request.target.current_project()?;
    let lease = (!request.dry_run)
        .then(|| super::super::acquire_saved_write(directory(&project)))
        .transpose()?;
    let session = DocumentSession::open(&project.manifest)?;
    if let Some(lease) = &lease
        && lease.owner() != session.journal_owner()
    {
        return Err("The saved Project changed write owner. Inspect it before retrying.".into());
    }
    check_saved_state(&session)?;
    let intent = request.intent(&project, &session)?;
    let inputs = intent.mount_inputs(&session)?;
    let needs_mounts = !inputs.is_empty();
    let mounts = inputs.prepare(cancel)?;
    let planes = intent.prepare_planes(&session, &mounts, cancel)?;
    let (preview, plan) = intent.preview(&session, &mounts, None, planes.as_ref())?;
    let (mut preview, current, proof) = if !needs_mounts && planes.is_none() && plan.is_empty() {
        (preview, plan, None)
    } else {
        drop(preview);
        let proof = intent.prepare_proof(&session, plan, mounts, planes, cancel)?;
        let (preview, current) = intent.preview_prepared(&session, &proof)?;
        (preview, current, Some(proof))
    };
    let check_exact = || {
        if cancel.load(Ordering::Acquire) {
            return Err("Project edit cancelled.".into());
        }
        if let Some(proof) = &proof {
            proof.geometry.verify(&current)?;
            if let Some(planes) = &proof.planes {
                planes.verify_inputs(true)?;
            }
        } else {
            current.verify_sources()?;
        }
        Ok(())
    };
    let report = Report::new(&project, Source::Saved, intent.dry_run, &preview);
    if report.changed {
        let lease = lease
            .as_ref()
            .expect("a saved mutation holds its write owner");
        preview.save(|owner| {
            lease.verify_current()?;
            ensure_closed(owner)?;
            if Recovery::load(session.recovery_key())?.is_some() {
                return Err(
                    "Studio has a Project recovery draft. Resolve it before applying the batch."
                        .into(),
                );
            }
            check_exact()
        })?;
    } else {
        ensure_closed(directory(&project))?;
        check_saved_state(&session)?;
        preview.verify_disk()?;
        check_exact()?;
    }
    Ok(report)
}

fn check_saved_state(session: &DocumentSession) -> Result<(), String> {
    if Recovery::load(session.recovery_key())?.is_some() || session.has_pending_save() {
        return Err(
            "Resolve the pending Project recovery or save in Studio before applying a batch."
                .into(),
        );
    }
    Ok(())
}

pub(in crate::studio_session) fn live_session(editor: &Editor) -> Result<&DocumentSession, String> {
    editor.require_no_design_draft()?;
    if editor.quit
        || crate::ui::modal::task_owns_input(editor)
        || editor.edit_in_progress()
        || editor.has_editor_draft()
        || editor.recovery.is_some()
        || crate::scenario_ui::visual_active(editor)
        || crate::try_system::owns_session(editor)
    {
        return Err("Finish the current Studio task or return to source editing.".into());
    }
    editor.verify_write_owner()?;
    editor
        .session
        .as_ref()
        .ok_or_else(|| "Studio no longer has the Project open.".into())
}

pub(in crate::studio_session) fn start_live(
    editor: &mut Editor,
    request: Request,
    live: impl Fn() -> bool,
) -> Result<Live, String> {
    let session = live_session(editor)?;
    let project = request.target.current_project()?;
    let intent = request.intent(&project, session)?;
    let inputs = intent.mount_inputs(session)?;
    if !inputs.is_empty() || intent.uses_planes() {
        let owner = Arc::downgrade(&editor.authoring_lease(session.journal_owner())?);
        let snapshot = session.clone();
        let job = Job::spawn(move |cancel| {
            let mounts = inputs.prepare(&cancel)?;
            let planes = intent.prepare_planes(&snapshot, &mounts, &cancel)?;
            let (_, plan) = intent.preview(&snapshot, &mounts, None, planes.as_ref())?;
            let proof = intent.prepare_proof(&snapshot, plan, mounts, planes, &cancel)?;
            Ok((intent, proof))
        });
        return Ok(Live::Preparing(PendingCad { owner, job }));
    }
    let mounts = stock::Prepared::default();
    let (preview, plan) = intent.preview(session, &mounts, None, None)?;
    if plan.is_empty() {
        return intent
            .admit_live(editor, &project, preview, plan, None, live)
            .map(Live::Applied);
    }
    let owner = Arc::downgrade(&editor.authoring_lease(session.journal_owner())?);
    let snapshot = session.clone();
    let job = Job::spawn(move |cancel| {
        let proof = intent.prepare_proof(&snapshot, plan, mounts, None, &cancel)?;
        Ok((intent, proof))
    });
    Ok(Live::Preparing(PendingCad { owner, job }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    use serde_json::json;

    #[test]
    fn live_first_system_geometry_frames_once_and_later_edits_keep_the_camera() {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path();
        for (path, xml) in [
            (
                "project.xml",
                r#"<project schema="1" uid="uid://lsbwihbo4zfwxfmwrbdv7d2a3a" name="Bench" entry="system.xml"><definition path="system.xml"/><definition path="motor.xml"/></project>"#,
            ),
            (
                "system.xml",
                r#"<system schema="1" uid="uid://5xznrh2synb5jnc4vguhojdpha"/>"#,
            ),
            (
                "motor.xml",
                r#"<component schema="1" uid="uid://pu77rhstifbcjlqe34qmp6x7ki"><solid id="can" geometry="cylinder" radius="0.014" length="0.038"/><primary body="can"/></component>"#,
            ),
        ] {
            fs::write(root.join(path), xml).unwrap();
        }
        let project = Project::open(root).unwrap();
        let mut editor = Editor::testing(DocumentSession::open(root.join("system.xml")).unwrap());
        let original_view = editor.view.clone();
        let request = |editor: &Editor, edit, dry_run| Request {
            target: Target::new(&project),
            dry_run,
            group: serde_json::from_value(json!({"documents":[{
                "definition":"system.xml",
                "if_revision":hex(editor.document().unwrap().digest().as_bytes()),
                "edits":[edit]
            }]}))
            .unwrap(),
        };
        let placement = json!({
            "op":"place_component", "id":"motor", "component":"motor.xml",
            "position_m":[0., 0., 0.02], "rotation_xyzw":[0., 0., 0., 1.]
        });
        for dry_run in [true, false] {
            let edit = request(&editor, placement.clone(), dry_run);
            assert!(matches!(
                start_live(&mut editor, edit, || true).unwrap(),
                Live::Applied(_)
            ));
            if dry_run {
                assert!(editor.view == original_view);
            }
        }
        assert_eq!(editor.graph.as_ref().unwrap().bodies.len(), 1);
        assert!(editor.view.distance < original_view.distance / 10.);
        editor.view.yaw += 0.4;
        let adjusted = editor.view.clone();
        let edit = request(
            &editor,
            json!({"op":"rename_definition","name":"Drive test"}),
            false,
        );
        assert!(matches!(
            start_live(&mut editor, edit, || true).unwrap(),
            Live::Applied(_)
        ));
        assert!(editor.view == adjusted);
    }

    #[test]
    fn scenario_subject_placement_edits_only_the_owned_include_and_undoes_live() {
        let scratch = tempfile::tempdir().unwrap();
        let project = scratch.path().join("project");
        let watcher = scratch.path().join("watcher");
        fs::create_dir(&project).unwrap();
        fs::create_dir(&watcher).unwrap();
        let files = [
            (
                project.join("project.xml"),
                r#"<project schema="1" uid="uid://lsbwihbo4zfwxfmwrbdv7d2a3a" name="Test" entry="scenario.xml"><definition path="scenario.xml"/><definition path="system.xml"/><definition path="world.scene.xml"/></project>"#,
            ),
            (
                project.join("scenario.xml"),
                r#"<scenario schema="1" uid="uid://e24oilna5jgsnehyyw4ec2bohq"><template path="world.scene.xml" uid="uid://kkv4gjljanbergym2rla62aj6q"/><!-- keep the companion Scene --><include id="subject" path="system.xml" ownership="owned" uid="uid://5xznrh2synb5jnc4vguhojdpha" label="Tested mechanism"/></scenario>"#,
            ),
            (
                project.join("system.xml"),
                r#"<system schema="1" uid="uid://5xznrh2synb5jnc4vguhojdpha"><include id="base" path="base.xml" ownership="owned"/><primary child="base"/></system>"#,
            ),
            (
                project.join("base.xml"),
                r#"<component schema="1" uid="uid://pu77rhstifbcjlqe34qmp6x7ki"><solid id="body" geometry="box" size="0.1 0.1 0.1"/><primary body="body"/></component>"#,
            ),
            (
                project.join("world.scene.xml"),
                r#"<scene schema="1" uid="uid://kkv4gjljanbergym2rla62aj6q"><include id="witness" path="../watcher/project.xml" ownership="external" uid="uid://4uvsebwpbfhejlkzpgwmyioova" position="1 0 0"/></scene>"#,
            ),
            (
                watcher.join("project.xml"),
                r#"<project schema="1" uid="uid://ketrr25qtfjsferqku6zegdtha" name="Independent" entry="system.xml"><definition path="system.xml"/></project>"#,
            ),
            (
                watcher.join("system.xml"),
                r#"<system schema="1" uid="uid://4uvsebwpbfhejlkzpgwmyioova"/>"#,
            ),
        ];
        for (path, source) in &files {
            fs::write(path, source).unwrap();
        }
        let root = project.join("scenario.xml").canonicalize().unwrap();
        let project = Project::open(project).unwrap();
        let mut editor = Editor::testing(DocumentSession::open(&root).unwrap());
        let original = editor.document().unwrap();
        editor.resolved.as_ref().unwrap().require_valid().unwrap();
        let request = |editor: &Editor, id, placement| Request {
            target: Target::new(&project),
            dry_run: false,
            group: serde_json::from_value(json!({
                "documents": [{
                    "definition": "scenario.xml",
                    "if_revision": hex(editor.document().unwrap().digest().as_bytes()),
                    "edits": [{
                        "op": "set_scenario_subject_placement",
                        "id": id,
                        "position_m": [0., 0., 0.05],
                        "rotation_xyzw": [0., 0., 0., 1.],
                        "placement": placement,
                    }],
                }],
            }))
            .unwrap(),
        };
        let external = request(&editor, "witness", "fixed_primary");
        let rejection = start_live(&mut editor, external, || true).err().unwrap();
        assert!(rejection.contains("not the Scenario's owned System occurrence"));
        assert!(!editor.session.as_ref().unwrap().has_undo());

        let fixed = request(&editor, "subject", "fixed_primary");
        let Live::Applied(report) = start_live(&mut editor, fixed, || true).unwrap() else {
            panic!("An analytic subject has no deferred geometry proof.")
        };
        assert!(report.changed);
        assert_eq!(report.documents.len(), 1);
        let document = editor.document().unwrap();
        let Definition::Scenario(scenario) = document.definition() else {
            panic!("Expected a Scenario.")
        };
        let subject = scenario.local_system.as_ref().unwrap();
        assert_eq!(subject.pose.position, [0., 0., 0.05]);
        assert_eq!(subject.label.as_deref(), Some("Tested mechanism"));
        assert!(matches!(
            &subject.placement,
            crate::source::Placement::Fixed(crate::source::Anchor {
                endpoint: crate::source::AnchorTarget::Primary,
                ..
            })
        ));
        assert!(
            document
                .write()
                .contains("<!-- keep the companion Scene -->")
        );

        let free = request(&editor, "subject", "free");
        assert!(matches!(
            start_live(&mut editor, free, || true).unwrap(),
            Live::Applied(_)
        ));
        assert!(!editor.document().unwrap().write().contains("<anchor "));
        let session = editor.session.as_mut().unwrap();
        assert!(session.undo().unwrap());
        assert_eq!(
            session.project_document(&root).unwrap().digest(),
            document.digest()
        );
        assert!(session.undo().unwrap());
        assert_eq!(
            session.project_document(&root).unwrap().digest(),
            original.digest()
        );
        assert!(!session.has_undo());
        for (path, source) in &files {
            assert_eq!(fs::read_to_string(path).unwrap(), *source);
        }
    }
}
