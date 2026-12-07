//! Owner-scoped mechanism transactions. Preview and commit share the same source edits.
use crate::source::*;
use crate::{
    app::Editor,
    assembly::{Address, Graph},
    construction::{Fields, clear_fields},
    integration_ui::timing,
    mechanics,
    ui::{theme, widgets},
};
use bevy::math::{DQuat, EulerRot};
use bevy_egui::egui;
pub(crate) fn measurement_fields<const N: usize>(
    ui: &mut egui::Ui,
    fields: &mut Fields,
    key: &str,
    model: &mut MeasurementModel<N>,
    channels: [(&str, &str); N],
    [period_ns, age_ns]: [u64; 2],
    context: timing::Context,
) {
    widgets::dialog::disclosure(ui, "Measurement model", egui::Id::new(key), false, |ui| {
        model.delay_ns = timing::delivery_delay(
            ui,
            fields,
            &format!("{key}_delay"),
            model.delay_ns,
            period_ns,
            age_ns,
            context,
        );
        let mut bounded = model.range.is_some();
        widgets::choice_card::toggle(ui, &mut bounded, "Limit measurement range");
        model.range = bounded.then(|| model.range.unwrap_or([1000.; N]));
        for (axis, (label, unit)) in channels.into_iter().enumerate() {
            if N > 1 {
                ui.strong(label);
            }
            model.bias[axis] = fields.number(
                ui,
                &format!("{key}_{axis}_bias"),
                "Bias",
                model.bias[axis],
                (unit, 1.),
                false,
            );
            model.noise[axis] = fields.number(
                ui,
                &format!("{key}_{axis}_noise"),
                "Noise half-width",
                model.noise[axis],
                (unit, 1.),
                false,
            );
            if let Some(range) = model.range.as_mut() {
                range[axis] = fields.number(
                    ui,
                    &format!("{key}_{axis}_range"),
                    "Saturation magnitude",
                    range[axis],
                    (unit, 1.),
                    true,
                );
            }
        }
    });
}
use phoxal::model::identity::{InstanceId, ObjectId, SourceDigest};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
};

/// Transform a complete owner-visible physical group without editing a private child body.
pub fn group_edits(
    graph: &Graph,
    definition: &Definition,
    scope: &[InstanceId],
    group: &BTreeSet<Address>,
    delta: Pose,
) -> Result<Vec<Edit>, String> {
    graph.require_attachment_frames()?;
    if group.iter().any(|a| !a.scope.starts_with(scope)) {
        return Err("This group extends outside the active definition. Edit the connection in its containing owner.".into());
    }
    let base = graph.placements.get(scope).copied().unwrap_or_default();
    let local_delta = mechanics::compose(mechanics::relative(base, delta), base);
    let mut edits = Vec::new();
    if let Definition::Assembly(c) = definition {
        for solid in &c.solids {
            if group.contains(&Address {
                scope: scope.to_vec(),
                object: solid.id.clone(),
            }) {
                edits.push(Edit::SetPose {
                    id: solid.id.clone(),
                    pose: mechanics::compose(local_delta, solid.pose),
                });
            }
        }
    }
    for child in definition.children() {
        let child_scope = crate::assembly::child_scope(scope, &child.id);
        let bodies = graph
            .bodies
            .keys()
            .filter(|a| a.scope.starts_with(&child_scope))
            .collect::<Vec<_>>();
        if bodies.iter().any(|a| group.contains(*a)) {
            if !bodies.iter().all(|a| group.contains(*a)) {
                return Err(format!(
                    "Moving {} would split its internal mechanism. Enter its definition to edit it.",
                    child.id
                ));
            }
            edits.push(Edit::SetPose {
                id: ObjectId::new(child.id.as_str()).unwrap(),
                pose: mechanics::compose(local_delta, child.pose),
            });
        }
    }
    Ok(edits)
}

fn cut_group(graph: &Graph, edge: &Address, body: &Address) -> BTreeSet<Address> {
    let mut graph = graph.clone();
    graph.constraints.retain(|c| &c.address != edge);
    let nodes = graph.bodies.keys().cloned().collect();
    graph
        .groups(&nodes)
        .into_iter()
        .find(|g| g.contains(body))
        .unwrap_or_default()
}

pub fn attachment_edits(
    graph: &Graph,
    definition: &Definition,
    scope: &[InstanceId],
    attachment: Attachment,
) -> Result<Vec<Edit>, String> {
    if definition
        .integration()
        .and_then(|i| i.attachments.iter().find(|a| a.id == attachment.id))
        .is_some_and(|old| {
            old.a == attachment.a
                && old.b == attachment.b
                && old.frame_a == attachment.frame_a
                && old.frame_b == attachment.frame_b
        })
    {
        // Acknowledging current geometry/contact policy does not move a body or reinterpret a
        // constraint cycle. Only actual frame/endpoint edits require a movable closure.
        return Ok(vec![Edit::ReplaceAttachment(attachment)]);
    }
    let a = graph.endpoint(scope, &attachment.a)?;
    let b = graph.endpoint(scope, &attachment.b)?;
    let group = cut_group(
        graph,
        &Address {
            scope: scope.to_vec(),
            object: attachment.id.clone(),
        },
        &b.body,
    );
    if group.contains(&a.body) {
        return Err("This attachment closes a constraint cycle. Disconnect another attachment before changing its pose.".into());
    }
    let desired = mechanics::compose(
        mechanics::compose(graph.world(&a)?, attachment.frame_a),
        mechanics::source(
            mechanics::rigid(mechanics::compose(b.frame, attachment.frame_b)).inverse(),
        ),
    );
    let delta = mechanics::compose(
        desired,
        mechanics::source(mechanics::rigid(graph.bodies[&b.body].pose).inverse()),
    );
    let mut edits = group_edits(graph, definition, scope, &group, delta)?;
    edits.push(Edit::ReplaceAttachment(attachment));
    Ok(edits)
}

pub(crate) fn validate_joint_travel(
    kind: JointKind,
    initial: f64,
    limits: Option<[f64; 2]>,
) -> Result<(), &'static str> {
    if kind == JointKind::Fixed && (initial != 0. || limits.is_some()) {
        return Err("A fixed Joint has no travel.");
    }
    if !initial.is_finite() {
        return Err("Enter a finite initial coordinate.");
    }
    if let Some([lower, upper]) = limits {
        if !lower.is_finite() || !upper.is_finite() || lower > upper {
            return Err("Enter ordered lower and upper travel limits.");
        }
        if initial < lower || initial > upper {
            return Err("The initial coordinate must be within the travel limits.");
        }
    }
    Ok(())
}

/// A nonzero change needs one independent movable side of the Joint in this assembly.
pub(crate) fn require_independent_joint(
    graph: &Graph,
    scope: &[InstanceId],
    joint: &Joint,
) -> Result<(), String> {
    let address = |id: &ObjectId| Address {
        scope: scope.to_vec(),
        object: id.clone(),
    };
    let edge = address(&joint.id);
    let group = cut_group(graph, &edge, &address(&joint.b));
    if group.contains(&address(&joint.a)) {
        return Err("Initial pose is ambiguous in this constraint cycle. Disconnect the cycle before changing the Joint.".into());
    }
    Ok(())
}

fn replace_joint(
    graph: &Graph,
    scope: &[InstanceId],
    original: &Joint,
    mut candidate: Joint,
    initial: f64,
) -> Result<Edit, String> {
    validate_joint_travel(candidate.kind, initial, candidate.limits)?;
    if initial != original.initial {
        require_independent_joint(graph, scope, &candidate)?;
    }
    candidate.initial = initial;
    Ok(Edit::ReplaceJoint(candidate))
}

#[derive(Default)]
pub struct State {
    form: Option<Form>,
    pub preview: Vec<Edit>,
    pub graph: Option<Graph>,
}
struct Form {
    camera: Option<crate::viewport::EditorFraming>,
    frame_joint_pending: bool,
    original: Operation,
    original_name: String,
    source: PathBuf,
    revision: FormRevision,
    fields: Fields,
    operation: Operation,
    error: Option<String>,
    name: String,
    timing_review: Option<timing::Review>,
}
enum FormRevision {
    Joint {
        source: SourceDigest,
        seen_assets: BTreeMap<crate::assets::Key, [u8; 32]>,
    },
    Attachment(SourceDigest),
}

impl FormRevision {
    fn capture(editor: &Editor, operation: &Operation) -> Result<Self, String> {
        match operation {
            Operation::Joint { .. } => Ok(Self::Joint {
                source: editor.authoring_digest_with_assets([])?,
                seen_assets: editor
                    .assets
                    .ready
                    .iter()
                    .map(|(key, asset)| (key.clone(), asset.cache_key))
                    .collect(),
            }),
            Operation::Attachment { .. } => Ok(Self::Attachment(editor.authoring_digest()?)),
        }
    }

    fn observe_ready_assets(&mut self, editor: &Editor) {
        if let Self::Joint { seen_assets, .. } = self {
            // Loading an authored model for the first time does not change the joint draft.
            for (key, asset) in &editor.assets.ready {
                if !seen_assets.contains_key(key) {
                    seen_assets.insert(key.clone(), asset.cache_key);
                }
            }
        }
    }

    fn matches(&self, editor: &Editor) -> Result<bool, String> {
        match self {
            Self::Joint {
                source,
                seen_assets,
            } => Ok(editor.authoring_digest_with_assets([])? == *source
                && seen_assets.iter().all(|(key, before)| {
                    editor
                        .assets
                        .ready
                        .get(key)
                        .is_some_and(|asset| asset.cache_key == *before)
                })),
            Self::Attachment(before) => Ok(editor.authoring_digest()? == *before),
        }
    }
}
impl Form {
    fn has_draft(&self) -> bool {
        self.fields.has_changes()
            || self.name != self.original_name
            || self.operation != self.original
    }

    fn inspects_read_only_attachment(&self, editor: &Editor) -> bool {
        matches!(&self.original, Operation::Attachment { .. }) && !editor.editable()
    }
}
#[derive(Clone, PartialEq)]
enum Operation {
    Joint { joint: Box<Joint>, initial: f64 },
    Attachment { attachment: Box<Attachment> },
}
impl Operation {
    fn id(&self) -> ObjectId {
        match self {
            Self::Joint { joint, .. } => joint.id.clone(),
            Self::Attachment { attachment } => attachment.id.clone(),
        }
    }
}
pub fn edit_attachment(editor: &mut Editor, id: &ObjectId) {
    if let Some(attachment) = editor.document().and_then(|doc| {
        doc.definition()
            .integration()
            .and_then(|i| i.attachments.iter().find(|a| &a.id == id))
            .cloned()
    }) {
        begin(
            editor,
            Operation::Attachment {
                attachment: Box::new(attachment),
            },
        );
    }
}
pub fn edit_joint(editor: &mut Editor, id: &ObjectId) {
    if let Some(doc) = editor.document()
        && let Definition::Assembly(component) = doc.definition()
        && let Some(joint) = component.joints.iter().find(|joint| &joint.id == id)
    {
        begin(
            editor,
            Operation::Joint {
                joint: Box::new(joint.clone()),
                initial: joint.initial,
            },
        );
    }
}
pub(crate) fn review_sampling(editor: &mut Editor, joint: &ObjectId, review: timing::Review) {
    if let Some(form) = &mut editor.mechanism.form
        && matches!(&form.operation, Operation::Joint { joint: model, .. } if &model.id == joint)
    {
        form.timing_review = Some(review);
    }
}
fn begin(editor: &mut Editor, operation: Operation) {
    if crate::construction::has_draft(editor)
        || crate::integration_ui::has_draft(editor)
        || has_draft(editor)
    {
        editor.fail("Apply or cancel the current editor draft before changing tasks".into());
        return;
    }
    crate::construction::cancel(editor);
    crate::integration_ui::cancel(editor);
    crate::workbench::spatial::cancel(editor);
    crate::assembly_ui::cancel(editor);
    let revision = match FormRevision::capture(editor, &operation) {
        Ok(revision) => revision,
        Err(error) => {
            editor.fail(error);
            return;
        }
    };
    let id = operation.id();
    let doc = editor.document().unwrap();
    let name = doc
        .object_element(id.as_str())
        .and_then(|i| doc.syntax().elements()[i].attribute("label"))
        .map(|a| a.value().to_owned())
        .unwrap_or_else(|| doc.object_name(&id));
    if doc.object_element(id.as_str()).is_some() {
        editor.select(id.clone());
    }
    editor.mechanism.form = Some(Form {
        camera: editor
            .document()
            .is_some_and(|doc| doc.kind().is_assembly())
            .then(|| crate::viewport::EditorFraming::new(editor)),
        frame_joint_pending: matches!(&operation, Operation::Joint { .. }),
        original: operation.clone(),
        original_name: name.clone(),
        source: editor.active.clone().unwrap(),
        revision,
        fields: Fields::load(editor, &id),
        operation,
        error: None,
        name,
        timing_review: None,
    });
}

pub(crate) fn frame_joint_review(editor: &mut Editor) {
    let Some(form) = &mut editor.mechanism.form else {
        return;
    };
    if editor.active.as_ref() != Some(&form.source)
        || !std::mem::take(&mut form.frame_joint_pending)
    {
        return;
    }
    let Operation::Joint { joint, .. } = &form.operation else {
        return;
    };
    let parts = [joint.a.clone(), joint.b.clone()].map(|object| Address {
        scope: editor.occurrence.clone(),
        object,
    });
    if let Some(mut framing) = form.camera.take() {
        framing.fit_initial_pair(editor, parts);
        editor.mechanism.form.as_mut().unwrap().camera = Some(framing);
    }
}

pub(crate) fn draft_status(editor: &Editor) -> Option<&'static str> {
    let form = editor.mechanism.form.as_ref()?;
    let has_draft = form.has_draft();
    if !has_draft && form.inspects_read_only_attachment(editor) {
        return None;
    }
    if !form.fields.valid || !form.fields.all_valid() {
        Some("Editor draft invalid · source unchanged")
    } else if has_draft {
        Some("Editor draft · not applied")
    } else {
        None
    }
}
pub(crate) fn pose(
    ui: &mut egui::Ui,
    editor: &Editor,
    fields: &mut Fields,
    prefix: &str,
    p: &mut Pose,
) {
    let frame_precision = |spec: &mut widgets::numeric::Spec<'_>| {
        spec.precision = 6;
        spec.trim_trailing_zeros = true;
    };
    p.position = fields.vector_with_spec(
        ui,
        &format!("{prefix}.position"),
        "Position",
        p.position,
        crate::construction::length_display(editor),
        frame_precision,
    );
    let (x, y, z) = DQuat::from_array(p.rotation).to_euler(EulerRot::XYZ);
    let [x, y, z] = fields.vector_with_spec(
        ui,
        &format!("{prefix}.rotation"),
        "Rotation XYZ",
        [x, y, z],
        ("deg", std::f64::consts::PI / 180.),
        frame_precision,
    );
    if (x, y, z) != DQuat::from_array(p.rotation).to_euler(EulerRot::XYZ) {
        p.rotation = DQuat::from_euler(EulerRot::XYZ, x, y, z).to_array();
    }
}

fn inspect_attachment(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    attachment: &Attachment,
    needs_review: bool,
) {
    ui.weak("Read-only attachment");
    crate::workbench::relationships::endpoints(
        ui,
        editor,
        ("Parent", &attachment.a),
        ("Attached", &attachment.b),
    );
    if needs_review {
        ui.colored_label(
            theme::WARNING.color(),
            "The saved geometry needs review. Use Attachment fit to check the connection.",
        );
    }
    for (label, frame) in [
        ("Parent offset", attachment.frame_a),
        ("Attached offset", attachment.frame_b),
    ] {
        ui.add_space(6.);
        ui.strong(label);
        // Inspector vectors convert saved SI values using the same display preferences as pose fields.
        widgets::inspector::vector(ui, "Position", "m", frame.position);
        let (x, y, z) = DQuat::from_array(frame.rotation).to_euler(EulerRot::XYZ);
        widgets::inspector::vector(ui, "Rotation XYZ", "rad", [x, y, z]);
    }
    ui.add_space(6.);
    widgets::inspector::readout(
        ui,
        "Contact setting",
        if attachment.collide {
            "Keep contact"
        } else {
            "Suppress contact"
        },
        "",
    );
}

fn operation_edits(editor: &Editor, operation: &Operation) -> Result<Vec<Edit>, String> {
    let graph = editor.graph.as_ref().ok_or("Mechanism is unresolved")?;
    let doc = editor.document().ok_or("Source closed")?;
    match operation {
        Operation::Joint { joint, initial } => {
            let Definition::Assembly(c) = doc.definition() else {
                return Err("Open a System".into());
            };
            let original = c
                .joints
                .iter()
                .find(|j| j.id == joint.id)
                .ok_or("Joint was removed")?;
            Ok(vec![replace_joint(
                graph,
                &editor.occurrence,
                original,
                (**joint).clone(),
                *initial,
            )?])
        }
        Operation::Attachment { attachment } => {
            let mut attachment = (**attachment).clone();
            crate::assets::acknowledge_attachment(
                graph,
                &editor.assets.ready,
                &editor.occurrence,
                &mut attachment,
            )?;
            attachment_edits(graph, doc.definition(), &editor.occurrence, attachment)
        }
    }
}
pub(crate) fn preview_graph(editor: &Editor, edits: &[Edit]) -> Result<Graph, String> {
    let session = editor.session.as_ref().ok_or("No source session")?;
    let mut document = (*editor.document().ok_or("No active source")?).clone();
    for edit in edits {
        document = document.apply(edit).map_err(|error| error.message)?;
    }
    let mut overlay = session
        .files()
        .iter()
        .map(|(p, s)| (p.clone(), s.document.clone()))
        .collect::<crate::resolution::Overlay>();
    overlay.insert(
        editor.active.clone().unwrap(),
        std::sync::Arc::new(document),
    );
    let candidate = crate::resolution::resolve_with(&session.entry, &overlay)?;
    let current = editor
        .resolved
        .as_ref()
        .ok_or("The current source has not resolved")?;
    let frames =
        crate::assets::mount_frames::for_preview(&editor.assets.mount_frames, current, &candidate);
    Ok(Graph::build_with_mount_frames(&candidate, &frames))
}
pub fn show(ctx: &egui::Context, editor: &mut Editor) {
    crate::ui::measurements(ctx, editor);
    let Some(mut form) = editor.mechanism.form.take() else {
        return;
    };
    if editor.active.as_ref() != Some(&form.source)
        || editor.pending.is_some()
        || editor.error.is_some()
        || editor.recovery.is_some()
    {
        editor.mechanism.preview.clear();
        editor.mechanism.graph = None;
        editor.mechanism.form = Some(form);
        return;
    }
    form.revision.observe_ready_assets(editor);
    let id = form.operation.id();
    let timing_context = form.timing_review.map_or_else(
        || timing::Context::for_editor(editor),
        |review| review.context,
    );
    let mut open = true;
    let mut commit = false;
    let mut cancel = false;
    let name = editor
        .document()
        .map(|d| d.object_name(&id))
        .unwrap_or_else(|| form.name.clone());
    let title = match &form.operation {
        Operation::Joint { joint, .. } => format!("{name} · {:?} Joint", joint.kind),
        Operation::Attachment { .. } => format!("{name} · Attachment"),
    };
    let inspect_only = form.inspects_read_only_attachment(editor);
    let attachment_review = matches!(&form.operation, Operation::Attachment { .. })
        .then(|| {
            let address = Address {
                scope: editor.occurrence.clone(),
                object: id.clone(),
            };
            editor
                .graph
                .as_ref()
                .and_then(|graph| editor.assets.attachment_reviews(graph).remove(&address))
        })
        .flatten();
    let window=widgets::dialog::object_editor(ctx, title).route("mechanism-editor").id(egui::Id::new(("mechanism-task", &editor.active, &id))).open(&mut open).show(ctx, |ui| {
        if inspect_only
            && let Operation::Attachment { attachment } = &form.original
        {
            widgets::dialog::compact_body_with_footer(ui, "mechanism-fields", 72., |ui| {
                inspect_attachment(ui, editor, attachment, attachment_review.is_some());
            });
            cancel = widgets::dialog::Footer {
                accept: "",
                enabled: false,
                dismiss: "Done",
                remove: None,
            }.show(ui).dismiss;
            return;
        }
        form.fields.valid = true;
        let footer_height = 72.
            + if form.error.is_some() { 80. } else { 0. }
            + if !form.fields.all_valid() { 48. } else { 0. };
        widgets::dialog::compact_body_with_footer(ui, "mechanism-fields", footer_height, |ui| {
            widgets::text_field::inline(ui, "Name", &mut form.name);
            let timing_focus = form.timing_review.as_mut().and_then(|review| review.take_focus(ui));
            match &mut form.operation {

                Operation::Joint { joint, initial } => {
                    crate::workbench::relationships::endpoints(ui, editor, ("Reference", &Endpoint::Solid(joint.a.clone())), ("Connected", &Endpoint::Solid(joint.b.clone())));
                    let unit = if joint.kind == JointKind::Rotational { "rad" } else { "m" };
                    if joint.kind != JointKind::Fixed {
                        let length = joint.axis.iter().map(|v|v*v).sum::<f64>().sqrt();
                        if length < 1e-9 { form.fields.valid=false; }
                        let (display_unit, display_factor) = crate::ui::quantity::preferred(ui.ctx(), unit, 1.);
                        *initial = form.fields.number(ui, "initial", if joint.kind==JointKind::Rotational { "Initial angle" } else { "Initial position" }, *initial, (unit,1.), false);
                        if let Err(message) = validate_joint_travel(joint.kind, *initial, joint.limits) {
                            ui.colored_label(theme::ERROR.color(), message);
                        }
                        let limits_label = joint.limits.map_or_else(
                            || "Travel limits · unrestricted".to_owned(),
                            |[lo, hi]| format!("Travel limits · {} to {} {}", widgets::property_row::display_number(ui, lo/display_factor), widgets::property_row::display_number(ui, hi/display_factor), crate::ui::quantity::symbol(display_unit)),
                        );
                        egui::CollapsingHeader::new(limits_label).id_salt("joint-travel-limits").show(ui, |ui| {
                            let mut limited = joint.limits.is_some();
                            widgets::choice_card::toggle(ui, &mut limited, "Limit travel");
                            joint.limits = if limited { let [lo,hi]=joint.limits.unwrap_or_else(|| crate::construction::default_joint_limits(joint.kind, *initial)); Some([form.fields.number(ui,"minimum","Lower limit",lo,(unit,1.),false),form.fields.number(ui,"maximum","Upper limit",hi,(unit,1.),false)]) } else { None };
                        });
                        form.fields.valid &= validate_joint_travel(joint.kind, *initial, joint.limits).is_ok();
                        if timing_focus.is_some() {
                            widgets::dialog::reveal_disclosure(ui, egui::Id::new("joint-encoder"));
                        }
                        if ["joint-actuation", "joint-encoder", "joint-brake"].iter().any(|section| {
                            ui.data(|data| data.get_temp::<bool>(egui::Id::new(section).with("reveal"))).unwrap_or(false)
                        }) {
                            widgets::dialog::reveal_disclosure(ui, egui::Id::new("joint-capabilities"));
                        }
                        let capabilities = widgets::dialog::disclosure(ui, "Manage capabilities", egui::Id::new("joint-capabilities"), false, |ui| {
                        let requested_actuation = ui.data(|data| data.get_temp::<bool>(egui::Id::new("joint-actuation").with("reveal"))).unwrap_or(false);
                        let actuation = widgets::dialog::disclosure(ui,"Actuation",egui::Id::new("joint-actuation"),false,|ui| {
                        let mut enabled=joint.actuation.is_some(); widgets::choice_card::toggle(ui, &mut enabled,"Enable Actuation");
                        if enabled {
                            let position_targets = joint.position_target_limits().is_some();
                            let a=joint.actuation.get_or_insert(Actuation{maximum_effort:1.,maximum_speed:10.,idle_w:0.1,maximum_w:10.,stall_loss_w:0.,response:None,servo:None});
                            let effort_unit=if joint.kind==JointKind::Rotational{"N m"}else{"N"};
                            let effort_label = if joint.kind == JointKind::Rotational { "Maximum torque" } else { "Maximum force" };
                            a.maximum_effort=form.fields.number(ui,"effort",effort_label,a.maximum_effort,(effort_unit,1.),true);
                            a.maximum_speed=form.fields.number(ui,"speed","Maximum speed",a.maximum_speed,(if unit=="rad"{"rad/s"}else{"m/s"},1.),true);
                            a.idle_w=form.fields.number(ui,"idle","Idle power",a.idle_w,("W",1.),false);
                            a.maximum_w=form.fields.number(ui,"power","Maximum power",a.maximum_w,("W",1.),true);
                            if a.idle_w < 0. || a.idle_w > a.maximum_w {
                                form.fields.valid = false;
                                ui.colored_label(theme::ERROR.color(), "Idle power must be between zero and maximum power.");
                            }
                            a.stall_loss_w = form.fields.number(ui, "stall-loss", "Extra power at stall", a.stall_loss_w, ("W", 1.), false);
                            if a.stall_loss_w < 0. {
                                form.fields.valid = false;
                                ui.colored_label(theme::WARNING.color(), "Stall power must be zero or greater.");
                            }
                            let mut response = a.response.is_some();
                            widgets::choice_card::toggle(ui, &mut response, "Model motor response");
                            if response {
                                let model = a.response.get_or_insert(MotorResponse { stall_effort: a.maximum_effort, no_load_speed: a.maximum_speed, rated_point: None, effort_rate: None, gear_ratio: 1., efficiency: 1. });
                                let speed_unit = if unit == "rad" { "rad/s" } else { "m/s" };
                                model.stall_effort = form.fields.number(ui, "stall_effort", "Stall effort", model.stall_effort, (effort_unit, 1.), true);
                                model.no_load_speed = form.fields.number(ui, "no_load_speed", "No-load speed", model.no_load_speed, (speed_unit, 1.), true);
                                let mut rated = model.rated_point.is_some();
                                widgets::choice_card::toggle(ui, &mut rated, "Include a rated operating point");
                                model.rated_point = rated.then(|| {
                                    let [speed, effort] = model.rated_point.unwrap_or([model.no_load_speed * 0.5, model.stall_effort * 0.5]);
                                    [
                                        form.fields.number(ui, "rated-speed", "Rated speed", speed, (speed_unit, 1.), true),
                                        form.fields.number(ui, "rated-effort", "Rated effort", effort, (effort_unit, 1.), true),
                                    ]
                                });
                                if !model.valid_rated_point() {
                                    form.fields.valid = false;
                                    ui.colored_label(theme::WARNING.color(), "Rated speed must be below no-load speed. Rated effort must be below stall effort.");
                                }
                                let mut limited = model.effort_rate.is_some();
                                widgets::choice_card::toggle(ui, &mut limited, "Limit effort rise rate");
                                model.effort_rate = limited.then(|| form.fields.number(
                                    ui, "effort_rate", "Effort rise rate", model.effort_rate.unwrap_or(10.),
                                    (if unit == "rad" { "N m/s" } else { "N/s" }, 1.), true,
                                ));
                                widgets::dialog::disclosure(ui, "Transmission", egui::Id::new("motor-transmission"), model.gear_ratio != 1. || model.efficiency != 1., |ui| {
                                    ui.weak("Enter motor response values on the input side. Effort and speed limits apply at the Joint.");
                                    if joint.kind == JointKind::Rotational {
                                        model.gear_ratio = form.fields.number(ui, "motor_gear_ratio", "Gear ratio", model.gear_ratio, ("", 1.), true);
                                    }
                                    model.efficiency = form.fields.number(ui, "motor_efficiency", "Efficiency", model.efficiency, ("%", 0.01), true);
                                    if model.efficiency > 1. {
                                        form.fields.valid = false;
                                        ui.colored_label(theme::WARNING.color(), "Efficiency must be at most 100%.");
                                    }
                                    if model.joint_stall_effort() > a.maximum_effort {
                                        form.fields.valid = false;
                                        ui.colored_label(theme::WARNING.color(), "Joint-side stall effort exceeds the maximum effort.");
                                    }
                                });
                            } else {
                                a.response = None;
                            }
                            widgets::dialog::disclosure(ui, "Closed-loop control", egui::Id::new("joint-servo"), a.servo.is_some(), |ui| {
                                let mut enabled = a.servo.is_some();
                                widgets::choice_card::toggle(ui, &mut enabled, "Enable closed-loop targets");
                                if enabled {
                                    ui.weak(if position_targets {
                                        "The Driver can request velocity or position."
                                    } else if joint.kind == JointKind::Rotational {
                                        "The Driver can request velocity. Position targets need travel limits inside ±180°."
                                    } else {
                                        "The Driver can request velocity. Set travel limits to enable position targets."
                                    });
                                    let servo = a.servo.get_or_insert(MotorServo {
                                        velocity_gain: a.maximum_effort / a.maximum_speed,
                                        position_gain: 4.,
                                        integral_gain: 0.,
                                        integral_effort_limit: 0.,
                                    });
                                    let (velocity_gain_unit, integral_gain_unit) = if unit == "rad" {
                                        ("N m s/rad", "N m/rad")
                                    } else {
                                        ("N s/m", "N/m")
                                    };
                                    servo.velocity_gain = form.fields.number(ui, "servo_velocity", "Velocity gain", servo.velocity_gain, (velocity_gain_unit, 1.), true);
                                    servo.position_gain = form.fields.number(ui, "servo_position", "Position gain", servo.position_gain, ("1/s", 1.), true);
                                    let mut integral = servo.integral_gain > 0.;
                                    widgets::choice_card::toggle(ui, &mut integral, "Compensate for sustained error");
                                    if integral {
                                        let gain = if servo.integral_gain > 0. { servo.integral_gain } else { servo.velocity_gain };
                                        let limit = if servo.integral_effort_limit > 0. { servo.integral_effort_limit } else { a.maximum_effort * 0.25 };
                                        servo.integral_gain = form.fields.number(ui, "servo_integral", "Integral gain", gain, (integral_gain_unit, 1.), true);
                                        servo.integral_effort_limit = form.fields.number(ui, "servo_integral_limit", "Integral effort limit", limit, (effort_unit, 1.), true);
                                    } else {
                                        servo.integral_gain = 0.;
                                        servo.integral_effort_limit = 0.;
                                    }
                                } else {
                                    a.servo = None;
                                }
                            });
                        } else {
                            joint.actuation=None;
                            ui.weak("Enable to set the simulated motor limits.");
                        }
                        });
                        let focus_actuation = actuation.body_response.is_some()
                            && (requested_actuation || actuation.header_response.clicked());
                        widgets::dialog::disclosure(ui,"Encoder",egui::Id::new("joint-encoder"),false,|ui| {
                        ui.weak("Samples this Joint coordinate while its configured physical power is available.");
                        let mut enabled=joint.encoder.is_some(); widgets::choice_card::toggle(ui, &mut enabled,"Enable Encoder");
                        if enabled {
                            let e=joint.encoder.get_or_insert(Encoder{period_ns:10_000_000,freshness_ns:50_000_000,resolution:0.001,power_w:0.1,measurement:Default::default()});
                            let timing_valid=timing::sample_fields(ui, &mut form.fields, ["period", "freshness"], &mut e.period_ns, &mut e.freshness_ns, e.measurement.delay_ns, timing_context);
                            form.fields.valid &= timing_valid;
                            e.resolution=form.fields.number(ui,"resolution","Resolution",e.resolution,(unit,1.),true);
                            e.power_w=form.fields.number(ui,"encoder_power","Encoder power",e.power_w,("W",1.),false);
                            if timing_focus == Some(timing::Focus::DeliveryDelay) {
                                widgets::dialog::reveal_disclosure(ui, egui::Id::new("encoder-measurement"));
                            }
                            measurement_fields(ui, &mut form.fields, "encoder-measurement", &mut e.measurement, [("Position", unit)], [e.period_ns, e.freshness_ns], timing_context);
                        } else {joint.encoder=None;}
                        });
                        widgets::dialog::disclosure(ui,"Passive Brake",egui::Id::new("joint-brake"),false,|ui| {
                            let mut enabled=joint.brake.is_some(); widgets::choice_card::toggle(ui, &mut enabled,"Enable passive Brake");
                            if enabled {
                                let b=joint.brake.get_or_insert(Brake{damping:0.01,maximum_effort:1.});
                                b.damping=form.fields.number(ui,"brake_damping","Viscous damping",b.damping,(if joint.kind==JointKind::Linear{"N s/m"}else{"N m s/rad"},1.),false);
                                b.maximum_effort=form.fields.number(ui,"brake_effort","Maximum Brake effort",b.maximum_effort,(if joint.kind==JointKind::Linear{"N"}else{"N m"},1.),true);
                                ui.weak("Passive resistance persists without power. Holding-brake control is unsupported.");
                            }else{joint.brake=None;}
                        });
                        focus_actuation.then_some(actuation.header_response)
                        });
                        if let Some(Some(heading)) = capabilities.body_returned {
                            heading.scroll_to_me(Some(egui::Align::Min));
                        }
                    }
                    let frames = widgets::dialog::disclosure(ui,"Edit reference frames",egui::Id::new("joint-frames"),false, |ui| {
                        widgets::choice_card::toggle(ui, &mut joint.collide, "Keep contact between joined Solids");
                        if joint.kind!=JointKind::Fixed { joint.axis=form.fields.vector(ui,"axis","Axis in first Joint frame",joint.axis,("",1.),false); }
                        ui.label("First Solid frame"); pose(ui, editor, &mut form.fields, "frame_a", &mut joint.frame_a);
                        ui.label("Second Solid frame"); pose(ui, editor, &mut form.fields, "frame_b", &mut joint.frame_b);
                    });
                    if frames.header_response.clicked() && frames.body_response.is_some() {
                        frames.header_response.scroll_to_me(Some(egui::Align::Min));
                    }
                    if joint.kind != JointKind::Fixed {
                            widgets::dialog::disclosure(ui, "Passive mechanics", egui::Id::new("joint-mechanics"), false, |ui| {
                                let mut enabled = joint.mechanics.is_some();
                                widgets::choice_card::toggle(ui, &mut enabled, "Enable passive mechanics");
                                if !enabled {
                                    joint.mechanics = None;
                                    return;
                                }
                                let mechanics = joint.mechanics.get_or_insert(JointMechanics {
                                    rest: joint.initial, stiffness: 0., damping: 0., friction: 0., maximum_effort: 1., stop: None,
                                });
                                let (force, stiffness, damping) = if joint.kind == JointKind::Rotational {
                                    ("N m", "N m/rad", "N m s/rad")
                                } else {
                                    ("N", "N/m", "N s/m")
                                };
                                mechanics.rest = form.fields.number(ui, "mechanics_rest", "Rest coordinate", mechanics.rest, (unit, 1.), false);
                                mechanics.stiffness = form.fields.number(ui, "mechanics_stiffness", "Stiffness", mechanics.stiffness, (stiffness, 1.), false);
                                mechanics.damping = form.fields.number(ui, "mechanics_damping", "Damping", mechanics.damping, (damping, 1.), false);
                                mechanics.friction = form.fields.number(ui, "mechanics_friction", "Dry friction", mechanics.friction, (force, 1.), false);
                                mechanics.maximum_effort = form.fields.number(ui, "mechanics_effort", "Maximum passive effort", mechanics.maximum_effort, (force, 1.), true);
                                let mut soft = mechanics.stop.is_some();
                                ui.add_enabled_ui(joint.limits.is_some() || soft, |ui| {
                                    widgets::choice_card::toggle(ui, &mut soft, "Compliant stops");
                                });
                                if soft {
                                    let margin = joint.limits.map_or(0.01, |[low, high]| (high - low) * 0.1);
                                    let stop = mechanics.stop.get_or_insert(CompliantStop { margin, stiffness: 10. });
                                    stop.margin = form.fields.number(ui, "mechanics_stop_margin", "Stop margin", stop.margin, (unit, 1.), true);
                                    stop.stiffness = form.fields.number(ui, "mechanics_stop_stiffness", "Stop stiffness", stop.stiffness, (stiffness, 1.), true);
                                } else {
                                    mechanics.stop = None;
                                }
                            });
                    }
                }
                Operation::Attachment { attachment } => {
                    crate::workbench::relationships::endpoints(ui, editor, ("Parent", &attachment.a), ("Attached", &attachment.b));
                    ui.weak("The parent stays fixed. Offset changes move the attached group.");
                    if let Some(message) = &attachment_review {
                        ui.colored_label(theme::WARNING.color(), message);
                    }
                    ui.label("Parent offset"); pose(ui,editor,&mut form.fields,"attachment_a",&mut attachment.frame_a);
                    ui.label("Attached offset"); pose(ui,editor,&mut form.fields,"attachment_b",&mut attachment.frame_b);
                    widgets::choice_card::toggle(ui, &mut attachment.collide,"Keep contact for this body pair");
                }
            }
        });
        if let Some(error)=&form.error {ui.colored_label(theme::ERROR.color(),error);}
        if !form.fields.all_valid(){ui.colored_label(theme::WARNING.color(),"Review unfinished fields in the closed sections, or Cancel to discard the draft.");}
        let changed = form.has_draft();
        let can_change = changed || attachment_review.is_some();
        let valid = form.fields.valid && form.fields.all_valid() && widgets::numeric::form_valid(ctx);
        if changed && valid {
            ui.weak("Live preview · Apply to keep changes");
        } else if changed {
            ui.weak("Fix the draft to apply changes.");
        } else if !can_change {
            ui.weak("Applied settings");
        }
        let actions = widgets::dialog::Footer {
            accept: if can_change { "Apply" } else { "" },
            enabled: editor.editable() && valid,
            dismiss: if can_change { "Cancel" } else { "Done" },
            remove: None,
        }.show(ui);
        commit = actions.accept;
        cancel = actions.dismiss;
    });
    if let Some(window) = window
        && let Some(camera) = &mut form.camera
    {
        camera.update_panel(editor, window.response.rect);
    }
    if !ctx.egui_wants_keyboard_input()
        && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
    {
        cancel = true;
    }
    editor.mechanism.preview = if !inspect_only && form.fields.valid && form.has_draft() {
        operation_edits(editor, &form.operation).unwrap_or_default()
    } else {
        Vec::new()
    };
    editor.mechanism.graph = if !editor.mechanism.preview.is_empty() {
        preview_graph(editor, &editor.mechanism.preview).ok()
    } else {
        None
    };
    editor.revision = editor.revision.wrapping_add(1);
    if commit {
        let result = (|| {
            if !form.revision.matches(editor)? {
                return Err(
                    "Source or geometry changed. Cancel and reopen the editor before applying."
                        .into(),
                );
            }
            let mut edits = operation_edits(editor, &form.operation)?;
            let preview = preview_graph(editor, &edits)?;
            if let Some(existing) = &editor.graph {
                let added = preview
                    .issues
                    .iter()
                    .filter(|i| !existing.issues.contains(i))
                    .cloned()
                    .collect::<Vec<_>>();
                if !added.is_empty() {
                    return Err(added.join("\n"));
                }
            }
            edits.push(Edit::Rename {
                id: id.clone(),
                label: form.name.clone(),
            });
            let mut next = (*editor.document().unwrap()).clone();
            for edit in &edits {
                next = next.apply(edit).map_err(|e| e.to_string())?;
            }
            if !next.is_valid() {
                return Err(next
                    .issues()
                    .iter()
                    .map(|i| i.diagnostic.to_string())
                    .collect::<Vec<_>>()
                    .join("\n"));
            }
            editor.apply(&edits)
        })();
        match result {
            Ok(()) => {
                clear_fields(editor, &form.source, &id);
                editor.mechanism.preview.clear();
                editor.mechanism.graph = None;
                if let Some(camera) = form.camera {
                    camera.restore(editor);
                }
                return;
            }
            Err(e) => form.error = Some(e),
        }
    }
    if !open || cancel {
        clear_fields(editor, &form.source, &id);
        editor.mechanism.preview.clear();
        editor.mechanism.graph = None;
        if let Some(camera) = form.camera {
            camera.restore(editor);
        }
        return;
    }
    if !inspect_only {
        form.fields.persist(editor, &form.source, &id);
    }
    editor.mechanism.form = Some(form);
}
pub fn cancel(editor: &mut Editor) -> bool {
    if let Some(form) = editor.mechanism.form.take() {
        clear_fields(editor, &form.source, &form.operation.id());
        if let Some(camera) = form.camera {
            camera.restore(editor);
        }
        editor.mechanism.preview.clear();
        editor.mechanism.graph = None;
        editor.revision = editor.revision.wrapping_add(1);
        true
    } else {
        false
    }
}

pub(crate) fn has_draft(editor: &Editor) -> bool {
    editor.mechanism.form.as_ref().is_some_and(Form::has_draft)
}
pub(crate) fn editing(editor: &Editor) -> Option<ObjectId> {
    editor.mechanism.form.as_ref().map(|f| f.operation.id())
}

#[cfg(test)]
mod qualification {
    use super::*;
    use crate::documents::DocumentSession;
    use phoxal::model::identity::{DefinitionUid, RunGeneration};
    fn fixture(entry: &str) -> (tempfile::TempDir, DocumentSession) {
        let temp = tempfile::tempdir().unwrap();
        let uid = |n| DefinitionUid::from_bytes([n; 16]).unwrap();
        std::fs::create_dir(temp.path().join("wheel")).unwrap();
        std::fs::write(temp.path().join("wheel/component.xml"),format!("<component schema=\"1\" uid=\"{}\" name=\"Wheel\"><solid id=\"body\" geometry=\"sphere\" radius=\"0.05\"/><primary body=\"body\"/></component>",uid(42))).unwrap();
        std::fs::write(temp.path().join("component.xml"),format!(r#"<component schema="1" uid="{}" name="Mechanism">
<solid id="housing" geometry="box" size="0.1 0.1 0.1"/>
<solid id="shaft" geometry="sphere" radius="0.05" position="1 0 0"/>
<primary body="housing"/>
<joint id="hinge" kind="rotational" a="housing" b="shaft" frame_a="0.5 0 0" frame_b="-0.5 0 0" axis="0 0 1" min="-3" max="3"/>
</component>"#,uid(44))).unwrap();
        std::fs::write(
            temp.path().join("system.xml"),
            format!(
                r#"<system schema="1" uid="{}" name="Assembly">
<include id="wheel" ownership="owned" path="wheel/component.xml" position="1.2 0 0"/>
<include id="drive" ownership="owned" path="component.xml"/>
<primary child="drive"/>
<attachment id="output" a="drive.solid:shaft" b="wheel.solid:body" frame_a="0.2 0 0"/>
</system>"#,
                uid(41)
            ),
        )
        .unwrap();
        let session = DocumentSession::open(temp.path().join(entry)).unwrap();
        (temp, session)
    }

    fn graph(session: &mut DocumentSession) -> Graph {
        let root = session.resolve().unwrap();
        root.require_valid().unwrap();
        let graph = Graph::build(&root);
        graph.require_valid().unwrap();
        graph
    }

    #[test]
    fn joint_draft_accepts_first_geometry_load_and_rejects_replaced_geometry() {
        use crate::ui_qualification::{click, context, frame};
        use std::sync::{Arc, atomic::AtomicBool};

        for replace_asset in [false, true] {
            let (temp, session) = fixture("component.xml");
            let mut editor = Editor::testing(session);
            let original = editor.document().unwrap().digest();
            let hinge = ObjectId::new("hinge").unwrap();
            let angle = 17_f64.to_radians();
            let settings = crate::model::GltfSettings::default();
            let path = temp.path().join("cube.glb");
            let asset = Arc::new(
                crate::imported::decode(
                    include_bytes!("../../tests/fixtures/workbench/imported/assets/cube.glb")
                        .as_slice()
                        .into(),
                    settings,
                    &AtomicBool::new(false),
                )
                .unwrap(),
            );
            let key = crate::assets::Key::File(
                path,
                settings.unit_scale.to_bits(),
                settings.source_up.name(),
                settings.source_forward.name(),
                crate::model::GeometryFormat::Glb,
            );
            let ctx = context();
            edit_joint(&mut editor, &hinge);
            let form = editor.mechanism.form.as_mut().unwrap();
            let Operation::Joint { initial, .. } = &mut form.operation else {
                panic!("expected the hinge editor");
            };
            *initial = angle;
            frame(&ctx, &mut editor, vec![]);
            assert!(has_draft(&editor));
            editor.assets.ready.insert(key.clone(), asset);
            frame(&ctx, &mut editor, vec![]);
            if replace_asset {
                Arc::make_mut(editor.assets.ready.get_mut(&key).unwrap()).cache_key[0] ^= 1;
            }
            click(&ctx, &mut editor, "Apply");
            if replace_asset {
                assert_eq!(editor.document().unwrap().digest(), original);
                assert!(
                    editor
                        .mechanism
                        .form
                        .as_ref()
                        .unwrap()
                        .error
                        .as_deref()
                        .is_some_and(|error| error.contains("geometry changed"))
                );
            } else {
                assert!(!has_draft(&editor));
                let graph = editor.graph.as_ref().unwrap();
                let pose = |id| {
                    graph.bodies[&Address {
                        scope: Vec::new(),
                        object: ObjectId::new(id).unwrap(),
                    }]
                        .pose
                };
                assert_eq!(pose("housing"), Pose::default());
                let shaft = pose("shaft");
                let [x, y, z] = shaft.position;
                assert!((x - (0.5 + 0.5 * angle.cos())).abs() < 1e-10);
                assert!((y - 0.5 * angle.sin()).abs() < 1e-10);
                assert_eq!(z, 0.);
            }
        }
    }

    #[test]
    fn default_joint_features_remain_visible_before_precision_fields_in_narrow_windows() {
        let (_temp, session) = fixture("component.xml");
        let mut editor = Editor::testing(session);
        let source = editor.document().unwrap().digest();
        edit_joint(&mut editor, &ObjectId::new("hinge").unwrap());
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        ctx.style_mut_of(ctx.theme(), |style| style.animation_time = 0.);
        for size in [
            egui::vec2(1440., 900.),
            egui::vec2(1280., 720.),
            egui::vec2(1024., 720.),
        ] {
            let mut visible = Vec::new();
            for _ in 0..3 {
                let output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                        ..Default::default()
                    },
                    |ui| show(ui.ctx(), &mut editor),
                );
                visible.clear();
                for shape in &output.shapes {
                    if let egui::Shape::Text(text) = &shape.shape {
                        let rect = egui::Rect::from_min_size(text.pos, text.galley.size());
                        if shape.clip_rect.contains_rect(rect) {
                            visible.push(text.galley.job.text.clone());
                        }
                    }
                }
                output.drop_without_applying_deltas();
            }
            for label in [
                "Travel limits · -171.887 to 171.887 °",
                "Manage capabilities",
                "Edit reference frames",
                "Applied settings",
                "Done",
            ] {
                assert!(
                    visible.iter().any(|text| text == label),
                    "{label} must be visible at {size:?}: {visible:?}"
                );
            }
            for deferred in ["Actuation", "Encoder", "Passive Brake", "First Solid frame"] {
                assert!(!visible.iter().any(|text| text == deferred));
            }
            assert!(!visible.iter().any(|text| text == "Apply"));
            assert!(editor.mechanism.preview.is_empty());
            assert_eq!(editor.document().unwrap().digest(), source);
        }
    }
    #[test]
    fn collapsed_joint_fields_cannot_apply_a_recovered_invalid_frame_or_limit_and_footer_survives_resize()
     {
        for field in [
            "construction.frame_a.position0@m",
            "construction.minimum@deg",
        ] {
            let (_temp, mut session) = fixture("component.xml");
            let id = ObjectId::new("hinge").unwrap();
            let path = session.entry.clone();
            session
                .set_draft(
                    &path,
                    crate::documents::DraftKey {
                        object: Some(id.clone()),
                        field: field.into(),
                    },
                    "1 +".into(),
                )
                .unwrap();
            let mut editor = Editor::testing(session);
            let original = editor.document().unwrap().digest();
            edit_joint(&mut editor, &id);
            let ctx = egui::Context::default();
            crate::ui::install(&ctx);
            ctx.style_mut_of(ctx.theme(), |style| style.animation_time = 0.);
            let frame = |editor: &mut Editor, size, events| {
                let output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                        events,
                        ..Default::default()
                    },
                    |ui| show(ui.ctx(), editor),
                );
                fn collect(shape: &egui::Shape, labels: &mut Vec<(String, egui::Rect)>) {
                    match shape {
                        egui::Shape::Text(t) => labels.push((
                            t.galley.job.text.clone(),
                            egui::Rect::from_min_size(t.pos, t.galley.size()),
                        )),
                        egui::Shape::Vec(shapes) => {
                            for shape in shapes {
                                collect(shape, labels);
                            }
                        }
                        _ => {}
                    }
                }
                let mut labels = Vec::new();
                for shape in &output.shapes {
                    collect(&shape.shape, &mut labels);
                }
                output.drop_without_applying_deltas();
                labels
            };
            frame(&mut editor, egui::vec2(1440., 900.), vec![]);
            frame(&mut editor, egui::vec2(1280., 720.), vec![]);
            let labels = frame(&mut editor, egui::vec2(1280., 720.), vec![]);
            assert!(
                !labels.iter().any(|(text, _)| text == "First Solid frame"),
                "the invalid recovered field is deliberately collapsed"
            );
            assert!(!labels.iter().any(|(text, _)| text == "Lower limit (rad)"));
            let apply = labels
                .iter()
                .find(|(text, _)| text == "Apply")
                .unwrap()
                .1
                .center();
            assert!(
                apply.y < 720. && apply.x < 1280.,
                "the footer cannot be clipped by the scroll body"
            );
            frame(
                &mut editor,
                egui::vec2(1280., 720.),
                vec![
                    egui::Event::PointerMoved(apply),
                    egui::Event::PointerButton {
                        pos: apply,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                    egui::Event::PointerButton {
                        pos: apply,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
            assert_eq!(editor.document().unwrap().digest(), original);
            assert!(has_draft(&editor));
            assert!(cancel(&mut editor));
            assert_eq!(editor.document().unwrap().digest(), original);
        }
    }

    #[test]
    fn moving_selected_occurrence_preserves_shared_source_and_follows_its_connected_group() {
        let (temp, mut session) = fixture("system.xml");
        let Definition::Assembly(c) = session.root().definition() else {
            panic!()
        };
        let mut spare = c.integration.children[0].clone();
        spare.id = InstanceId::new("spare").unwrap();
        spare.pose.position = [3., 0., 0.];
        session
            .apply(&session.entry.clone(), &[Edit::AddInclude(spare)])
            .unwrap();
        session.save().unwrap();
        let source = std::fs::read(temp.path().join("wheel/component.xml")).unwrap();
        let mut editor = Editor::testing(session);
        let before = editor.graph.clone().unwrap();
        let delta = Pose {
            position: [0., 0., 1.],
            ..Default::default()
        };
        editor.select(ObjectId::new("spare").unwrap());
        let edits = crate::workbench::spatial::selected_edits(&editor, delta).unwrap();
        editor.apply(&edits).unwrap();
        for (id, body) in &editor.graph.as_ref().unwrap().bodies {
            let expected = if id.scope.first().is_some_and(|v| v.as_str() == "spare") {
                mechanics::compose(delta, before.bodies[id].pose)
            } else {
                before.bodies[id].pose
            };
            assert!(crate::assembly::coincident(body.pose, expected));
        }
        editor.session.as_mut().unwrap().undo().unwrap();
        editor.refresh().unwrap();
        editor.select(ObjectId::new("wheel").unwrap());
        let edits = crate::workbench::spatial::selected_edits(&editor, delta).unwrap();
        editor.apply(&edits).unwrap();
        for (id, body) in &editor.graph.as_ref().unwrap().bodies {
            let expected = if id.scope.first().is_some_and(|v| v.as_str() == "spare") {
                before.bodies[id].pose
            } else {
                mechanics::compose(delta, before.bodies[id].pose)
            };
            assert!(crate::assembly::coincident(body.pose, expected));
        }
        assert_eq!(
            std::fs::read(temp.path().join("wheel/component.xml")).unwrap(),
            source
        );
    }
    #[test]
    fn joint_initial_coordinate_and_explicit_occurrence_pose_reset_without_constraint_jump() {
        let (temp, mut session) = fixture("system.xml");
        let component = temp.path().join("component.xml").canonicalize().unwrap();
        let before_component = session.files()[&component].document.source().to_owned();
        let before_system = session.root().source().to_owned();
        let drive_scope = [InstanceId::new("drive").unwrap()];
        let wheel_scope = [InstanceId::new("wheel").unwrap()];
        let g = graph(&mut session);
        let wheel_address = g
            .bodies
            .keys()
            .find(|a| a.scope == wheel_scope)
            .unwrap()
            .clone();
        assert!(crate::run_ui::physical_selection(
            &g,
            &crate::run_ui::Selection::Occurrence(Vec::new()),
            &wheel_address
        ));
        assert!(crate::run_ui::physical_selection(
            &g,
            &crate::run_ui::Selection::Occurrence(vec![InstanceId::new("wheel").unwrap()]),
            &wheel_address
        ));
        assert!(
            !crate::run_ui::physical_selection(
                &g,
                &crate::run_ui::Selection::Joint(Address {
                    scope: drive_scope.to_vec(),
                    object: ObjectId::new("hinge").unwrap()
                }),
                &wheel_address
            ),
            "Joint frame selection must not invent ownership of a nested physical body"
        );
        let Definition::Assembly(c) = session.files()[&component].document.definition() else {
            panic!()
        };
        let edits = [replace_joint(
            &g,
            &drive_scope,
            &c.joints[0],
            c.joints[0].clone(),
            std::f64::consts::FRAC_PI_2,
        )
        .unwrap()];
        session.apply(&component, &edits).unwrap();
        let mismatched = Graph::build(&session.resolve().unwrap());
        assert!(
            mismatched
                .issues
                .iter()
                .any(|issue| issue.contains("constraint frames disagree"))
        );
        session
            .apply(
                &session.entry.clone(),
                &[Edit::SetPose {
                    id: ObjectId::new("wheel").unwrap(),
                    pose: Pose {
                        position: [0.5, 0.7, 0.],
                        rotation: DQuat::from_rotation_z(std::f64::consts::FRAC_PI_2).to_array(),
                    },
                }],
            )
            .unwrap();
        let g = graph(&mut session);
        let wheel = &g.bodies[&wheel_address];
        assert!((wheel.pose.position[0] - 0.5).abs() < 1e-10);
        assert!((wheel.pose.position[1] - 0.7).abs() < 1e-10);
        let Definition::Assembly(c) = session.files()[&component].document.definition() else {
            panic!()
        };
        assert_eq!(
            c.solids[1].pose.position,
            [1., 0., 0.],
            "zero-reference Solid source must survive initial configuration"
        );
        session.save().unwrap();
        let scene = temp.path().join("scene.xml");
        std::fs::write(&scene,format!("<scene schema=\"1\" uid=\"{}\" name=\"Test\"><environment gravity=\"0 0 0\" ground=\"false\"/><include id=\"subject\" ownership=\"owned\" path=\"system.xml\"/></scene>",DefinitionUid::from_bytes([43;16]).unwrap())).unwrap();
        let captured =
            crate::run::Prepared::capture(&scene, &std::sync::atomic::AtomicBool::new(false))
                .unwrap();
        let mut run = crate::run::Simulation::new(captured, RunGeneration::INITIAL).unwrap();
        let poses = run.observation().poses;
        for _ in 0..20 {
            run.step().unwrap();
        }
        for (id, pose) in run.observation().poses {
            assert!(
                crate::assembly::coincident(poses[&id], pose),
                "constraint jumped at {id}"
            );
        }
        session.undo().unwrap();
        session.undo().unwrap();
        assert_eq!(
            session.files()[&component].document.source(),
            before_component
        );
        assert_eq!(session.root().source(), before_system);
    }
    #[test]
    fn attachment_editor_labels_the_endpoint_offsets_and_shows_actions_for_the_current_state() {
        let (_temp, session) = fixture("system.xml");
        let mut editor = Editor::testing(session);
        edit_attachment(&mut editor, &ObjectId::new("output").unwrap());
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        ctx.style_mut_of(ctx.theme(), |style| style.animation_time = 0.);
        let visible_labels = |editor: &mut Editor| {
            let mut labels = Vec::new();
            for _ in 0..3 {
                let output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(1440., 900.),
                        )),
                        ..Default::default()
                    },
                    |ui| show(ui.ctx(), editor),
                );
                labels.clear();
                for shape in &output.shapes {
                    if let egui::Shape::Text(text) = &shape.shape
                        && shape
                            .clip_rect
                            .contains_rect(egui::Rect::from_min_size(text.pos, text.galley.size()))
                    {
                        labels.push(text.galley.job.text.clone());
                    }
                }
                output.drop_without_applying_deltas();
            }
            labels
        };
        let applied = visible_labels(&mut editor);
        for label in [
            "The parent stays fixed. Offset changes move the attached group.",
            "Parent offset",
            "Attached offset",
            "Done",
        ] {
            assert!(applied.iter().any(|text| text == label), "{applied:?}");
        }
        assert!(!applied.iter().any(|text| text.contains("Cancel")));

        editor.mechanism.form.as_mut().unwrap().name = "Wheel mount".into();
        let draft = visible_labels(&mut editor);
        assert!(draft.iter().any(|text| text == "Apply"));
        assert!(draft.iter().any(|text| text == "Cancel"));
        assert!(!draft.iter().any(|text| text == "Done"));
        assert_eq!(draft_status(&editor), Some("Editor draft · not applied"));
        editor.mechanism.form.as_mut().unwrap().fields.valid = false;
        assert_eq!(
            draft_status(&editor),
            Some("Editor draft invalid · source unchanged")
        );
    }

    #[test]
    fn published_attachment_shows_offsets_without_edit_controls() {
        let (temp, _) = fixture("system.xml");
        let snapshot = temp
            .path()
            .join(phoxal_tooling::library::BUNDLED_CACHE)
            .join("v1.0.0")
            .join("a".repeat(40))
            .join("source");
        std::fs::create_dir_all(snapshot.join("wheel")).unwrap();
        for path in ["system.xml", "component.xml", "wheel/component.xml"] {
            std::fs::copy(temp.path().join(path), snapshot.join(path)).unwrap();
        }
        std::fs::write(
            snapshot.join("project.xml"),
            format!(
                r#"<project schema="1" uid="{}" name="Published assembly" entry="system.xml" length_unit="mm">
  <definition path="system.xml"/>
  <definition path="component.xml"/>
  <definition path="wheel/component.xml"/>
</project>"#,
                DefinitionUid::from_bytes([31; 16]).unwrap()
            ),
        )
        .unwrap();
        let session = DocumentSession::open(snapshot.join("system.xml")).unwrap();
        let mut editor = Editor::testing(session);
        assert!(!editor.editable());
        editor.preferences.length_unit = "m".into();
        editor.preferences.angle_unit = "deg".into();
        editor.sync_project_presentation();
        assert_eq!(editor.length_unit(), "mm");
        edit_attachment(&mut editor, &ObjectId::new("output").unwrap());
        assert_eq!(draft_status(&editor), None);
        let ctx = crate::ui_qualification::context();
        let mut output = None;
        for _ in 0..3 {
            let mut frame = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1440., 900.),
                    )),
                    ..Default::default()
                },
                |ui| show(ui.ctx(), &mut editor),
            );
            output = frame.platform_output.accesskit_update.take();
            frame.drop_without_applying_deltas();
        }
        let nodes = output.unwrap().nodes;
        let labels = nodes
            .iter()
            .filter_map(|(_, node)| node.label().or_else(|| node.value()))
            .collect::<Vec<_>>();
        assert!(
            !nodes.iter().any(|(_, node)| matches!(
                node.role(),
                egui::accesskit::Role::TextInput | egui::accesskit::Role::CheckBox
            )),
            "read-only attachment exposes edit controls: {labels:?}"
        );
        for label in [
            "Read-only attachment",
            "Parent offset",
            "Attached offset",
            "Position (mm)",
            "Rotation XYZ (°)",
            "Done",
        ] {
            assert!(labels.contains(&label), "{labels:?}");
        }
        assert!(
            !labels
                .iter()
                .any(|label| matches!(*label, "Apply" | "Cancel") || label.starts_with("Scrub"))
        );
        assert!(
            nodes.iter().any(|(_, node)| {
                node.label() == Some("Position X")
                    && node
                        .numeric_value()
                        .is_some_and(|x| (x - 200.).abs() < 1e-10)
            }),
            "{labels:?}"
        );
        assert!(!has_draft(&editor));
        assert_eq!(draft_status(&editor), None);
        assert!(editor.mechanism.preview.is_empty());
    }

    #[test]
    fn attachment_edit_moves_one_child_and_undo_restores_source_without_deleting_definition() {
        let (temp, mut session) = fixture("system.xml");
        let before = session.root().source().to_owned();
        let g = graph(&mut session);
        let Definition::Assembly(c) = session.root().definition() else {
            panic!()
        };
        let mut attachment = c.integration.attachments[0].clone();
        attachment.frame_a.position = [0.4, 0., 0.];
        attachment.collide = true;
        let attachment_id = attachment.id.clone();
        let mut edits = attachment_edits(&g, session.root().definition(), &[], attachment).unwrap();
        edits.push(Edit::Rename {
            id: attachment_id.clone(),
            label: "Wheel output".into(),
        });
        session.apply(&session.entry.clone(), &edits).unwrap();
        assert!(
            session.root().is_valid(),
            "native attachment frame/name edits must leave valid source: {:?}",
            session.root().issues()
        );
        assert_eq!(session.root().object_name(&attachment_id), "Wheel output");
        let g = graph(&mut session);
        assert!(
            (g.bodies
                .values()
                .find(|b| b
                    .address
                    .scope
                    .first()
                    .is_some_and(|id| id.as_str() == "wheel"))
                .unwrap()
                .pose
                .position[0]
                - 1.4)
                .abs()
                < 1e-10
        );
        assert_eq!(
            g.bodies
                .values()
                .find(|b| b.address.object.as_str() == "shaft")
                .unwrap()
                .pose
                .position,
            [1., 0., 0.]
        );
        session.undo().unwrap();
        assert_eq!(session.root().source(), before);
        assert!(temp.path().join("wheel/component.xml").is_file());
        session.redo().unwrap();
        assert!(session.root().is_valid());
        assert_eq!(session.root().object_name(&attachment_id), "Wheel output");
        graph(&mut session);
    }
    #[test]
    fn move_assembly_preserves_joint_coordinates_and_cycle_edits_fail_without_mutation() {
        let (temp, mut session) = fixture("system.xml");
        let g = graph(&mut session);
        let delta = Pose {
            position: [2., -1., 3.],
            rotation: DQuat::from_rotation_y(0.4).to_array(),
        };
        let edits = group_edits(
            &g,
            session.root().definition(),
            &[],
            &g.bodies.keys().cloned().collect(),
            delta,
        )
        .unwrap();
        session.apply(&session.entry.clone(), &edits).unwrap();
        let moved = graph(&mut session);
        for (id, b) in &g.bodies {
            assert!(crate::assembly::coincident(
                mechanics::compose(delta, b.pose),
                moved.bodies[id].pose
            ));
        }
        session.undo().unwrap();
        let attachment = Attachment {
            id: ObjectId::new("cycle").unwrap(),
            a: Endpoint::Body {
                path: vec![InstanceId::new("drive").unwrap()],
                solid: ObjectId::new("housing").unwrap(),
            },
            b: Endpoint::Body {
                path: vec![InstanceId::new("wheel").unwrap()],
                solid: ObjectId::new("body").unwrap(),
            },
            frame_a: Pose {
                position: [1.2, 0., 0.],
                ..Default::default()
            },
            frame_b: Pose::default(),
            collide: false,
            method: AttachmentMethod::Explicit,
            geometry_a: None,
            geometry_b: None,
        };
        session
            .apply(&session.entry.clone(), &[Edit::AddAttachment(attachment)])
            .unwrap();
        let g = graph(&mut session);
        let Definition::Assembly(c) = session.root().definition() else {
            panic!()
        };
        let mut reviewed = c
            .integration
            .attachments
            .iter()
            .find(|a| a.id.as_str() == "cycle")
            .unwrap()
            .clone();
        reviewed.geometry_b = Some([0xab; 32]);
        let review = attachment_edits(&g, session.root().definition(), &[], reviewed).unwrap();
        assert_eq!(
            review.len(),
            1,
            "geometry-only acknowledgment must not move a cyclic assembly"
        );
        assert!(matches!(&review[0], Edit::ReplaceAttachment(_)));
        let before = session.root().digest();
        let component = temp.path().join("component.xml").canonicalize().unwrap();
        let Definition::Assembly(drive) = session.files()[&component].document.definition() else {
            panic!()
        };
        assert!(
            replace_joint(
                &g,
                &[InstanceId::new("drive").unwrap()],
                &drive.joints[0],
                drive.joints[0].clone(),
                0.5
            )
            .unwrap_err()
            .contains("cycle")
        );
        let mut moved_attachment = c.integration.attachments[0].clone();
        moved_attachment.frame_a.position[0] += 0.1;
        assert!(
            attachment_edits(&g, session.root().definition(), &[], moved_attachment)
                .unwrap_err()
                .contains("cycle")
        );
        assert_eq!(before, session.root().digest());
    }
}
