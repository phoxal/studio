//! Revision-checked authoring operations for live and saved documents.
pub(super) mod appearance;
mod assembly;
pub(super) mod behavior;
pub(super) mod cad;
mod cad_proof;
mod host;
pub(super) mod project_batch;
mod scenario;

use phoxal::model::identity::ObjectId;
use schemars::{JsonSchema, Schema, generate::SchemaSettings};
use serde::{Deserialize, Serialize};
use std::{
    fmt,
    path::{Path, PathBuf},
};

use super::{Session, hex};
use crate::{
    app::Editor,
    documents::DocumentSession,
    source::{
        Definition, Edit, Kind, Placement, Pose, SelfCollision, SolverQuality, SourceDocument,
    },
};

pub(super) const MAX_INPUT_BYTES: usize = 8 * 1024;
const MAX_EDITS: usize = 32;

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Batch {
    #[schemars(length(min = 1, max = MAX_EDITS))]
    edits: Vec<Change>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Change {
    RenameDefinition {
        name: String,
    },
    RenameSolid {
        id: String,
        name: String,
    },
    SetSolidAppearance {
        /// Local Solid ID in the owning Component.
        id: String,
        appearance: appearance::Appearance,
    },
    /// Set how the containing Component or System handles collisions between its own bodies.
    SetSelfCollision {
        policy: CollisionPolicy,
    },
    /// Set the Scene solver and physics step, preserving the rest of the environment.
    SetScenePhysics {
        solver: SceneSolver,
        /// Physics step in nanoseconds, from 100,000 through 100,000,000.
        step_ns: u64,
    },
    MoveSceneOccurrence {
        id: String,
        /// Absolute position in metres.
        position_m: [f64; 3],
        /// Orientation as a unit quaternion in XYZW order.
        rotation_xyzw: [f64; 4],
    },
    SetBehaviorSetting {
        occurrence: String,
        setting: String,
        value: serde_json::Value,
    },
    BindBehaviorSetting {
        occurrence: String,
        setting: String,
        source: behavior::Binding,
    },
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum CollisionPolicy {
    /// Use the authored Joint, attachment and explicit contact rules.
    Authored,
    /// Disable ordinary internal collisions while preserving designated contact pairs.
    Off,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum SceneSolver {
    Standard,
    High,
}

pub(super) fn schema(grouped: bool) -> Schema {
    let generator = SchemaSettings::draft2020_12().into_generator();
    if grouped {
        generator.into_root_schema_for::<project_batch::Group>()
    } else {
        generator.into_root_schema_for::<Batch>()
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Request {
    pub(super) entry: PathBuf,
    pub(super) expected_revision: String,
    pub(super) batch: Batch,
}

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Applied {
    session: Session,
    changed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    preview: Option<Preview>,
    #[serde(skip_serializing_if = "Option::is_none")]
    warning: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Rejected {
    code: String,
    message: String,
    current_revision: Option<String>,
}

impl Rejected {
    fn new(code: &str, message: impl Into<String>) -> Self {
        Self {
            code: code.to_owned(),
            message: message.into(),
            current_revision: None,
        }
    }
}

impl fmt::Display for Rejected {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "{}: {}", self.code, self.message)?;
        if let Some(revision) = &self.current_revision {
            write!(out, " Current document revision is {revision}.")?;
        }
        Ok(())
    }
}

pub(super) type Outcome = Result<Applied, Rejected>;

#[derive(Serialize)]
pub(super) struct SavedDocument {
    source: &'static str,
    entry: PathBuf,
    project: PathBuf,
    package: PathBuf,
    name: String,
    definition_uid: Option<String>,
    definition_version: String,
    document_revision: String,
    recovery_pending: bool,
    save_pending: bool,
}

impl SavedDocument {
    fn read(session: &DocumentSession) -> Result<Self, String> {
        let document = session.root();
        Ok(Self {
            source: "saved",
            entry: session.entry.clone(),
            project: phoxal_tooling::project::directory(&session.entry)
                .unwrap_or(&session.package)
                .to_path_buf(),
            package: session.package.clone(),
            name: document.header().name.clone(),
            definition_uid: document.header().uid.as_ref().map(ToString::to_string),
            definition_version: document.header().version.to_string(),
            document_revision: revision(document),
            recovery_pending: crate::state::Recovery::load(session.recovery_key())?.is_some(),
            save_pending: session.has_pending_save(),
        })
    }
}

#[derive(Serialize)]
pub(super) struct SavedEdit {
    changed: bool,
    document: SavedDocument,
    #[serde(skip_serializing_if = "Option::is_none")]
    preview: Option<Preview>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Preview {
    would_change: bool,
    candidate_revision: String,
}

impl Preview {
    fn new(current: &str, next: &SourceDocument) -> Self {
        let candidate_revision = revision(next);
        Self {
            would_change: current != candidate_revision,
            candidate_revision,
        }
    }
}

pub(super) fn inspect_saved(entry: &Path) -> Result<SavedDocument, String> {
    SavedDocument::read(&DocumentSession::open(entry)?)
}

pub(super) fn apply_saved(
    request: Request,
    dry_run: bool,
    ensure_closed: impl FnOnce(&Path) -> Result<(), String>,
) -> Result<SavedEdit, String> {
    let lease = (!dry_run)
        .then(|| super::acquire_saved_entry_write(&request.entry))
        .transpose()?;
    let mut session = DocumentSession::open(&request.entry)?;
    if let Some(lease) = &lease
        && lease.owner() != session.journal_owner()
    {
        return Err("The saved definition changed write owner. Inspect it before retrying.".into());
    }
    let mut document = SavedDocument::read(&session)?;
    check_saved_state(&document)?;
    let edits = checked_edits(&session, request.batch, &request.expected_revision)
        .map_err(|rejected| rejected.to_string())?;
    if dry_run {
        let candidate = session.preview_checked(&request.entry, &edits, validate)?;
        ensure_closed(session.journal_owner())?;
        check_saved_state(&SavedDocument::read(&session)?)?;
        let current = crate::resolution::read_source(&request.entry)?;
        check_revision(&document.document_revision, revision(&current))
            .map_err(|rejected| rejected.to_string())?;
        return Ok(SavedEdit {
            changed: false,
            preview: Some(Preview::new(&document.document_revision, &candidate)),
            document,
        });
    }
    session.apply_checked(&request.entry, &edits, validate)?;
    let changed = document.document_revision != revision(session.root());
    if changed {
        ensure_closed(session.journal_owner())?;
        // A late recovery draft belongs to Studio, even if its owner has just closed.
        check_saved_state(&SavedDocument::read(&session)?)?;
        let lease = lease
            .as_ref()
            .expect("a saved mutation holds its write owner");
        let recovery = session.recovery_key().to_owned();
        session.save_with_new_files_checked(Vec::new(), || {
            lease.verify_current()?;
            if crate::state::Recovery::load(&recovery)?.is_some() {
                return Err(
                    "Studio has a recovery draft. Resolve it before editing saved source.".into(),
                );
            }
            Ok(())
        })?;
        document.name = session.root().header().name.clone();
        document.document_revision = revision(session.root());
    }
    Ok(SavedEdit {
        changed,
        document,
        preview: None,
    })
}

fn check_saved_state(document: &SavedDocument) -> Result<(), String> {
    if document.recovery_pending {
        return Err("Studio has a recovery draft for this package. Resolve it in Studio before editing the saved source.".into());
    }
    if document.save_pending {
        return Err("This package has an active or unfinished save. Resolve it before editing the saved source.".into());
    }
    Ok(())
}

fn revision(document: &SourceDocument) -> String {
    hex(document.digest().as_bytes())
}

fn checked_edits(
    session: &DocumentSession,
    batch: Batch,
    expected_revision: &str,
) -> Result<Vec<Edit>, Rejected> {
    check_revision(expected_revision, revision(session.root()))?;
    let root = &session.files()[&session.entry];
    if !root.editable {
        return Err(Rejected::new(
            "read_only",
            "The selected root is read-only.",
        ));
    }
    batch
        .into_edits(&root.document)
        .map_err(|error| Rejected::new("invalid_edit", error))
}

fn check_revision(expected: &str, current: String) -> Result<(), Rejected> {
    require_revision(expected).map_err(|error| Rejected::new("invalid_revision", error))?;
    if !expected.eq_ignore_ascii_case(&current) {
        return Err(Rejected {
            code: "revision_conflict".into(),
            message: "The document changed. Inspect the current document before retrying.".into(),
            current_revision: Some(current),
        });
    }
    Ok(())
}

fn validate(document: &SourceDocument) -> Result<(), String> {
    document
        .issues()
        .first()
        .map_or(Ok(()), |issue| Err(issue.diagnostic.to_string()))
}

impl Batch {
    pub(super) fn require_size(&self) -> Result<(), String> {
        if (1..=MAX_EDITS).contains(&self.edits.len()) {
            Ok(())
        } else {
            Err(format!(
                "Provide between 1 and {MAX_EDITS} edits in one batch"
            ))
        }
    }

    fn into_edits(self, document: &SourceDocument) -> Result<Vec<Edit>, String> {
        self.require_size()?;
        self.edits
            .into_iter()
            .enumerate()
            .map(|(index, change)| {
                change
                    .into_edit(document)
                    .map_err(|error| format!("Edit {}: {error}", index + 1))
            })
            .collect()
    }
}

impl Change {
    fn into_edit(self, document: &SourceDocument) -> Result<Edit, String> {
        match self {
            Self::RenameDefinition { name } => Ok(Edit::RenameRoot(name_for_edit(name)?)),
            Self::RenameSolid { id, name } => {
                let id = ObjectId::new(&id).map_err(|error| error.to_string())?;
                if !matches!(document.definition(), Definition::Assembly(assembly) if assembly.solids.iter().any(|solid| solid.id == id))
                {
                    return Err(format!(
                        "The root document has no local Solid with ID '{id}'"
                    ));
                }
                Ok(Edit::Rename {
                    id,
                    label: name_for_edit(name)?,
                })
            }
            Self::SetSolidAppearance { id, appearance } => Ok(Edit::SetSolidAppearance {
                id: ObjectId::new(id).map_err(|error| error.to_string())?,
                appearance: appearance.into(),
            }),
            Self::SetSelfCollision { policy } => Ok(Edit::SetSelfCollision(match policy {
                CollisionPolicy::Authored => SelfCollision::Authored,
                CollisionPolicy::Off => SelfCollision::Off,
            })),
            Self::SetScenePhysics { solver, step_ns } => {
                let Definition::Scene(scene) = document.definition() else {
                    return Err("Choose the Scene that owns the solver and physics step.".into());
                };
                let mut environment = scene.environment.clone();
                environment.solver = match solver {
                    SceneSolver::Standard => SolverQuality::Standard,
                    SceneSolver::High => SolverQuality::High,
                };
                environment.step_ns = step_ns;
                Ok(Edit::SetEnvironment(environment))
            }
            Self::MoveSceneOccurrence {
                id,
                position_m,
                rotation_xyzw,
            } => {
                let id = ObjectId::new(&id).map_err(|error| error.to_string())?;
                if document.kind() != Kind::Scene {
                    return Err("Moving an occurrence requires the open root to be a Scene".into());
                }
                let occurrence = document
                    .definition()
                    .children()
                    .iter()
                    .find(|occurrence| occurrence.id.as_str() == id.as_str())
                    .ok_or_else(|| format!("The Scene has no occurrence with ID '{id}'"))?;
                if !matches!(occurrence.placement, Placement::Free) {
                    return Err(format!(
                        "Occurrence '{id}' has a fixed anchor. Edit its attachment in Studio."
                    ));
                }
                Ok(Edit::SetPose {
                    id,
                    pose: Pose {
                        position: position_m,
                        rotation: rotation_xyzw,
                    },
                })
            }
            Self::SetBehaviorSetting {
                occurrence,
                setting,
                value,
            } => behavior::setting_edit(
                document,
                &occurrence,
                setting,
                behavior::SettingValue::Literal(value),
            ),
            Self::BindBehaviorSetting {
                occurrence,
                setting,
                source,
            } => behavior::setting_edit(
                document,
                &occurrence,
                setting,
                behavior::SettingValue::Design(source),
            ),
        }
    }
}

fn name_for_edit(name: String) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() || name.chars().any(char::is_control) {
        return Err("Enter a nonempty name without control characters".into());
    }
    Ok(name.to_owned())
}

pub(super) fn require_revision(value: &str) -> Result<(), String> {
    if value.len() != 64 || !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("Use the document_revision value reported by studio inspect".into());
    }
    Ok(())
}

pub(super) fn apply(
    editor: &mut Editor,
    session: Option<Session>,
    request: Request,
    dry_run: bool,
    live: impl Fn() -> bool,
) -> Outcome {
    let mut session = session
        .filter(|session| session.entry == request.entry)
        .ok_or_else(|| {
            Rejected::new(
                "session_changed",
                "The selected root is no longer open in Studio.",
            )
        })?;
    editor
        .require_no_design_draft()
        .map_err(|error| Rejected::new("editor_busy", error))?;
    if crate::ui::modal::task_owns_input(editor)
        || editor.edit_in_progress()
        || editor.has_editor_draft()
        || crate::scenario_ui::visual_active(editor)
    {
        return Err(Rejected::new(
            "editor_busy",
            "Finish the current Studio task or return to source editing.",
        ));
    }
    editor
        .verify_write_owner()
        .map_err(|error| Rejected::new("write_owner_changed", error))?;
    let documents = editor
        .session
        .as_ref()
        .expect("The external session was resolved above");
    let edits = checked_edits(documents, request.batch, &request.expected_revision)?;
    let root = &documents.files()[&request.entry];
    let read_disk = || crate::file_io::read(&request.entry, crate::format::MAX_BYTES);
    let disk = read_disk().map_err(|error| Rejected::new("disk_conflict", error.to_string()))?;
    if root.conflict.is_some() || root.baseline_source().map(str::as_bytes) != Some(disk.as_slice())
    {
        return Err(Rejected::new(
            "disk_conflict",
            "The root file changed on disk. Resolve its revision in Studio.",
        ));
    }
    let validate_current = |next: &SourceDocument| {
        validate(next)?;
        if read_disk().map_err(|error| error.to_string())? != disk {
            return Err(
                "The root file changed on disk during the edit. Review its revision in Studio."
                    .into(),
            );
        }
        if !live() {
            return Err("The requesting command expired or disconnected".into());
        }
        Ok(())
    };
    if dry_run {
        let candidate = documents
            .preview_checked(&request.entry, &edits, validate_current)
            .map_err(|error| Rejected::new("edit_rejected", error))?;
        return Ok(Applied {
            preview: Some(Preview::new(&session.document_revision, &candidate)),
            session,
            changed: false,
            warning: None,
        });
    }
    let warning = editor
        .apply_to_checked(&request.entry, &edits, validate_current)
        .map_err(|error| Rejected::new("edit_rejected", error))?;
    // The batch may already be committed even if Studio could not persist its recovery data.
    let current = editor
        .session
        .as_ref()
        .expect("Applying an authoring edit keeps its document owner");
    let current_document = current.root();
    let revision = revision(current_document);
    let changed = session.document_revision != revision;
    session.name = current_document.header().name.clone();
    session.document_revision = revision;
    session.dirty = editor.dirty();
    Ok(Applied {
        session,
        changed,
        preview: None,
        warning,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use uuid::Uuid;

    const SCENE: &str = r#"<scene schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae" name="Original">
        <include id="part" ownership="owned" path="part.xml" placement="free"/>
    </scene>"#;

    fn open(root: &Path) -> Editor {
        std::fs::write(root.join("part.xml"), r#"<component schema="1" uid="uid://5xznrh2synb5jnc4vguhojdpha" name="Part"><solid id="body" geometry="box" size="0.1 0.1 0.1"/><primary body="body"/></component>"#).unwrap();
        let scene = root.join("scene.xml");
        std::fs::write(&scene, SCENE).unwrap();
        Editor::testing(crate::documents::DocumentSession::open(scene).unwrap())
    }

    fn batch(session: &Session, quaternion_w: f64) -> Request {
        Request {
            entry: session.entry.clone(),
            expected_revision: session.document_revision.clone(),
            batch: Batch {
                edits: vec![
                    Change::RenameDefinition {
                        name: "Updated".into(),
                    },
                    Change::MoveSceneOccurrence {
                        id: "part".into(),
                        position_m: [0.1, 0.2, 0.3],
                        rotation_xyzw: [0., 0., 0., quaternion_w],
                    },
                ],
            },
        }
    }

    #[test]
    fn rejects_invalid_and_cancelled_batches_then_applies_one_undo_action() {
        let directory = tempfile::tempdir().unwrap();
        let mut editor = open(directory.path());
        let id = Uuid::new_v4();
        let before = Session::from_editor(id, &editor).unwrap();
        let invalid = batch(&before, 2.);
        let rejection = apply(&mut editor, Some(before), invalid, false, || true).unwrap_err();
        assert!(rejection.message.contains("expected unit quaternion"));
        let before = Session::from_editor(id, &editor).unwrap();
        assert_eq!(before.name, "Original");
        let cancelled = batch(&before, 1.);
        let rejection = apply(&mut editor, Some(before), cancelled, false, || false).unwrap_err();
        assert!(rejection.message.contains("expired or disconnected"));
        assert!(!editor.session.as_mut().unwrap().undo().unwrap());

        let before = Session::from_editor(id, &editor).unwrap();
        let request = batch(&before, 1.);
        let stale = batch(&before, 1.);
        let preview = apply(
            &mut editor,
            Some(before.clone()),
            batch(&before, 1.),
            true,
            || true,
        )
        .unwrap();
        let proposed = preview.preview.unwrap();
        assert!(proposed.would_change);
        assert!(!preview.changed && !preview.session.dirty);
        assert_eq!(preview.session.document_revision, before.document_revision);
        assert!(!editor.session.as_ref().unwrap().has_undo());
        let output = apply(&mut editor, Some(before), request, false, || true).unwrap();
        assert!(output.changed && output.session.dirty);
        assert_eq!(
            output.session.document_revision,
            proposed.candidate_revision
        );
        assert!(output.warning.is_none(), "{:?}", output.warning);
        let session = editor.session.as_ref().unwrap();
        assert_eq!(
            session.root().definition().children()[0].pose.position,
            [0.1, 0.2, 0.3]
        );
        assert_eq!(std::fs::read_to_string(&session.entry).unwrap(), SCENE);
        let after = Session::from_editor(id, &editor).unwrap();
        let rejection = apply(&mut editor, Some(after), stale, false, || true).unwrap_err();
        assert_eq!(rejection.code, "revision_conflict");
        assert_eq!(
            rejection.current_revision.as_deref(),
            Some(output.session.document_revision.as_str())
        );
        let session = editor.session.as_mut().unwrap();
        assert!(session.undo().unwrap());
        assert_eq!(session.root().source(), SCENE);
        assert!(!session.undo().unwrap());
    }

    #[test]
    fn rejects_a_disk_change_even_if_the_live_revision_has_not_refreshed() {
        let directory = tempfile::tempdir().unwrap();
        let mut editor = open(directory.path());
        let session = Session::from_editor(Uuid::new_v4(), &editor).unwrap();
        let request = batch(&session, 1.);
        let changed_on_disk = SCENE.replace("Original", "External edit");
        std::fs::write(&session.entry, &changed_on_disk).unwrap();
        let rejection = apply(&mut editor, Some(session), request, false, || true).unwrap_err();
        assert_eq!(rejection.code, "disk_conflict");
        let session = editor.session.as_ref().unwrap();
        assert_eq!(session.root().source(), SCENE);
        assert_eq!(
            std::fs::read_to_string(&session.entry).unwrap(),
            changed_on_disk
        );
    }
}
