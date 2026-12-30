//! Place an existing Component or Scene participant before changing its owning source.

mod face;
use super::{candidate::Candidate, verify_reference, verify_target};
use crate::{
    app::Editor,
    assembly::{self, Graph},
    assembly_ui::{ReferenceReview, reference_edits},
    assets,
    construction::Fields,
    documents::{DocumentSession, LibraryAddition},
    file_io::FileStamp,
    mechanics,
    preparation::Job,
    resolution::{self, ResolvedRoot},
    source::{
        Attachment, Definition, Edit, Endpoint, Include, Kind, Pose, Reference, SourceDocument,
    },
    ui::{theme, widgets},
};
use bevy::math::{DQuat, DVec3};
use bevy_egui::egui;
use face::Fit;
pub(crate) use face::{Chassis, Contact, Face};
use phoxal::model::identity::{InstanceId, ObjectId, SourceDigest};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

pub(in crate::assembly_ui) struct Draft {
    form: ReferenceReview,
    scene: bool,
    boundary: Boundary,
    fields: Fields,
    preparation: Option<Job<Stage>>,
    stage: Option<Stage>,
    tool: PlacementTool,
    suggestion: Option<face::Suggestion>,
    fit: Option<Fit>,
    lenses: Vec<Arc<crate::viewport::optics::Lens>>,
    lens: usize,
    guide: bool,
    independent: bool,
    framing: Option<crate::camera::AutoFrame>,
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
    addition: Option<Arc<LibraryAddition>>,
}

struct Stage {
    root: ResolvedRoot,
    candidate: Candidate,
    graph: Graph,
    geometry_bindings: BTreeMap<PathBuf, PathBuf>,
}

struct StagedSource {
    root: ResolvedRoot,
    edits: Vec<Edit>,
    digest: SourceDigest,
    disk: BTreeMap<PathBuf, Option<SourceDigest>>,
}

struct Confirmation {
    edits: Vec<Edit>,
    digest: SourceDigest,
    inputs: Inputs,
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
        let root = match &self.addition {
            Some(addition) => {
                resolution::resolve_project_overlay(addition.project(), &self.entry, &overlay)?
            }
            None => resolution::resolve_with(&self.entry, &overlay)?,
        };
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
        let mut disk: BTreeMap<_, _> = root
            .project_manifests
            .iter()
            .map(|(path, digest)| (path.clone(), Some(*digest)))
            .collect();
        if let Some(addition) = &self.addition {
            // The preview uses the proposed Library version. Check the original file on disk.
            disk.insert(
                addition.project().manifest.clone(),
                Some(addition.baseline()),
            );
        }
        for (path, source) in &root.definitions {
            let revision = if overlay.contains_key(path) {
                let state = session
                    .files()
                    .get(path)
                    .ok_or("The part left this room.")?;
                match state.baseline_source() {
                    Some(bytes) => Some(SourceDigest::capture(bytes.as_bytes())),
                    None if session.can_restore_new_component(path) => None,
                    None => {
                        return Err(format!(
                            "{} is no longer available for placement.",
                            path.display()
                        ));
                    }
                }
            } else {
                Some(source.document.digest())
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
    addition: Option<LibraryAddition>,
) -> Result<(), String> {
    verify_reference(&form)?;
    editor.verify_write_owner()?;
    let session = editor.session.clone().ok_or("The Project closed.")?;
    let owner = editor.document().ok_or("The owning definition closed.")?;
    if !(owner.kind().is_assembly() || owner.kind().is_world()) {
        return Err(
            "Open a System, composite Component, or Scene before placing a definition.".into(),
        );
    }
    let scene = owner.kind().is_world();
    if scene && !crate::scene_ui::placement_available(editor) {
        return Err("Choose Edit start or stop the run before adding an object.".into());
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
        addition: addition.map(Arc::new),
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
        Ok(Stage {
            root,
            candidate,
            graph,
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
        suggestion: None,
        fit: None,
        lenses: Vec::new(),
        lens: 0,
        guide: true,
        independent: false,
        framing: None,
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

    #[cfg(test)]
    pub(in crate::assembly_ui) fn failure(&self) -> Option<&str> {
        self.error.as_deref()
    }

    pub(in crate::assembly_ui) fn status(&self) -> &'static str {
        if self.scene {
            "Room placement · preview"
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
        let attachment = if !self.scene && !self.independent {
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

type Inputs = BTreeMap<PathBuf, Option<FileStamp>>;

fn input_stamps(
    root: &ResolvedRoot,
    sources: &BTreeMap<PathBuf, Option<SourceDigest>>,
    cancel: &AtomicBool,
) -> Result<Inputs, String> {
    let mut paths: BTreeSet<_> = sources.keys().cloned().collect();
    paths.extend(assets::requests(root).keys().map(|key| key.path.clone()));
    paths
        .into_iter()
        .map(|path| {
            if cancel.load(Ordering::Acquire) {
                return Err("Placement cancelled.".into());
            }
            if sources.get(&path) == Some(&None) {
                // A new, session-owned part has no disk revision. It must remain absent.
                if !resolution::absent_component_path(&path) {
                    return Err(format!(
                        "{} appeared on disk. Check the placement again.",
                        path.display()
                    ));
                }
                return Ok((path, None));
            }
            let stamp = FileStamp::read(&path).ok_or_else(|| {
                format!(
                    "{} changed its file binding during placement.",
                    path.display()
                )
            })?;
            if let Some(Some(expected)) = sources.get(&path) {
                let text = resolution::read_text(&path, phoxal_tooling::format::MAX_BYTES)?;
                if SourceDigest::capture(text.as_bytes()) != *expected {
                    return Err(format!(
                        "{} changed. Cancel and choose the source again.",
                        path.display()
                    ));
                }
            }
            Ok((path, Some(stamp)))
        })
        .collect()
}

fn verify_stamps(inputs: &Inputs) -> Result<(), String> {
    for (path, expected) in inputs {
        let changed = match expected {
            Some(expected) => FileStamp::read(path).as_ref() != Some(expected),
            None => !resolution::absent_component_path(path),
        };
        if changed {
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
    if let Some(stage) = &draft.stage {
        editor.assets.reuse_verified(
            stage.candidate.assets.iter().filter_map(|(key, asset)| {
                Some((key, ready.inputs.get(&key.path)?.as_ref()?, asset))
            }),
        );
    }
    let warning = editor.apply_to_checked(&draft.boundary.source, &ready.edits, |candidate| {
        if candidate.digest() != ready.digest {
            return Err("The placement changed after exact review.".into());
        }
        verify_geometry_bindings(&ready.geometry_bindings)?;
        // This is the last fallible step before the entire placement enters undo history.
        if let Some(addition) = &draft.boundary.addition {
            addition.publish()?;
        }
        Ok(())
    })?;
    if let Some(addition) = &draft.boundary.addition {
        editor.library_pin_saved(addition.project(), addition.baseline());
    }
    editor.assembly.occurrence = None;
    editor.select(ObjectId::new(draft.boundary.child.as_str()).map_err(|error| error.to_string())?);
    if draft.suggestion.is_some() {
        crate::workbench::object_editor::keep_on_canvas(editor);
    }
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
    let clearance = ((fixed_high.x - low.x + gap) * 1_000.).ceil() / 1_000.;
    let shift = DVec3::new(clearance, 0., 0.);
    let owner = graph.placements.get(scope).copied().unwrap_or_default();
    Pose {
        position: (DQuat::from_array(owner.rotation).inverse() * shift).to_array(),
        ..Pose::default()
    }
}

fn room_pose(stage: &Stage, draft: &Draft) -> Pose {
    let scope = &draft.boundary.scope;
    let child = assembly::child_scope(scope, &draft.boundary.child);
    let mut pose = draft.form.include.pose;
    let assets = &stage.candidate.assets;
    if let Some(bounds) = super::bounds(&stage.graph, scope, assets, &child, true) {
        pose.position[0] += super::clear_x(
            &stage.graph,
            assets,
            Some(&child),
            bounds,
            draft.kind() == Kind::System,
        );
    }
    if stage
        .root
        .world
        .as_ref()
        .is_some_and(|world| world.environment.ground)
        && let Ok(offset) = ground_position(stage, scope, &draft.boundary.child)
    {
        pose.position[2] += offset;
    }
    pose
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
                if !draft.scene {
                    let scope = assembly::child_scope(&draft.boundary.scope, &draft.boundary.child);
                    draft.lenses =
                        crate::viewport::optics::lenses(&stage.root, &stage.graph, &scope);
                }
                draft.stage = Some(stage);
                draft.fit = Fit::new(&draft);
                let pose = draft.suggested_pose().or_else(|| {
                    let stage = draft.stage.as_ref()?;
                    Some(if draft.scene {
                        room_pose(stage, &draft)
                    } else {
                        start_pose(editor, stage, &draft.boundary.child)
                    })
                });
                if let Ok(revision) = editor.authoring_digest() {
                    draft.form.revision = revision;
                }
                if let Some(pose) = pose
                    && let Err(error) = draft.move_to(pose)
                {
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
    widgets::dialog::object_editor(ctx, &draft.form.definition_name)
        .route("assembly-editor")
        .id(egui::Id::new((
            "place-reference",
            &draft.boundary.source,
            &draft.boundary.child,
        )))
        .open(&mut open)
        .show(ctx, |ui| {
            widgets::dialog::body_with_footer(ui, "tentative-placement-fields", 48., |ui| {
                let link = if draft.boundary.addition.is_some() && !editor.untitled() {
                    "Place to record the Library version. Save to keep the part."
                } else if matches!(draft.form.include.reference, Reference::Owned(_)) {
                    "Owned by this assembly"
                } else if matches!(draft.form.include.reference, Reference::Library(_)) {
                    "Linked from the Library"
                } else {
                    "Linked from a saved design"
                };
                ui.weak(link)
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
                accept: &title,
                enabled: current
                    && ready
                    && !checking
                    && draft.fields.all_valid()
                    && draft
                        .form
                        .include
                        .label
                        .as_deref()
                        .is_some_and(|label| !label.trim().is_empty()),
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
    let reveal = !was_ready && ready;
    editor.assembly.tentative = Some(draft);
    if reveal {
        let before = editor.view.clone();
        crate::viewport::reveal_placement(
            editor,
            crate::ui::panels::object_rect(ctx).unwrap_or(egui::Rect::NOTHING),
        );
        if let Some(draft) = editor.assembly.tentative.as_mut() {
            draft.framing = crate::camera::AutoFrame::changed(before, &editor.view);
        }
    }
}

fn fields(ui: &mut egui::Ui, editor: &mut Editor, draft: &mut Draft) {
    if let Some(label) = &mut draft.form.include.label {
        if draft.scene {
            widgets::text_field::inline(ui, "Name in room", label);
        } else if draft.suggestion.is_some() {
            widgets::text_field::inline(ui, "Name", label);
        } else {
            widgets::text_field::labeled(ui, "Name in this assembly", label);
        }
    }
    if let Some((parent, _)) = draft.offset_pair() {
        let name = crate::assembly_ui::attachment_endpoint_name(editor, &parent);
        let mut connected = !draft.independent;
        ui.checkbox(&mut connected, format!("Attach to {name}")).on_hover_text("Fix the housing at this position relative to the selected body. Clear to place the part independently.");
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
    let fit = if draft.scene || draft.independent {
        None
    } else {
        draft.fit.as_ref().and_then(|fit| fit.controls(ui, draft))
    };
    let mut pose = draft.form.include.pose;
    let has_ground = draft.scene
        && draft
            .stage
            .as_ref()
            .and_then(|stage| stage.root.world.as_ref())
            .is_some_and(|world| world.environment.ground);
    let set_on_ground = (draft.scene || crate::workbench::work_area_maximized(editor))
        && ui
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
    if !draft.lenses.is_empty() {
        ui.horizontal(|ui| {
            let key = ui.make_persistent_id("lens-guide");
            crate::device_model::lens_picker(
                ui,
                key,
                &draft.lenses,
                &mut draft.lens,
                &mut draft.guide,
            );
        });
        if draft.guide {
            ui.small(&draft.lenses[draft.lens].view);
        }
    }
    let invalid_fields = !draft.fields.all_valid();
    let mut exact = |ui: &mut egui::Ui| {
        draft
            .fields
            .placement(ui, crate::construction::length_display(editor), &mut pose)
    };
    if draft.suggestion.is_some() {
        let exact = egui::CollapsingHeader::new("Exact position and rotation")
            .id_salt(("exact-fit", &draft.boundary.child))
            .open(invalid_fields.then_some(true))
            .show(ui, exact);
        if exact.header_response.clicked() && exact.body_response.is_some() {
            exact.header_response.scroll_to_me(Some(egui::Align::Min));
        }
    } else {
        exact(ui);
    }
    if pose != draft.form.include.pose && draft.fields.all_valid() {
        draft.error = draft.move_to(pose).err();
        editor.revision = editor.revision.wrapping_add(1);
    }
    if let Some((face, pose)) = fit
        && draft.fields.all_valid()
    {
        draft.error = draft
            .move_to(pose)
            .map(|()| {
                draft.fields = Fields::default();
                draft.suggest_name(face);
            })
            .err();
        editor.revision = editor.revision.wrapping_add(1);
    }
    if let Some(suggestion) = &draft.suggestion
        && draft.occupied(draft.form.include.pose)
    {
        ui.colored_label(
            theme::WARNING.color(),
            format!(
                "A {} is already here. Drag the part or choose a different face.",
                suggestion.model
            ),
        );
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

pub(crate) fn set_placement_tool(editor: &mut Editor, tool: PlacementTool) {
    if let Some(draft) = editor.assembly.tentative.as_mut()
        && draft.stage.is_some()
        && draft.confirmation.is_none()
        && draft.fields.all_valid()
    {
        draft.tool = tool;
    }
}

pub(in crate::assembly_ui) fn tool(editor: &Editor) -> Option<PlacementTool> {
    let draft = editor.assembly.tentative.as_ref()?;
    draft.fields.all_valid().then_some(draft.tool)
}

/// Surface fits point the local Z axis out of the parent face.
/// Dragging the part itself should change only the two coordinates on that face.
pub(crate) fn placement_slide(editor: &Editor) -> Option<DQuat> {
    let draft = editor.assembly.tentative.as_ref()?;
    if tool(editor)? != PlacementTool::Move {
        return None;
    }
    let pose = pose(editor)?;
    Some(if draft.independent || draft.scene {
        DQuat::IDENTITY
    } else {
        DQuat::from_array(pose.rotation)
    })
}

pub(in crate::assembly_ui) fn cancel(editor: &mut Editor) -> bool {
    let Some(draft) = editor.assembly.tentative.take() else {
        return false;
    };
    if let Some(framing) = draft.framing {
        framing.restore(&mut editor.view);
    }
    editor.revision = editor.revision.wrapping_add(1);
    true
}

pub(crate) fn placement_lens(editor: &Editor) -> Option<&crate::viewport::optics::Lens> {
    let draft = editor.assembly.tentative.as_ref()?;
    if !draft.guide || !draft.boundary.current(editor) {
        return None;
    }
    draft.lenses.get(draft.lens).map(Arc::as_ref)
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
    (draft.stage.is_some() && draft.confirmation.is_none() && draft.boundary.current(editor))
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
    let result = if !draft.boundary.current(editor) || draft.confirmation.is_some() {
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
