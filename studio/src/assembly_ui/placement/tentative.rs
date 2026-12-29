//! Place an existing Component or Scene participant before changing its owning source.

use super::{candidate::Candidate, verify_reference, verify_target};
use crate::{
    app::Editor,
    assembly::{self, Graph},
    assembly_ui::{MountMarkers, ReferenceReview, reference_edits},
    assets,
    construction::{self, Fields},
    documents::DocumentSession,
    preparation::Job,
    resolution::{self, ResolvedRoot},
    source::{
        Attachment, AttachmentMethod, Definition, Edit, Endpoint, Include, Kind, Pose, Reference,
        SourceDocument,
    },
    ui::{theme, widgets},
};
use bevy::math::{DQuat, DVec3};
use bevy_egui::egui;
use phoxal::model::identity::{InstanceId, ObjectId, SourceDigest};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::SystemTime,
};

pub(in crate::assembly_ui) struct Draft {
    form: ReferenceReview,
    scene: bool,
    boundary: Boundary,
    fields: Fields,
    preparation: Option<Job<Stage>>,
    stage: Option<Stage>,
    tool: PlacementTool,
    connect: bool,
    independent: bool,
    framing: Option<(crate::camera::View, crate::camera::View)>,
    fixed: Option<usize>,
    moving: Option<usize>,
    attachment: Option<Attachment>,
    unaligned_pose: Option<Pose>,
    confirmation: Option<Job<Confirmation>>,
    error: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum PlacementTool {
    Move,
    Rotate,
}

#[derive(Clone)]
struct Boundary {
    source: PathBuf,
    entry: PathBuf,
    owner: Arc<SourceDocument>,
    owner_revision: SourceDigest,
    scope: Vec<InstanceId>,
    child: InstanceId,
    target: PathBuf,
    target_revision: SourceDigest,
}

struct Stage {
    root: ResolvedRoot,
    candidate: Candidate,
    graph: Graph,
    choices: Vec<(String, Endpoint)>,
    geometry_bindings: BTreeMap<PathBuf, PathBuf>,
}

struct StagedSource {
    root: ResolvedRoot,
    edits: Vec<Edit>,
    digest: SourceDigest,
    disk: BTreeMap<PathBuf, SourceDigest>,
}

struct Confirmation {
    edits: Vec<Edit>,
    digest: SourceDigest,
    inputs: Vec<(PathBuf, Stamp)>,
    dependencies: Vec<(PathBuf, SourceDigest)>,
    geometry_bindings: BTreeMap<PathBuf, PathBuf>,
}

impl Boundary {
    fn current(&self, editor: &Editor) -> bool {
        editor.editable()
            && editor.active.as_ref() == Some(&self.source)
            && editor.occurrence == self.scope
            && editor
                .session
                .as_ref()
                .is_some_and(|session| session.entry == self.entry)
            && editor
                .document()
                .is_some_and(|doc| Arc::ptr_eq(&doc, &self.owner))
    }

    fn resolve(
        &self,
        mut session: DocumentSession,
        include: Include,
        attachment: Option<Attachment>,
    ) -> Result<StagedSource, String> {
        verify_target(&self.target, self.target_revision)?;
        let fresh = session.resolve()?;
        let owner = fresh
            .definitions
            .get(&self.source)
            .filter(|owner| owner.document.digest() == self.owner_revision)
            .ok_or("The destination changed. Cancel and choose the source again.")?;
        if let Some(conflict) = session
            .files()
            .get(&self.source)
            .and_then(|state| state.conflict.as_ref())
        {
            return Err(conflict.clone());
        }
        let mut edits = reference_edits(&owner.document, include);
        edits.extend(attachment.map(Edit::AddAttachment));
        let staged = session.preview_checked(&self.source, &edits, |_| Ok(()))?;
        let digest = staged.digest();
        let mut overlay = session
            .files()
            .iter()
            .filter(|(_, state)| state.editable && state.is_dirty())
            .map(|(path, state)| (path.clone(), state.document.clone()))
            .collect::<resolution::Overlay>();
        overlay.insert(self.source.clone(), Arc::new(staged));
        let root = resolution::resolve_with(&self.entry, &overlay)?;
        root.require_valid()?;
        if let Some(conflict) = root.definitions.keys().find_map(|path| {
            session
                .files()
                .get(path)
                .and_then(|state| state.conflict.as_ref())
        }) {
            return Err(conflict.clone());
        }
        verify_target(&self.target, self.target_revision)?;
        let scope = assembly::child_scope(&self.scope, &self.child);
        let placed = root.occurrences.iter().any(|actual| {
            actual.path.instances == scope
                && actual.source == self.target
                && actual
                    .declaration
                    .as_ref()
                    .is_some_and(|(owner, child)| owner == &self.source && child == &self.child)
        });
        if !placed {
            return Err("The placement no longer resolves to the selected source.".into());
        }
        let mut disk = root.project_manifests.clone();
        for (path, source) in &root.definitions {
            let revision = if overlay.contains_key(path) {
                session
                    .files()
                    .get(path)
                    .and_then(|state| state.baseline_source())
                    .map(|bytes| SourceDigest::capture(bytes.as_bytes()))
                    .ok_or_else(|| {
                        format!("Save {} before confirming placement.", path.display())
                    })?
            } else {
                source.document.digest()
            };
            disk.insert(path.clone(), revision);
        }
        Ok(StagedSource {
            root,
            edits,
            digest,
            disk,
        })
    }
}

pub(in crate::assembly_ui) fn begin(
    editor: &mut Editor,
    form: ReferenceReview,
) -> Result<(), String> {
    verify_reference(&form)?;
    editor.verify_write_owner()?;
    let session = editor.session.clone().ok_or("The Project closed.")?;
    let owner = editor.document().ok_or("The owning definition closed.")?;
    let scene = owner.kind().is_world();
    if scene && !crate::scene_ui::placement_available(editor) {
        return Err("Stop the simulation before placing a Scene occurrence.".into());
    }
    let boundary = Boundary {
        source: form.source.clone(),
        entry: session.entry.clone(),
        owner_revision: owner.digest(),
        owner,
        scope: form.scope.clone(),
        child: form.include.id.clone(),
        target: form.path.clone(),
        target_revision: form.target_revision,
    };
    let captured = boundary.clone();
    let include = form.include.clone();
    let ready = editor.assets.ready.clone();
    let preparation = Job::spawn(move |cancel| {
        let StagedSource { root, disk, .. } = captured.resolve(session, include, None)?;
        let geometry_bindings = capture_geometry_bindings(&root)?;
        let inputs = input_stamps(&root, &disk, &cancel)?;
        let candidate =
            Candidate::prepare(&root, &captured.scope, &captured.child, ready, &cancel)?;
        verify_stamps(&inputs)?;
        verify_geometry_bindings(&geometry_bindings)?;
        let graph = candidate.graph.clone();
        let mut choices = candidate.fixed.clone();
        choices.extend(candidate.moving.iter().cloned());
        Ok(Stage {
            root,
            candidate,
            graph,
            choices,
            geometry_bindings,
        })
    });
    crate::workbench::restore_work_area_for_panel(editor, "assembly-editor");
    editor.assembly.tentative = Some(Draft {
        form,
        scene,
        boundary,
        fields: Fields::default(),
        preparation: Some(preparation),
        stage: None,
        tool: PlacementTool::Move,
        connect: false,
        independent: false,
        framing: None,
        fixed: None,
        moving: None,
        attachment: None,
        unaligned_pose: None,
        confirmation: None,
        error: None,
    });
    editor.revision = editor.revision.wrapping_add(1);
    Ok(())
}

impl Draft {
    pub(in crate::assembly_ui) fn kind(&self) -> Kind {
        self.form.kind
    }

    pub(in crate::assembly_ui) fn status(&self) -> &'static str {
        if self.scene {
            "Scene placement · preview"
        } else {
            "Component placement · preview"
        }
    }

    fn move_to(&mut self, pose: Pose) -> Result<(), String> {
        let stage = self
            .stage
            .as_mut()
            .ok_or("Wait for geometry preparation to finish.")?;
        stage.graph = stage.candidate.preview_at(&stage.root, pose)?;
        self.form.include.pose = pose;
        self.attachment = None;
        Ok(())
    }

    fn review_mounts(&mut self) -> Result<(), String> {
        let stage = self
            .stage
            .as_mut()
            .ok_or("Wait for geometry preparation to finish.")?;
        verify_geometry_bindings(&stage.geometry_bindings)?;
        let fixed = self
            .fixed
            .and_then(|i| stage.candidate.fixed.get(i))
            .ok_or("Choose a fixed Mount.")?;
        let moving = self
            .moving
            .and_then(|i| stage.candidate.moving.get(i))
            .ok_or("Choose a Mount on the new Component.")?;
        let pose = stage.candidate.aligned_pose(&fixed.1, &moving.1)?;
        let graph = stage.candidate.preview_at(&stage.root, pose)?;
        let mut attachment = Attachment {
            id: construction::id("attachment"),
            a: fixed.1.clone(),
            b: moving.1.clone(),
            frame_a: Pose::default(),
            frame_b: Pose::default(),
            collide: false,
            method: AttachmentMethod::Explicit,
            geometry_a: None,
            geometry_b: None,
        };
        assets::acknowledge_attachment(
            &graph,
            &stage.candidate.assets,
            &self.boundary.scope,
            &mut attachment,
        )?;
        stage.graph = graph;
        self.form.include.pose = pose;
        self.fields = Fields::default();
        self.attachment = Some(attachment);
        Ok(())
    }

    fn offset_pair(&self) -> Option<(Endpoint, Endpoint)> {
        if self.scene {
            return None;
        }
        crate::assembly_ui::placement_contact::placement_pair(
            &self.stage.as_ref()?.graph,
            &self.boundary.scope,
            &self.boundary.child,
        )
    }

    fn confirm(&mut self, editor: &Editor) -> Result<(), String> {
        verify_reference(&self.form)?;
        editor.verify_write_owner()?;
        let session = editor.session.clone().ok_or("The Project closed.")?;
        let stage = self
            .stage
            .as_ref()
            .ok_or("Wait for geometry preparation to finish.")?;
        let base = self.boundary.clone();
        let root = stage.root.clone();
        let candidate = stage.candidate.clone();
        let geometry_bindings = stage.geometry_bindings.clone();
        let mut include = self.form.include.clone();
        include.label = include.label.as_deref().map(str::trim).map(str::to_owned);
        let attachment = if self.connect {
            Some(self.attachment.clone().ok_or("Choose both Mounts first.")?)
        } else if !self.scene && !self.independent {
            crate::assembly_ui::placement_contact::placed_offset(
                &stage.graph,
                &candidate.assets,
                &base.scope,
                &base.child,
            )?
        } else {
            None
        };
        self.confirmation = Some(Job::spawn(move |cancel| {
            let StagedSource {
                root: current,
                edits,
                digest,
                disk,
            } = base.resolve(session, include, attachment)?;
            if !same_sources(&root, &current, &base.source) {
                return Err(
                    "The selected source or one of its dependencies changed. Cancel and choose the source again."
                        .into(),
                );
            }
            let inputs = input_stamps(&current, &disk, &cancel)?;
            verify_geometry_bindings(&geometry_bindings)?;
            candidate.verify_inputs(&current, &cancel)?;
            candidate.preview_graph(&current)?;
            verify_stamps(&inputs)?;
            verify_geometry_bindings(&geometry_bindings)?;
            let dependencies = current
                .definitions
                .iter()
                .filter(|(path, _)| *path != &base.source)
                .map(|(path, source)| (path.clone(), source.document.digest()))
                .collect();
            Ok(Confirmation {
                edits,
                digest,
                inputs,
                dependencies,
                geometry_bindings,
            })
        }));
        Ok(())
    }
}

fn same_sources(before: &ResolvedRoot, after: &ResolvedRoot, owner: &Path) -> bool {
    before.project_manifests == after.project_manifests
        && before.definitions.len() == after.definitions.len()
        && before.definitions.iter().all(|(path, source)| {
            after.definitions.get(path).is_some_and(|current| {
                path == owner || current.document.digest() == source.document.digest()
            })
        })
        && before
            .occurrences
            .iter()
            .zip(&after.occurrences)
            .all(|(old, new)| {
                old.path == new.path
                    && old.source == new.source
                    && old.declaration == new.declaration
            })
        && before.occurrences.len() == after.occurrences.len()
}

fn capture_geometry_bindings(root: &ResolvedRoot) -> Result<BTreeMap<PathBuf, PathBuf>, String> {
    let mut bindings = BTreeMap::new();
    for source in root.definitions.values() {
        let Definition::Assembly(assembly) = source.document.definition() else {
            continue;
        };
        let parent = source
            .path
            .parent()
            .ok_or("The geometry source has no folder.")?;
        for asset in assembly
            .solids
            .iter()
            .filter_map(|solid| solid.geometry.external_asset())
        {
            let authored = parent.join(asset);
            let resolved = authored
                .canonicalize()
                .map_err(|_| changed_geometry_binding(&authored))?;
            if !root.assets.contains(&resolved) || !resolved.starts_with(&source.package) {
                return Err(changed_geometry_binding(&authored));
            }
            bindings.insert(authored, resolved);
        }
    }
    Ok(bindings)
}

fn verify_geometry_bindings(bindings: &BTreeMap<PathBuf, PathBuf>) -> Result<(), String> {
    for (authored, expected) in bindings {
        if authored.canonicalize().ok().as_ref() != Some(expected) {
            return Err(changed_geometry_binding(authored));
        }
    }
    Ok(())
}

fn changed_geometry_binding(authored: &Path) -> String {
    format!(
        "{} changed its geometry binding. Cancel and choose the source again.",
        authored.display()
    )
}

#[derive(PartialEq, Eq)]
struct Stamp {
    length: u64,
    modified: SystemTime,
    #[cfg(unix)]
    identity: [u64; 4],
}

impl Stamp {
    fn read(path: &Path) -> Result<Self, String> {
        let metadata =
            fs::symlink_metadata(path).map_err(|error| format!("{}: {error}", path.display()))?;
        if !metadata.is_file() || path.canonicalize().ok().as_deref() != Some(path) {
            return Err(format!(
                "{} changed its file binding during placement.",
                path.display()
            ));
        }
        Ok(Self {
            length: metadata.len(),
            modified: metadata
                .modified()
                .map_err(|error| format!("{}: {error}", path.display()))?,
            #[cfg(unix)]
            identity: {
                use std::os::unix::fs::MetadataExt;
                [
                    metadata.dev(),
                    metadata.ino(),
                    metadata.ctime() as u64,
                    metadata.ctime_nsec() as u64,
                ]
            },
        })
    }
}

fn input_stamps(
    root: &ResolvedRoot,
    sources: &BTreeMap<PathBuf, SourceDigest>,
    cancel: &AtomicBool,
) -> Result<Vec<(PathBuf, Stamp)>, String> {
    let mut paths: BTreeSet<_> = sources.keys().cloned().collect();
    paths.extend(
        assets::requests(root)
            .keys()
            .filter_map(|key| key.input_path().map(Path::to_owned)),
    );
    paths
        .into_iter()
        .map(|path| {
            if cancel.load(Ordering::Acquire) {
                return Err("Placement cancelled.".into());
            }
            let stamp = Stamp::read(&path)?;
            if let Some(expected) = sources.get(&path) {
                let text = resolution::read_text(&path, phoxal_tooling::format::MAX_BYTES)?;
                if SourceDigest::capture(text.as_bytes()) != *expected {
                    return Err(format!(
                        "{} changed. Cancel and choose the source again.",
                        path.display()
                    ));
                }
            }
            Ok((path, stamp))
        })
        .collect()
}

fn verify_stamps(inputs: &[(PathBuf, Stamp)]) -> Result<(), String> {
    for (path, expected) in inputs {
        if Stamp::read(path)? != *expected {
            return Err(format!(
                "{} changed. Cancel and choose the source again.",
                path.display()
            ));
        }
    }
    Ok(())
}

fn publish(editor: &mut Editor, draft: &Draft, ready: Confirmation) -> Result<(), String> {
    if !draft.boundary.current(editor)
        || editor
            .document()
            .is_none_or(|doc| doc.digest() != draft.boundary.owner_revision)
    {
        return Err("The destination changed. Cancel and choose the source again.".into());
    }
    verify_reference(&draft.form)?;
    verify_stamps(&ready.inputs)?;
    let session = editor.session.as_ref().ok_or("The Project closed.")?;
    for (path, revision) in ready.dependencies {
        if session
            .files()
            .get(&path)
            .is_some_and(|state| state.conflict.is_some() || state.document.digest() != revision)
        {
            return Err(format!(
                "{} changed in this Project. Cancel and choose the source again.",
                path.display()
            ));
        }
    }
    let warning = editor.apply_to_checked(&draft.boundary.source, &ready.edits, |candidate| {
        if candidate.digest() != ready.digest {
            return Err("The placement changed after exact review.".into());
        }
        verify_geometry_bindings(&ready.geometry_bindings)
    })?;
    editor.assembly.occurrence = None;
    editor.select(ObjectId::new(draft.boundary.child.as_str()).map_err(|error| error.to_string())?);
    if let Some(warning) = warning {
        editor.fail(warning);
    }
    Ok(())
}

fn start_pose(editor: &Editor, stage: &Stage, child: &InstanceId) -> Pose {
    let scope = &editor.occurrence;
    let moving_scope = assembly::child_scope(scope, child);
    let assets = &stage.candidate.assets;
    let graph = &stage.graph;
    let moving = super::bounds(graph, scope, assets, &moving_scope, true);
    let fixed = super::bounds(graph, scope, assets, &moving_scope, false);
    let (Some((low, high)), Some((fixed_low, fixed_high))) = (moving, fixed) else {
        return Pose::default();
    };
    let gap = ((high - low).length().max((fixed_high - fixed_low).length()) * 0.25).max(0.01);
    let shift = DVec3::new(fixed_high.x - low.x + gap, 0., 0.);
    let owner = graph.placements.get(scope).copied().unwrap_or_default();
    Pose {
        position: (DQuat::from_array(owner.rotation).inverse() * shift).to_array(),
        ..Pose::default()
    }
}

fn ground_position(stage: &Stage, scope: &[InstanceId], child: &InstanceId) -> Result<f64, String> {
    crate::scene_ui::prepared_ground_offset(
        &stage.graph,
        &stage.candidate.assets,
        &assembly::child_scope(scope, child),
    )
}

pub(in crate::assembly_ui) fn show(ctx: &egui::Context, editor: &mut Editor) {
    let Some(mut draft) = editor.assembly.tentative.take() else {
        return;
    };
    let current = draft.boundary.current(editor);
    if !current {
        draft.preparation = None;
        draft.confirmation = None;
    }
    let was_ready = draft.stage.is_some();
    if let Some(prepared) = draft.preparation.as_mut().and_then(Job::poll) {
        draft.preparation = None;
        match prepared {
            Ok(stage) => {
                let mut pose = if draft.scene {
                    draft.form.include.pose
                } else {
                    start_pose(editor, &stage, &draft.boundary.child)
                };
                if draft.scene
                    && stage
                        .root
                        .world
                        .as_ref()
                        .is_some_and(|world| world.environment.ground)
                    && let Ok(offset) =
                        ground_position(&stage, &draft.boundary.scope, &draft.boundary.child)
                {
                    pose.position[2] += offset;
                }
                draft.stage = Some(stage);
                if let Ok(revision) = editor.authoring_digest() {
                    draft.form.revision = revision;
                }
                if let Err(error) = draft.move_to(pose) {
                    draft.error = Some(error);
                }
                editor.revision = editor.revision.wrapping_add(1);
            }
            Err(error) => draft.error = Some(error),
        }
    }
    let checking = draft.confirmation.is_some();
    let ready = draft.stage.is_some();
    let mut open = true;
    let mut apply = false;
    let mut dismiss = false;
    let kind = draft.form.kind.label();
    let title = format!("Place {kind}");
    widgets::dialog::object_editor(ctx, &title)
        .route("assembly-editor")
        .id(egui::Id::new((
            "place-reference",
            &draft.boundary.source,
            &draft.boundary.child,
        )))
        .open(&mut open)
        .show(ctx, |ui| {
            widgets::dialog::body_with_footer(ui, "tentative-placement-fields", 48., |ui| {
                let ownership = if matches!(draft.form.include.reference, Reference::Owned(_)) {
                    "Owned"
                } else {
                    "Linked"
                };
                ui.weak(format!("{} · {ownership}", draft.form.definition_name))
                    .on_hover_text(draft.form.reference_path.display().to_string());
                if !current {
                    ui.colored_label(
                        theme::WARNING.color(),
                        "The destination changed. Cancel and choose the source again.",
                    );
                } else if draft.preparation.is_some() || checking {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        if checking {
                            ui.label("Checking exact placement…");
                        } else {
                            ui.label(format!("Preparing {kind} geometry…"));
                        }
                    });
                }
                if ready {
                    ui.add_enabled_ui(current && !checking, |ui| fields(ui, editor, &mut draft));
                }
                if let Some(error) = &draft.error {
                    ui.colored_label(theme::ERROR.color(), error);
                }
            });
            let actions = widgets::dialog::Footer {
                accept: if draft.connect {
                    "Place and attach"
                } else {
                    &title
                },
                enabled: current
                    && ready
                    && !checking
                    && draft.fields.all_valid()
                    && draft
                        .form
                        .include
                        .label
                        .as_deref()
                        .is_some_and(|label| !label.trim().is_empty())
                    && (!draft.connect || draft.attachment.is_some()),
                dismiss: "Cancel",
                remove: None,
            }
            .show(ui);
            apply = actions.accept;
            dismiss = actions.dismiss;
        });
    if !open || dismiss {
        editor.assembly.tentative = Some(draft);
        cancel(editor);
        return;
    }
    if apply {
        draft.error = draft.confirm(editor).err();
    } else if let Some(confirmed) = draft.confirmation.as_mut().and_then(Job::poll) {
        draft.confirmation = None;
        match confirmed.and_then(|confirmation| publish(editor, &draft, confirmation)) {
            Ok(()) => return,
            Err(error) => draft.error = Some(error),
        }
    }
    let reveal = !was_ready && ready && !draft.scene;
    editor.assembly.tentative = Some(draft);
    if reveal {
        let before = editor.view.clone();
        crate::viewport::reveal_placement(
            editor,
            crate::ui::panels::object_rect(ctx).unwrap_or(egui::Rect::NOTHING),
        );
        if before != editor.view
            && let Some(draft) = editor.assembly.tentative.as_mut()
        {
            draft.framing = Some((before, editor.view.clone()));
        }
    }
}

fn fields(ui: &mut egui::Ui, editor: &mut Editor, draft: &mut Draft) {
    if let Some(label) = &mut draft.form.include.label {
        if draft.scene {
            widgets::text_field::inline(ui, "Name in this Scene", label);
        } else {
            widgets::text_field::labeled(ui, "Name in this assembly", label);
        }
    }
    let previous = (draft.connect, draft.fixed, draft.moving);
    if let Some(stage) = &draft.stage
        && !stage.candidate.fixed.is_empty()
        && !stage.candidate.moving.is_empty()
    {
        widgets::choice_card::toggle(ui, &mut draft.connect, "Connect using Mounts");
    }
    if draft.connect
        && let Some(stage) = &draft.stage
    {
        for (label, selected, choices) in [
            (
                "Fixed Mount",
                &mut draft.fixed,
                stage.candidate.fixed.as_slice(),
            ),
            (
                "Moving Mount",
                &mut draft.moving,
                stage.candidate.moving.as_slice(),
            ),
        ] {
            let current = selected
                .and_then(|index| choices.get(index))
                .map_or("Choose a Mount", |choice| choice.0.as_str());
            widgets::form::stacked_choice(ui, label, label, current, |ui| {
                for (index, (name, _)) in choices.iter().enumerate() {
                    widgets::form::menu_choice(ui, selected, Some(index), name);
                }
            });
        }
    }
    let changed = previous != (draft.connect, draft.fixed, draft.moving);
    if changed {
        draft.attachment = None;
        draft.error = None;
        if let Some(pose) = draft.unaligned_pose.take() {
            draft.error = draft.move_to(pose).err();
        }
        editor.revision = editor.revision.wrapping_add(1);
    }
    if previous.0 != draft.connect {
        draft.fields = Fields::default();
    }
    if draft.connect {
        let update =
            changed && draft.fixed.is_some() && draft.moving.is_some() && draft.error.is_none();
        if update {
            let before = draft.form.include.pose;
            draft.error = draft.review_mounts().err();
            if draft.attachment.is_some() {
                draft.unaligned_pose = Some(before);
            }
        }
        if draft.attachment.is_some() {
            ui.colored_label(
                theme::SUCCESS.color(),
                "The authored Mount frames match in this preview.",
            );
        }
        return;
    }
    if let Some((parent, _)) = draft.offset_pair() {
        let name = crate::assembly_ui::attachment_endpoint_name(editor, &parent);
        let mut connected = !draft.independent;
        ui.checkbox(&mut connected, format!("Move with {name}")).on_hover_text("Keep this offset in simulation, even across a gap. Clear to place independently for a different connection.");
        draft.independent = !connected;
    } else if !draft.scene && !draft.boundary.owner.definition().children().is_empty() {
        ui.colored_label(
            theme::WARNING.color(),
            "No primary body available. This part will be independent.",
        );
    }
    ui.separator();
    draft.fields.valid = true;
    if draft.scene
        && let Some(stage) = &draft.stage
    {
        draft.fields.valid &= crate::scene_ui::anchoring(
            ui,
            &mut draft.form.include,
            Some(&stage.graph),
            &draft.boundary.scope,
        );
    }
    let mut pose = draft.form.include.pose;
    let has_ground = draft.scene
        && draft
            .stage
            .as_ref()
            .and_then(|stage| stage.root.world.as_ref())
            .is_some_and(|world| world.environment.ground);
    let set_on_ground = ui
        .horizontal_wrapped(|ui| {
            ui.selectable_value(&mut draft.tool, PlacementTool::Move, "Move")
                .on_hover_text("Show translation handles.");
            ui.selectable_value(&mut draft.tool, PlacementTool::Rotate, "Rotate")
                .on_hover_text("Show rotation handles.");
            has_ground
                && widgets::action(
                    ui,
                    "Set on Ground",
                    widgets::Action::Ordinary,
                    draft.fields.all_valid(),
                )
                .clicked()
        })
        .inner;
    crate::mechanism_edit::pose(ui, editor, &mut draft.fields, "insert-component", &mut pose);
    if pose != draft.form.include.pose && draft.fields.all_valid() {
        draft.error = draft.move_to(pose).err();
        editor.revision = editor.revision.wrapping_add(1);
    }
    if set_on_ground
        && draft.fields.all_valid()
        && let Some(stage) = &draft.stage
    {
        draft.error = ground_position(stage, &draft.boundary.scope, &draft.boundary.child)
            .and_then(|offset| {
                let mut pose = draft.form.include.pose;
                pose.position[2] += offset;
                draft.move_to(pose)?;
                draft.fields = Fields::default();
                Ok(())
            })
            .err();
        editor.revision = editor.revision.wrapping_add(1);
    }
}

pub(in crate::assembly_ui) fn tool(editor: &Editor) -> Option<PlacementTool> {
    editor
        .assembly
        .tentative
        .as_ref()
        .filter(|draft| !draft.connect)
        .map(|draft| draft.tool)
}

pub(in crate::assembly_ui) fn cancel(editor: &mut Editor) -> bool {
    let Some(draft) = editor.assembly.tentative.take() else {
        return false;
    };
    if let Some((before, automatic)) = draft.framing
        && editor.view == automatic
    {
        editor.view = before;
    };
    editor.revision = editor.revision.wrapping_add(1);
    true
}

pub(in crate::assembly_ui) fn graph(editor: &Editor) -> Option<&Graph> {
    let draft = editor.assembly.tentative.as_ref()?;
    draft
        .boundary
        .current(editor)
        .then_some(&draft.stage.as_ref()?.graph)
}

pub(in crate::assembly_ui) fn assets(editor: &Editor) -> Option<&assets::Prepared> {
    let draft = editor.assembly.tentative.as_ref()?;
    draft
        .boundary
        .current(editor)
        .then_some(&draft.stage.as_ref()?.candidate.assets)
}

pub(in crate::assembly_ui) fn child(editor: &Editor) -> Option<&InstanceId> {
    Some(&editor.assembly.tentative.as_ref()?.boundary.child)
}

pub(in crate::assembly_ui) fn pose(editor: &Editor) -> Option<Pose> {
    let draft = editor.assembly.tentative.as_ref()?;
    (draft.stage.is_some()
        && draft.confirmation.is_none()
        && !draft.connect
        && draft.boundary.current(editor))
    .then_some(draft.form.include.pose)
}

pub(in crate::assembly_ui) fn preview_pose(editor: &Editor, pose: Pose) -> Result<Graph, String> {
    let _ = self::pose(editor).ok_or("This placement is no longer editable.")?;
    let stage = editor
        .assembly
        .tentative
        .as_ref()
        .and_then(|draft| draft.stage.as_ref())
        .ok_or("Wait for geometry preparation to finish.")?;
    stage.candidate.preview_at(&stage.root, pose)
}

pub(in crate::assembly_ui) fn set_pose(editor: &mut Editor, pose: Pose) -> Result<(), String> {
    let mut draft = editor
        .assembly
        .tentative
        .take()
        .ok_or("There is no active placement.")?;
    let result = if !draft.boundary.current(editor) || draft.confirmation.is_some() || draft.connect
    {
        Err("This placement is no longer editable.".into())
    } else {
        draft.move_to(pose).map(|()| {
            draft.fields = Fields::default();
            draft.error = None;
            editor.revision = editor.revision.wrapping_add(1);
        })
    };
    editor.assembly.tentative = Some(draft);
    result
}

pub(in crate::assembly_ui) fn markers(editor: &Editor) -> Option<MountMarkers<'_>> {
    let draft = editor.assembly.tentative.as_ref()?;
    let Some(stage) = draft
        .stage
        .as_ref()
        .filter(|_| draft.boundary.current(editor))
    else {
        return Some(MountMarkers::Unavailable);
    };
    let revision = draft.form.revision;
    if let Some(attachment) = &draft.attachment {
        return Some(MountMarkers::Reviewing {
            revision,
            fixed: (&attachment.a, attachment.frame_a),
            moving: (&attachment.b, attachment.frame_b),
        });
    }
    if stage.candidate.fixed.is_empty() || stage.candidate.moving.is_empty() {
        return Some(MountMarkers::Unavailable);
    }
    Some(MountMarkers::Picking {
        revision,
        choices: &stage.choices,
        fixed: draft.fixed.unwrap_or(usize::MAX),
        moving: draft
            .moving
            .map_or(usize::MAX, |index| stage.candidate.fixed.len() + index),
    })
}
