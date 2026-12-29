//! Scene authoring uses ordinary System occurrences and explicit environment anchors.
pub(crate) mod frame;
mod sun;

use crate::source::*;
use crate::{
    app::Editor,
    construction::{Fields, clear_fields},
    ui::{theme, widgets},
};
use bevy_egui::egui;
use phoxal::model::identity::{DefinitionUid, InstanceId, ObjectId};
#[derive(Default)]
pub struct State {
    placement: Option<Form>,
    environment: Option<EnvironmentForm>,
    frame: Option<frame::Form>,
}
struct Form {
    source: std::path::PathBuf,
    revision: phoxal::model::identity::SourceDigest,
    include: Include,
    original_name: String,
    original_placement: Placement,
    template: Option<(std::path::PathBuf, phoxal::model::identity::SourceDigest)>,
    fields: Fields,
    error: Option<String>,
}
impl Form {
    fn changed(&self) -> bool {
        self.fields.has_changes()
            || !self.fields.all_valid()
            || self.include.label.as_deref() != Some(self.original_name.as_str())
            || self.include.placement != self.original_placement
    }
}
struct EnvironmentForm {
    value: Environment,
    original: Environment,
    materials: crate::ui::material::Draft,
    lighting_only: bool,
    valid: bool,
    step_ms: f64,
    step_field: egui::Id,
    template: Option<TemplateStep>,
    revision: phoxal::model::identity::SourceDigest,
}
struct TemplateStep {
    link: SourceLink,
    inherited_ns: Option<u64>,
    overridden: bool,
}
impl EnvironmentForm {
    fn changed(&self) -> bool {
        !self.valid
            || if let Some(template) = &self.template {
                template.overridden.then_some(self.value.step_ns) != template.link.step_ns
            } else {
                self.value != self.original
                    || self.materials.showing_editor()
                    || self.materials.changed()
            }
    }
}

fn form_footer(ui: &mut egui::Ui, changed: bool, valid: bool) -> (bool, bool) {
    let actions = widgets::dialog::Footer {
        accept: if changed { "Apply" } else { "" },
        enabled: valid,
        dismiss: if changed { "Cancel" } else { "Done" },
        remove: None,
    }
    .show(ui);
    (actions.accept, actions.dismiss)
}
/// Explicit placement edit, never an implicit simulation correction.
pub(crate) fn ground_offset(editor: &Editor) -> Result<f64, String> {
    let world = editor
        .resolved
        .as_ref()
        .and_then(|root| root.world.as_ref())
        .ok_or("Resolve the Scene environment first")?;
    if !world.environment.ground {
        return Err("Enable Ground in the Environment first".into());
    }
    let id = editor.selected().ok_or("Select a Scene occurrence")?;
    let scope = &participant(editor, id)
        .ok_or("Select a Scene participant")?
        .path
        .instances;
    let graph = editor.graph.as_ref().ok_or("Resolve the Scene first")?;
    prepared_ground_offset(graph, &editor.assets.ready, scope)
}

pub(crate) fn prepared_ground_offset(
    graph: &crate::assembly::Graph,
    assets: &crate::assets::Prepared,
    scope: &[InstanceId],
) -> Result<f64, String> {
    prepared_ground_offset_in(graph, assets, scope, Pose::default())
}

/// Measure support in the new world frame when trying a nested assembly on its own.
pub(crate) fn prepared_ground_offset_in(
    graph: &crate::assembly::Graph,
    assets: &crate::assets::Prepared,
    scope: &[InstanceId],
    frame: Pose,
) -> Result<f64, String> {
    let mut lowest = f64::INFINITY;
    for body in graph
        .bodies
        .values()
        .filter(|b| b.address.scope.starts_with(scope))
    {
        let pose = crate::mechanics::relative(frame, body.pose);
        let normal = bevy::math::DQuat::from_array(pose.rotation).inverse() * bevy::math::DVec3::Z;
        let support = match &body.solid.geometry {
            Geometry::Sphere(radius) => *radius,
            Geometry::Box(size) => normal.abs().dot(bevy::math::DVec3::from_array(*size)) / 2.,
            Geometry::Cylinder { radius, length } => {
                radius * normal.x.hypot(normal.y) + length / 2. * normal.z.abs()
            }
            Geometry::Capsule { radius, length } => {
                radius + (length / 2. - radius).max(0.) * normal.z.abs()
            }
            Geometry::Imported { .. } | Geometry::Cad(_) => {
                let key = crate::assets::key(&body.source, &body.solid.geometry)
                    .ok_or("Restore or repair the Solid geometry")?;
                let asset = assets
                    .get(&key)
                    .ok_or("Wait for Solid geometry preparation")?;
                // Imported placement uses conservative prepared bounds, without inventing mesh topology.
                let (lo, hi) = asset.bounds;
                let low: [f64; 3] =
                    std::array::from_fn(|i| if normal[i] >= 0. { lo[i] } else { hi[i] });
                -normal.dot(bevy::math::DVec3::from_array(low))
            }
        };
        lowest = lowest.min(pose.position[2] - support);
    }
    if !lowest.is_finite() {
        return Err("The occurrence has no prepared physical geometry".into());
    }
    Ok(-lowest)
}
pub(crate) fn anchoring(
    ui: &mut egui::Ui,
    include: &mut Include,
    graph: Option<&crate::assembly::Graph>,
    scope: &[InstanceId],
) -> bool {
    let mut fixed = matches!(include.placement, Placement::Fixed(_));
    widgets::choice_card::toggle(ui, &mut fixed, "Fixed to Environment");
    if !fixed {
        include.placement = Placement::Free;
        return true;
    }

    let mut options = Vec::new();
    if let Some(graph) = graph {
        let child = crate::assembly::child_scope(scope, &include.id);
        if graph.primary(&child).is_ok() {
            options.push(("Primary body".into(), AnchorTarget::Primary));
        }
        options.extend(
            crate::assembly_ui::body_choices(graph, &child)
                .into_iter()
                .map(|(label, endpoint)| (label, AnchorTarget::Body(endpoint))),
        );
    }
    let Some((_, first)) = options.first() else {
        ui.weak("This occurrence has no body to anchor.");
        return false;
    };
    if matches!(include.placement, Placement::Free) {
        include.placement = Placement::Fixed(Anchor {
            endpoint: first.clone(),
            pose: Pose::default(),
        });
    }
    let Placement::Fixed(anchor) = &mut include.placement else {
        return false;
    };
    let selected = options
        .iter()
        .find(|(_, target)| target == &anchor.endpoint)
        .map_or("Choose a body", |(name, _)| name.as_str());
    widgets::form::stacked_choice(ui, "anchor-body", "Anchor body", selected, |ui| {
        for (label, target) in &options {
            ui.selectable_value(&mut anchor.endpoint, target.clone(), label);
        }
    });
    ui.weak("Only this body is anchored. Internal Joints remain mobile.");
    options.iter().any(|(_, target)| *target == anchor.endpoint)
}

pub(crate) fn placement_available(editor: &Editor) -> bool {
    crate::workbench::scene_authoring_setup(editor) && !crate::try_system::empty_world(editor)
}

pub(crate) fn can_edit_placement(editor: &Editor) -> bool {
    editor.editable() && placement_available(editor)
}

pub(crate) fn participant<'a>(
    editor: &'a Editor,
    id: &ObjectId,
) -> Option<&'a crate::resolution::Occurrence> {
    editor.resolved.as_ref()?.occurrences.iter().find(
        |item| matches!(item.path.instances.as_slice(), [part] if part.as_str() == id.as_str()),
    )
}

pub(crate) fn participant_pose_edit(
    editor: &Editor,
    id: &ObjectId,
    pose: Pose,
) -> Result<Edit, String> {
    let item = participant(editor, id).ok_or("Select a placed participant.")?;
    let (owner, child) = item
        .declaration
        .as_ref()
        .ok_or("Participant has no source.")?;
    let document = editor.document().ok_or("Open a Scene or Scenario.")?;
    if let Definition::Scenario(scenario) = document.definition() {
        let existing = scenario
            .overrides
            .iter()
            .find(|value| &value.occurrence == child);
        if editor.active.as_ref() != Some(owner)
            || existing.is_some_and(|value| value.pose.is_some())
        {
            let mut value = existing.cloned().unwrap_or_else(|| PlacementOverride {
                occurrence: child.clone(),
                pose: None,
                placement: None,
                parameters: Default::default(),
            });
            value.pose = Some(pose);
            return Ok(Edit::SetPlacementOverride(value));
        }
    }
    Ok(Edit::SetPose {
        id: id.clone(),
        pose,
    })
}

pub(crate) fn place_on_ground(editor: &mut Editor) -> Result<(), String> {
    if !can_edit_placement(editor) {
        return Err(
            "Open an editable Scene or Scenario and stop playback before changing placement".into(),
        );
    }
    let offset = ground_offset(editor)?;
    let id = editor
        .selected()
        .ok_or("Select a Scene occurrence")?
        .clone();
    let mut pose = participant(editor, &id)
        .ok_or("Select a Scene participant")?
        .pose;
    pose.position[2] += offset;
    editor.apply(&[participant_pose_edit(editor, &id, pose)?])
}

pub(crate) fn open_placement(editor: &mut Editor, id: &ObjectId) {
    if !can_edit_placement(editor) {
        return;
    }
    if has_draft(editor) {
        editor.fail("Apply or cancel the current Scene editor before opening another task".into());
        return;
    }
    let Some(doc) = editor.document() else {
        return;
    };
    if doc.kind().is_assembly() {
        return;
    }
    let Some(root) = &editor.resolved else { return };
    let Some(resolved) = participant(editor, id) else {
        return;
    };
    let Some((owner, _)) = &resolved.declaration else {
        return;
    };
    let owner_doc = &root.definitions[owner].document;
    let Some(child) = owner_doc
        .definition()
        .children()
        .iter()
        .find(|child| child.id.as_str() == id.as_str())
    else {
        return;
    };
    if editor
        .scene
        .placement
        .as_ref()
        .is_some_and(|form| form.include.id == child.id)
    {
        return;
    }
    let template = (owner != &root.entry).then(|| (owner.clone(), owner_doc.digest()));
    let mut include = child.clone();
    include.pose = resolved.pose;
    include.placement = resolved.placement.clone();
    let original_name = owner_doc.object_name(id);
    include.label = Some(original_name.clone());
    cancel(editor);
    editor.scene.placement = Some(Form {
        source: editor.active.clone().unwrap(),
        revision: doc.digest(),
        original_placement: include.placement.clone(),
        include,
        original_name,
        template,
        fields: Fields::load(editor, id),
        error: None,
    });
}

pub(crate) fn open_environment(editor: &mut Editor) {
    open_environment_form(editor, false);
}

pub(crate) fn can_edit_lighting(editor: &Editor) -> bool {
    editor.editable()
        && !has_draft(editor)
        && crate::workbench::scene_authoring_setup(editor)
        && editor
            .document()
            .is_some_and(|doc| doc.kind() == Kind::Scene)
}

pub(crate) fn open_lighting(editor: &mut Editor) {
    open_environment_form(editor, true);
}

pub(crate) fn lighting_preview(editor: &Editor) -> Option<WorldLighting> {
    editor
        .scene
        .environment
        .as_ref()
        .map(|form| form.value.lighting)
}

fn open_environment_form(editor: &mut Editor, lighting_only: bool) {
    if has_draft(editor) || crate::ui::material::has_draft(editor) {
        editor.fail("Apply or cancel the current Scene editor before opening another task".into());
        return;
    }
    let Some(doc) = editor.document() else { return };
    let (environment, template) = match doc.definition() {
        Definition::Scene(scene) => (scene.environment.clone(), None),
        Definition::Scenario(scenario) if !lighting_only => {
            let Some(link) = scenario.template.clone() else {
                return;
            };
            let Some(root) = editor.resolved.as_ref() else {
                return;
            };
            let Some(world) = root.world.as_ref() else {
                return;
            };
            let inherited_ns = root
                .definitions
                .get(&world.environment_source)
                .and_then(|source| source.document.definition().world())
                .map(|scene| scene.environment.step_ns);
            (
                world.environment.clone(),
                Some(TemplateStep {
                    overridden: link.step_ns.is_some(),
                    link,
                    inherited_ns,
                }),
            )
        }
        _ => return,
    };
    cancel(editor);
    editor.materials = None;
    editor.scene.environment = Some(EnvironmentForm {
        step_ms: environment.step_ns as f64 / 1_000_000.,
        step_field: egui::Id::new(uuid::Uuid::new_v4()),
        template,
        revision: doc.digest(),
        original: environment.clone(),
        value: environment,
        materials: crate::ui::material::Draft::new(&doc),
        lighting_only,
        valid: true,
    });
}
pub(crate) fn has_draft(editor: &Editor) -> bool {
    crate::scenario_ui::has_draft(editor) || has_spatial_draft(editor)
}

pub(crate) fn has_spatial_draft(editor: &Editor) -> bool {
    editor
        .scene
        .frame
        .as_ref()
        .is_some_and(frame::Form::changed)
        || editor.scene.placement.as_ref().is_some_and(Form::changed)
        || editor
            .scene
            .environment
            .as_ref()
            .is_some_and(EnvironmentForm::changed)
}
pub(crate) fn spatial_task_open(editor: &Editor) -> bool {
    editor.scene.placement.is_some()
        || editor.scene.environment.is_some()
        || editor.scene.frame.is_some()
}
pub(crate) fn environment_open(editor: &Editor) -> bool {
    editor.scene.environment.is_some()
}
pub(crate) fn draft_status(editor: &Editor) -> Option<&'static str> {
    if let Some(status) = crate::scenario_ui::draft_status(editor) {
        return Some(status);
    }
    if editor
        .scene
        .frame
        .as_ref()
        .is_some_and(frame::Form::changed)
    {
        return Some("Frame draft · not applied");
    }
    if let Some(form) = editor
        .scene
        .placement
        .as_ref()
        .filter(|form| form.changed())
    {
        return Some(
            if !form.fields.all_valid()
                || form
                    .include
                    .label
                    .as_ref()
                    .is_none_or(|name| name.trim().is_empty())
            {
                "Editor draft invalid · source unchanged"
            } else {
                "Scene placement draft · not applied"
            },
        );
    }
    editor
        .scene
        .environment
        .as_ref()
        .filter(|form| form.changed())
        .map(|_| "Scene environment draft · not applied")
}

#[cfg(test)]
pub(crate) fn cube(editor: &mut Editor) -> Result<(), String> {
    cube_at(
        editor,
        Pose {
            position: [0., 0., 0.5],
            ..Default::default()
        },
    )
}

pub(crate) fn begin_cube(editor: &mut Editor) -> Result<(), String> {
    check_cube(editor)?;
    crate::scene_ui::cancel(editor);
    let mut solid = crate::construction::new_solid(Geometry::Box([0.1; 3]));
    solid.pose.position[2] = 0.05;
    editor.construction.place_solid(solid);
    editor.revision = editor.revision.wrapping_add(1);
    Ok(())
}

fn check_cube(editor: &Editor) -> Result<(), String> {
    if !editor.editable()
        || editor
            .document()
            .is_none_or(|document| !document.kind().is_world())
        || !crate::workbench::scene_authoring_setup(editor)
    {
        return Err("Open the Scene in Design before adding a Box during a run.".into());
    }
    if has_draft(editor)
        || crate::construction::has_draft(editor)
        || crate::mechanism_edit::has_draft(editor)
        || crate::integration_ui::has_draft(editor)
        || crate::assembly_ui::has_draft(editor)
    {
        return Err("Apply or cancel the current task before adding a Box".into());
    }
    Ok(())
}

pub(crate) fn cube_at(editor: &mut Editor, pose: Pose) -> Result<(), String> {
    check_cube(editor)?;
    let active = editor.active.as_ref().ok_or("no Scene")?;
    let base = active.parent().unwrap().join("components");
    std::fs::create_dir_all(&base).map_err(|e| e.to_string())?;
    let base = base.canonicalize().map_err(|e| e.to_string())?;
    if !base.starts_with(&editor.session.as_ref().unwrap().package) {
        return Err("Component directory escapes root".into());
    }
    let uid =
        DefinitionUid::from_bytes(*uuid::Uuid::new_v4().as_bytes()).map_err(|e| e.to_string())?;
    let folder = base.join(uuid::Uuid::new_v4().simple().to_string());
    std::fs::create_dir(&folder)
        .map_err(|e| format!("Could not create Cube package {}: {e}", folder.display()))?;
    let mut session =
        crate::documents::DocumentSession::create(folder, Kind::Component, uid, "Cube")?;
    let solid = crate::construction::new_solid(Geometry::Box([0.1; 3]));
    session.apply(
        &session.entry.clone(),
        &[
            Edit::AddSolid(solid.clone()),
            Edit::SetPrimary(Primary::Body(solid.id)),
        ],
    )?;
    session.save()?;
    crate::assembly_ui::include_at(editor, session.entry, pose)?;
    Ok(())
}
pub fn show(ctx: &egui::Context, editor: &mut Editor) {
    crate::ui::measurements(ctx, editor);
    if editor.pending.is_some() || editor.error.is_some() || editor.recovery.is_some() {
        return;
    }
    frame::show(ctx, editor);
    if let Some(mut form) = editor.scene.placement.take() {
        let editable = can_edit_placement(editor);
        let id = ObjectId::new(form.include.id.as_str()).unwrap();
        let mut open = true;
        let mut apply = false;
        let mut cancel = false;
        let title = editor
            .document()
            .map(|d| {
                if form.template.is_some() {
                    form.original_name.clone()
                } else {
                    d.object_name(&id)
                }
            })
            .unwrap_or_else(|| "Occurrence".into());
        widgets::dialog::task_window(ctx, format!("{title} · Initial placement"))
            .route("placement-editor")
            .open(&mut open)
            .show(ctx, |ui| {
                widgets::dialog::header(
                    ui,
                    crate::ui::icons::Icon::Transform,
                    &title,
                    "Initial placement",
                );
                widgets::dialog::body(ui, "scene-placement-fields", |ui| {
                    ui.add_enabled_ui(editable, |ui| {
                        form.fields.valid = true;
                        if form.template.is_some() {
                            ui.weak("Changes are saved as Scenario placement overrides.");
                        } else {
                            widgets::text_field::inline(
                                ui,
                                if editor
                                    .document()
                                    .is_some_and(|doc| doc.kind() == Kind::Scenario)
                                {
                                    "Name in this Scenario"
                                } else {
                                    "Name in this Scene"
                                },
                                form.include.label.as_mut().unwrap(),
                            );
                        }
                        form.fields.valid &= anchoring(
                            ui,
                            &mut form.include,
                            editor.graph.as_ref(),
                            &editor.occurrence,
                        );
                        ui.add_space(crate::ui::theme::GAP);
                        form.include.pose.position = form.fields.vector(
                            ui,
                            "position",
                            "Position",
                            form.include.pose.position,
                            crate::construction::length_display(editor),
                            false,
                        );
                        let angles = bevy::math::DQuat::from_array(form.include.pose.rotation)
                            .to_euler(bevy::math::EulerRot::XYZ);
                        let v = form.fields.vector(
                            ui,
                            "rotation",
                            "Rotation XYZ",
                            [angles.0, angles.1, angles.2],
                            ("deg", std::f64::consts::PI / 180.),
                            false,
                        );
                        form.include.pose.rotation = bevy::math::DQuat::from_euler(
                            bevy::math::EulerRot::XYZ,
                            v[0],
                            v[1],
                            v[2],
                        )
                        .to_array();
                        if let Some(e) = &form.error {
                            widgets::dialog::notice(
                                ui,
                                widgets::dialog::Tone::Error,
                                "Placement could not be applied",
                                e,
                            );
                        }
                    });
                });
                (apply, cancel) = form_footer(
                    ui,
                    form.changed(),
                    editable
                        && form.fields.valid
                        && form.fields.all_valid()
                        && widgets::numeric::form_valid(ctx)
                        && form
                            .include
                            .label
                            .as_ref()
                            .is_some_and(|n| !n.trim().is_empty()),
                );
            });
        if apply {
            let result = (|| {
                if editor.active.as_ref() != Some(&form.source)
                    || editor.document().unwrap().digest() != form.revision
                {
                    return Err("Source changed; reopen the placement before applying".into());
                }
                let document = editor.document().unwrap();
                let edit = if let Some((template, revision)) = &form.template {
                    let source = crate::resolution::read_source(template)?;
                    if source.digest() != *revision {
                        return Err(
                            "The linked Scene changed. Reopen the placement to review it.".into(),
                        );
                    }
                    let Definition::Scenario(scenario) = document.definition() else {
                        return Err("Open the Scenario first".into());
                    };
                    let parameters = scenario
                        .overrides
                        .iter()
                        .find(|item| item.occurrence == form.include.id)
                        .map(|item| item.parameters.clone())
                        .unwrap_or_default();
                    Edit::SetPlacementOverride(PlacementOverride {
                        occurrence: form.include.id.clone(),
                        pose: Some(form.include.pose),
                        placement: Some(form.include.placement.clone()),
                        parameters,
                    })
                } else {
                    Edit::ReplaceInclude(form.include.clone())
                };
                let mut edits = vec![edit];
                if form.template.is_none()
                    && let Some(label) = &form.include.label
                    && label != &form.original_name
                {
                    edits.push(Edit::Rename {
                        id: id.clone(),
                        label: label.clone(),
                    });
                }
                let mut updated = document.as_ref().clone();
                for edit in &edits {
                    updated = updated.apply(edit).map_err(|error| error.to_string())?;
                }
                if !updated.is_valid() {
                    return Err("Placement is invalid. Check the anchor and finite values.".into());
                }
                editor.apply(&edits)?;
                clear_fields(editor, &form.source, &id);
                Ok(())
            })();
            match result {
                Ok(()) => open = false,
                Err(e) => form.error = Some(e),
            }
        }
        if open && !cancel {
            form.fields.persist(editor, &form.source, &id);
            editor.scene.placement = Some(form);
        } else {
            clear_fields(editor, &form.source, &id);
        }
    }
    if let Some(mut form) = editor.scene.environment.take() {
        let mut open = true;
        let mut apply = false;
        let mut cancel = false;
        let mut step_valid = true;
        let title = if form.lighting_only {
            "World Lighting"
        } else if editor
            .document()
            .is_some_and(|doc| doc.kind() == Kind::Scenario)
        {
            "Scenario · Environment"
        } else {
            "Scene · Environment"
        };
        widgets::dialog::object_editor(ctx, title)
            .route("scene-editor")
            .open(&mut open)
            .show(ctx, |ui| widgets::numeric::form_scope(ui, |ui| {
                use crate::ui::material::Assignment;
                let document = editor.document();
                let current = document.as_ref().is_some_and(|doc| doc.digest() == form.revision);
                if form.materials.showing_editor() {
                    let result = form.materials.assignment_editor(ui, current && editor.editable(), None, |id, target| {
                        let mut users = document.as_ref().map_or_else(Vec::new, |doc| doc.material_users(id));
                        users.retain(|name| name != "Ground");
                        if target == Some(&Assignment::Ground)
                            || form.value.ground_material == MaterialRef::Local(id.clone())
                        {
                            users.push("Ground".into());
                        }
                        users
                    });
                    if let Some((Assignment::Ground, material)) = result {
                        form.value.ground_material = material;
                    }
                    return;
                }
                widgets::dialog::compact_body_with_footer(ui, "scene-environment-fields", if form.changed() { 64. } else { 48. }, |ui| {
                    let environment = &mut form.value;
                    let label_width = (ui.available_width() >= 300.)
                        .then(|| (ui.available_width() * 0.38).clamp(112., 152.));
                    if let Some(template) = &mut form.template {
                        widgets::dialog::section(ui, "World physics");
                        widgets::choice_card::toggle(ui, &mut template.overridden, "Override linked Scene step");
                        if template.overridden {
                            step_valid = step_field(ui, form.step_field, &mut form.step_ms, &mut environment.step_ns, label_width);
                        } else if let Some(ns) = template.inherited_ns {
                            ui.label(format!("Linked Scene step · {} ms", ns as f64 / 1_000_000.));
                        }
                        return;
                    }
                    if !form.lighting_only {
                        widgets::dialog::section(ui, "World physics");
                        step_valid = step_field(ui, form.step_field, &mut form.step_ms, &mut environment.step_ns, label_width);
                        widgets::form::choice(
                            ui,
                            "solver-quality",
                            "Solver quality",
                            environment.solver.label(),
                            |ui| {
                                for quality in [SolverQuality::Standard, SolverQuality::High] {
                                    ui.selectable_value(
                                        &mut environment.solver,
                                        quality,
                                        quality.label(),
                                    );
                                }
                            },
                        )
                        .on_hover_text("High increases solver iterations and allows more collision substeps. Simulation may run slower.");
                        for (axis, v) in ["Gravity X", "Gravity Y", "Gravity Z"].into_iter().zip(&mut environment.gravity) {
                            widgets::Quantity::new(v)
                                .label(axis)
                                .unit("m/s²")
                                .row_with_label_width(ui, label_width);
                        }
                        widgets::dialog::section(ui, "Ground");
                        widgets::choice_card::toggle(
                            ui,
                            &mut environment.ground,
                            "Built-in ground",
                        );
                        if environment.ground {
                            let selected = form.materials.name(&environment.ground_material);
                            widgets::dialog::disclosure(
                                ui,
                                &format!("Ground material · {selected}"),
                                egui::Id::new("environment-ground-material"),
                                false,
                                |ui| form.materials.pick(ui, &mut environment.ground_material, Assignment::Ground, None, true),
                            );
                        }
                    }
                    if form.lighting_only {
                        lighting_fields(ui, &mut environment.lighting);
                    } else if crate::workbench::scene_authoring_setup(editor) {
                        widgets::dialog::disclosure(
                            ui,
                            "Lighting",
                            egui::Id::new("environment-lighting"),
                            false,
                            |ui| {
                                lighting_fields(ui, &mut environment.lighting);
                            },
                        );
                    }
                    if editor.run.state.mode != crate::run::Mode::Stopped {
                        widgets::dialog::notice(
                            ui,
                            widgets::dialog::Tone::Info,
                            "Simulation in progress",
                            "Apply the edits, then restart the simulation to use them.",
                        );
                    }
                });
                form.valid = step_valid && widgets::numeric::form_valid(ctx) && form.materials.valid();
                if !current {
                    ui.colored_label(theme::WARNING.color(), "Source changed. Cancel and reopen Environment to review the current values.");
                }
                if form.changed() && form.valid {
                    ui.weak("Unapplied changes");
                }
                (apply, cancel) = form_footer(ui, form.changed(), form.valid && current && editor.editable());
            }));
        if apply {
            let edits = if let Some(template) = form.template.as_ref() {
                let mut link = template.link.clone();
                link.step_ns = template.overridden.then_some(form.value.step_ns);
                vec![Edit::SetTemplate(link)]
            } else {
                let mut edits = form.materials.edits();
                edits.push(Edit::SetEnvironment(form.value.clone()));
                edits
            };
            match editor.apply(&edits) {
                Ok(()) => open = false,
                Err(e) => editor.fail(e),
            }
        }
        if open && !cancel {
            editor.scene.environment = Some(form);
        }
    }
}

fn step_field(
    ui: &mut egui::Ui,
    id: egui::Id,
    ms: &mut f64,
    ns: &mut u64,
    label_width: Option<f32>,
) -> bool {
    ui.push_id(id, |ui| {
        widgets::Quantity::new(ms)
            .label("Physics step")
            .unit("ms")
            .range(0.1..=100.)
            .row_with_label_width(ui, label_width)
            .on_hover_text(
                "Driver and sensor periods must be whole multiples of the physics step.",
            );
    });
    if let Some(step) = step_nanoseconds(*ms) {
        *ns = step;
        true
    } else {
        ui.colored_label(
            theme::ERROR.color(),
            "Enter 0.1 to 100 ms with up to six decimal places.",
        );
        false
    }
}

fn step_nanoseconds(milliseconds: f64) -> Option<u64> {
    if !(0.1..=100.).contains(&milliseconds) {
        return None;
    }
    let nanoseconds = (milliseconds * 1_000_000.).round() as u64;
    (nanoseconds as f64 / 1_000_000. == milliseconds).then_some(nanoseconds)
}

fn lighting_fields(ui: &mut egui::Ui, light: &mut WorldLighting) {
    widgets::dialog::section(ui, "Sun");
    let sun_fields = |ui: &mut egui::Ui, light: &mut WorldLighting, label_width| {
        light_quantities(
            ui,
            label_width,
            [
                ("Azimuth", &mut light.azimuth_deg, "deg", 0.5, -180. ..=180.),
                (
                    "Elevation",
                    &mut light.elevation_deg,
                    "deg",
                    0.5,
                    -90. ..=90.,
                ),
                (
                    "Illuminance",
                    &mut light.sun_lux,
                    "lx",
                    100.,
                    0. ..=150_000.,
                ),
            ],
        );
    };
    let globe_gap = 12.;
    let side_by_side = ui.available_width() >= sun::GLOBE_WIDTH + globe_gap + 180.;
    if side_by_side {
        ui.horizontal_top(|ui| {
            let field_gap = ui.spacing().item_spacing.x;
            ui.spacing_mut().item_spacing.x = globe_gap;
            sun::globe(ui, light);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.x = field_gap;
                sun_fields(ui, light, Some(72.));
            });
        });
    } else {
        sun::globe(ui, light);
        sun_fields(ui, light, None);
    }
    widgets::choice_card::toggle(ui, &mut light.shadows, "Cast sun shadows");
    widgets::dialog::section(ui, "Environment");
    light_quantities(
        ui,
        None,
        [
            (
                "Ambient light",
                &mut light.ambient,
                "cd/m²",
                5.,
                0. ..=20_000.,
            ),
            ("Sky brightness", &mut light.background, "", 0.01, 0. ..=4.),
            (
                "Camera exposure",
                &mut light.exposure_ev,
                "EV",
                0.1,
                -4. ..=20.,
            ),
        ],
    );
}

fn light_quantities(
    ui: &mut egui::Ui,
    label_width: Option<f32>,
    fields: [(&str, &mut f64, &str, f64, std::ops::RangeInclusive<f64>); 3],
) {
    for (label, value, unit, speed, range) in fields {
        widgets::Quantity::new(value)
            .label(label)
            .unit(unit)
            .speed(speed)
            .range(range)
            .row_with_label_width(ui, label_width);
    }
}

pub fn cancel(editor: &mut Editor) -> bool {
    let mut changed = editor.scene.environment.take().is_some();
    changed |= frame::cancel(editor);
    if let Some(form) = editor.scene.placement.take() {
        clear_fields(
            editor,
            &form.source,
            &ObjectId::new(form.include.id.as_str()).unwrap(),
        );
        changed = true;
    }
    changed
}

#[cfg(test)]
mod qualification {
    use super::*;

    #[test]
    fn applying_a_placement_rename_updates_saved_source_and_undo() {
        use crate::ui_qualification::{click, context};

        let dir = tempfile::tempdir().unwrap();
        let mut session = crate::documents::DocumentSession::create(
            dir.path(),
            Kind::Scene,
            DefinitionUid::from_bytes([47; 16]).unwrap(),
            "Placement rename",
        )
        .unwrap();
        session.save().unwrap();
        let mut editor = Editor::testing(session);
        cube(&mut editor).unwrap();
        editor.save().unwrap();
        let id = editor.selected().unwrap().clone();
        let ctx = context();
        click(&ctx, &mut editor, "Edit placement…");
        editor.scene.placement.as_mut().unwrap().include.label = Some("Lifted Cube".into());
        click(&ctx, &mut editor, "Apply");
        assert!(!spatial_task_open(&editor));
        assert_eq!(editor.document().unwrap().object_name(&id), "Lifted Cube");
        editor.save().unwrap();
        let path = dir.path().join("scene.xml");
        assert!(
            std::fs::read_to_string(&path)
                .unwrap()
                .contains("label=\"Lifted Cube\"")
        );
        let session = editor.session.as_mut().unwrap();
        assert!(session.undo().unwrap());
        assert_eq!(
            session.files()[&path.canonicalize().unwrap()]
                .document
                .object_name(&id),
            "Cube"
        );
    }

    #[test]
    fn native_fixed_placement_expansion_keeps_actions_visible_and_drafts_unapplied() {
        let dir = tempfile::tempdir().unwrap();
        let mut session = crate::documents::DocumentSession::create(
            dir.path(),
            Kind::Scene,
            DefinitionUid::from_bytes([46; 16]).unwrap(),
            "Placement review",
        )
        .unwrap();
        session.save().unwrap();
        let mut editor = Editor::testing(session);
        cube(&mut editor).unwrap();
        let id = ObjectId::new(
            editor.document().unwrap().definition().children()[0]
                .id
                .as_str(),
        )
        .unwrap();
        editor.select(id.clone());
        open_placement(&mut editor, &id);
        let original = editor.document().unwrap().digest();
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        ctx.enable_accesskit();
        ctx.data_mut(|d| {
            d.insert_temp(egui::Id::new("native-tool-window"), true);
            d.insert_temp(
                egui::Id::new("native-modal-id"),
                "placement-editor".to_owned(),
            );
        });
        let draw = |editor: &mut Editor, size, events| {
            ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                    focused: true,
                    events,
                    ..Default::default()
                },
                |_| show(&ctx, editor),
            )
        };
        let size = egui::vec2(560., 480.);
        draw(&mut editor, size, vec![]).drop_without_applying_deltas();
        let out = draw(&mut editor, size, vec![]);
        let rect = out
            .platform_output
            .accesskit_update
            .as_ref()
            .unwrap()
            .nodes
            .iter()
            .find(|(_, n)| n.label() == Some("Fixed to Environment"))
            .unwrap()
            .1
            .bounds()
            .unwrap();
        let at = egui::pos2(
            ((rect.x0 + rect.x1) / 2.) as f32,
            ((rect.y0 + rect.y1) / 2.) as f32,
        );
        out.drop_without_applying_deltas();
        for pressed in [true, false] {
            draw(
                &mut editor,
                size,
                vec![
                    egui::Event::PointerMoved(at),
                    egui::Event::PointerButton {
                        pos: at,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            )
            .drop_without_applying_deltas();
        }
        assert!(matches!(
            editor.scene.placement.as_ref().unwrap().include.placement,
            Placement::Fixed(_)
        ));
        for size in [size, egui::vec2(420., 300.)] {
            for _ in 0..3 {
                let out = draw(&mut editor, size, vec![]);
                for name in ["Apply", "Cancel"] {
                    let rect = out
                        .platform_output
                        .accesskit_update
                        .as_ref()
                        .unwrap()
                        .nodes
                        .iter()
                        .find(|(_, n)| n.label() == Some(name))
                        .unwrap()
                        .1
                        .bounds()
                        .unwrap();
                    assert!(
                        rect.x0 >= 0.
                            && rect.y0 >= 0.
                            && rect.x1 <= size.x as f64
                            && rect.y1 <= size.y as f64,
                        "{name} clipped at {size:?}: {rect:?}"
                    );
                }
                out.drop_without_applying_deltas();
            }
        }
        assert_eq!(editor.document().unwrap().digest(), original);
        cancel(&mut editor);
        assert_eq!(editor.document().unwrap().digest(), original);
    }

    #[test]
    fn add_cube_creates_and_captures_an_owned_passive_component() {
        let directory = tempfile::tempdir().unwrap();
        let mut session = crate::documents::DocumentSession::create(
            directory.path(),
            Kind::Scene,
            DefinitionUid::from_bytes([93; 16]).unwrap(),
            "Room",
        )
        .unwrap();
        session.save().unwrap();
        let mut editor = Editor::testing(session);
        cube(&mut editor).unwrap();
        editor.save().unwrap();
        let entry = editor.session.as_ref().unwrap().entry.clone();
        let prepared =
            crate::run::Prepared::capture(&entry, &std::sync::atomic::AtomicBool::new(false))
                .unwrap();
        assert_eq!(prepared.graph.bodies.len(), 1);
        assert!(prepared.powered.hosts.is_empty());
        let body = prepared.graph.bodies.values().next().unwrap();
        assert_eq!(body.pose.position, [0., 0., 0.5]);
        assert!(body.source.is_file());
        assert!(matches!(
            prepared.root.root().definition().children()[0].reference,
            Reference::Owned(_)
        ));
    }
}

#[cfg(test)]
mod timestep_qualification {
    use super::step_nanoseconds;

    #[test]
    fn millisecond_step_preserves_whole_nanoseconds() {
        for ns in [
            100_000,
            100_001,
            1_999_999,
            2_000_000,
            29_999_999,
            99_999_999,
            100_000_000,
        ] {
            assert_eq!(step_nanoseconds(ns as f64 / 1_000_000.), Some(ns));
        }
        for ms in [0.09, 2.000_000_1, 99.999_999_9, 100.000_001, f64::NAN] {
            assert_eq!(step_nanoseconds(ms), None);
        }
    }
}
