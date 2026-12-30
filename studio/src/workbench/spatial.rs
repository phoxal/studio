//! Viewport authoring tools. Only existing owner transactions mutate source, once per gesture.
mod align;
pub(super) mod pointer;
mod precision;
pub(crate) use align::{
    SurfaceWitness, active as alignment_active, align_component_origins, align_surface_points,
    hovered_boundary as hovered_alignment_boundary,
};
pub(super) use align::{
    indicators as alignment_indicators, input as alignment_input, picking as alignment_picking,
    poll as poll_alignment,
};

#[cfg(test)]
use crate::source::Geometry;
use crate::source::{Definition, Edit, Pose};
use crate::{
    app::Editor,
    assembly::{Address, Graph},
    assembly_ui::{
        PlacementTool,
        placement_contact::{self, Bodies},
    },
    camera, mechanics,
    ui::theme,
};
use bevy::math::{DQuat, DVec3};
use bevy_egui::egui;
use phoxal::model::identity::{InstanceId, ObjectId, SourceDigest};
use std::{collections::BTreeSet, path::PathBuf, sync::Arc};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Motion {
    Move,
    Rotate,
}
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Tool {
    #[default]
    Direct,
    Inspect,
    Handles,
}

#[derive(Default)]
pub struct State {
    pub preview: Option<Graph>,
    pub(super) local: bool,
    pub(super) snap: bool,
    pub(super) tool: Tool,
    drag: Option<Drag>,
    precision: Option<precision::Draft>,
    numeric: Option<Numeric>,
    alignment: Option<align::Task>,
    placement: Option<Placement>,
    cached: Option<(Stamp, Result<Arc<Target>, String>)>,
    message: Option<String>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
struct Stamp {
    source: PathBuf,
    scope: Vec<InstanceId>,
    selection: ObjectId,
    revision: SourceDigest,
    additional: BTreeSet<ObjectId>,
}
#[derive(Clone)]
enum Owner {
    Placements(Vec<(ObjectId, Pose)>),
    Assembly(BTreeSet<Address>),
    Tentative(Pose),
}
#[derive(Clone)]
struct Target {
    stamp: Stamp,
    owner: Owner,
    pivot: DVec3,
    orientation: DQuat,
    initial_pose: Pose,
}
struct Drag {
    target: Arc<Target>,
    pivot: DVec3,
    axis: usize,
    track: pointer::Track,
    frame: DQuat,
    amount: f64,
    translation: DVec3,
    delta: Pose,
    edits: Vec<Edit>,
}
impl Drag {
    fn motion(&self) -> Motion {
        if self.axis >= 6 {
            Motion::Rotate
        } else {
            Motion::Move
        }
    }
}
struct Numeric {
    target: Arc<Target>,
    pose: Pose,
    fields: crate::construction::Fields,
    error: Option<String>,
    preview_error: Option<String>,
    previewed_pose: Option<Pose>,
    attachment: Option<Bodies>,
    attach: bool,
}
struct Placement {
    target: Arc<Target>,
    bodies: Bodies,
    delta: Pose,
    staged: Option<(Vec<Edit>, Graph)>,
}

fn attachment_bodies(editor: &Editor, target: &Target) -> Option<Bodies> {
    match &target.owner {
        Owner::Assembly(nodes) if target.stamp.additional.is_empty() => Bodies::new(editor, nodes),
        _ => None,
    }
}
fn stamp(editor: &Editor) -> Result<Stamp, String> {
    let tentative = crate::assembly_ui::tentative_active(editor);
    if editor.construction.placing.is_some() {
        return Err("Finish or cancel Solid placement before transforming another object".into());
    }
    if crate::construction::shaping_active(editor) {
        return Err("Apply or cancel the shape preview before moving a part.".into());
    }
    if (!tentative && crate::construction::has_draft(editor))
        || crate::mechanism_edit::has_draft(editor)
        || crate::integration_ui::has_draft(editor)
        || crate::scene_ui::has_draft(editor)
    {
        return Err("Apply or cancel the editor draft before moving the viewport object".into());
    }
    if !editor.editable() {
        return Err("Open the linked source as a root to transform it".into());
    }
    if editor.document().is_some_and(|doc| doc.kind().is_world())
        && !crate::scene_ui::can_edit_placement(editor)
    {
        return Err("Choose Edit start to move objects in this room.".into());
    }
    let (selection, additional) = if tentative {
        let child = crate::assembly_ui::placement_child(editor)
            .filter(|_| crate::assembly_ui::tentative_pose(editor).is_some())
            .ok_or("This placement is not ready to move")?;
        (
            ObjectId::new(child.as_str()).map_err(|error| error.to_string())?,
            BTreeSet::new(),
        )
    } else {
        (
            editor
                .selected()
                .cloned()
                .ok_or("Select a Solid or System")?,
            editor.construction.additional.clone(),
        )
    };
    if super::solid_visibility::hidden(editor, &selection)
        || additional
            .iter()
            .any(|id| super::solid_visibility::hidden(editor, id))
    {
        return Err("Show the selected Solids before changing their placement.".into());
    }
    Ok(Stamp {
        source: editor.active.clone().ok_or("Open a root")?,
        scope: editor.occurrence.clone(),
        selection,
        revision: editor.authoring_digest()?,
        additional,
    })
}

fn visible_bodies(graph: &Graph, scope: &[InstanceId]) -> BTreeSet<Address> {
    graph
        .bodies
        .keys()
        .filter(|id| id.scope.starts_with(scope))
        .cloned()
        .collect()
}

fn occurrence_bodies(
    visible: &BTreeSet<Address>,
    scope: &[InstanceId],
    child: &InstanceId,
) -> BTreeSet<Address> {
    let scope = crate::assembly::child_scope(scope, child);
    visible
        .iter()
        .filter(|body| body.scope.starts_with(&scope))
        .cloned()
        .collect()
}

// Moving the base carries its children. Moving a placed child adjusts its
// rigid offset. Precision connections and internal joints stay intact.
fn movement_groups(
    graph: &Graph,
    definition: &Definition,
    scope: &[InstanceId],
    visible: &BTreeSet<Address>,
    seeds: Option<&BTreeSet<Address>>,
) -> Vec<BTreeSet<Address>> {
    let offsets = definition
        .attachments()
        .iter()
        .filter(|a| a.method == crate::source::AttachmentMethod::Placement)
        .map(|a| &a.id)
        .collect::<BTreeSet<_>>();
    graph.groups_matching(visible, |c| {
        c.address.scope != scope
            || !offsets.contains(&c.address.object)
            || seeds.is_some_and(|s| !s.contains(&c.b) || s.contains(&c.a))
    })
}

fn connected_bodies(
    graph: &Graph,
    definition: &Definition,
    scope: &[InstanceId],
    visible: &BTreeSet<Address>,
    seeds: &BTreeSet<Address>,
) -> BTreeSet<Address> {
    movement_groups(graph, definition, scope, visible, Some(seeds))
        .into_iter()
        .filter(|group| !group.is_disjoint(seeds))
        .flatten()
        .collect()
}

fn target(editor: &Editor, stamp: Stamp) -> Result<Target, String> {
    if let Some(pose) = crate::assembly_ui::tentative_pose(editor) {
        return Ok(Target {
            stamp,
            owner: Owner::Tentative(pose),
            initial_pose: pose,
            pivot: DVec3::from_array(pose.position),
            orientation: DQuat::from_array(pose.rotation),
        });
    }
    let doc = editor.document().ok_or("No authored definition")?;
    let graph = editor
        .graph
        .as_ref()
        .ok_or("Resolve the mechanical assembly first")?;
    let visible = visible_bodies(graph, &stamp.scope);
    let mut seeds = BTreeSet::new();
    let mut placements = Vec::new();
    let mut initial_pose = Pose::default();
    for id in std::iter::once(&stamp.selection).chain(&stamp.additional) {
        let pose = if doc.kind().is_world() {
            let participant =
                crate::scene_ui::participant(editor, id).ok_or("Select an object in the room.")?;
            let (_, child) = participant
                .declaration
                .as_ref()
                .ok_or("Select a placed participant.")?;
            seeds.extend(occurrence_bodies(&visible, &stamp.scope, child));
            placements.push((id.clone(), participant.pose));
            participant.pose
        } else {
            let pose = selected_pose(doc.definition(), id)
                .ok_or("Choose an editable Solid or occurrence.")?;
            if let Some(child) = doc
                .definition()
                .children()
                .iter()
                .find(|child| child.id.as_str() == id.as_str())
            {
                seeds.extend(occurrence_bodies(&visible, &stamp.scope, &child.id));
            } else {
                seeds.insert(Address {
                    scope: stamp.scope.clone(),
                    object: id.clone(),
                });
            }
            pose
        };
        if id == &stamp.selection {
            initial_pose = pose;
        }
    }
    if seeds.is_empty() {
        return Err("The selection has no prepared physical geometry".into());
    }
    let (owner, nodes) = if doc.kind().is_world() {
        (Owner::Placements(placements), seeds)
    } else {
        let nodes = connected_bodies(graph, doc.definition(), &stamp.scope, &visible, &seeds);
        (Owner::Assembly(nodes.clone()), nodes)
    };
    let base = graph
        .placements
        .get(&stamp.scope)
        .copied()
        .unwrap_or_default();
    let mut lo = DVec3::splat(f64::INFINITY);
    let mut hi = DVec3::splat(f64::NEG_INFINITY);
    for id in &nodes {
        let body = &graph.bodies[id];
        let pose = mechanics::relative(base, body.pose);
        let (min, max) = if body.solid.geometry.requires_preparation() {
            let key = crate::assets::key(&body.source, &body.solid.geometry)
                .ok_or("Restore the imported asset before transforming")?;
            editor
                .assets
                .ready
                .get(&key)
                .ok_or("Wait for imported geometry preparation")?
                .bounds
        } else {
            let half = crate::viewport::extent(&body.solid.geometry).map(|v| v * 0.5);
            (half.map(|v| -v), half)
        };
        for corner in 0..8 {
            let p = std::array::from_fn(|i| {
                if corner & (1 << i) == 0 {
                    min[i]
                } else {
                    max[i]
                }
            });
            let p = DVec3::from_array(mechanics::point(pose, p));
            lo = lo.min(p);
            hi = hi.max(p);
        }
    }
    Ok(Target {
        stamp,
        owner,
        pivot: (lo + hi) * 0.5,
        orientation: DQuat::from_array(initial_pose.rotation),
        initial_pose,
    })
}
fn affected_objects(editor: &Editor, target: &Target) -> String {
    let document = editor.document().unwrap();
    let mut names = vec![document.object_name(&target.stamp.selection)];
    if let Owner::Assembly(nodes) = &target.owner {
        for body in nodes {
            let id = body
                .scope
                .get(target.stamp.scope.len())
                .map(|c| ObjectId::new(c.as_str()).unwrap())
                .unwrap_or_else(|| body.object.clone());
            let name = document.object_name(&id);
            if !names.contains(&name) {
                names.push(name);
            }
        }
    }
    for id in &target.stamp.additional {
        let name = document.object_name(id);
        if !names.contains(&name) {
            names.push(name);
        }
    }
    let rest = names.len().saturating_sub(3);
    names.truncate(3);
    format!(
        "{}{}",
        names.join(" + "),
        if rest > 0 {
            format!(" + {rest} more")
        } else {
            String::new()
        }
    )
}

fn scope_label(editor: &Editor, target: &Target, motion: Option<Motion>) -> String {
    let action = match motion {
        Some(Motion::Move) => "Moving",
        Some(Motion::Rotate) => "Rotating",
        None => "Transform",
    };
    match &target.owner {
        Owner::Placements(placements) if placements.len() == 1 => format!("{action} placement"),
        Owner::Placements(placements) => format!("{action} {} placements", placements.len()),
        Owner::Assembly(_) => format!("{action} {}", affected_objects(editor, target)),
        Owner::Tentative(_) => {
            let kind =
                crate::assembly_ui::placement_kind(editor).map_or("placement", |kind| kind.label());
            format!("{action} {kind} preview")
        }
    }
}
fn edits(editor: &Editor, target: &Target, delta: Pose) -> Result<Vec<Edit>, String> {
    if stamp(editor)? != target.stamp {
        return Err(
            "Source, geometry or selection changed. Cancel and start the transform again.".into(),
        );
    }
    owner_edits(editor, target, delta)
}
fn owner_edits(editor: &Editor, target: &Target, delta: Pose) -> Result<Vec<Edit>, String> {
    match &target.owner {
        Owner::Placements(placements) => placements
            .iter()
            .map(|(id, pose)| {
                crate::scene_ui::participant_pose_edit(editor, id, mechanics::compose(delta, *pose))
            })
            .collect(),
        Owner::Assembly(nodes) => {
            let graph = editor.graph.as_ref().ok_or("Unresolved assembly")?;
            assembly_edits(
                graph,
                editor.document().unwrap().definition(),
                &target.stamp.scope,
                nodes,
                delta,
            )
        }
        Owner::Tentative(_) => Err("Use the placement preview to stage this transform".into()),
    }
}

fn assembly_edits(
    graph: &Graph,
    definition: &Definition,
    scope: &[InstanceId],
    nodes: &BTreeSet<Address>,
    delta: Pose,
) -> Result<Vec<Edit>, String> {
    let base = graph.placements.get(scope).copied().unwrap_or_default();
    let world = mechanics::compose(
        mechanics::compose(base, delta),
        mechanics::source(mechanics::rigid(base).inverse()),
    );
    let mut edits = crate::mechanism_edit::group_edits(graph, definition, scope, nodes, world)?;
    update_offsets(graph, definition, scope, &mut edits)?;
    Ok(edits)
}

/// Recompute the relative frame after all selected occurrences have moved.
/// Use actual body frames, including nested primary bodies and rotated owners.
fn update_offsets(
    graph: &Graph,
    definition: &Definition,
    scope: &[InstanceId],
    edits: &mut Vec<Edit>,
) -> Result<(), String> {
    let base = graph.placements.get(scope).copied().unwrap_or_default();
    for offset in definition
        .attachments()
        .iter()
        .filter(|a| a.method == crate::source::AttachmentMethod::Placement)
    {
        let endpoint = |end: &crate::source::Endpoint| -> Result<_, String> {
            let body = mechanics::relative(base, graph.world(&graph.endpoint(scope, end)?)?);
            let child = definition
                .children()
                .iter()
                .find(|child| Some(&child.id) == end.child())
                .ok_or("Missing placement owner")?;
            let next = edits.iter().find_map(|edit| match edit {
                Edit::SetPose { id, pose } if id.as_str() == child.id.as_str() => Some(*pose),
                _ => None,
            });
            Ok((
                next.is_some(),
                next.map_or(body, |pose| {
                    mechanics::compose(pose, mechanics::relative(child.pose, body))
                }),
            ))
        };
        let (moved_a, a) = endpoint(&offset.a)?;
        let (moved_b, b) = endpoint(&offset.b)?;
        if moved_a || moved_b {
            let mut updated = offset.clone();
            updated.frame_a = mechanics::relative(a, mechanics::compose(b, offset.frame_b));
            edits.push(Edit::ReplaceAttachment(updated));
        }
    }
    Ok(())
}

/// Set one direct Component placement and carry its connected bodies in the same owner.
pub(crate) fn move_component_edits(
    graph: &Graph,
    definition: &Definition,
    scope: &[InstanceId],
    id: &InstanceId,
    mut requested: Pose,
) -> Result<Vec<Edit>, String> {
    let Definition::Assembly(assembly) = definition else {
        return Err("Moving a Component requires its containing assembly.".into());
    };
    let occurrence = assembly
        .integration
        .children
        .iter()
        .find(|child| &child.id == id)
        .ok_or_else(|| format!("No direct Component occurrence '{id}'."))?;
    if !matches!(occurrence.placement, crate::source::Placement::Free) {
        return Err(format!(
            "Component occurrence '{id}' has a fixed placement."
        ));
    }
    let authored = occurrence.pose;
    let norm = requested
        .rotation
        .iter()
        .map(|value| value * value)
        .sum::<f64>();
    if !requested.position.iter().all(|value| value.is_finite())
        || !norm.is_finite()
        || (norm - 1.).abs() > 1e-9
    {
        return Err("Use a finite position and a unit quaternion in XYZW order.".into());
    }
    let visible = visible_bodies(graph, scope);
    let seeds = occurrence_bodies(&visible, scope, id);
    if seeds.is_empty() {
        return Err(format!(
            "Component occurrence '{id}' has no resolved physical bodies."
        ));
    }
    requested.rotation = requested.rotation.map(|value| value / norm.sqrt());
    if requested.position == authored.position
        && (requested.rotation == authored.rotation
            || requested.rotation.map(|value| -value) == authored.rotation)
    {
        return Ok(Vec::new());
    }
    let nodes = connected_bodies(graph, definition, scope, &visible, &seeds);
    assembly_edits(
        graph,
        definition,
        scope,
        &nodes,
        exact_delta(authored, requested),
    )
}
#[cfg(test)]
pub(crate) fn selected_edits(editor: &Editor, delta: Pose) -> Result<Vec<Edit>, String> {
    edits(editor, &target(editor, stamp(editor)?)?, delta)
}
fn preview(editor: &Editor, edits: &[Edit]) -> Result<Graph, String> {
    let next = crate::mechanism_edit::preview_graph(editor, edits)?;
    if let Some(old) = &editor.graph {
        let added = next
            .issues
            .iter()
            .filter(|issue| !old.issues.contains(issue))
            .cloned()
            .collect::<Vec<_>>();
        if !added.is_empty() {
            return Err(added.join("\n"));
        }
    }
    Ok(next)
}
fn axis(index: usize) -> DVec3 {
    [DVec3::X, DVec3::Y, DVec3::Z][index]
}
fn ray(editor: &Editor, position: egui::Pos2) -> (DVec3, DVec3) {
    let (origin, direction) = editor.view.ray(editor.canvas, position);
    (
        DVec3::from_array(camera::canonical(origin)),
        DVec3::from_array(camera::canonical(direction)).normalize(),
    )
}
fn parameter(origin: DVec3, direction: DVec3, pivot: DVec3, axis: DVec3) -> Option<f64> {
    let c = axis.dot(direction);
    let denominator = 1. - c * c;
    (denominator > 1e-5).then(|| (axis - direction * c).dot(origin - pivot) / denominator)
}
fn plane_direction(origin: DVec3, direction: DVec3, pivot: DVec3, normal: DVec3) -> Option<DVec3> {
    let denominator = direction.dot(normal);
    if denominator.abs() < 1e-5 {
        return None;
    }
    let distance = (pivot - origin).dot(normal) / denominator;
    if distance < 0. {
        return None;
    }
    (origin + direction * distance - pivot).try_normalize()
}
pub(crate) fn project(editor: &Editor, point: DVec3) -> Option<egui::Pos2> {
    project_view(&editor.view, editor.canvas, point)
}

pub(crate) fn project_view(
    view: &camera::View,
    canvas: egui::Rect,
    point: DVec3,
) -> Option<egui::Pos2> {
    let transform = view.transform();
    let p =
        transform.rotation.inverse() * (camera::point(point.to_array()) - transform.translation);
    let scale = if view.orthographic {
        view.distance * camera::VERTICAL_FACTOR * 0.5
    } else {
        if p.z >= -view.near_clip() {
            return None;
        }
        -p.z * (std::f32::consts::PI / 8.).tan()
    };
    let point = canvas.center() + egui::vec2(p.x, -p.y) * (canvas.height() * 0.5 / scale);
    point.is_finite().then_some(point)
}
fn distance_to_segment(point: egui::Pos2, a: egui::Pos2, b: egui::Pos2) -> f32 {
    let direction = b - a;
    let length = direction.length_sq();
    if length < 0.01 {
        return point.distance(a);
    }
    point.distance(a + direction * ((point - a).dot(direction) / length).clamp(0., 1.))
}
fn inside_plane(point: egui::Pos2, corners: &[egui::Pos2]) -> bool {
    if corners.len() != 5 {
        return false;
    }
    let area = corners
        .windows(2)
        .map(|edge| edge[0].x * edge[1].y - edge[0].y * edge[1].x)
        .sum::<f32>();
    if area.abs() < 1. {
        return false;
    }
    let mut turns = corners
        .windows(2)
        .map(|edge| (edge[1] - edge[0]).rot90().dot(point - edge[0]));
    turns.clone().all(|turn| turn >= 0.) || turns.all(|turn| turn <= 0.)
}
pub fn dragging(editor: &Editor) -> bool {
    editor.spatial.drag.is_some()
}
pub(super) fn placing(editor: &Editor) -> bool {
    editor.spatial.placement.is_some()
}

pub(crate) fn placement_task_active(editor: &Editor) -> bool {
    super::activity::authoring_active(editor) && placing(editor)
}

pub(crate) fn placement_task(root: &mut egui::Ui, editor: &mut Editor) {
    use crate::construction::tool_panel;

    let placement = editor.spatial.placement.as_ref().expect("active placement");
    let names = affected_objects(editor, &placement.target);
    let actions = tool_panel::panel(
        root,
        "Place & Attach",
        tool_panel::Context::Label(&names),
        "Attach",
        |ui| {
            tool_panel::body(ui, |ui| {
                ui.weak("Drag the viewport handles to move or rotate the part.");
                if let Some(message) = &editor.spatial.message {
                    ui.label(message);
                }
            });
            tool_panel::actions(ui, "Place", !dragging(editor))
        },
    );
    if actions.cancel {
        cancel(editor);
    } else if actions.accept {
        finish_placement(editor);
    }
}

pub(crate) fn preview_graph(editor: &Editor) -> Option<&Graph> {
    let state = &editor.spatial;
    state
        .preview
        .as_ref()
        .or_else(|| state.alignment.as_ref()?.graph())
        .or_else(|| {
            state
                .placement
                .as_ref()?
                .staged
                .as_ref()
                .map(|(_, graph)| graph)
        })
}
pub fn highlighted(editor: &Editor, address: &Address) -> bool {
    if connecting(editor)
        || crate::assembly_ui::picking_surfaces(editor)
        || crate::assembly_ui::reviewing_attachment(editor)
        || crate::assembly_ui::surface_attachment::active(editor)
    {
        return false;
    }
    if let Some(task) = &editor.spatial.alignment {
        return task.highlighted(address);
    }
    let target = editor
        .spatial
        .numeric
        .as_ref()
        .map(|n| n.target.as_ref())
        .or_else(|| editor.spatial.placement.as_ref().map(|p| p.target.as_ref()))
        .or_else(|| {
            editor
                .spatial
                .cached
                .as_ref()
                .and_then(|(_, t)| t.as_ref().ok().map(Arc::as_ref))
        });
    target.is_some_and(|target| match &target.owner {
        Owner::Assembly(nodes) => nodes.contains(address),
        Owner::Placements(placements) => placements.iter().any(|(id, _)| {
            address
                .scope
                .strip_prefix(target.stamp.scope.as_slice())
                .and_then(|path| path.first())
                .is_some_and(|child| child.as_str() == id.as_str())
        }),
        Owner::Tentative(_) => false,
    })
}
pub fn cancel(editor: &mut Editor) -> bool {
    let changed = editor.spatial.drag.is_some()
        || editor.spatial.precision.is_some()
        || editor.spatial.numeric.is_some()
        || editor.spatial.alignment.is_some()
        || placing(editor)
        || editor.spatial.preview.is_some();
    if let Some(form) = editor.spatial.numeric.take() {
        crate::construction::end_move_repick(editor);
        clear_exact(
            editor,
            &form.target.stamp.source,
            &form.target.stamp.selection,
        );
    }
    editor.spatial = State {
        local: editor.spatial.local,
        tool: editor.spatial.tool,
        snap: editor.spatial.snap,
        ..Default::default()
    };
    if changed {
        editor.revision = editor.revision.wrapping_add(1);
    }
    changed
}
pub fn transform_available(editor: &Editor) -> bool {
    !crate::assembly_ui::tentative_active(editor)
        && stamp(editor).and_then(|s| target(editor, s)).is_ok()
}

pub(crate) fn select_only(editor: &mut Editor) {
    if editor.spatial.tool == Tool::Handles && super::activity::design_active(editor) {
        super::object_editor::selection_clicked(editor);
    }
    cancel(editor);
    if connecting(editor) {
        crate::construction::cancel(editor);
    }
    if editor.spatial.tool == Tool::Handles {
        editor.spatial.tool = Tool::Direct;
    }
}
pub(super) fn toggle_inspect(editor: &mut Editor) {
    let locked = editor.spatial.tool == Tool::Inspect;
    editor.cancel_viewport_command();
    select_only(editor);
    editor.spatial.tool = if locked { Tool::Direct } else { Tool::Inspect };
}
pub fn connecting(editor: &Editor) -> bool {
    editor.construction.connect_pick.is_some()
        || crate::construction::replacing_joint_endpoint(editor)
}
pub fn connect_available(editor: &Editor) -> bool {
    if editor.construction.placing.is_some()
        || !editor.editable()
        || crate::construction::shaping_active(editor)
        || crate::construction::has_draft(editor)
        || crate::mechanism_edit::has_draft(editor)
        || crate::integration_ui::has_draft(editor)
        || editor
            .document()
            .is_none_or(|doc| !doc.kind().is_assembly())
    {
        return false;
    }
    connect_targets_available(editor)
}
pub(super) fn connect_targets_available(editor: &Editor) -> bool {
    let Some(graph) = &editor.graph else {
        return false;
    };
    editor.document().is_some_and(|doc| {
        let local = match doc.definition() {
            Definition::Assembly(c) => c.solids.len(),
            _ => 0,
        };
        local
            + doc
                .definition()
                .children()
                .iter()
                .filter(|c| {
                    graph
                        .primary(&crate::assembly::child_scope(&editor.occurrence, &c.id))
                        .is_ok()
                })
                .count()
            >= 2
    })
}
pub(super) fn snap_key() -> &'static str {
    if cfg!(target_os = "macos") {
        "⌘"
    } else {
        "Ctrl"
    }
}
pub fn transform_menu(ui: &mut egui::Ui, editor: &mut Editor) {
    use crate::ui::icons::Icon;
    use crate::ui::widgets::submenu as menu;
    if menu::command(
        ui,
        Icon::Move,
        "Edit Position & Rotation…",
        "",
        transform_available(editor),
        "Set the position and rotation of the selected object. Apply saves both in one step.",
    ) {
        open_exact(editor);
    }
    alignment_menu(ui, editor);
    if placement_selection(editor).is_some()
        && menu::command(
            ui,
            Icon::Connect,
            "Place & attach…",
            "",
            true,
            "Move or rotate a loose part, then attach it at the previewed placement.",
        )
    {
        begin_placement(editor);
    }
    transform_settings_menu(ui, editor);
}

pub(super) fn alignment_menu(ui: &mut egui::Ui, editor: &mut Editor) {
    use crate::ui::{icons::Icon, widgets::submenu as menu};
    if editor
        .document()
        .is_some_and(|doc| doc.kind().is_assembly())
        && menu::command(
            ui,
            Icon::Move,
            "Align Origins…",
            "",
            align::available(editor, false),
            "Shift-select two or more objects. Choose a fixed origin and align the others along one axis.",
        )
    {
        align::begin(editor, false);
    }
    if editor
        .document()
        .is_some_and(|doc| doc.kind().is_assembly())
        && menu::command(
            ui,
            Icon::Move,
            "Align to Plane…",
            "",
            crate::construction::placement_command_available(
                editor,
                crate::construction::PlacementCommand::AlignPlane,
            ),
            "Select the parts to move. Pick a fixed planar face and one point on each mover.",
        )
    {
        crate::construction::begin_placement_command(
            editor,
            crate::construction::PlacementCommand::AlignPlane,
        );
    }
}

pub(crate) fn align_to_plane(editor: &mut Editor) {
    align::begin(editor, true);
}

pub(crate) fn alignment_available(editor: &Editor) -> bool {
    align::available(editor, true)
}

pub(crate) fn alignment_task(root: &mut egui::Ui, editor: &mut Editor) {
    if let Some(task) = editor.spatial.alignment.take() {
        align::show(root, editor, task);
    }
}

fn transform_settings_menu(ui: &mut egui::Ui, editor: &mut Editor) {
    use crate::ui::{icons::Icon, widgets::submenu as menu};
    menu::branch(
        ui,
        Icon::Transform,
        "Coordinate space",
        if editor.spatial.local {
            "Local"
        } else {
            "World"
        },
        "Choose the orientation of the gizmo. This does not change object placement.",
        |ui| {
            if menu::choice(
                ui,
                Icon::Scene,
                "World",
                !editor.spatial.local,
                "Align the gizmo with the world axes.",
            ) {
                editor.spatial.local = false;
            }
            if menu::choice(
                ui,
                Icon::Solid,
                "Local",
                editor.spatial.local,
                "Align the gizmo with the selected object's rotation.",
            ) {
                editor.spatial.local = true;
            }
        },
    );
    menu::branch(
        ui,
        Icon::Settings,
        "Snap increments",
        "",
        "Set distance and angle steps for dragging.",
        |ui| snap_settings(ui, editor),
    );
}

pub(super) fn snap_values(ctx: &egui::Context, editor: &Editor) -> String {
    let (unit, factor) = crate::ui::quantity::preferred(ctx, "deg", 1.);
    let distance = crate::ui::quantity::display_length(ctx, editor.preferences.translation_snap);
    let angle = crate::ui::quantity::compact_trimmed(editor.preferences.angular_snap / factor, 4);
    format!("{distance} · {angle}{}", crate::ui::quantity::symbol(unit))
}

pub(super) fn snap_settings(ui: &mut egui::Ui, editor: &mut Editor) {
    use crate::ui::widgets::{self, submenu as menu};
    ui.checkbox(&mut editor.spatial.snap, "Snap while dragging");
    ui.weak(format!(
        "Hold {} to switch snapping temporarily.",
        snap_key()
    ));
    let (unit, factor) = crate::construction::length_display(editor);
    menu::section(ui, "Translation");
    let mut distance = editor.preferences.translation_snap / factor;
    if ui
        .add(
            widgets::Quantity::new(&mut distance)
                .label("Translation snap")
                .unit(unit)
                .range(1e-6..=1e6),
        )
        .changed()
    {
        editor.preferences.translation_snap = distance * factor;
    }
    menu::section(ui, "Rotation");
    ui.add(
        widgets::Quantity::new(&mut editor.preferences.angular_snap)
            .label("Rotation snap")
            .unit("°")
            .range(0.001..=180.),
    );
}
pub fn has_draft(editor: &Editor) -> bool {
    editor.spatial.alignment.is_some()
        || editor.spatial.numeric.is_some()
        || has_unapplied_changes(editor)
}
pub(crate) fn has_unapplied_changes(editor: &Editor) -> bool {
    editor
        .spatial
        .numeric
        .as_ref()
        .is_some_and(|form| form.pose != form.target.initial_pose || form.fields.has_changes())
        || editor.spatial.precision.is_some()
        || placing(editor)
}
pub fn draft_status(editor: &Editor) -> Option<&'static str> {
    if editor.spatial.alignment.is_some() {
        return Some("Alignment draft · source unchanged");
    }
    if placing(editor) {
        return Some("Placement preview · source unchanged");
    }
    if editor.spatial.precision.is_some() {
        return Some("Transform preview · source unchanged");
    }
    if room_move(editor) {
        // The Move column already shows the instructions and field errors.
        return None;
    }
    editor.spatial.numeric.as_ref().map(|f| {
        if !f.fields.all_valid() {
            "Transform draft invalid · source unchanged"
        } else if !f.attach && f.pose == f.target.initial_pose && !f.fields.has_changes() {
            "Move · Drag a handle or enter a position or rotation"
        } else if f.attach {
            "Placement draft · Place checks for a parent"
        } else {
            "Move preview · Apply to keep this placement"
        }
    })
}
pub fn open_exact(editor: &mut Editor) {
    if let Some(draft) = &mut editor.spatial.precision {
        draft.use_inspector();
        return;
    }
    let result = stamp(editor).and_then(|s| target(editor, s));
    match result {
        Ok(target) => {
            cancel(editor);
            crate::construction::cancel(editor);
            crate::mechanism_edit::cancel(editor);
            crate::assembly_ui::cancel(editor);
            crate::integration_ui::cancel(editor);
            set_numeric_target(editor, target);
        }
        Err(error) => editor.fail(error),
    }
}

fn set_numeric_target(editor: &mut Editor, target: Target) {
    let pose = target.initial_pose;
    let fields = crate::construction::Fields::load_with_prefix(
        editor,
        &target.stamp.selection,
        "construction.transform.",
    );
    let attachment = attachment_bodies(editor, &target);
    editor.spatial.numeric = Some(Numeric {
        target: Arc::new(target),
        pose,
        fields,
        error: None,
        preview_error: None,
        previewed_pose: None,
        attach: attachment.is_some(),
        attachment,
    });
}

pub(crate) fn replace_move_target(editor: &mut Editor, id: ObjectId) -> Result<(), String> {
    let form = editor.spatial.numeric.as_ref().expect("active Move task");
    if !exact_current(editor, form) {
        return Err("Source changed. Cancel and reopen Move.".into());
    }
    if id == form.target.stamp.selection {
        return Ok(());
    }
    if super::solid_visibility::hidden(editor, &id) {
        return Err("Show this Solid before moving it.".into());
    }
    let stamp = Stamp {
        selection: id.clone(),
        additional: BTreeSet::new(),
        ..form.target.stamp.clone()
    };
    let replacement = target(editor, stamp)?;
    cancel(editor);
    super::object_editor::select_for_task(editor, id);
    set_numeric_target(editor, replacement);
    Ok(())
}

fn selected_pose(definition: &Definition, id: &ObjectId) -> Option<Pose> {
    definition
        .children()
        .iter()
        .find(|c| c.id.as_str() == id.as_str())
        .map(|c| c.pose)
        .or_else(|| {
            if let Definition::Assembly(c) = definition {
                c.solids.iter().find(|s| &s.id == id).map(|s| s.pose)
            } else {
                None
            }
        })
}
fn clear_exact(editor: &mut Editor, source: &std::path::Path, id: &ObjectId) {
    if let Some(session) = &mut editor.session {
        let keys = session
            .files()
            .get(source)
            .map(|s| {
                s.drafts
                    .keys()
                    .filter(|k| {
                        k.object.as_ref() == Some(id)
                            && k.field.starts_with("construction.transform.")
                    })
                    .cloned()
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        for key in keys {
            let _ = session.clear_draft(source, &key);
        }
    }
}
fn exact_edits(editor: &Editor, form: &Numeric) -> Result<Vec<Edit>, String> {
    if !exact_current(editor, form) {
        return Err("Source changed. Cancel and reopen Position & Rotation.".into());
    }
    owner_edits(
        editor,
        &form.target,
        exact_delta(form.target.initial_pose, form.pose),
    )
}

fn exact_delta(original: Pose, requested: Pose) -> Pose {
    let rotation =
        DQuat::from_array(requested.rotation) * DQuat::from_array(original.rotation).inverse();
    Pose {
        position: (DVec3::from_array(requested.position)
            - rotation * DVec3::from_array(original.position))
        .to_array(),
        rotation: rotation.to_array(),
    }
}
pub(super) fn removed(editor: &mut Editor, id: &ObjectId) {
    if editor
        .spatial
        .numeric
        .as_ref()
        .is_some_and(|form| &form.target.stamp.selection == id)
    {
        cancel(editor);
    }
}
fn exact_current(editor: &Editor, form: &Numeric) -> bool {
    editor.editable()
        && editor.active.as_ref() == Some(&form.target.stamp.source)
        && editor.occurrence == form.target.stamp.scope
        && editor
            .authoring_digest()
            .is_ok_and(|digest| digest == form.target.stamp.revision)
        && (!super::scene::active(editor) || super::scene::authoring_setup(editor))
}
/// Absolute pose fields are one deliberate native task, with the existing grouped source owner.
pub(super) fn editing_exact(editor: &Editor) -> bool {
    editor.spatial.numeric.is_some()
        || editor
            .spatial
            .precision
            .as_ref()
            .is_some_and(precision::Draft::in_inspector)
}

pub(crate) fn move_task_active(editor: &Editor) -> bool {
    super::activity::authoring_active(editor) && editor.spatial.numeric.is_some()
}

/// The room already reserves a column for the selected participant.
pub(crate) fn room_move(editor: &Editor) -> bool {
    move_task_active(editor) && super::scene::active(editor)
}

pub(crate) fn move_task(root: &mut egui::Ui, editor: &mut Editor) {
    let ctx = root.ctx().clone();
    numeric_editor(&ctx, Some(root), editor);
}

pub fn exact_window(ctx: &egui::Context, editor: &mut Editor) {
    if editor
        .spatial
        .precision
        .as_ref()
        .is_some_and(precision::Draft::in_inspector)
    {
        let draft = editor.spatial.precision.take().unwrap();
        editor.spatial.precision = draft.inspector(ctx, editor);
        return;
    }
    if !move_task_active(editor) {
        numeric_editor(ctx, None, editor);
    }
}

fn numeric_editor(ctx: &egui::Context, mut root: Option<&mut egui::Ui>, editor: &mut Editor) {
    use crate::{construction::tool_panel, ui::widgets};

    let Some(mut form) = editor.spatial.numeric.take() else {
        return;
    };
    let source = form.target.stamp.source.clone();
    let id = form.target.stamp.selection.clone();
    let mut open = true;
    let display = crate::construction::length_display(editor);
    let current = exact_current(editor, &form);
    let previous_preview_error = form.preview_error.clone();
    let names = editor.document().map_or_else(
        || id.to_string(),
        |_| affected_objects(editor, &form.target),
    );
    if !current {
        form.error = Some("Source changed. Cancel and reopen Position & Rotation.".into());
    }
    let fields = |ui: &mut egui::Ui, form: &mut Numeric| {
        let previous_pose = form.pose;
        let previous_attach = form.attach;
        form.fields.valid = true;
        form.pose.position = form.fields.vector(
            ui,
            "transform.position",
            "Position",
            form.pose.position,
            display,
            false,
        );
        let (x, y, z) = DQuat::from_array(form.pose.rotation).to_euler(bevy::math::EulerRot::XYZ);
        let angles = [x.to_degrees(), y.to_degrees(), z.to_degrees()];
        let next = form.fields.vector(
            ui,
            "transform.rotation",
            "Rotation XYZ",
            angles,
            ("deg", 1.),
            false,
        );
        if next != angles {
            form.pose.rotation = DQuat::from_euler(
                bevy::math::EulerRot::XYZ,
                next[0].to_radians(),
                next[1].to_radians(),
                next[2].to_radians(),
            )
            .to_array();
        }
        if form.attachment.is_some() {
            widgets::choice_card::toggle(ui, &mut form.attach, "Attach at this placement");
        }
        if form.pose != previous_pose || form.attach != previous_attach {
            if current {
                form.error = None;
            }
            form.preview_error = None;
        }
        if let Some(error) = form.error.as_ref().or(form.preview_error.as_ref()) {
            ui.colored_label(theme::ERROR.color(), error);
        }
    };
    let action_state = |form: &Numeric| {
        let valid = form.fields.valid
            && form.fields.all_valid()
            && crate::ui::widgets::numeric::form_valid(ctx);
        let changed = form.pose != form.target.initial_pose
            || form.fields.has_changes()
            || !valid
            || form.attach;
        let label = if form.attach { "Place" } else { "Apply" };
        let enabled = current && changed && valid && form.preview_error.is_none();
        (label, enabled, changed)
    };
    let (apply, canceled) = if let Some(ui) =
        root.as_deref_mut().filter(|_| super::scene::active(editor))
    {
        widgets::panel_header::section(ui, "Move", |_| {});
        let mut actions = tool_panel::Actions::default();
        egui::ScrollArea::vertical()
            .id_salt("move-participant")
            .show(ui, |ui| {
                ui.strong(&names);
                ui.add_space(4.);
                ui.weak("Drag a handle in the room or enter the starting position here.");
                ui.add_space(8.);
                fields(ui, &mut form);
                let (label, enabled, _) = action_state(&form);
                actions = tool_panel::actions(ui, label, enabled);
            });
        (actions.accept, actions.cancel)
    } else if let Some(root) = root {
        let feedback = crate::construction::move_pick_feedback(editor);
        let picking = feedback.is_some();
        let mut pick = false;
        let actions = tool_panel::panel(root, "Move", tool_panel::Context::None, "Move", |ui| {
            tool_panel::body(ui, |ui| {
                pick = tool_panel::selection(ui, "Moving parts", &names, current, picking);
                if let Some(feedback) = feedback {
                    ui.weak(feedback);
                }
                ui.add_enabled_ui(!picking, |ui| fields(ui, &mut form));
            });
            let (label, enabled, _) = action_state(&form);
            tool_panel::actions_with_dismiss(
                ui,
                label,
                enabled && !picking && !pick,
                if picking { "Back" } else { "Cancel" },
            )
        });
        if picking || pick {
            if picking
                && (pick
                    || actions.cancel
                    || !egui::Popup::is_any_open(ctx)
                        && ctx.input_mut(|input| {
                            input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)
                        }))
            {
                crate::construction::end_move_repick(editor);
            } else if pick {
                crate::construction::begin_move_repick(editor);
            }
            editor.spatial.numeric = Some(form);
            return;
        }
        (actions.accept, actions.cancel)
    } else {
        let identity = egui::Id::new(("transform-editor", &source, &form.target.stamp.scope, &id));
        let mut actions = widgets::dialog::FooterResponse::default();
        widgets::dialog::object_editor(ctx, "Position & Rotation")
            .route("transform-editor")
            .id(identity)
            .open(&mut open)
            .show(ctx, |ui| {
                widgets::dialog::body(ui, "transform-pose-fields", |ui| {
                    ui.strong(&names);
                    ui.weak("Positions use this definition’s coordinates. Connected bodies move together.");
                    fields(ui, &mut form);
                });
                let (label, enabled, changed) = action_state(&form);
                actions = widgets::dialog::Footer {
                    accept: if changed { label } else { "" },
                    enabled,
                    dismiss: if changed { "Cancel" } else { "Done" },
                    remove: None,
                }
                .show(ui);
            });
        (actions.accept, actions.dismiss)
    };
    if !open || canceled {
        clear_exact(editor, &source, &id);
        editor.spatial.preview = None;
        editor.revision = editor.revision.wrapping_add(1);
        return;
    }
    let changed = form.pose != form.target.initial_pose || form.fields.has_changes();
    if current && form.fields.all_valid() {
        if !apply
            && (form.previewed_pose == Some(form.pose)
                || (!changed && form.previewed_pose.is_none()))
        {
            form.fields.persist(editor, &source, &id);
            editor.spatial.numeric = Some(form);
            return;
        }
        form.previewed_pose = Some(form.pose);
        match exact_edits(editor, &form)
            .and_then(|edits| preview(editor, &edits).map(|graph| (edits, graph)))
        {
            Ok((edits, graph)) => {
                form.preview_error = None;
                if apply {
                    let result = match form.attachment.as_ref().filter(|_| form.attach) {
                        Some(bodies) => placement_contact::place(editor, bodies, graph, edits),
                        None => editor.apply(&edits),
                    };
                    match result {
                        Ok(()) => {
                            clear_exact(editor, &source, &id);
                            editor.spatial.preview = None;
                            editor.spatial.cached = None;
                            crate::construction::refresh_clean(editor);
                            return;
                        }
                        Err(error) => form.error = Some(error),
                    }
                } else {
                    editor.spatial.preview = changed.then_some(graph);
                    editor.revision = editor.revision.wrapping_add(1);
                }
            }
            Err(error) => {
                form.preview_error = Some(error);
                editor.spatial.preview = None;
            }
        }
    } else {
        form.previewed_pose = None;
        form.preview_error = None;
        editor.spatial.preview = None;
    }
    if form.preview_error != previous_preview_error {
        ctx.request_repaint();
    }
    form.fields.persist(editor, &source, &id);
    editor.spatial.numeric = Some(form);
}

fn placement_selection(editor: &Editor) -> Option<(Arc<Target>, Bodies)> {
    let current = stamp(editor).ok()?;
    let target = match &editor.spatial.cached {
        Some((stamp, target)) if stamp == &current => target.as_ref().ok()?.clone(),
        _ => Arc::new(target(editor, current).ok()?),
    };
    let bodies = attachment_bodies(editor, &target)?;
    Some((target, bodies))
}

pub(super) fn can_place(editor: &Editor) -> bool {
    placement_selection(editor).is_some()
}

pub(super) fn begin_placement(editor: &mut Editor) {
    let Some((target, bodies)) = placement_selection(editor) else {
        return;
    };
    cancel(editor);
    crate::assembly_ui::dismiss_clean_occurrence(editor);
    editor.spatial.placement = Some(Placement {
        target,
        bodies,
        delta: Pose::default(),
        staged: None,
    });
    editor.revision = editor.revision.wrapping_add(1);
}

pub(super) fn finish_placement(editor: &mut Editor) {
    if dragging(editor) {
        return;
    }
    let Some(placement) = editor.spatial.placement.take() else {
        return;
    };
    let result = (|| {
        if stamp(editor)? != placement.target.stamp {
            return Err(
                "Source, geometry or selection changed. Cancel and start placement again.".into(),
            );
        }
        let (edits, graph) = match &placement.staged {
            Some(stage) => stage.clone(),
            None => (
                Vec::new(),
                editor.graph.as_ref().ok_or("Unresolved assembly")?.clone(),
            ),
        };
        placement_contact::place(editor, &placement.bodies, graph, edits)
    })();
    match result {
        Ok(()) => {
            cancel(editor);
            crate::construction::refresh_clean(editor);
        }
        Err(error) => {
            editor.spatial.placement = Some(placement);
            editor.fail(error);
        }
    }
}

pub fn canvas(ui: &mut egui::Ui, editor: &mut Editor, input_allowed: bool) -> bool {
    let mut state = std::mem::take(&mut editor.spatial);
    let parent_clip = ui.clip_rect();
    ui.set_clip_rect(parent_clip.intersect(editor.canvas));
    let consumed = show(ui, editor, &mut state, input_allowed);
    ui.set_clip_rect(parent_clip);
    editor.spatial = state;
    consumed
}
fn plane_point(origin: DVec3, direction: DVec3, pivot: DVec3, normal: DVec3) -> Option<DVec3> {
    let denominator = direction.dot(normal);
    if denominator.abs() < 1e-5 {
        return None;
    }
    let distance = (pivot - origin).dot(normal) / denominator;
    (distance >= 0.).then_some(origin + direction * distance)
}
fn gizmo_radius(editor: &Editor, pivot: DVec3) -> f64 {
    let camera = editor.view.transform();
    let depth = if editor.view.orthographic {
        editor.view.distance
    } else {
        -(camera.rotation.inverse() * (camera::point(pivot.to_array()) - camera.translation)).z
    };
    f64::from(
        depth.max(editor.view.near_clip()) * camera::VERTICAL_FACTOR * HANDLE_PIXELS
            / editor.canvas.height().max(1.),
    )
}
const HANDLE_PIXELS: f32 = 82.;
const ROTATION_RADIUS: f32 = HANDLE_PIXELS * 0.85;

// A manipulator is an orientation reference, not a perspective-scaled model.
// Project its offsets uniformly so every great-circle arc lies on one screen-sized sphere.
fn gizmo_project(editor: &Editor, pivot: DVec3, offset: DVec3, radius: f64) -> Option<egui::Pos2> {
    let local = editor.view.transform().rotation.inverse() * camera::point(offset.to_array());
    Some(
        project(editor, pivot)?
            + egui::vec2(local.x, -local.y) * (f64::from(HANDLE_PIXELS) / radius) as f32,
    )
}
fn rotation_direction(
    editor: &Editor,
    position: egui::Pos2,
    pivot: DVec3,
    normal: DVec3,
    radius: f64,
) -> Option<DVec3> {
    let screen = position - project(editor, pivot)?;
    let rotation = editor.view.transform().rotation;
    let offset = DVec3::from_array(camera::canonical(
        rotation * bevy::math::Vec3::new(screen.x, -screen.y, 0.),
    )) * radius
        / f64::from(HANDLE_PIXELS);
    let direction = DVec3::from_array(camera::canonical(rotation * bevy::math::Vec3::NEG_Z));
    plane_direction(
        pivot + offset - direction * radius * 4.,
        direction,
        pivot,
        normal,
    )
}
fn handle_points(
    editor: &Editor,
    frame: DQuat,
    pivot: DVec3,
    radius: f64,
    index: usize,
) -> Vec<egui::Pos2> {
    let normal = frame * axis(index % 3);
    let u = frame * axis((index + 1) % 3);
    let v = frame * axis((index + 2) % 3);
    let offsets = if index >= 6 {
        let toward = DVec3::from_array(camera::canonical(
            editor.view.transform().rotation * bevy::math::Vec3::Z,
        ));
        let x = toward.dot(u);
        let y = toward.dot(v);
        let face_on = x.hypot(y) < 1e-6;
        let phase = if face_on { 0. } else { y.atan2(x) };
        let sweep = if face_on {
            std::f64::consts::TAU
        } else {
            std::f64::consts::PI
        };
        (0..=64)
            .map(|i| {
                let angle = phase + (i as f64 / 64. - 0.5) * sweep;
                (u * angle.cos() + v * angle.sin()) * radius * 0.85
            })
            .collect::<Vec<_>>()
    } else if index >= 3 {
        [
            (0.20, 0.20),
            (0.44, 0.20),
            (0.44, 0.44),
            (0.20, 0.44),
            (0.20, 0.20),
        ]
        .map(|(x, y)| (u * x + v * y) * radius)
        .to_vec()
    } else {
        vec![DVec3::ZERO, normal * radius]
    };
    offsets
        .into_iter()
        .filter_map(|offset| gizmo_project(editor, pivot, offset, radius))
        .collect()
}
fn translation_step(editor: &Editor) -> f64 {
    editor.preferences.translation_snap.clamp(1e-9, 1e6)
}

pub(crate) fn placement_step(editor: &Editor, mods: egui::Modifiers) -> Option<f64> {
    (editor.spatial.snap != mods.command)
        .then(|| translation_step(editor) * if mods.shift { 0.1 } else { 1. })
}

fn snapped_translation(editor: &Editor, drag: &Drag, frame: DQuat, snapping: bool) -> DVec3 {
    if !snapping {
        return drag.translation;
    }
    let step = translation_step(editor);
    frame * ((frame.inverse() * drag.translation / step).round() * step)
}
fn snapped_angle(editor: &Editor, angle: f64, snapping: bool) -> f64 {
    if snapping {
        let step = editor
            .preferences
            .angular_snap
            .clamp(0.001, 180.)
            .to_radians();
        (angle / step).round() * step
    } else {
        angle
    }
}

fn seat_placement(
    editor: &Editor,
    bodies: &Bodies,
    graph: &Graph,
    drag: &Drag,
    frame: DQuat,
) -> Option<(Pose, Vec<Edit>, Graph, String)> {
    if drag.motion() != Motion::Move || bodies.contact(graph, &editor.assets.ready).is_ok() {
        return None;
    }
    let offset = bodies.seating_offset(graph, 0.005)?;
    let base = graph
        .placements
        .get(&drag.target.stamp.scope)
        .copied()
        .unwrap_or_default();
    let offset = DQuat::from_array(base.rotation).inverse() * offset;
    let axis = frame * axis(drag.axis % 3);
    let along = axis * offset.dot(axis);
    let constrained = if drag.axis < 3 { along } else { offset - along };
    if offset.distance_squared(constrained) > offset.length_squared() * 1e-12 {
        return None;
    }
    let mut delta = drag.delta;
    delta.position = (DVec3::from_array(delta.position) + offset).to_array();
    let edits = edits(editor, &drag.target, delta).ok()?;
    let aligned = preview(editor, &edits).ok()?;
    let (parent, _, _) = bodies.contact(&aligned, &editor.assets.ready).ok()?;
    let name = aligned.names.get(parent)?.clone();
    Some((delta, edits, aligned, name))
}
fn show(ui: &mut egui::Ui, editor: &mut Editor, state: &mut State, input_allowed: bool) -> bool {
    let tentative = crate::assembly_ui::tentative_active(editor);
    if connecting(editor)
        || state
            .numeric
            .as_ref()
            .is_some_and(|form| !exact_current(editor, form) || !form.fields.all_valid())
        || state.alignment.is_some()
        || (tentative && crate::assembly_ui::tentative_tool(editor).is_none())
        || (state.tool != Tool::Handles
            && state.drag.is_none()
            && !tentative
            && state.placement.is_none()
            && state.numeric.is_none())
    {
        return false;
    }
    let interrupted = ui.ctx().input(|i| {
        !i.focused
            || i.events
                .iter()
                .any(|event| matches!(event, egui::Event::PointerGone))
            || i.modifiers.alt
            || i.pointer.button_down(egui::PointerButton::Secondary)
            || i.pointer.button_down(egui::PointerButton::Middle)
    }) || editor.pending.is_some()
        || editor.error.is_some()
        || editor.recovery.is_some();
    let outside = state.drag.as_ref().is_some_and(Drag::direct)
        && ui.input(|i| {
            !i.pointer
                .interact_pos()
                .is_some_and(|p| editor.canvas.contains(p))
        });
    if state.precision.is_none()
        && (interrupted || outside || !input_allowed)
        && (state.drag.take().is_some() || (state.numeric.is_none() && state.preview.is_some()))
    {
        state.preview = None;
        if let Some(form) = &mut state.numeric {
            form.previewed_pose = None;
        }
        state.message = None;
        editor.revision = editor.revision.wrapping_add(1);
    }
    let interactive = input_allowed && ui.is_enabled() && !interrupted;
    if interactive
        && state.drag.is_some()
        && ui
            .ctx()
            .input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
    {
        state.drag = None;
        state.preview = None;
        state.cached = None;
        if let Some(form) = &mut state.numeric {
            form.previewed_pose = None;
        }
        state.message = None;
        editor.revision = editor.revision.wrapping_add(1);
        return true;
    }
    let current = match stamp(editor) {
        Ok(stamp) => stamp,
        Err(_) => {
            state.cached = None;
            state.drag = None;
            state.precision = None;
            state.message = None;
            if state.preview.take().is_some() {
                editor.revision = editor.revision.wrapping_add(1);
            }
            return false;
        }
    };
    if state
        .placement
        .as_ref()
        .is_some_and(|placement| placement.target.stamp != current)
    {
        state.drag = None;
        state.preview = None;
        return false;
    }
    if state
        .drag
        .as_ref()
        .is_some_and(|drag| drag.target.stamp != current)
    {
        state.drag = None;
        state.preview = None;
        if let Some(form) = &mut state.numeric {
            form.previewed_pose = None;
        }
        state.message = None;
        editor.revision = editor.revision.wrapping_add(1);
    }
    let cached_pose_changed = state.drag.is_none()
        && state.cached.as_ref().is_some_and(|(_, target)| {
            matches!(
                target.as_ref().map(|target| &target.owner),
                Ok(Owner::Tentative(pose)) if Some(*pose) != crate::assembly_ui::tentative_pose(editor)
            )
        });
    if cached_pose_changed
        || state
            .cached
            .as_ref()
            .is_none_or(|(stamp, _)| stamp != &current)
    {
        state.cached = Some((current.clone(), target(editor, current).map(Arc::new)));
    }
    let target = match state.cached.as_ref().unwrap().1.as_ref() {
        Ok(target) => target.clone(),
        Err(_) => return false,
    };
    let staged = state
        .placement
        .as_ref()
        .map(|p| p.delta)
        .or_else(|| {
            state
                .numeric
                .as_ref()
                .map(|form| exact_delta(form.target.initial_pose, form.pose))
        })
        .unwrap_or_default();
    let base_pivot = DVec3::from_array(mechanics::point(staged, target.pivot.to_array()));
    let direct = state.drag.as_ref().is_some_and(Drag::direct);
    let frame = if let Some(drag) = state.drag.as_ref() {
        drag.frame
    } else if let Some(draft) = &state.precision {
        draft.frame()
    } else if state.local {
        DQuat::from_array(staged.rotation) * target.orientation
    } else {
        DQuat::IDENTITY
    };
    let snapping = state.snap != ui.ctx().input(|i| i.modifiers.command);
    let pivot = state.precision.as_ref().map_or_else(
        || {
            state
                .drag
                .as_ref()
                .filter(|d| d.motion() == Motion::Move)
                .map_or(base_pivot, |d| {
                    d.pivot + snapped_translation(editor, d, frame, snapping)
                })
        },
        |draft| base_pivot + draft.offset(),
    );
    let radius = gizmo_radius(editor, base_pivot);
    let placement_tool = crate::assembly_ui::tentative_tool(editor);
    let visible_handles = match placement_tool {
        _ if direct => 0..0,
        Some(PlacementTool::Move) => 0..6,
        Some(PlacementTool::Rotate) => 6..9,
        None => 0..9,
    };
    let handles = (0..visible_handles.end)
        .map(|index| {
            if visible_handles.contains(&index) {
                handle_points(editor, frame, pivot, radius, index)
            } else {
                Vec::new()
            }
        })
        .collect::<Vec<_>>();
    // A reactive frame can receive the button press and later drag positions together.
    let (press, pointer) = ui.ctx().input(|i| {
        let press = i.events.iter().find_map(|event| match event {
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                ..
            } => Some(*pos),
            _ => None,
        });
        (press, press.or_else(|| i.pointer.hover_pos()))
    });
    let hovered = pointer
        .filter(|p| {
            interactive
                && ui.clip_rect().contains(*p)
                && ui.ctx().layer_id_at(*p) == Some(ui.layer_id())
        })
        .and_then(|p| {
            handles
                .iter()
                .enumerate()
                .filter_map(|(index, points)| {
                    if points.len() < 2 {
                        return None;
                    }
                    let distance = if (3..6).contains(&index) && inside_plane(p, points) {
                        4.
                    } else {
                        points
                            .windows(2)
                            .map(|edge| distance_to_segment(p, edge[0], edge[1]))
                            .fold(f32::INFINITY, f32::min)
                    };
                    (distance < if index >= 6 { 8. } else { 10. }).then_some((index, distance))
                })
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(i, _)| i)
        });
    let motion = state
        .drag
        .as_ref()
        .map(Drag::motion)
        .or_else(|| state.precision.as_ref().map(precision::Draft::motion))
        .or_else(|| hovered.map(|i| if i >= 6 { Motion::Rotate } else { Motion::Move }));
    if (!super::scene::active(editor) && placement_tool.is_none()) || state.drag.is_some() {
        let scope = scope_label(
            editor,
            &target,
            motion.or(placement_tool.map(|tool| match tool {
                PlacementTool::Move => Motion::Move,
                PlacementTool::Rotate => Motion::Rotate,
            })),
        );
        let caption_area = editor.canvas;
        let mut job = egui::text::LayoutJob::simple(
            scope,
            egui::FontId::proportional(13.),
            theme::TEXT.color(),
            (caption_area.width() - 160.).clamp(120., 440.),
        );
        job.wrap.max_rows = 2;
        let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
        let at = caption_area.left_top()
            + egui::vec2(
                16.,
                (crate::ui::annotations::TOP_CAPTION_HEIGHT - galley.size().y) * 0.5,
            );
        let rect = egui::Rect::from_min_size(at, galley.size()).expand(6.);
        crate::ui::annotations::paint(ui.painter(), rect, || {
            ui.painter().rect_filled(rect, 4., theme::SURFACE.color());
            ui.painter().galley(at, galley, theme::TEXT.color());
        });
    }
    if visible_handles.contains(&6)
        && let Some(center) = project(editor, pivot)
    {
        ui.painter().circle_stroke(
            center,
            ROTATION_RADIUS,
            egui::Stroke::new(1., theme::SECONDARY.color().gamma_multiply(0.45)),
        );
    }
    for (index, points) in handles.iter().enumerate().filter(|(_, p)| p.len() >= 2) {
        let active = state.drag.as_ref().is_some_and(|d| d.axis == index)
            || state
                .precision
                .as_ref()
                .is_some_and(|draft| draft.handle() == index);
        let emphasized = active || hovered == Some(index);
        let mut color = theme::AXES[index % 3];
        if (state.drag.is_some() || state.precision.is_some()) && !active {
            color = color.gamma_multiply(0.25);
        } else if index >= 6 && !emphasized {
            color = color.gamma_multiply(0.85);
        }
        let stroke = egui::Stroke::new(if emphasized { 3. } else { 1.8 }, color);
        if (3..6).contains(&index) && points.len() == 5 {
            ui.painter().add(egui::Shape::convex_polygon(
                points[..4].to_vec(),
                color.gamma_multiply(if emphasized { 0.3 } else { 0.1 }),
                stroke,
            ));
        }
        for segment in points.windows(2) {
            ui.painter().line_segment(
                [segment[0], segment[1]],
                egui::Stroke::new(stroke.width + 2., theme::CANVAS.color()),
            );
            ui.painter().line_segment([segment[0], segment[1]], stroke);
        }
        if index < 3 {
            ui.painter().arrow(points[0], points[1] - points[0], stroke);
            ui.painter().text(
                points[1] + egui::vec2(4., -8.),
                egui::Align2::LEFT_BOTTOM,
                ["X", "Y", "Z"][index],
                egui::FontId::proportional(12.),
                color,
            );
        }
    }
    if state.drag.is_some() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    } else if hovered.is_some() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
    }
    let placing = state.placement.is_some();
    if let Some(draft) = state.precision.take() {
        let mut graph = state.preview.take();
        let guide_bounds = project(editor, pivot).map_or(egui::Rect::NOTHING, |center| {
            egui::Rect::from_center_size(center, egui::Vec2::splat(2. * ROTATION_RADIUS))
        });
        let guide_bounds = handles
            .iter()
            .flatten()
            .fold(guide_bounds, |mut bounds, &point| {
                bounds.extend_with(point);
                bounds
            });
        state.precision = draft.viewport(ui, editor, &mut graph, guide_bounds);
        state.preview = graph;
        return true;
    }
    let exact = !direct
        && state.numeric.is_none()
        && !placing
        && !tentative
        && interactive
        && (state.drag.is_some()
            || hovered.is_some()
            || (pointer.is_some_and(|position| editor.canvas.contains(position))
                && !ui.ctx().egui_wants_keyboard_input()))
        && precision::begin_requested(ui);
    let mut consumed = placing || state.drag.is_some();
    if interactive
        && state.drag.is_none()
        && !ui.ctx().text_edit_focused()
        && let (Some(index), Some(position)) = (hovered, press)
        && let Some(drag) = Drag::handle(
            editor,
            target.clone(),
            base_pivot,
            index,
            frame,
            position,
            staged,
        )
    {
        state.drag = Some(drag);
        state.message = None;
        consumed = true;
    }
    if let Some(mut drag) = state.drag.take() {
        consumed = true;
        if let Some(position) = ui.ctx().input(|i| i.pointer.interact_pos()) {
            let normal = frame * axis(drag.axis % 3);
            let fine = ui.ctx().input(|i| if i.modifiers.shift { 0.1 } else { 1. });
            drag.advance(editor, position, normal, fine);
            let angle = snapped_angle(editor, drag.amount, snapping);
            let rotation = if drag.motion() == Motion::Rotate {
                DQuat::from_axis_angle(normal, angle)
            } else {
                DQuat::IDENTITY
            };
            let translation = if drag.motion() == Motion::Move {
                snapped_translation(editor, &drag, frame, snapping)
            } else {
                drag.pivot - rotation * drag.pivot
            };
            let delta = Pose {
                position: translation.to_array(),
                rotation: rotation.to_array(),
            };
            let delta = mechanics::compose(delta, staged);
            if state.preview.is_none() || delta != drag.delta {
                let release = if placing || tentative || state.numeric.is_some() {
                    "Release to preview"
                } else {
                    "Release to apply"
                };
                let stage = match drag.target.owner {
                    Owner::Tentative(start) => {
                        let pose = mechanics::compose(delta, start);
                        crate::assembly_ui::preview_tentative_pose(editor, pose)
                            .map(|graph| (Vec::new(), graph))
                    }
                    _ => edits(editor, &drag.target, delta)
                        .and_then(|edits| preview(editor, &edits).map(|graph| (edits, graph))),
                };
                match stage {
                    Ok((edits, graph)) => {
                        drag.edits = edits;
                        drag.delta = delta;
                        state.preview = Some(graph);
                        use crate::ui::quantity;
                        let movement = if drag.motion() == Motion::Move {
                            let (unit, factor) = crate::construction::length_display(editor);
                            let decimals = quantity::geometry_decimals(ui.ctx(), unit).unwrap_or(3);
                            let [x, y, z] = translation
                                .to_array()
                                .map(|value| quantity::coordinate(value / factor, decimals));
                            format!("X {x}   Y {y}   Z {z} {unit}")
                        } else {
                            let (unit, factor) = quantity::preferred(ui.ctx(), "rad", 1.);
                            let decimals = quantity::geometry_decimals(ui.ctx(), unit).unwrap_or(3);
                            let angle = quantity::coordinate(angle / factor, decimals);
                            format!("{angle} {}", quantity::symbol(unit))
                        };
                        state.message = Some(format!("{movement} · {release}"));
                    }
                    Err(error) => {
                        drag.edits.clear();
                        state.preview = None;
                        state.message = Some(error);
                    }
                }
                editor.revision = editor.revision.wrapping_add(1);
            }
        }
        if exact {
            let translation = snapped_translation(editor, &drag, frame, snapping);
            let angle = snapped_angle(editor, drag.amount, snapping);
            let index = drag.axis;
            state.precision = Some(precision::Draft::new(
                ui.ctx(),
                editor,
                drag.target,
                frame,
                index,
                translation,
                angle,
            ));
            state.message = None;
        } else if ui.ctx().input(|i| i.pointer.primary_released()) {
            let moved = drag.delta != staged;
            if moved && let Owner::Tentative(start) = drag.target.owner {
                if state.preview.is_some() {
                    let pose = mechanics::compose(drag.delta, start);
                    state.message = crate::assembly_ui::set_tentative_pose(editor, pose).err();
                }
            } else if moved && !drag.edits.is_empty() {
                if let Some(form) = &mut state.numeric {
                    form.pose = mechanics::compose(drag.delta, form.target.initial_pose);
                    clear_exact(
                        editor,
                        &form.target.stamp.source,
                        &form.target.stamp.selection,
                    );
                    form.fields = Default::default();
                    form.previewed_pose = None;
                    state.message = None;
                } else if let Some(placement) = &mut state.placement {
                    if let Some(graph) = state.preview.take() {
                        if let Some((delta, edits, graph, parent)) =
                            seat_placement(editor, &placement.bodies, &graph, &drag, frame)
                        {
                            placement.delta = delta;
                            placement.staged = Some((edits, graph));
                            state.message = Some(format!("Seated against {parent}"));
                        } else {
                            placement.delta = drag.delta;
                            placement.staged = Some((drag.edits, graph));
                            state.message = None;
                        }
                    }
                } else {
                    match edits(editor, &drag.target, Pose::default())
                        .and_then(|_| editor.apply(&drag.edits))
                    {
                        Ok(()) => {
                            crate::construction::refresh_clean(editor);
                            state.message = Some("Applied · Undo to restore".into());
                        }
                        Err(error) => state.message = Some(error),
                    }
                }
            }
            state.preview = None;
            state.cached = None;
            editor.revision = editor.revision.wrapping_add(1);
        } else if ui.ctx().input(|i| i.pointer.primary_down()) {
            state.drag = Some(drag);
        } else {
            state.preview = None;
            state.message = None;
            editor.revision = editor.revision.wrapping_add(1);
        }
    }
    if exact && state.precision.is_none() {
        state.precision = Some(precision::Draft::new(
            ui.ctx(),
            editor,
            target,
            frame,
            hovered.unwrap_or(0),
            DVec3::ZERO,
            0.,
        ));
        state.message = None;
        consumed = true;
    }
    if let Some(drag) = &state.drag {
        let snap = if snapping {
            format!("Snap · {} · Esc to cancel", snap_values(ui.ctx(), editor))
        } else {
            let exact = if placing || tentative || state.numeric.is_some() {
                ""
            } else {
                " · Tab for values"
            };
            format!(
                "{} to {} · Shift for fine moves{exact} · Esc to cancel",
                snap_key(),
                if state.snap {
                    "resume snapping"
                } else {
                    "snap"
                }
            )
        };
        if let (Some(a), Some(b)) = (project(editor, drag.pivot), project(editor, pivot)) {
            ui.painter()
                .circle_stroke(a, 5., egui::Stroke::new(1., theme::SECONDARY.color()));
            ui.painter()
                .line_segment([a, b], egui::Stroke::new(1., theme::SECONDARY.color()));
        }
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        if let Some(position) = ui.input(|i| i.pointer.interact_pos()) {
            crate::ui::annotations::feedback(
                ui,
                editor.canvas,
                position,
                state.message.as_deref().unwrap_or("Placement"),
                &snap,
            );
        }
    } else if let Some(message) = &state.message {
        let painter = ui.painter().with_clip_rect(editor.canvas);
        let at = editor.canvas.center_bottom() - egui::vec2(0., 68.);
        let galley = painter.layout(
            message.clone(),
            egui::FontId::proportional(12.),
            theme::TEXT.color(),
            (editor.canvas.width() - 40.).max(40.),
        );
        let rect = egui::Rect::from_center_size(at, galley.size() + egui::vec2(16., 10.));
        crate::ui::annotations::paint(&painter, rect, || {
            painter.rect_filled(rect, 6, theme::VIEWPORT_SURFACE.color());
            painter.galley(at - galley.size() * 0.5, galley, theme::TEXT.color());
        });
    }
    consumed
}

pub(crate) fn shortcuts(ctx: &egui::Context, editor: &mut Editor) {
    if placing(editor) {
        if !ctx.egui_wants_keyboard_input()
            && !egui::Popup::is_any_open(ctx)
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter))
        {
            finish_placement(editor);
        }
        return;
    }
    if !ctx.egui_wants_keyboard_input()
        && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::C))
        && connect_available(editor)
    {
        cancel(editor);
        crate::construction::begin_connect(editor);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::documents::{DocumentSession, DraftKey};

    const COMPONENT: &str = r#"<component schema="1" uid="uid://mmjljon26etxb7l5y4yhc2n7um" name="Mechanism">
<solid id="a" geometry="box" size="0.1 0.1 0.1"/>
<solid id="b" geometry="box" size="0.1 0.1 0.1" position="0.2 0 0"/>
<joint id="hinge" kind="rotational" a="a" b="b" frame_a="0.1 0 0" frame_b="-0.1 0 0" axis="0 0 1"/>
<primary body="a"/></component>"#;

    fn editor() -> (tempfile::TempDir, Editor) {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("component.xml");
        std::fs::write(&path, COMPONENT).unwrap();
        let mut editor = Editor::testing(DocumentSession::open(path).unwrap());
        editor.select(ObjectId::new("a").unwrap());
        editor.canvas = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000., 800.));
        editor.view.distance = 0.8;

        (directory, editor)
    }

    fn frame(ctx: &egui::Context, editor: &mut Editor, events: Vec<egui::Event>) {
        let input = egui::RawInput {
            screen_rect: Some(editor.canvas),
            events,
            focused: true,
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| {
            ui.allocate_rect(editor.canvas, egui::Sense::click_and_drag());
            canvas(ui, editor, true);
        });
        output.textures_delta.clear();
    }

    fn pointer(position: egui::Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton {
            pos: position,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }
    }

    fn transform_editor() -> (tempfile::TempDir, Editor) {
        let (directory, mut editor) = editor();
        editor.spatial.tool = Tool::Handles;
        (directory, editor)
    }

    fn transform_key(key: egui::Key, modifiers: egui::Modifiers) -> Vec<egui::Event> {
        [true, false]
            .into_iter()
            .map(|pressed| egui::Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers,
            })
            .collect()
    }

    #[test]
    fn scenario_move_stages_pointer_edits_and_releases_navigation() {
        use crate::ui_qualification::{click, context, frame};

        let folder = crate::scenario::qualification::fixture();
        let path = folder.path().join("scenario.xml");
        let mut editor = Editor::testing(DocumentSession::open(&path).unwrap());
        let id = ObjectId::new("cube").unwrap();
        editor.select(id.clone());
        let ctx = context();
        frame(&ctx, &mut editor, vec![]);
        crate::viewport::fit(&mut editor);
        let before = editor.document().unwrap().digest();
        click(&ctx, &mut editor, "Move");
        let target = editor.spatial.numeric.as_ref().unwrap().target.clone();
        editor.view.pivot = target.pivot.to_array();
        editor.view.distance = 1.;
        frame(&ctx, &mut editor, vec![]);
        let start = handle_points(
            &editor,
            DQuat::IDENTITY,
            target.pivot,
            gizmo_radius(&editor, target.pivot),
            2,
        )[1];
        let end = start - egui::vec2(0., 32.);
        frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(start)]);
        frame(
            &ctx,
            &mut editor,
            vec![egui::Event::PointerMoved(start), pointer(start, true)],
        );
        assert!(dragging(&editor));
        frame(
            &ctx,
            &mut editor,
            vec![egui::Event::PointerMoved(end), pointer(end, false)],
        );
        let moved = editor.spatial.numeric.as_ref().unwrap().pose;
        assert_ne!(moved, target.initial_pose);
        assert_eq!(editor.document().unwrap().digest(), before);
        click(&ctx, &mut editor, "Apply");
        assert_eq!(
            crate::scene_ui::participant(&editor, &id).unwrap().pose,
            moved
        );
        let applied = editor.document().unwrap().digest();
        click(&ctx, &mut editor, "Move");
        click(&ctx, &mut editor, "Measure");
        assert!(crate::viewport::measurement::active(&editor));
        click(&ctx, &mut editor, "Move");
        assert!(move_task_active(&editor));
        click(&ctx, &mut editor, "Start empty");
        assert_ne!(editor.active.as_ref(), Some(&path));
        editor.request(crate::app::Intent::Open(path));
        assert_eq!(editor.document().unwrap().digest(), applied);
        assert!(!editor.viewport_command_active());
        assert!(editor.session.as_mut().unwrap().undo().unwrap());
        assert_eq!(editor.document().unwrap().digest(), before);
    }

    #[test]
    fn viewport_exact_move_takes_over_drag_and_applies_connected_group_once() {
        let (_directory, mut editor) = transform_editor();
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        workbench_frame(&ctx, &mut editor, vec![]);
        let before = editor.document().unwrap().digest();
        let target = target(&editor, stamp(&editor).unwrap()).unwrap();
        let start = handle_points(
            &editor,
            DQuat::IDENTITY,
            target.pivot,
            gizmo_radius(&editor, target.pivot),
            0,
        )[1];
        workbench_frame(
            &ctx,
            &mut editor,
            vec![egui::Event::PointerMoved(start), pointer(start, true)],
        );
        assert!(dragging(&editor));
        let end = start + egui::vec2(16., 8.);
        workbench_frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(end)]);
        workbench_frame(
            &ctx,
            &mut editor,
            transform_key(egui::Key::Tab, egui::Modifiers::NONE),
        );
        assert!(editor.spatial.precision.is_some());
        assert!(!dragging(&editor));
        for _ in 0..3 {
            workbench_frame(&ctx, &mut editor, vec![]);
        }
        workbench_frame(&ctx, &mut editor, vec![pointer(end, false)]);
        workbench_frame(&ctx, &mut editor, vec![egui::Event::Text("2.54 mm".into())]);
        workbench_frame(
            &ctx,
            &mut editor,
            transform_key(egui::Key::Tab, egui::Modifiers::NONE),
        );
        workbench_frame(&ctx, &mut editor, vec![egui::Event::Text("1 mm".into())]);
        workbench_frame(
            &ctx,
            &mut editor,
            transform_key(egui::Key::Tab, egui::Modifiers::SHIFT),
        );
        assert_eq!(editor.spatial.precision.as_ref().unwrap().handle(), 0);
        assert_eq!(editor.document().unwrap().digest(), before);
        let b = Address {
            scope: vec![],
            object: ObjectId::new("b").unwrap(),
        };
        let preview = editor.spatial.preview.as_ref().unwrap().bodies[&b].pose;
        assert!((preview.position[0] - 0.20254).abs() < 1e-10, "{preview:?}");
        assert!((preview.position[1] - 0.001).abs() < 1e-10, "{preview:?}");
        let offset = editor.spatial.precision.as_ref().unwrap().offset();
        let center = project(&editor, target.pivot + offset).unwrap();
        let gizmo = egui::Rect::from_center_size(center, egui::Vec2::splat(2. * ROTATION_RADIUS));
        let card = ctx
            .memory(|memory| memory.area_rect(egui::Id::new("viewport-transform")))
            .unwrap();
        assert!(!card.intersects(gizmo), "{card:?} intersects {gizmo:?}");
        click_workbench_label(&ctx, &mut editor, "Apply");
        assert!(editor.spatial.precision.is_none());
        assert!(editor.spatial.preview.is_none());
        assert_ne!(editor.document().unwrap().digest(), before);
        assert_eq!(editor.graph.as_ref().unwrap().bodies[&b].pose, preview);
        assert!(editor.session.as_mut().unwrap().undo().unwrap());
        editor.refresh().unwrap();
        assert_eq!(editor.document().unwrap().digest(), before);
        assert!(!editor.session.as_mut().unwrap().undo().unwrap());
    }

    #[test]
    fn viewport_exact_rotation_shares_preview_with_inspector_and_cancels() {
        let (_directory, mut editor) = transform_editor();
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        workbench_frame(&ctx, &mut editor, vec![]);
        let before = editor.document().unwrap().digest();
        let target = Arc::new(target(&editor, stamp(&editor).unwrap()).unwrap());
        let frame = DQuat::from_rotation_x(std::f64::consts::FRAC_PI_2);
        editor.spatial.precision = Some(precision::Draft::new(
            &ctx,
            &editor,
            target,
            frame,
            7,
            DVec3::ZERO,
            0.,
        ));
        for _ in 0..3 {
            workbench_frame(&ctx, &mut editor, vec![]);
        }
        workbench_frame(&ctx, &mut editor, vec![egui::Event::Text("90 deg".into())]);
        let b = Address {
            scope: vec![],
            object: ObjectId::new("b").unwrap(),
        };
        let pose = editor.spatial.preview.as_ref().unwrap().bodies[&b].pose;
        assert!((pose.position[0] - 0.1).abs() < 1e-10, "{pose:?}");
        assert!((pose.position[1] - 0.1).abs() < 1e-10, "{pose:?}");
        open_exact(&mut editor);
        for _ in 0..3 {
            workbench_frame(&ctx, &mut editor, vec![]);
        }
        assert!(editing_exact(&editor));
        workbench_frame(&ctx, &mut editor, vec![egui::Event::Text("bad".into())]);
        workbench_frame(
            &ctx,
            &mut editor,
            transform_key(egui::Key::Enter, egui::Modifiers::NONE),
        );
        assert_eq!(editor.document().unwrap().digest(), before);
        assert_eq!(
            editor.spatial.preview.as_ref().unwrap().bodies[&b].pose,
            pose
        );
        assert!(editing_exact(&editor));
        workbench_frame(
            &ctx,
            &mut editor,
            transform_key(egui::Key::Escape, egui::Modifiers::NONE),
        );
        assert!(!editing_exact(&editor));
        assert!(editor.spatial.preview.is_none());
        assert_eq!(editor.document().unwrap().digest(), before);
        assert!(!editor.session.as_mut().unwrap().undo().unwrap());
    }

    #[test]
    fn shallow_viewport_clips_transform_handles() {
        let (_directory, mut editor) = transform_editor();
        editor.canvas = egui::Rect::from_min_size(egui::pos2(80., 160.), egui::vec2(800., 96.));
        let ctx = egui::Context::default();
        let output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1000., 800.),
                )),
                ..Default::default()
            },
            |ui| {
                let parent_clip = ui.clip_rect();
                canvas(ui, &mut editor, true);
                assert_eq!(ui.clip_rect(), parent_clip);
            },
        );
        let mut arc_count = 0;
        let mut caption_count = 0;
        for shape in &output.shapes {
            if let egui::Shape::Circle(circle) = &shape.shape
                && circle.radius == ROTATION_RADIUS
            {
                arc_count += 1;
                assert!(circle.center.y - circle.radius < editor.canvas.top());
                assert_eq!(shape.clip_rect, editor.canvas);
            }
            if let egui::Shape::Text(text) = &shape.shape
                && text.galley.job.text == "Transform a + b"
            {
                caption_count += 1;
                let bottom = text.pos.y + text.galley.size().y;
                assert!(bottom < editor.canvas.top() + crate::ui::annotations::TOP_CAPTION_HEIGHT);
            }
        }
        output.drop_without_applying_deltas();
        assert_eq!(arc_count, 1);
        assert_eq!(caption_count, 1);
    }

    #[test]
    fn transform_uses_press_position_when_motion_and_release_arrive_in_one_frame() {
        let (_folder, mut editor) = transform_editor();
        let ctx = egui::Context::default();
        frame(&ctx, &mut editor, vec![]);
        let target = target(&editor, stamp(&editor).unwrap()).unwrap();
        let handle = handle_points(
            &editor,
            DQuat::IDENTITY,
            target.pivot,
            gizmo_radius(&editor, target.pivot),
            0,
        );
        let press = handle[1];
        let release = press + (handle[1] - handle[0]).normalized() * 60.;
        let before = editor.document().unwrap().digest();
        frame(
            &ctx,
            &mut editor,
            vec![
                egui::Event::PointerMoved(press),
                pointer(press, true),
                egui::Event::PointerMoved(release),
                pointer(release, false),
            ],
        );
        assert_ne!(editor.document().unwrap().digest(), before);
        assert!(!dragging(&editor));
        assert!(editor.session.as_mut().unwrap().undo().unwrap());
        assert_eq!(editor.document().unwrap().digest(), before);
    }

    #[test]
    fn direct_selection_keeps_transform_available_on_demand() {
        let (_dir, mut editor) = editor();
        editor.session.as_mut().unwrap().selection = None;
        let before = editor.document().unwrap().digest();
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        let size = egui::vec2(1280., 720.);
        workbench_frame_size(&ctx, &mut editor, size, vec![]);
        let labels = workbench_frame_size(&ctx, &mut editor, size, vec![]);
        assert!(!labels.iter().any(|(l, _)| {
            ["Rotate", "Select", "World", "Local", "Snap", "Δ Exact…"].contains(&l.as_str())
        }));
        assert!(!labels.iter().any(|(l, _)| l == "Transform"));
        ctx.enable_accesskit();
        let controls = crate::ui_qualification::frame_size(&ctx, &mut editor, vec![], size);
        assert!(controls.contains_key("View") && controls.contains_key("Transform"));
        assert!(editor.spatial.cached.is_none());
        let at = project(&editor, DVec3::ZERO).unwrap();
        workbench_frame_size(
            &ctx,
            &mut editor,
            size,
            vec![egui::Event::PointerMoved(at), pointer(at, true)],
        );
        workbench_frame_size(&ctx, &mut editor, size, vec![pointer(at, false)]);
        let labels = workbench_frame_size(&ctx, &mut editor, size, vec![]);
        assert_eq!(editor.selected().unwrap().as_str(), "a");
        assert!(transform_available(&editor));
        assert!(editor.spatial.cached.is_none());
        assert!(!labels.iter().any(|(l, _)| l == "Transform"));
        assert!(!labels.iter().any(|(l, _)| {
            ["Rotate", "Select", "World", "Local", "Snap", "Δ Exact…"].contains(&l.as_str())
        }));
        let target = target(&editor, stamp(&editor).unwrap()).unwrap();
        for index in 0..9 {
            assert!(
                handle_points(
                    &editor,
                    DQuat::IDENTITY,
                    target.pivot,
                    gizmo_radius(&editor, target.pivot),
                    index
                )
                .len()
                    >= 2
            );
        }
        editor.select(ObjectId::new("hinge").unwrap());
        for _ in 0..3 {
            workbench_frame_size(&ctx, &mut editor, size, vec![]);
        }
        let labels = workbench_frame_size(&ctx, &mut editor, size, vec![]);
        assert!(!transform_available(&editor));
        assert!(
            labels.iter().any(|(l, _)| l == "hinge")
                && labels.iter().any(|(l, _)| l == "Rotational Joint"),
            "The editor identifies the Joint while any covered viewport caption stays hidden: {labels:?}"
        );
        editor.select(ObjectId::new("a").unwrap());
        editor.construction.placing = Some(crate::construction::new_solid(Geometry::Box([0.1; 3])));
        assert!(
            !transform_available(&editor),
            "new Solid placement owns the pointer before existing object handles"
        );
        assert!(!connect_available(&editor));
        let controls = crate::ui_qualification::frame_size(&ctx, &mut editor, vec![], size);
        assert!(controls.contains_key("Transform"));
        assert_eq!(editor.document().unwrap().digest(), before);
    }

    #[test]
    fn viewport_select_only_keeps_picking_and_camera_but_never_admits_a_transform_drag() {
        let (_dir, mut editor) = editor();
        let before = editor.document().unwrap().digest();
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        ctx.enable_accesskit();
        let size = egui::vec2(1280., 720.);
        let draw = |editor: &mut Editor, events| {
            let output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                    focused: true,
                    events,
                    ..Default::default()
                },
                |ui| {
                    crate::workbench::show(
                        ui.ctx(),
                        editor,
                        &mut bevy_egui::EguiClipboard::default(),
                    )
                },
            );
            let nodes = output
                .platform_output
                .accesskit_update
                .as_ref()
                .unwrap()
                .nodes
                .clone();
            output.drop_without_applying_deltas();
            nodes
        };
        draw(&mut editor, vec![]);
        let center = |editor: &mut Editor, label: &str| {
            let nodes = draw(editor, vec![]);
            let rect = nodes
                .iter()
                .find(|(_, n)| n.label() == Some(label))
                .unwrap()
                .1
                .bounds()
                .unwrap();
            egui::pos2(
                ((rect.x0 + rect.x1) / 2.) as f32,
                ((rect.y0 + rect.y1) / 2.) as f32,
            )
        };
        let click = |editor: &mut Editor, at| {
            for pressed in [true, false] {
                draw(
                    editor,
                    vec![egui::Event::PointerMoved(at), pointer(at, pressed)],
                );
            }
        };
        let selected = target(&editor, stamp(&editor).unwrap()).unwrap();
        let handle = handle_points(
            &editor,
            DQuat::IDENTITY,
            selected.pivot,
            gizmo_radius(&editor, selected.pivot),
            0,
        )[1];
        let select = center(&mut editor, "Select only");
        let move_objects = center(&mut editor, "Transform objects");
        let menu = center(&mut editor, "Transform");
        let overlay = ctx
            .memory(|memory| memory.area_rect(egui::Id::new("viewport-navigation")))
            .unwrap();
        assert!(overlay.bottom() <= editor.canvas.bottom());
        assert!(
            [select, move_objects, menu]
                .into_iter()
                .all(|at| overlay.contains(at))
        );
        click(&mut editor, select);
        assert!(editor.spatial.tool == Tool::Inspect);
        assert!(editor.spatial.cached.is_none());
        draw(
            &mut editor,
            vec![egui::Event::PointerMoved(handle), pointer(handle, true)],
        );
        draw(
            &mut editor,
            vec![egui::Event::PointerMoved(handle + egui::vec2(60., 30.))],
        );
        draw(
            &mut editor,
            vec![pointer(handle + egui::vec2(60., 30.), false)],
        );
        assert!(!dragging(&editor));
        assert!(editor.spatial.preview.is_none());
        // Closing Properties expands the viewport. Project into the new canvas before picking.
        crate::construction::cancel(&mut editor);
        draw(&mut editor, vec![]);
        let b = project(&editor, DVec3::new(0.2, 0., 0.)).unwrap();
        click(&mut editor, b);
        assert_eq!(
            editor.selected().unwrap().as_str(),
            "b",
            "point {b:?}, panel {:?}",
            ctx.data(|d| d.get_temp::<egui::Rect>(egui::Id::new("object-editor-rect")))
        );
        crate::construction::cancel(&mut editor);
        draw(&mut editor, vec![]);
        let view = editor.view.clone();
        let secondary = |at, pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        draw(
            &mut editor,
            vec![egui::Event::PointerMoved(b), secondary(b, true)],
        );
        draw(
            &mut editor,
            vec![egui::Event::PointerMoved(b + egui::vec2(40., 20.))],
        );
        draw(
            &mut editor,
            vec![secondary(b + egui::vec2(40., 20.), false)],
        );
        assert!(editor.view != view);
        crate::workbench::system::open_selected(&mut editor);
        assert!(crate::construction::editing(&editor).is_some());
        let transform = center(&mut editor, "Transform objects");
        click(&mut editor, transform);
        assert!(editor.spatial.tool == Tool::Handles);
        draw(&mut editor, vec![]);
        assert!(editor.spatial.cached.is_some());
        assert!(crate::construction::editing(&editor).is_none());
        editor.select(ObjectId::new("a").unwrap());
        draw(&mut editor, vec![]);
        assert!(crate::construction::editing(&editor).is_none());
        let select = center(&mut editor, "Select only");
        click(&mut editor, select);
        draw(&mut editor, vec![]);
        assert_eq!(crate::construction::editing(&editor), editor.selected());
        assert_eq!(editor.document().unwrap().digest(), before);
        assert!(!editor.dirty());
    }

    #[test]
    fn direct_translation_temporarily_snaps_and_returns_to_free_preview() {
        let (_dir, mut editor) = transform_editor();
        editor.preferences.translation_snap = 0.025;
        let original = editor.document().unwrap().digest();
        let target = target(&editor, stamp(&editor).unwrap()).unwrap();
        let radius = gizmo_radius(&editor, target.pivot);
        let start = project(&editor, target.pivot + DVec3::X * radius * 0.8).unwrap();
        let end = project(&editor, target.pivot + DVec3::X * (radius * 0.8 + 0.037)).unwrap();
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        frame(&ctx, &mut editor, vec![]);
        frame(
            &ctx,
            &mut editor,
            vec![egui::Event::PointerMoved(start), pointer(start, true)],
        );
        assert!(dragging(&editor));
        let draw = |editor: &mut Editor, modifiers, mut events: Vec<egui::Event>| {
            events.insert(0, egui::Event::ModifiersChanged(modifiers));
            ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(editor.canvas),
                    focused: true,
                    events,
                    ..Default::default()
                },
                |ui| {
                    ui.allocate_rect(editor.canvas, egui::Sense::click_and_drag());
                    canvas(ui, editor, true);
                },
            )
        };
        let mut out = draw(
            &mut editor,
            egui::Modifiers::COMMAND,
            vec![egui::Event::PointerMoved(end)],
        );
        out.textures_delta.clear();
        let labels = out
            .shapes
            .iter()
            .filter_map(|s| {
                if let egui::Shape::Text(t) = &s.shape {
                    Some(t.galley.job.text.clone())
                } else {
                    None
                }
            })
            .collect::<Vec<_>>();
        assert!(
            labels
                .iter()
                .any(|l| l.starts_with("Snap · 25 mm") || l.starts_with("Snap · 0.025 m")),
            "{labels:?}; modifiers {:?}; drag {}",
            ctx.input(|i| i.modifiers),
            dragging(&editor)
        );
        out.drop_without_applying_deltas();
        let a = Address {
            scope: vec![],
            object: ObjectId::new("a").unwrap(),
        };
        assert!(
            (editor.spatial.preview.as_ref().unwrap().bodies[&a]
                .pose
                .position[0]
                - 0.025)
                .abs()
                < 1e-6
        );
        let visible = crate::viewport::bodies(&editor);
        let source = editor.graph.as_ref().unwrap();
        assert_eq!(visible.len(), source.bodies.len());
        for body in visible {
            assert_eq!(body.color, source.bodies[&body.address].surface_color());
            assert!(highlighted(&editor, &body.address));
        }
        draw(&mut editor, egui::Modifiers::NONE, vec![]).drop_without_applying_deltas();
        assert!(
            (editor.spatial.preview.as_ref().unwrap().bodies[&a]
                .pose
                .position[0]
                - 0.037)
                .abs()
                < 1e-6
        );
        assert_eq!(editor.document().unwrap().digest(), original);
        frame(&ctx, &mut editor, vec![pointer(end, false)]);
        assert!((editor.graph.as_ref().unwrap().bodies[&a].pose.position[0] - 0.037).abs() < 1e-6);
        assert!(editor.session.as_mut().unwrap().undo().unwrap());
        editor.refresh().unwrap();
        assert_eq!(editor.document().unwrap().digest(), original);
    }

    #[test]
    fn rotation_arcs_share_one_circular_silhouette_across_views_and_projection() {
        let (_directory, mut editor) = editor();
        let target = target(&editor, stamp(&editor).unwrap()).unwrap();
        let original = editor.document().unwrap().digest();
        for orthographic in [false, true] {
            for (yaw, pitch) in [(-0.95, 0.48), (0., 0.), (1.57, -0.72), (2.1, 1.2)] {
                editor.view.orthographic = orthographic;
                editor.view.yaw = yaw;
                editor.view.pitch = pitch;
                editor.view.roll = 0.3;
                // Off-center framing must not stretch a manipulator's spherical envelope.
                editor.view.pivot = [0.03, -0.08, 0.01];
                let center = project(&editor, target.pivot).unwrap();
                let radius = gizmo_radius(&editor, target.pivot);
                for frame in [DQuat::IDENTITY, DQuat::from_rotation_y(0.41)] {
                    for index in 6..9 {
                        let arc = handle_points(&editor, frame, target.pivot, radius, index);
                        assert_eq!(arc.len(), 65);
                        for point in &arc {
                            assert!(point.distance(center) <= ROTATION_RADIUS + 0.001);
                        }
                        for endpoint in [arc[0], *arc.last().unwrap()] {
                            assert!(
                                (endpoint.distance(center) - ROTATION_RADIUS).abs() < 0.001,
                                "arc endpoints must meet the circular silhouette"
                            );
                        }
                        let normal = frame * axis(index % 3);
                        let toward = DVec3::from_array(camera::canonical(
                            editor.view.transform().rotation * bevy::math::Vec3::Z,
                        ));
                        if normal.dot(toward).abs() > 0.05 {
                            for point in arc.iter().step_by(8) {
                                let direction = rotation_direction(
                                    &editor,
                                    *point,
                                    target.pivot,
                                    normal,
                                    radius,
                                )
                                .unwrap();
                                let projected = gizmo_project(
                                    &editor,
                                    target.pivot,
                                    direction * radius * 0.85,
                                    radius,
                                )
                                .unwrap();
                                assert!(
                                    projected.distance(*point) < 0.001,
                                    "rotation picking must use the same sphere projection as its arc"
                                );
                            }
                        }
                    }
                }
            }
        }
        assert_eq!(editor.document().unwrap().digest(), original);
    }

    #[test]
    fn direct_gizmo_screen_size_is_constant_for_depth_and_projection() {
        let (_dir, mut editor) = editor();
        for orthographic in [true, false] {
            for distance in [0.2, 2., 20.] {
                editor.view.orthographic = orthographic;
                editor.view.distance = distance;
                let pivot = DVec3::from_array(editor.view.pivot);
                let right = DVec3::from_array(camera::canonical(
                    editor.view.transform().rotation * bevy::math::Vec3::X,
                ));
                let at = project(&editor, pivot).unwrap();
                let end = project(&editor, pivot + right * gizmo_radius(&editor, pivot)).unwrap();
                assert!((at.distance(end) - 82.).abs() < 0.01);
            }
        }
    }

    #[test]
    fn exact_pose_task_keeps_si_drafts_isolated_and_moves_the_connected_owner_once() {
        let (_dir, mut editor) = editor();
        editor.preferences.length_unit = "mm".into();
        let original = editor.document().unwrap();
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        ctx.enable_accesskit();
        let draw = |editor: &mut Editor, events| {
            ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(900., 740.),
                    )),
                    focused: true,
                    events,
                    ..Default::default()
                },
                |_| numeric_editor(&ctx, None, editor),
            )
        };
        let point = |out: &egui::FullOutput, name: &str| {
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
            egui::pos2(
                ((rect.x0 + rect.x1) / 2.) as f32,
                ((rect.y0 + rect.y1) / 2.) as f32,
            )
        };
        let text = |editor: &mut Editor, value: &str| {
            let out = draw(editor, vec![]);
            let at = point(&out, "Position X mm");
            out.drop_without_applying_deltas();
            for pressed in [true, false] {
                draw(
                    editor,
                    vec![egui::Event::PointerMoved(at), pointer(at, pressed)],
                )
                .drop_without_applying_deltas();
            }
            draw(
                editor,
                vec![
                    egui::Event::Key {
                        key: egui::Key::A,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: egui::Modifiers::COMMAND,
                    },
                    egui::Event::Text(value.into()),
                ],
            )
            .drop_without_applying_deltas();
        };
        open_exact(&mut editor);
        draw(&mut editor, vec![]).drop_without_applying_deltas();
        text(&mut editor, "pi /");
        let out = draw(&mut editor, vec![]);
        assert!(
            out.platform_output
                .accesskit_update
                .as_ref()
                .unwrap()
                .nodes
                .iter()
                .any(|(_, n)| n.label() == Some("Apply") && n.is_disabled())
        );
        out.drop_without_applying_deltas();
        assert_eq!(editor.document().unwrap().digest(), original.digest());
        assert!(editor.spatial.numeric.is_some());
        text(&mut editor, "1 cm + 2 cm");
        draw(
            &mut editor,
            vec![egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        )
        .drop_without_applying_deltas();
        assert!(
            editor.spatial.numeric.is_some(),
            "Enter belongs to a field, not the source Apply action"
        );
        assert_eq!(editor.document().unwrap().digest(), original.digest());
        assert!(
            editor.session.as_ref().unwrap().files()[editor.active.as_ref().unwrap()]
                .drafts
                .keys()
                .any(|k| k.field.starts_with("construction.transform."))
        );
        let out = draw(&mut editor, vec![]);
        let at = point(&out, "Apply");
        out.drop_without_applying_deltas();
        for pressed in [true, false] {
            draw(
                &mut editor,
                vec![egui::Event::PointerMoved(at), pointer(at, pressed)],
            )
            .drop_without_applying_deltas();
        }
        assert!(
            editor.spatial.numeric.is_none(),
            "Apply failed at {at:?}, panel {:?}, state {:?}",
            ctx.data(|d| d.get_temp::<egui::Rect>(egui::Id::new("object-editor-rect"))),
            editor.spatial.numeric.as_ref().map(|f| (
                &f.error,
                f.fields.has_changes(),
                f.fields.all_valid(),
                exact_current(&editor, f)
            ))
        );
        let Definition::Assembly(after) = editor.document().unwrap().definition().clone() else {
            panic!()
        };
        assert!((after.solids[0].pose.position[0] - 0.03).abs() < 1e-10);
        assert!((after.solids[1].pose.position[0] - 0.23).abs() < 1e-10);
        let Definition::Assembly(before) = original.definition() else {
            panic!()
        };
        assert_eq!(after.joints, before.joints);
        assert!(editor.session.as_mut().unwrap().undo().unwrap());
        editor.refresh().unwrap();
        assert_eq!(editor.document().unwrap().digest(), original.digest());
        open_exact(&mut editor);
        text(&mut editor, "pi /");
        crate::workbench::cancel_native_dialog(&mut editor, "transform-editor");
        assert!(!has_draft(&editor));
        assert!(editor.spatial.preview.is_none());
        assert_eq!(editor.document().unwrap().digest(), original.digest());
        assert!(
            editor.session.as_ref().unwrap().files()[editor.active.as_ref().unwrap()]
                .drafts
                .keys()
                .all(|k| !k.field.starts_with("construction.transform."))
        );
        open_exact(&mut editor);
        text(&mut editor, "20 mm");
        assert!(
            editor
                .apply(&[Edit::Rename {
                    id: ObjectId::new("b").unwrap(),
                    label: "blocked".into()
                }])
                .is_err(),
            "a task draft owns its source"
        );
        let source = editor.active.clone().unwrap();
        editor
            .session
            .as_mut()
            .unwrap()
            .apply(
                &source,
                &[Edit::Rename {
                    id: ObjectId::new("b").unwrap(),
                    label: "Externally changed".into(),
                }],
            )
            .unwrap();
        editor.refresh().unwrap();
        let changed = editor.document().unwrap().digest();
        let mut out = draw(&mut editor, vec![]);
        out.textures_delta.clear();
        assert!(
            out.platform_output
                .accesskit_update
                .as_ref()
                .unwrap()
                .nodes
                .iter()
                .any(|(_, n)| n.label() == Some("Apply") && n.is_disabled())
        );
        assert!(
            editor.spatial.preview.is_none(),
            "a stale task cannot keep a preview on new source"
        );
        assert!(
            editor
                .spatial
                .numeric
                .as_ref()
                .unwrap()
                .error
                .as_ref()
                .unwrap()
                .contains("changed")
        );
        assert_eq!(editor.document().unwrap().digest(), changed);
        crate::workbench::cancel_native_dialog(&mut editor, "transform-editor");
        assert_eq!(editor.document().unwrap().digest(), changed);
    }

    #[test]
    fn persistent_viewport_handles_survive_focus_and_camera_input_without_committing() {
        for (focused, event) in [
            (false, egui::Event::WindowFocused(false)),
            (
                true,
                egui::Event::PointerButton {
                    pos: egui::pos2(500., 400.),
                    button: egui::PointerButton::Secondary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ),
            (
                true,
                egui::Event::PointerButton {
                    pos: egui::pos2(500., 400.),
                    button: egui::PointerButton::Middle,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ),
        ] {
            let (_directory, mut editor) = transform_editor();
            let before = editor.document().unwrap().digest();
            let target = target(&editor, stamp(&editor).unwrap()).unwrap();
            let radius = gizmo_radius(&editor, target.pivot);
            let start = project(&editor, target.pivot + DVec3::X * radius * 0.8).unwrap();
            let end = project(&editor, target.pivot + DVec3::X * (radius * 0.8 + 0.1)).unwrap();
            let ctx = egui::Context::default();
            crate::ui::install(&ctx);
            frame(&ctx, &mut editor, vec![]);
            frame(
                &ctx,
                &mut editor,
                vec![egui::Event::PointerMoved(start), pointer(start, true)],
            );
            frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(end)]);
            assert!(dragging(&editor));
            assert!(editor.spatial.preview.is_some());
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(editor.canvas),
                    focused,
                    events: vec![event],
                    ..Default::default()
                },
                |ui| {
                    ui.allocate_rect(editor.canvas, egui::Sense::click_and_drag());
                    canvas(ui, &mut editor, true);
                },
            );
            let labels = out
                .shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    egui::Shape::Text(t) => Some(t.galley.job.text.as_str()),
                    _ => None,
                })
                .collect::<Vec<_>>();
            assert!(
                labels.contains(&"Transform a + b"),
                "focus and camera input must not erase transform scope: {labels:?}"
            );
            for axis in ["X", "Y", "Z"] {
                assert!(labels.contains(&axis), "{axis} handle vanished");
            }
            assert!(!dragging(&editor));
            assert!(editor.spatial.preview.is_none());
            assert_eq!(editor.document().unwrap().digest(), before);
            out.drop_without_applying_deltas();
            frame(
                &ctx,
                &mut editor,
                vec![egui::Event::WindowFocused(true), pointer(end, false)],
            );
            assert_eq!(
                editor.document().unwrap().digest(),
                before,
                "release after interruption must not save a stale gesture"
            );
        }
    }

    #[test]
    fn persistent_viewport_context_escape_closes_menu_before_the_underlying_tool() {
        let (_directory, mut editor) = editor();
        let before = editor.document().unwrap().digest();
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        let size = egui::vec2(1440., 900.);
        workbench_frame_size(&ctx, &mut editor, size, vec![]);
        let at = editor.canvas.left_top() + egui::vec2(500., 150.);
        for pressed in [true, false] {
            workbench_frame_size(
                &ctx,
                &mut editor,
                size,
                vec![
                    egui::Event::PointerMoved(at),
                    egui::Event::PointerButton {
                        pos: at,
                        button: egui::PointerButton::Secondary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
        assert!(egui::Popup::is_any_open(&ctx));
        workbench_frame_size(
            &ctx,
            &mut editor,
            size,
            vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(!egui::Popup::is_any_open(&ctx));
        assert!(
            editor.selected().is_some(),
            "Escape belongs to the menu before its underlying tool"
        );
        assert_eq!(editor.document().unwrap().digest(), before);
    }

    #[test]
    fn persistent_viewport_scope_is_drawn_while_hovering_transform_context() {
        let (_directory, mut editor) = transform_editor();
        editor.view.joint_markers = true;
        let before = editor.document().unwrap().digest();
        let ctx = crate::ui_qualification::context();
        let size = egui::vec2(1440., 900.);
        workbench_frame_size(&ctx, &mut editor, size, vec![]);
        let context = editor.canvas.left_top() + egui::vec2(32., 32.);
        let labels = workbench_frame_size(
            &ctx,
            &mut editor,
            size,
            vec![egui::Event::PointerMoved(context)],
        );
        assert!(
            labels.iter().any(|(label, _)| label == "Transform a + b"),
            "hovering chrome must not skip viewport rendering"
        );
        editor.select(ObjectId::new("hinge").unwrap());
        workbench_frame_size(&ctx, &mut editor, size, vec![]);
        crate::ui_qualification::click(&ctx, &mut editor, "Hide Inspector");
        let labels = workbench_frame_size(
            &ctx,
            &mut editor,
            size,
            vec![egui::Event::PointerMoved(context)],
        );
        assert!(
            labels
                .iter()
                .any(|(label, _)| label == "hinge · Rotational Joint\na ↔ b"),
            "The selected Joint caption remains visible while hovering chrome: {labels:?}"
        );
        assert_eq!(editor.document().unwrap().digest(), before);
    }

    #[test]
    fn pointer_move_previews_then_commits_complete_mechanism_once_and_undo_restores_zero_frames() {
        let (_directory, mut editor) = transform_editor();
        let before = editor.document().unwrap();
        let target = target(&editor, stamp(&editor).unwrap()).unwrap();
        let radius = gizmo_radius(&editor, target.pivot);
        let start = project(&editor, target.pivot + DVec3::X * radius * 0.8).unwrap();
        let end = project(&editor, target.pivot + DVec3::X * (radius * 0.8 + 0.125)).unwrap();
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        frame(&ctx, &mut editor, vec![]);
        frame(
            &ctx,
            &mut editor,
            vec![egui::Event::PointerMoved(start), pointer(start, true)],
        );
        assert!(dragging(&editor), "real handle hit must start the gesture");
        frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(end)]);
        assert_eq!(
            editor.document().unwrap().digest(),
            before.digest(),
            "held movement is preview only"
        );
        assert!(editor.spatial.preview.is_some());
        frame(&ctx, &mut editor, vec![pointer(end, false)]);
        assert!(!dragging(&editor));
        let after = editor.document().unwrap();
        let (Definition::Assembly(old), Definition::Assembly(new)) =
            (before.definition(), after.definition())
        else {
            panic!()
        };
        assert!((new.solids[0].pose.position[0] - 0.125).abs() < 1e-5);
        assert!(
            (new.solids[1].pose.position[0] - 0.325).abs() < 1e-5,
            "connected second body must move"
        );
        assert_eq!(
            old.joints, new.joints,
            "frames and Joint initial coordinate are not transform handles"
        );
        editor.session.as_mut().unwrap().undo().unwrap();
        editor.refresh().unwrap();
        assert_eq!(
            editor.document().unwrap().digest(),
            before.digest(),
            "one Undo restores the complete gesture"
        );
    }

    #[test]
    fn shift_selection_toggles_a_complete_physical_set_without_silently_dropping_objects() {
        let (_directory, mut editor) = editor();
        let mut c = crate::construction::new_solid(Geometry::Sphere(0.05));
        c.id = ObjectId::new("c").unwrap();
        c.pose.position = [0.4, 0., 0.];
        editor.apply(&[Edit::AddSolid(c)]).unwrap();
        let original = editor.document().unwrap();
        let id = |id: &str| ObjectId::new(id).unwrap();
        crate::construction::select(&mut editor, id("a"), false);
        crate::construction::select(&mut editor, id("b"), true);
        crate::construction::select(&mut editor, id("c"), true);
        assert_eq!(editor.selected(), Some(&id("c")));
        assert_eq!(
            editor.construction.additional,
            BTreeSet::from([id("a"), id("b")])
        );
        let target = target(&editor, stamp(&editor).unwrap()).unwrap();
        let changes = edits(
            &editor,
            &target,
            Pose {
                position: [0., 0.1, 0.],
                ..Default::default()
            },
        )
        .unwrap();
        editor.apply(&changes).unwrap();
        let Definition::Assembly(after) = editor.document().unwrap().definition().clone() else {
            panic!()
        };
        assert!(
            after
                .solids
                .iter()
                .all(|solid| (solid.pose.position[1] - 0.1).abs() < 1e-10)
        );
        let Definition::Assembly(before) = original.definition() else {
            panic!()
        };
        assert_eq!(after.joints, before.joints);
        editor.session.as_mut().unwrap().undo().unwrap();
        editor.refresh().unwrap();
        assert_eq!(editor.document().unwrap().digest(), original.digest());
        crate::construction::select(&mut editor, id("c"), true);
        assert_eq!(editor.selected(), Some(&id("a")));
        assert_eq!(editor.construction.additional, BTreeSet::from([id("b")]));
        crate::construction::select(&mut editor, id("b"), true);
        assert!(editor.construction.additional.is_empty());
        crate::construction::select(&mut editor, id("hinge"), true);
        assert_eq!(
            editor.selected(),
            Some(&id("a")),
            "an incompatible addition must preserve the existing set"
        );
        assert!(
            editor
                .error
                .as_deref()
                .unwrap()
                .contains("Select joints or connections one at a time")
        );
        editor.error = None;
        crate::construction::select(&mut editor, id("a"), true);
        assert!(editor.selected().is_none());
        assert_eq!(editor.document().unwrap().digest(), original.digest());
    }

    #[test]
    fn held_rotation_ring_moves_the_connected_assembly_and_preserves_joint_zero_frames() {
        let (_directory, mut editor) = transform_editor();

        editor.view.pitch = std::f32::consts::FRAC_PI_2;
        let before = editor.document().unwrap();
        let target = target(&editor, stamp(&editor).unwrap()).unwrap();
        let radius = gizmo_radius(&editor, target.pivot);
        let arc = handle_points(&editor, DQuat::IDENTITY, target.pivot, radius, 8);
        let points = [4, 9, 14, 20].map(|i| arc[i]);
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        frame(&ctx, &mut editor, vec![]);
        frame(
            &ctx,
            &mut editor,
            vec![
                egui::Event::PointerMoved(points[0]),
                pointer(points[0], true),
            ],
        );
        assert_eq!(editor.spatial.drag.as_ref().unwrap().axis, 8);
        for point in points.iter().skip(1) {
            frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(*point)]);
        }
        assert_eq!(editor.document().unwrap().digest(), before.digest());
        assert!(editor.spatial.preview.is_some());
        frame(&ctx, &mut editor, vec![pointer(points[3], false)]);
        let Definition::Assembly(after) = editor.document().unwrap().definition().clone() else {
            panic!()
        };
        let Definition::Assembly(original) = before.definition() else {
            panic!()
        };
        assert_eq!(after.joints, original.joints);
        assert!(
            (DVec3::from_array(after.solids[0].pose.position) - DVec3::new(0.1, -0.1, 0.)).length()
                < 1e-5
        );
        assert!(
            (DVec3::from_array(after.solids[1].pose.position) - DVec3::new(0.1, 0.1, 0.)).length()
                < 1e-5
        );
        editor.session.as_mut().unwrap().undo().unwrap();
        editor.refresh().unwrap();
        assert_eq!(editor.document().unwrap().digest(), before.digest());
    }

    #[test]
    fn rotation_arc_uses_temporary_angular_increment_without_rewriting_joint_frames() {
        let (_directory, mut editor) = transform_editor();
        editor.preferences.angular_snap = 45.;
        editor.view.pitch = std::f32::consts::FRAC_PI_2;
        let original = editor.document().unwrap().digest();
        let target = target(&editor, stamp(&editor).unwrap()).unwrap();
        let points = handle_points(
            &editor,
            DQuat::IDENTITY,
            target.pivot,
            gizmo_radius(&editor, target.pivot),
            8,
        );
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        frame(&ctx, &mut editor, vec![]);
        frame(
            &ctx,
            &mut editor,
            vec![
                egui::Event::PointerMoved(points[4]),
                pointer(points[4], true),
            ],
        );
        frame(
            &ctx,
            &mut editor,
            vec![
                egui::Event::ModifiersChanged(egui::Modifiers::COMMAND),
                egui::Event::PointerMoved(points[15]),
            ],
        );
        let address = Address {
            scope: vec![],
            object: ObjectId::new("a").unwrap(),
        };
        let angle = |editor: &Editor| {
            DQuat::from_array(
                editor.spatial.preview.as_ref().unwrap().bodies[&address]
                    .pose
                    .rotation,
            )
            .angle_between(DQuat::IDENTITY)
            .to_degrees()
        };
        assert!((angle(&editor) - 45.).abs() < 1e-4);
        frame(
            &ctx,
            &mut editor,
            vec![egui::Event::ModifiersChanged(egui::Modifiers::NONE)],
        );
        assert!((angle(&editor) - 61.875).abs() < 1e-4);
        frame(&ctx, &mut editor, vec![egui::Event::PointerGone]);
        frame(&ctx, &mut editor, vec![egui::Event::WindowFocused(false)]);
        assert!(!dragging(&editor));
        assert!(editor.spatial.preview.is_none());
        assert_eq!(editor.document().unwrap().digest(), original);
    }

    #[test]
    fn plane_interior_gesture_constrains_two_axes_and_escape_leaves_source_intact() {
        let (_directory, mut editor) = transform_editor();
        editor.view.yaw = 0.;
        editor.view.pitch = 0.;
        let original = editor.document().unwrap();
        let target = target(&editor, stamp(&editor).unwrap()).unwrap();
        let radius = gizmo_radius(&editor, target.pivot);
        let offset = (DVec3::Y + DVec3::Z) * radius * 0.32;
        let start = project(&editor, target.pivot + offset).unwrap();
        let end = project(&editor, target.pivot + offset + DVec3::new(0., 0.02, 0.03)).unwrap();
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        frame(&ctx, &mut editor, vec![]);
        frame(
            &ctx,
            &mut editor,
            vec![egui::Event::PointerMoved(start), pointer(start, true)],
        );
        assert_eq!(
            editor.spatial.drag.as_ref().unwrap().axis,
            3,
            "the filled YZ plane interior must be a target"
        );
        frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(end)]);
        assert_eq!(editor.document().unwrap().digest(), original.digest());
        frame(&ctx, &mut editor, vec![pointer(end, false)]);
        let Definition::Assembly(c) = editor.document().unwrap().definition().clone() else {
            panic!()
        };
        assert!(c.solids[0].pose.position[0].abs() < 1e-7);
        assert!((c.solids[0].pose.position[1] - 0.02).abs() < 1e-6);
        assert!((c.solids[0].pose.position[2] - 0.03).abs() < 1e-6);
        editor.session.as_mut().unwrap().undo().unwrap();
        editor.refresh().unwrap();
        frame(
            &ctx,
            &mut editor,
            vec![egui::Event::PointerMoved(start), pointer(start, true)],
        );
        frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(end)]);
        frame(
            &ctx,
            &mut editor,
            vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(editor.spatial.preview.is_none());
        assert!(!dragging(&editor));
        assert_eq!(editor.document().unwrap().digest(), original.digest());
    }

    fn workbench_frame(
        ctx: &egui::Context,
        editor: &mut Editor,
        events: Vec<egui::Event>,
    ) -> Vec<(String, egui::Rect)> {
        workbench_frame_size(ctx, editor, egui::vec2(1280., 720.), events)
    }
    fn workbench_frame_size(
        ctx: &egui::Context,
        editor: &mut Editor,
        size: egui::Vec2,
        events: Vec<egui::Event>,
    ) -> Vec<(String, egui::Rect)> {
        let output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                focused: true,
                events,
                ..Default::default()
            },
            |ui| crate::workbench::show(ui.ctx(), editor, &mut bevy_egui::EguiClipboard::default()),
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
    }

    #[test]
    fn move_keeps_the_viewport_task_and_browser_after_picking_a_part() {
        let (_directory, mut editor) = editor();
        editor.preferences.length_unit = "mm".into();
        editor.session.as_mut().unwrap().selection = None;
        let original = editor.document().unwrap().digest();
        let ctx = crate::ui_qualification::context();

        click_workbench_label(&ctx, &mut editor, "Move");
        assert!(crate::construction::picking_placement_target(&editor));
        let position = project(&editor, DVec3::new(0.2, 0., 0.)).unwrap();
        for pressed in [true, false] {
            workbench_frame(
                &ctx,
                &mut editor,
                vec![
                    egui::Event::PointerMoved(position),
                    pointer(position, pressed),
                ],
            );
        }
        workbench_frame(&ctx, &mut editor, vec![]);
        let labels = workbench_frame(&ctx, &mut editor, vec![]);
        let card = crate::workbench::design_overlay::task_rect(&editor);
        assert!(card.is_positive() && card.width() <= 273., "{card:?}");
        assert!(card.left() > editor.canvas.center().x, "{card:?}");
        assert!(card.bottom() >= editor.canvas.bottom() - 12., "{card:?}");
        for label in ["Browser", "b + a", "Apply", "Cancel"] {
            assert!(labels.iter().any(|(text, _)| text == label), "{labels:?}");
        }
        let controls =
            crate::ui_qualification::frame_size(&ctx, &mut editor, vec![], egui::vec2(1280., 720.));
        assert_eq!(controls["Position X mm"].y, controls["Position Z mm"].y);
        assert_eq!(
            controls["Rotation XYZ X deg"].y,
            controls["Rotation XYZ Z deg"].y
        );

        click_workbench_label(&ctx, &mut editor, "Cancel");
        assert!(!has_draft(&editor));
        assert_eq!(editor.document().unwrap().digest(), original);
        assert!(!editor.session.as_mut().unwrap().undo().unwrap());
    }

    #[test]
    fn move_repick_keeps_the_draft_until_a_different_physical_target_is_chosen() {
        use crate::ui_qualification as ui;

        let (_directory, mut editor) = editor();
        editor.preferences.length_unit = "mm".into();
        let original = editor.document().unwrap().digest();
        let ctx = ui::context();
        let size = egui::vec2(1280., 720.);
        let click = |editor: &mut Editor, at| {
            for pressed in [true, false] {
                ui::frame_size(
                    &ctx,
                    editor,
                    vec![egui::Event::PointerMoved(at), pointer(at, pressed)],
                    size,
                );
            }
        };
        let a = ObjectId::new("a").unwrap();
        let b = ObjectId::new("b").unwrap();

        click_workbench_label(&ctx, &mut editor, "Move");
        let labels = ui::frame_size(&ctx, &mut editor, vec![], size);
        click(&mut editor, labels["Position Z mm"]);
        let mut input = transform_key(egui::Key::A, egui::Modifiers::COMMAND);
        input.push(egui::Event::Text("20".into()));
        ui::frame_size(&ctx, &mut editor, input, size);
        let draft = editor.spatial.numeric.as_ref().unwrap().pose;
        assert_eq!(draft.position[2], 0.02);
        let b_point = project(&editor, DVec3::new(0.2, 0., 0.02)).unwrap();
        click(&mut editor, b_point);
        assert_eq!(editor.selected(), Some(&a));

        click_workbench_label(&ctx, &mut editor, "a + b");
        assert!(crate::construction::picking_placement_target(&editor));
        let empty = editor.canvas.center_top() + egui::vec2(0., 12.);
        click(&mut editor, empty);
        assert!(crate::construction::picking_placement_target(&editor));
        crate::construction::move_browser_pick(&mut editor, &ObjectId::new("hinge").unwrap());
        assert_eq!(
            crate::construction::move_pick_feedback(&editor),
            Some("Choose an editable Solid or occurrence.")
        );
        click_workbench_label(&ctx, &mut editor, "Back");
        assert!(!crate::construction::picking_placement_target(&editor));
        assert_eq!(editor.spatial.numeric.as_ref().unwrap().pose, draft);
        assert!(editor.spatial.preview.is_some());

        click_workbench_label(&ctx, &mut editor, "a + b");
        click(&mut editor, b_point);
        assert!(!crate::construction::picking_placement_target(&editor));
        assert_eq!(editor.selected(), Some(&b));
        assert_eq!(
            editor.spatial.numeric.as_ref().unwrap().pose.position,
            [0.2, 0., 0.]
        );
        assert!(editor.spatial.preview.is_none());
        assert_eq!(editor.document().unwrap().digest(), original);
        click_workbench_label(&ctx, &mut editor, "Cancel");
        assert!(!editor.session.as_mut().unwrap().undo().unwrap());
    }

    #[test]
    fn viewport_context_selects_the_hit_object_and_camera_drag_does_not_open_actions() {
        let (_directory, mut editor) = editor();

        let original = editor.document().unwrap().digest();
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        workbench_frame(&ctx, &mut editor, vec![]);
        workbench_frame(&ctx, &mut editor, vec![]);
        crate::construction::cancel(&mut editor);
        workbench_frame(&ctx, &mut editor, vec![]);
        let b = project(&editor, DVec3::new(0.2, 0., 0.)).unwrap();
        let secondary = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        workbench_frame(
            &ctx,
            &mut editor,
            vec![egui::Event::PointerMoved(b), secondary(b, true)],
        );
        workbench_frame(&ctx, &mut editor, vec![secondary(b, false)]);
        let labels = workbench_frame(&ctx, &mut editor, vec![]);
        assert_eq!(
            editor.selected(),
            Some(&ObjectId::new("b").unwrap()),
            "point {b:?}, panel {:?}",
            ctx.data(|d| d.get_temp::<egui::Rect>(egui::Id::new("object-editor-rect")))
        );
        assert!(labels.iter().any(|(text, _)| text == "Edit properties…"));
        workbench_frame(
            &ctx,
            &mut editor,
            vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        editor.select(ObjectId::new("a").unwrap());
        let end = b + egui::vec2(60., 20.);
        workbench_frame(
            &ctx,
            &mut editor,
            vec![egui::Event::PointerMoved(b), secondary(b, true)],
        );
        workbench_frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(end)]);
        workbench_frame(&ctx, &mut editor, vec![secondary(end, false)]);
        let labels = workbench_frame(&ctx, &mut editor, vec![]);
        assert_eq!(editor.selected(), Some(&ObjectId::new("a").unwrap()));
        assert!(!labels.iter().any(|(text, _)| text == "Edit properties…"));
        assert_eq!(editor.document().unwrap().digest(), original);
    }

    #[test]
    fn contextual_editor_preserves_the_camera_on_open_and_close() {
        for user_moved_camera in [false, true] {
            let (_directory, mut editor) = editor();

            let original = editor.document().unwrap().digest();
            let ctx = egui::Context::default();
            crate::ui::install(&ctx);
            workbench_frame(&ctx, &mut editor, vec![]);
            let before = editor.view.clone();
            let Definition::Assembly(c) = editor.document().unwrap().definition().clone() else {
                panic!()
            };
            crate::construction::open_solid(&mut editor, c.solids[0].clone());
            workbench_frame(&ctx, &mut editor, vec![]);
            workbench_frame(&ctx, &mut editor, vec![]);
            assert!(editor.view == before, "selection must not move the camera");
            assert_eq!(editor.document().unwrap().digest(), original);
            if user_moved_camera {
                editor.view.orbit(egui::vec2(15., 4.));
            }
            let changed = editor.view.clone();
            crate::construction::cancel(&mut editor);
            assert!(
                editor.view == if user_moved_camera { changed } else { before },
                "closing cannot undo an independent camera gesture"
            );
            assert_eq!(editor.document().unwrap().digest(), original);
        }
    }

    #[test]
    fn design_solid_visibility_from_browser_and_viewport_preserves_the_physical_graph() {
        let (_directory, mut editor) = editor();
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        let (a, b) = (ObjectId::new("a").unwrap(), ObjectId::new("b").unwrap());
        workbench_frame(&ctx, &mut editor, vec![]);
        workbench_frame(&ctx, &mut editor, vec![]);
        crate::viewport::fit_all(&mut editor);
        ctx.enable_accesskit();
        let controls =
            crate::ui_qualification::frame_size(&ctx, &mut editor, vec![], egui::vec2(1280., 720.));
        if controls.contains_key("Hide Inspector") {
            crate::ui_qualification::click(&ctx, &mut editor, "Hide Inspector");
        }
        workbench_frame(&ctx, &mut editor, vec![]);
        let before = editor.document().unwrap().digest();
        let view = editor.view.clone();
        let right_click = |editor: &mut Editor, at: egui::Pos2| {
            for pressed in [true, false] {
                workbench_frame(
                    &ctx,
                    editor,
                    vec![
                        egui::Event::PointerMoved(at),
                        egui::Event::PointerButton {
                            pos: at,
                            button: egui::PointerButton::Secondary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                );
            }
        };
        let point = project(&editor, DVec3::new(0.2, 0., 0.)).unwrap();
        assert_eq!(crate::viewport::pick(&editor, point).as_ref(), Some(&b));
        right_click(&mut editor, point);
        click_workbench_label(&ctx, &mut editor, "Hide Solid");
        assert_eq!(crate::viewport::bodies(&editor).len(), 1);
        assert!(crate::viewport::pick(&editor, point).is_none());
        assert!(!transform_available(&editor));
        let labels = workbench_frame(&ctx, &mut editor, vec![]);
        let hidden = labels
            .iter()
            .find(|(label, _)| label == "Hidden")
            .unwrap()
            .1
            .center();
        right_click(&mut editor, hidden);
        click_workbench_label(&ctx, &mut editor, "Isolate Solid");
        assert_eq!(crate::viewport::bodies(&editor)[0].address.object, b);
        right_click(&mut editor, point);
        click_workbench_label(&ctx, &mut editor, "Exit Isolate");
        assert_eq!(crate::viewport::bodies(&editor)[0].address.object, a);
        right_click(&mut editor, hidden);
        click_workbench_label(&ctx, &mut editor, "Show Solid");
        assert_eq!(crate::viewport::bodies(&editor).len(), 2);
        assert_eq!(crate::viewport::pick(&editor, point).as_ref(), Some(&b));
        assert!(editor.view == view);
        let graph = editor.graph.as_ref().unwrap();
        assert_eq!(graph.bodies.len(), 2);
        assert_eq!(graph.constraints.len(), 1);
        assert_eq!(editor.document().unwrap().digest(), before);
        assert!(!editor.session.as_mut().unwrap().undo().unwrap());
        right_click(&mut editor, point);
        click_workbench_label(&ctx, &mut editor, "Rename…");
        assert_eq!(crate::workbench::object_editor::renaming(&editor), Some(&b));
        assert_eq!(editor.document().unwrap().digest(), before);
    }

    fn click_workbench_label(ctx: &egui::Context, editor: &mut Editor, label: &str) {
        workbench_frame(ctx, editor, vec![]);
        let mut labels = workbench_frame(ctx, editor, vec![]);
        if !labels.iter().any(|(text, _)| text == label) {
            scroll_editor_to_end(ctx, editor);
            labels = workbench_frame(ctx, editor, vec![]);
        }
        let at = labels
            .iter()
            .rev()
            .find(|(text, _)| text == label)
            .unwrap_or_else(|| panic!("missing {label}: {labels:?}"))
            .1
            .center();
        for pressed in [true, false] {
            workbench_frame(
                ctx,
                editor,
                vec![egui::Event::PointerMoved(at), pointer(at, pressed)],
            );
        }
        for _ in 0..4 {
            workbench_frame(ctx, editor, vec![]);
        }
    }
    fn scroll_editor_to_end(ctx: &egui::Context, editor: &mut Editor) {
        scroll_editor_to_edge(ctx, editor, true);
    }
    fn scroll_editor_to_edge(ctx: &egui::Context, editor: &mut Editor, end: bool) {
        let panel = ctx
            .data(|d| d.get_temp::<egui::Rect>(egui::Id::new("object-editor-rect")))
            .unwrap();
        workbench_frame(
            ctx,
            editor,
            vec![
                egui::Event::PointerMoved(panel.center()),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    phase: egui::TouchPhase::Move,
                    delta: egui::vec2(0., if end { -10000. } else { 10000. }),
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        for _ in 0..5 {
            workbench_frame(ctx, editor, vec![]);
        }
    }
    fn labels_after_removal(ctx: &egui::Context, editor: &mut Editor) -> bool {
        workbench_frame(ctx, editor, vec![]);
        let labels = workbench_frame(ctx, editor, vec![]);
        assert!(
            labels
                .iter()
                .any(|(text, _)| text.contains("This object is still in use")),
            "{labels:?}"
        );
        labels
            .iter()
            .any(|(text, _)| text.contains("Joint") && text.contains("hinge"))
    }

    #[test]
    fn component_quantity_labels_scope_and_draft_feedback_preserve_source_precision() {
        let (_directory, mut editor) = transform_editor();
        editor.preferences.length_unit = "m".into();
        let original = editor.document().unwrap().digest();
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        workbench_frame(&ctx, &mut editor, vec![]);
        let target = target(&editor, stamp(&editor).unwrap()).unwrap();
        assert_eq!(
            scope_label(&editor, &target, Some(Motion::Move)),
            "Moving a + b"
        );
        assert_eq!(
            scope_label(&editor, &target, Some(Motion::Rotate)),
            "Rotating a + b"
        );
        let Definition::Assembly(c) = editor.document().unwrap().definition().clone() else {
            panic!()
        };
        crate::construction::open_solid(&mut editor, c.solids[0].clone());
        workbench_frame(&ctx, &mut editor, vec![]);
        let mut labels = workbench_frame(&ctx, &mut editor, vec![]);
        scroll_editor_to_end(&ctx, &mut editor);
        click_workbench_label(&ctx, &mut editor, "Position & Rotation");
        labels.extend(workbench_frame(&ctx, &mut editor, vec![]));
        // Compact panels preserve orientation controls and scroll their extended quantities.
        scroll_editor_to_end(&ctx, &mut editor);
        labels.extend(workbench_frame(&ctx, &mut editor, vec![]));
        for label in [
            "Solid",
            "Position (m)",
            "Rotation XYZ (°)",
            "Dimensions (m)",
            "Transform a + b",
        ] {
            assert!(
                labels.iter().any(|(s, _)| s == label),
                "Missing {label}: {labels:?}"
            );
        }
        assert_eq!(editor.document().unwrap().digest(), original);
        crate::construction::cancel(&mut editor);
        editor.preferences.length_unit = "mm".into();
        crate::construction::open_solid(&mut editor, c.solids[0].clone());
        workbench_frame(&ctx, &mut editor, vec![]);
        scroll_editor_to_edge(&ctx, &mut editor, false);
        let mut labels = workbench_frame(&ctx, &mut editor, vec![]);
        scroll_editor_to_end(&ctx, &mut editor);
        labels.extend(workbench_frame(&ctx, &mut editor, vec![]));
        assert!(labels.iter().any(|(s, _)| s == "Position (mm)"));
        assert!(labels.iter().any(|(s, _)| s == "Dimensions (mm)"));
        crate::construction::cancel(&mut editor);
        let path = editor.active.clone().unwrap();
        editor
            .session
            .as_mut()
            .unwrap()
            .set_draft(
                &path,
                DraftKey {
                    object: Some(c.solids[0].id.clone()),
                    field: "construction.rotation0@deg".into(),
                },
                "pi /".into(),
            )
            .unwrap();
        crate::construction::open_solid(&mut editor, c.solids[0].clone());
        workbench_frame(&ctx, &mut editor, vec![]);
        let labels = workbench_frame(&ctx, &mut editor, vec![]);
        assert!(
            labels
                .iter()
                .any(|(s, _)| s == "Editor draft invalid · source unchanged")
        );
        assert!(labels.iter().any(|(s, _)| s == "Authored source valid"));
        scroll_editor_to_end(&ctx, &mut editor);
        let labels = workbench_frame(&ctx, &mut editor, vec![]);
        assert!(labels.iter().any(|(s, _)| s == "pi /"));
        assert_eq!(editor.document().unwrap().digest(), original);
        crate::construction::cancel(&mut editor);
        assert_eq!(editor.document().unwrap().digest(), original);
    }

    #[test]
    fn system_move_scope_names_the_connected_closure_and_preserves_shared_sources_and_frames() {
        let (_directory, mut editor) = Editor::testing_rover();
        editor
            .apply(&[Edit::Rename {
                id: ObjectId::new("left").unwrap(),
                label: "Left drive".into(),
            }])
            .unwrap();
        editor.select(ObjectId::new("left").unwrap());
        let original = editor.document().unwrap();
        let sources = editor
            .session
            .as_ref()
            .unwrap()
            .files()
            .iter()
            .map(|(path, state)| (path.clone(), state.document.digest()))
            .collect::<std::collections::BTreeMap<_, _>>();
        let graph = editor.graph.as_ref().unwrap().clone();
        let plan = crate::resources::Plan::resolve(editor.resolved.as_ref().unwrap(), 2_000_000);
        for tool in [Motion::Move, Motion::Rotate] {
            let target = target(&editor, stamp(&editor).unwrap()).unwrap();
            assert_eq!(
                scope_label(&editor, &target, Some(tool)),
                format!(
                    "{} Left drive + chassis + electronics + 1 more",
                    if tool == Motion::Move {
                        "Moving"
                    } else {
                        "Rotating"
                    }
                )
            );
            let delta = if tool == Motion::Move {
                Pose {
                    position: [0.125, 0., 0.],
                    ..Default::default()
                }
            } else {
                Pose {
                    rotation: DQuat::from_rotation_z(std::f64::consts::FRAC_PI_2).to_array(),
                    ..Default::default()
                }
            };
            let edits = edits(&editor, &target, delta).unwrap();
            assert_eq!(
                edits.len(),
                4,
                "only the four parent-owned placements change"
            );
            let preview = preview(&editor, &edits).unwrap();
            assert_eq!(editor.document().unwrap().digest(), original.digest());
            for (address, body) in &graph.bodies {
                let expected = mechanics::rigid(mechanics::compose(delta, body.pose));
                let actual = mechanics::rigid(preview.bodies[address].pose);
                assert!((actual.translation - expected.translation).length() < 1e-9);
                assert!(actual.rotation.angle_between(expected.rotation).abs() < 1e-7);
            }
            editor.apply(&edits).unwrap();
            let Definition::Assembly(before) = original.definition() else {
                panic!()
            };
            let Definition::Assembly(after) = editor.document().unwrap().definition().clone()
            else {
                panic!()
            };
            assert_eq!(
                after.integration.attachments,
                before.integration.attachments
            );
            let after_plan =
                crate::resources::Plan::resolve(editor.resolved.as_ref().unwrap(), 2_000_000);
            assert_eq!(after_plan.power, plan.power);
            assert_eq!(after_plan.execution, plan.execution);
            for (path, state) in editor.session.as_ref().unwrap().files() {
                if Some(path) != editor.active.as_ref() {
                    assert_eq!(
                        state.document.digest(),
                        sources[path],
                        "nested and shared definitions must remain unchanged"
                    );
                }
            }
            assert!(editor.session.as_mut().unwrap().undo().unwrap());
            editor.refresh().unwrap();
            assert_eq!(editor.document().unwrap().digest(), original.digest());
        }
        editor
            .apply(&[Edit::Remove(ObjectId::new("left_to_chassis").unwrap())])
            .unwrap();
        let isolated = target(&editor, stamp(&editor).unwrap()).unwrap();
        assert_eq!(
            scope_label(&editor, &isolated, Some(Motion::Move)),
            "Moving Left drive"
        );
        assert_eq!(
            scope_label(&editor, &isolated, Some(Motion::Rotate)),
            "Rotating Left drive"
        );
    }

    #[test]
    fn default_joint_hierarchy_and_precision_fields_are_object_scoped_and_inert() {
        let (_directory, mut editor) = editor();
        editor.preferences.length_unit = "m".into();
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        let draw = |editor: &mut Editor, events| {
            workbench_frame_size(&ctx, editor, egui::vec2(1440., 900.), events)
        };
        draw(&mut editor, vec![]);
        ctx.style_mut_of(ctx.theme(), |s| s.animation_time = 0.);
        let original = editor.document().unwrap().digest();
        crate::mechanism_edit::edit_joint(&mut editor, &ObjectId::new("hinge").unwrap());
        draw(&mut editor, vec![]);
        let labels = draw(&mut editor, vec![]);
        for name in [
            "Rotational Joint",
            "Edit reference frames",
            "Initial angle (°)",
            "Manage capabilities",
        ] {
            assert!(
                labels.iter().any(|(s, _)| s == name),
                "missing {name}: {labels:?}"
            );
        }
        assert!(!labels.iter().any(|(s, _)| s == "Position (m)"));
        let at = labels
            .iter()
            .find(|(s, _)| s == "Edit reference frames")
            .unwrap()
            .1
            .center();
        draw(
            &mut editor,
            vec![egui::Event::PointerMoved(at), pointer(at, true)],
        );
        draw(&mut editor, vec![pointer(at, false)]);
        // Opening precision details reveals their fields through the existing animated scroll.
        for _ in 0..24 {
            draw(&mut editor, vec![]);
        }
        let labels = draw(&mut editor, vec![]);
        assert!(labels.iter().any(|(s, _)| s == "Position (m)"));
        assert!(labels.iter().any(|(s, _)| s == "Rotation XYZ (°)"));
        assert_eq!(editor.document().unwrap().digest(), original);
        crate::mechanism_edit::cancel(&mut editor);
    }

    #[test]
    fn escape_resolves_a_blurred_editor_draft_before_the_viewport_tool() {
        let (_directory, mut editor) = editor();
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        workbench_frame(&ctx, &mut editor, vec![]);
        let original = editor.document().unwrap().digest();
        let path = editor.active.clone().unwrap();
        let Definition::Assembly(component) = editor.document().unwrap().definition().clone()
        else {
            panic!()
        };
        let solid = component.solids[0].clone();
        // This is the same invalid draft retained when a native resize leaves its field unfocused.
        editor
            .session
            .as_mut()
            .unwrap()
            .set_draft(
                &path,
                DraftKey {
                    object: Some(solid.id.clone()),
                    field: "construction.rotation2@deg".into(),
                },
                "pi /".into(),
            )
            .unwrap();
        crate::construction::open_solid(&mut editor, solid);

        workbench_frame_size(&ctx, &mut editor, egui::vec2(1440., 900.), vec![]);
        workbench_frame_size(&ctx, &mut editor, egui::vec2(1280., 720.), vec![]);
        scroll_editor_to_end(&ctx, &mut editor);
        let labels = workbench_frame_size(&ctx, &mut editor, egui::vec2(1280., 720.), vec![]);
        assert!(
            labels.iter().any(|(text, _)| text == "pi /"),
            "draft {:?}; labels: {labels:?}",
            editor.session.as_ref().unwrap().files()[&path].drafts
        );
        assert!(crate::construction::has_draft(&editor));
        assert!(!ctx.egui_wants_keyboard_input());
        let escape = || {
            vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }]
        };
        workbench_frame(&ctx, &mut editor, escape());
        assert!(
            !crate::construction::has_draft(&editor),
            "Escape must resolve the editor instead of consuming the viewport tool's event first"
        );
        assert!(
            editor.selected().is_some(),
            "Cancelling the editor must not also cancel its underlying tool"
        );
        assert_eq!(editor.document().unwrap().digest(), original);
        workbench_frame(&ctx, &mut editor, escape());
        assert!(editor.selected().is_none());
        assert_eq!(editor.document().unwrap().digest(), original);
    }

    #[test]
    fn connect_escape_cancels_explicit_picking_without_a_persistent_mode() {
        let (_directory, mut editor) = editor();
        let original = editor.document().unwrap().digest();
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        workbench_frame(&ctx, &mut editor, vec![]);
        let key = |key| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        workbench_frame(&ctx, &mut editor, vec![key(egui::Key::C)]);
        assert!(editor.construction.connect_pick.is_some());
        assert!(connecting(&editor));
        workbench_frame(&ctx, &mut editor, vec![key(egui::Key::Escape)]);
        assert!(editor.construction.connect_pick.is_none());
        assert!(
            !connecting(&editor),
            "Escape must finish the explicit point-picking workflow"
        );
        assert_eq!(editor.document().unwrap().digest(), original);
    }

    #[test]
    fn authoring_backspace_and_delete_share_dependency_aware_removal_and_one_undo() {
        for key in [egui::Key::Backspace, egui::Key::Delete] {
            let (_directory, mut editor) = editor();
            let mut spare = crate::construction::new_solid(Geometry::Box([0.1; 3]));
            spare.id = ObjectId::new("spare").unwrap();
            spare.pose.position = [0.5, 0., 0.];
            editor.apply(&[Edit::AddSolid(spare)]).unwrap();
            editor.select(ObjectId::new("spare").unwrap());
            let before = editor.document().unwrap().digest();
            let ctx = egui::Context::default();
            crate::ui::install(&ctx);
            workbench_frame(&ctx, &mut editor, vec![]);
            let remove = || egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            };
            workbench_frame(&ctx, &mut editor, vec![remove()]);
            assert!(
                editor.document().unwrap().object_element("spare").is_none(),
                "{key:?} must remove the selected free Solid"
            );
            editor.session.as_mut().unwrap().undo().unwrap();
            editor.refresh().unwrap();
            assert_eq!(editor.document().unwrap().digest(), before);
            editor.select(ObjectId::new("a").unwrap());
            workbench_frame(&ctx, &mut editor, vec![remove()]);
            assert_eq!(
                editor.document().unwrap().digest(),
                before,
                "a referenced Solid must not leave dangling Joints"
            );
            assert!(
                labels_after_removal(&ctx, &mut editor),
                "removal review must explain the dependency"
            );
        }
    }

    fn mount_fixture(part: &str, geometry: &str, placement: &str) -> (tempfile::TempDir, Editor) {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("system.xml");
        std::fs::write(directory.path().join("base.xml"), r#"<component schema="1" uid="uid://fivcukrkfivcukrkfivcukrkfi" name="Base"><solid id="body" geometry="box" size="0.2 0.2 0.02"/><primary body="body"/></component>"#).unwrap();
        let uid = phoxal::model::identity::DefinitionUid::from_bytes([201; 16]).unwrap();
        std::fs::write(directory.path().join("part.xml"), format!(r#"<component schema="1" uid="{uid}" name="{part}"><solid id="body" {geometry}/><primary body="body"/></component>"#)).unwrap();
        std::fs::write(
            &path,
            format!(
                r#"<system schema="1" uid="uid://mmjljon26etxb7l5y4yhc2n7um" name="Mount">
<include id="base" ownership="owned" path="base.xml"/>
<include id="{part}" ownership="owned" path="part.xml" {placement}/>
<primary child="base"/></system>"#
            ),
        )
        .unwrap();
        let editor = Editor::testing(DocumentSession::open(path).unwrap());
        (directory, editor)
    }

    #[test]
    fn viewport_placement_stages_two_drags_seats_and_saves_with_one_undo() {
        let (_directory, mut editor) = mount_fixture(
            "motor",
            r#"geometry="cylinder" radius="0.04" length="0.1""#,
            r#"position="0 0 0.16""#,
        );
        editor.select(ObjectId::new("motor").unwrap());
        let address = Address {
            scope: vec![InstanceId::new("motor").unwrap()],
            object: ObjectId::new("body").unwrap(),
        };
        let before = editor.document().unwrap().digest();
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        ctx.enable_accesskit();
        let size = egui::vec2(1280., 720.);
        crate::ui_qualification::frame_size(&ctx, &mut editor, vec![], size);
        let at = crate::ui_qualification::frame_size(&ctx, &mut editor, vec![], size)["Transform"];
        for pressed in [true, false] {
            workbench_frame(
                &ctx,
                &mut editor,
                vec![egui::Event::PointerMoved(at), pointer(at, pressed)],
            );
        }
        click_workbench_label(&ctx, &mut editor, "Place & attach…");
        assert!(placing(&editor));
        let translate = |editor: &mut Editor, amount: f64| {
            workbench_frame(&ctx, editor, vec![]);
            let placement = editor.spatial.placement.as_ref().unwrap();
            let pivot = DVec3::from_array(mechanics::point(
                placement.delta,
                placement.target.pivot.to_array(),
            ));
            let handle = pivot + DVec3::Z * gizmo_radius(editor, pivot) * 0.9;
            let start = project(editor, handle).unwrap();
            let end = project(editor, handle + DVec3::Z * amount).unwrap();
            workbench_frame(
                &ctx,
                editor,
                vec![egui::Event::PointerMoved(start), pointer(start, true)],
            );
            assert!(dragging(editor), "missed the Z handle at {start:?}");
            workbench_frame(&ctx, editor, vec![egui::Event::PointerMoved(end)]);
            workbench_frame(&ctx, editor, vec![pointer(end, false)]);
            assert!(!dragging(editor));
            assert_eq!(editor.document().unwrap().digest(), before);
            preview_graph(editor).unwrap().bodies[&address]
                .pose
                .position[2]
        };
        assert!((translate(&mut editor, -0.04) - 0.12).abs() < 1e-6);
        assert!((translate(&mut editor, -0.057) - 0.06).abs() < 1e-10);
        assert_eq!(
            editor.spatial.message.as_deref(),
            Some("Seated against base / body")
        );
        click_workbench_label(&ctx, &mut editor, "Place");
        assert!(!placing(&editor));
        let doc = editor.document().unwrap();
        let saved = &doc.definition().integration().unwrap().attachments[0];
        assert_eq!(saved.method, crate::source::AttachmentMethod::Contact);
        assert!(
            (editor.graph.as_ref().unwrap().bodies[&address]
                .pose
                .position[2]
                - 0.06)
                .abs()
                < 1e-10
        );
        assert!(editor.session.as_mut().unwrap().undo().unwrap());
        editor.refresh().unwrap();
        assert_eq!(editor.document().unwrap().digest(), before);
        assert!(!editor.session.as_mut().unwrap().undo().unwrap());

        begin_placement(&mut editor);
        assert!((translate(&mut editor, -0.04) - 0.12).abs() < 1e-6);
        click_workbench_label(&ctx, &mut editor, "Place");
        assert!(crate::assembly_ui::selecting_placement_parent(&editor));
        assert_eq!(editor.document().unwrap().digest(), before);
        assert!(
            (crate::assembly_ui::placement_graph(&editor).unwrap().bodies[&address]
                .pose
                .position[2]
                - 0.12)
                .abs()
                < 1e-6
        );
        click_workbench_label(&ctx, &mut editor, "Cancel");
        assert!(!editor.has_editor_draft());
        assert_eq!(
            editor.graph.as_ref().unwrap().bodies[&address]
                .pose
                .position[2],
            0.16
        );

        begin_placement(&mut editor);
        assert!((translate(&mut editor, -0.02) - 0.14).abs() < 1e-6);
        click_workbench_label(&ctx, &mut editor, "Place");
        assert!(crate::assembly_ui::selecting_placement_parent(&editor));
        let click_body = |editor: &mut Editor, point: DVec3| {
            let position = project(editor, point).unwrap();
            for pressed in [true, false] {
                workbench_frame(
                    &ctx,
                    editor,
                    vec![
                        egui::Event::PointerMoved(position),
                        pointer(position, pressed),
                    ],
                );
            }
        };
        click_body(&mut editor, DVec3::new(0., 0., 0.14));
        let labels = workbench_frame(&ctx, &mut editor, vec![]);
        assert!(labels.iter().any(|(label, _)| label == "Browser"));
        assert!(
            labels
                .iter()
                .any(|(label, _)| label.contains("primary body"))
        );
        assert_eq!(editor.document().unwrap().digest(), before);
        click_body(&mut editor, DVec3::new(0.06, 0.06, 0.01));
        click_workbench_label(&ctx, &mut editor, "Place and attach");
        assert!(!crate::assembly_ui::selecting_placement_parent(&editor));
        let document = editor.document().unwrap();
        let attachment = &document.definition().integration().unwrap().attachments[0];
        assert_eq!(attachment.method, crate::source::AttachmentMethod::Explicit);
        assert!(
            (editor.graph.as_ref().unwrap().bodies[&address]
                .pose
                .position[2]
                - 0.14)
                .abs()
                < 1e-6
        );
        assert!(editor.session.as_mut().unwrap().undo().unwrap());
        editor.refresh().unwrap();
        assert_eq!(editor.document().unwrap().digest(), before);
    }

    #[test]
    fn position_and_rotation_places_an_unconnected_box_and_owns_return() {
        let (_directory, mut editor) = mount_fixture(
            "bracket",
            r#"geometry="box" size="0.04 0.06 0.02""#,
            r#"position="0 0 0.02" rotation="0 0 0.3826834323650898 0.9238795325112867""#,
        );
        editor.select(ObjectId::new("bracket").unwrap());
        let before = editor.document().unwrap().digest();
        open_exact(&mut editor);
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        workbench_frame(&ctx, &mut editor, vec![]);
        workbench_frame(
            &ctx,
            &mut editor,
            vec![egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(editor.error.is_none(), "{:?}", editor.error);
        assert_eq!(editor.document().unwrap().digest(), before);
        assert!(has_draft(&editor));
        click_workbench_label(&ctx, &mut editor, "Place");
        let doc = editor.document().unwrap();
        let saved = &doc.definition().integration().unwrap().attachments[0];
        assert_eq!(saved.method, crate::source::AttachmentMethod::Contact);
        assert_eq!(
            saved.a,
            crate::source::Endpoint::Body {
                path: vec![InstanceId::new("base").unwrap()],
                solid: ObjectId::new("body").unwrap(),
            }
        );
        assert_eq!(
            saved.b,
            crate::source::Endpoint::Body {
                path: vec![InstanceId::new("bracket").unwrap()],
                solid: ObjectId::new("body").unwrap(),
            }
        );
        assert!(!has_draft(&editor));
    }

    #[test]
    fn return_from_driver_settings_draft_does_not_open_the_selected_object() {
        let (_directory, mut editor) = editor();
        editor
            .apply(&[crate::source::Edit::SetDriver(Some(
                crate::source::Driver {
                    manifest: "driver/Cargo.toml".into(),
                    tick_ns: 10_000_000,
                    memory_bytes: 65536,
                    fuel_per_callback: 2_000_000,
                    configuration: None,
                    hardware_requirements: Vec::new(),
                },
            ))])
            .unwrap();
        let before = editor.document().unwrap().digest();
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        let frame = |editor: &mut Editor, events| {
            workbench_frame_size(&ctx, editor, egui::vec2(1440., 900.), events)
        };
        frame(&mut editor, vec![]);
        crate::integration_ui::open_driver_task(&mut editor);
        frame(&mut editor, vec![]);
        let labels = frame(&mut editor, vec![]);
        let manifest = labels
            .iter()
            .rev()
            .find(|(s, _)| s == "2000000")
            .unwrap()
            .1
            .center();
        frame(
            &mut editor,
            vec![egui::Event::PointerMoved(manifest), pointer(manifest, true)],
        );
        frame(&mut editor, vec![pointer(manifest, false)]);
        frame(&mut editor, vec![egui::Event::Text("x".into())]);
        assert!(crate::integration_ui::has_draft(&editor));
        frame(
            &mut editor,
            vec![egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(
            editor.error.is_none(),
            "submitting a text field cannot invoke authoring Open: {:?}",
            editor.error
        );
        assert_eq!(editor.document().unwrap().digest(), before);
        assert!(crate::integration_ui::has_draft(&editor));
        assert!(!crate::construction::has_draft(&editor));
        assert!(crate::integration_ui::cancel(&mut editor));
        assert_eq!(editor.document().unwrap().digest(), before);
        // After leaving the task, deliberate authoring Enter still opens the selected Solid.
        frame(&mut editor, vec![]);
        frame(
            &mut editor,
            vec![egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(crate::construction::cancel(&mut editor));
    }

    #[test]
    fn backspace_in_a_solid_name_edits_only_the_field_draft() {
        let (_directory, mut editor) = editor();
        let before = editor.document().unwrap().digest();
        let Definition::Assembly(component) = editor.document().unwrap().definition().clone()
        else {
            panic!()
        };
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        workbench_frame(&ctx, &mut editor, vec![]);
        crate::construction::open_solid(&mut editor, component.solids[0].clone());
        workbench_frame(&ctx, &mut editor, vec![]);
        let labels = workbench_frame(&ctx, &mut editor, vec![]);
        let name = labels
            .iter()
            .rev()
            .find(|(text, rect)| text == "a" && rect.left() >= 820. && rect.top() > 185.)
            .unwrap()
            .1
            .center();
        workbench_frame(
            &ctx,
            &mut editor,
            vec![egui::Event::PointerMoved(name), pointer(name, true)],
        );
        workbench_frame(&ctx, &mut editor, vec![pointer(name, false)]);
        assert!(
            ctx.text_edit_focused(),
            "Name must receive focus at {name:?}, labels: {labels:?}"
        );
        workbench_frame(
            &ctx,
            &mut editor,
            vec![egui::Event::Key {
                key: egui::Key::Backspace,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert_eq!(editor.document().unwrap().digest(), before);
        assert!(crate::construction::has_draft(&editor));
        assert!(
            editor.error.is_none(),
            "text editing cannot trigger object removal"
        );
        crate::construction::cancel(&mut editor);
        assert_eq!(editor.document().unwrap().digest(), before);
    }

    #[test]
    fn explicit_frame_after_task_resize_uses_the_full_canvas() {
        for all in [false, true] {
            let (_directory, mut editor) = editor();

            let original = editor.document().unwrap().digest();
            let ctx = egui::Context::default();
            crate::ui::install(&ctx);
            let draw = |editor: &mut Editor, size, events| {
                ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                        focused: true,
                        events,
                        ..Default::default()
                    },
                    |ui| {
                        crate::workbench::show(
                            ui.ctx(),
                            editor,
                            &mut bevy_egui::EguiClipboard::default(),
                        )
                    },
                )
                .drop_without_applying_deltas();
            };
            let narrow = egui::vec2(1280., 720.);
            let wide = egui::vec2(1440., 900.);
            draw(&mut editor, narrow, vec![]);
            let Definition::Assembly(c) = editor.document().unwrap().definition().clone() else {
                panic!()
            };
            crate::construction::open_solid(&mut editor, c.solids[0].clone());
            draw(&mut editor, narrow, vec![]);
            draw(&mut editor, narrow, vec![]);
            draw(&mut editor, wide, vec![]);
            // An independent camera gesture must not disable a later deliberate Frame request.
            editor.view.orbit(egui::vec2(15., 4.));
            draw(
                &mut editor,
                wide,
                vec![egui::Event::Key {
                    key: egui::Key::F,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: if all {
                        egui::Modifiers::SHIFT
                    } else {
                        egui::Modifiers::NONE
                    },
                }],
            );
            draw(&mut editor, wide, vec![]);
            assert!(crate::ui::panels::object_rect(&ctx).is_some());
            let center = project(&editor, DVec3::from_array(editor.view.pivot)).unwrap();
            assert!(center.distance(editor.canvas.center()) < 1.);
            for solid in c.solids.iter().take(if all { 2 } else { 1 }) {
                for x in [-0.05, 0.05] {
                    for y in [-0.05, 0.05] {
                        for z in [-0.05, 0.05] {
                            let point = crate::mechanics::point(solid.pose, [x, y, z]);
                            let at = project(&editor, DVec3::from_array(point)).unwrap();
                            assert!(
                                editor.canvas.contains(at),
                                "Frame All={all}: {at:?} is outside the viewport"
                            );
                        }
                    }
                }
            }
            assert_eq!(editor.document().unwrap().digest(), original);
            crate::construction::cancel(&mut editor);
            let restored = editor.view.clone();
            if all {
                crate::viewport::fit_all(&mut editor);
            } else {
                crate::viewport::fit(&mut editor);
            }
            assert!(
                editor.view == restored,
                "closing retains the deliberate full-canvas Frame"
            );
            assert_eq!(editor.document().unwrap().digest(), original);
        }
    }

    #[test]
    fn solid_draft_previews_geometry_without_source_writes_and_hidden_invalid_fields_block_apply() {
        let (_directory, mut editor) = editor();
        editor.preferences.length_unit = "m".into();

        let original = editor.document().unwrap().digest();
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        workbench_frame(&ctx, &mut editor, vec![]);
        let Definition::Assembly(c) = editor.document().unwrap().definition().clone() else {
            panic!()
        };
        crate::construction::open_solid(&mut editor, c.solids[0].clone());
        workbench_frame(&ctx, &mut editor, vec![]);
        let labels = workbench_frame(&ctx, &mut editor, vec![]);
        let dimensions = labels
            .iter()
            .find(|(text, _)| text == "Dimensions (m)")
            .unwrap()
            .1
            .bottom();
        let at = labels
            .iter()
            .filter(|(text, rect)| {
                text == "0.1" && rect.top() > dimensions && rect.top() < dimensions + 50.
            })
            .min_by(|a, b| a.1.left().total_cmp(&b.1.left()))
            .unwrap()
            .1
            .center();
        workbench_frame(
            &ctx,
            &mut editor,
            vec![egui::Event::PointerMoved(at), pointer(at, true)],
        );
        workbench_frame(&ctx, &mut editor, vec![pointer(at, false)]);
        let key = |key, modifiers| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        workbench_frame(
            &ctx,
            &mut editor,
            vec![
                key(egui::Key::A, egui::Modifiers::COMMAND),
                egui::Event::Text("0.18".into()),
                key(egui::Key::Enter, egui::Modifiers::NONE),
            ],
        );
        assert_eq!(editor.document().unwrap().digest(), original);
        assert!(editor.construction.graph.is_some());
        let preview = crate::viewport::bodies(&editor);
        assert_eq!(
            preview
                .iter()
                .find(|body| body.address.object.as_str() == "a")
                .unwrap()
                .geometry,
            Geometry::Box([0.18, 0.1, 0.1])
        );
        // A finite negative size is invalid even after its field is hidden by another tab.
        workbench_frame(
            &ctx,
            &mut editor,
            vec![egui::Event::PointerMoved(at), pointer(at, true)],
        );
        workbench_frame(&ctx, &mut editor, vec![pointer(at, false)]);
        let labels = workbench_frame(
            &ctx,
            &mut editor,
            vec![
                key(egui::Key::A, egui::Modifiers::COMMAND),
                egui::Event::Text("-1".into()),
                key(egui::Key::Enter, egui::Modifiers::NONE),
            ],
        );
        let material = labels
            .iter()
            .find(|(text, _)| text == "Appearance")
            .unwrap()
            .1
            .center();
        workbench_frame(
            &ctx,
            &mut editor,
            vec![egui::Event::PointerMoved(material), pointer(material, true)],
        );
        workbench_frame(&ctx, &mut editor, vec![pointer(material, false)]);
        let labels = workbench_frame(&ctx, &mut editor, vec![]);
        let apply = labels
            .iter()
            .find(|(text, _)| text == "Apply")
            .unwrap()
            .1
            .center();
        assert!(
            apply.y < 720. && apply.x < 1280.,
            "validation cannot push the action footer outside the window"
        );
        workbench_frame(
            &ctx,
            &mut editor,
            vec![egui::Event::PointerMoved(apply), pointer(apply, true)],
        );
        workbench_frame(&ctx, &mut editor, vec![pointer(apply, false)]);
        assert_eq!(editor.document().unwrap().digest(), original);
        assert!(crate::construction::has_draft(&editor));
        assert!(editor.construction.graph.is_none());
        crate::construction::cancel(&mut editor);
        assert_eq!(
            crate::viewport::bodies(&editor)
                .iter()
                .find(|body| body.address.object.as_str() == "a")
                .unwrap()
                .geometry,
            Geometry::Box([0.1; 3])
        );
        assert_eq!(editor.document().unwrap().digest(), original);
    }

    #[test]
    fn clean_solid_card_follows_source_undo_and_redo_without_an_unrelated_apply() {
        let (_directory, mut editor) = editor();
        editor.preferences.length_unit = "m".into();
        let original = editor.document().unwrap().digest();
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        workbench_frame(&ctx, &mut editor, vec![]);
        let Definition::Assembly(c) = editor.document().unwrap().definition().clone() else {
            panic!()
        };
        crate::construction::open_solid(&mut editor, c.solids[0].clone());
        workbench_frame(&ctx, &mut editor, vec![]);
        scroll_editor_to_end(&ctx, &mut editor);
        click_workbench_label(&ctx, &mut editor, "Position & Rotation");
        scroll_editor_to_end(&ctx, &mut editor);
        let target = target(&editor, stamp(&editor).unwrap()).unwrap();
        let changes = edits(
            &editor,
            &target,
            Pose {
                position: [0.03, 0., 0.],
                ..Default::default()
            },
        )
        .unwrap();
        editor.apply(&changes).unwrap();
        crate::construction::refresh_clean(&mut editor);
        let labels = workbench_frame(&ctx, &mut editor, vec![]);
        assert!(labels.iter().any(|(text, _)| text == "0.03"));
        let key = |modifiers, pressed| egui::Event::Key {
            key: egui::Key::Z,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers,
        };
        workbench_frame(
            &ctx,
            &mut editor,
            vec![
                key(egui::Modifiers::COMMAND, true),
                key(egui::Modifiers::COMMAND, false),
            ],
        );
        let labels = workbench_frame(&ctx, &mut editor, vec![]);
        assert_eq!(editor.document().unwrap().digest(), original);
        assert!(
            !labels.iter().any(|(text, _)| text == "0.03"),
            "a clean card must display the restored source value after Undo"
        );
        assert!(!crate::construction::has_draft(&editor));
        workbench_frame(
            &ctx,
            &mut editor,
            vec![
                key(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, true),
                key(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, false),
            ],
        );
        let labels = workbench_frame(&ctx, &mut editor, vec![]);
        assert!(labels.iter().any(|(text, _)| text == "0.03"));
        assert!(!crate::construction::has_draft(&editor));
    }

    #[test]
    fn expanded_joint_features_keep_title_and_actions_inside_the_workspace() {
        for size in [egui::vec2(1440., 900.), egui::vec2(1280., 720.)] {
            let (_directory, mut editor) = editor();
            let Definition::Assembly(c) = editor.document().unwrap().definition().clone() else {
                panic!()
            };
            let mut joint = c.joints[0].clone();
            joint.limits = Some([-1., 1.]);
            joint.actuation = Some(crate::source::Actuation {
                maximum_effort: 2.,
                maximum_speed: 20.,
                idle_w: 0.1,
                maximum_w: 20.,
                stall_loss_w: 0.,
                response: None,
                servo: None,
            });
            joint.encoder = Some(crate::source::Encoder {
                period_ns: 10_000_000,
                freshness_ns: 50_000_000,
                resolution: 0.001,
                power_w: 0.1,
                measurement: Default::default(),
            });
            joint.brake = Some(crate::source::Brake {
                damping: 0.01,
                maximum_effort: 1.,
            });
            editor.apply(&[Edit::ReplaceJoint(joint.clone())]).unwrap();
            crate::mechanism_edit::edit_joint(&mut editor, &joint.id);
            let ctx = egui::Context::default();
            crate::ui::install(&ctx);
            ctx.style_mut_of(ctx.theme(), |style| style.animation_time = 0.);
            let draw = |editor: &mut Editor, events| {
                let output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                        events,
                        focused: true,
                        ..Default::default()
                    },
                    |ui| crate::mechanism_edit::show(ui.ctx(), editor),
                );
                fn collect(
                    shape: &egui::Shape,
                    clip: egui::Rect,
                    text: &mut Vec<(String, egui::Rect, egui::Rect)>,
                ) {
                    match shape {
                        egui::Shape::Text(t) => text.push((
                            t.galley.job.text.clone(),
                            egui::Rect::from_min_size(t.pos, t.galley.size()),
                            clip,
                        )),
                        egui::Shape::Vec(shapes) => {
                            for shape in shapes {
                                collect(shape, clip, text);
                            }
                        }
                        _ => {}
                    }
                }
                let mut text = Vec::new();
                for shape in &output.shapes {
                    collect(&shape.shape, shape.clip_rect, &mut text);
                }
                output.drop_without_applying_deltas();
                text
            };
            draw(&mut editor, vec![]);
            draw(&mut editor, vec![]);
            let text = draw(&mut editor, vec![]);
            let body = text
                .iter()
                .find(|(label, _, _)| label == "Initial angle (°)")
                .unwrap()
                .2;
            let scroll = |at| {
                vec![
                    egui::Event::PointerMoved(at),
                    egui::Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Point,
                        phase: egui::TouchPhase::Move,
                        delta: egui::vec2(0., -10000.),
                        modifiers: egui::Modifiers::NONE,
                    },
                ]
            };
            draw(&mut editor, scroll(body.center()));
            draw(&mut editor, vec![]);
            let text = draw(&mut editor, vec![]);
            let at = text
                .iter()
                .find(|(label, _, _)| label == "Manage capabilities")
                .unwrap()
                .1
                .center();
            draw(
                &mut editor,
                vec![egui::Event::PointerMoved(at), pointer(at, true)],
            );
            draw(&mut editor, vec![pointer(at, false)]);
            let text = draw(&mut editor, vec![]);
            let (_, header, _) = text
                .iter()
                .find(|(label, _, _)| label == "Actuation")
                .expect("the section must be reached through actual scrolling");
            let at = header.center();
            draw(
                &mut editor,
                vec![egui::Event::PointerMoved(at), pointer(at, true)],
            );
            draw(&mut editor, vec![pointer(at, false)]);
            draw(&mut editor, scroll(body.center()));
            draw(&mut editor, vec![]);
            let text = draw(&mut editor, vec![]);
            assert!(
                text.iter()
                    .any(|(label, _, _)| label == "Extra power at stall (W)"),
                "the regression must exercise an expanded feature: {text:?}"
            );
            let clip = text
                .iter()
                .find(|(label, _, _)| label == "Rotational Joint")
                .unwrap()
                .2;
            let corner = clip.right_bottom() - egui::vec2(4., 4.);
            let end = corner + egui::vec2(0., size.y);
            draw(
                &mut editor,
                vec![egui::Event::PointerMoved(corner), pointer(corner, true)],
            );
            draw(&mut editor, vec![egui::Event::PointerMoved(end)]);
            draw(&mut editor, vec![pointer(end, false)]);
            draw(&mut editor, vec![]);
            let text = draw(&mut editor, vec![]);
            let viewport = egui::Rect::from_min_size(egui::Pos2::ZERO, size);
            let (_, rect, clip) = text
                .iter()
                .find(|(label, _, _)| label == "Done")
                .expect("The clean Joint editor keeps its Done action visible");
            assert!(
                viewport.contains_rect(*rect) && clip.contains_rect(*rect),
                "{size:?} Done: rect={rect:?}, clip={clip:?}"
            );
            let (_, title, _) = text
                .iter()
                .find(|(label, _, _)| label == "Rotational Joint")
                .unwrap();
            assert!(
                title.top() >= 96.,
                "a long task cannot displace its title over the document header: {title:?}"
            );
        }
    }

    #[test]
    fn recovered_numeric_draft_blocks_transform_and_changed_source_invalidates_old_target() {
        let (_directory, mut editor) = editor();
        let original = target(&editor, stamp(&editor).unwrap()).unwrap();
        let path = editor.active.clone().unwrap();
        editor
            .session
            .as_mut()
            .unwrap()
            .set_draft(
                &path,
                DraftKey {
                    object: Some(ObjectId::new("a").unwrap()),
                    field: "construction.position0@m".into(),
                },
                "0.1 +".into(),
            )
            .unwrap();
        let Definition::Assembly(c) = editor.document().unwrap().definition().clone() else {
            panic!()
        };
        crate::construction::open_solid(&mut editor, c.solids[0].clone());
        assert!(stamp(&editor).unwrap_err().contains("editor draft"));
        assert!(edits(&editor, &original, Pose::default()).is_err());
        crate::construction::cancel(&mut editor);
        editor
            .apply(&[Edit::Rename {
                id: ObjectId::new("a").unwrap(),
                label: "Changed source".into(),
            }])
            .unwrap();
        assert!(
            edits(&editor, &original, Pose::default())
                .unwrap_err()
                .contains("changed")
        );
    }

    #[test]
    fn owner_space_transform_preserves_nested_placement_and_private_source_boundary() {
        let directory = tempfile::tempdir().unwrap();
        let nested = directory.path().join("components/module");
        std::fs::create_dir_all(&nested).unwrap();
        std::fs::write(nested.join("system.xml"), COMPONENT).unwrap();
        std::fs::write(directory.path().join("scene.xml"),r#"<scene schema="1" uid="uid://fivcukrkfivcukrkfivcukrkfi"><include id="module" ownership="owned" path="components/module/system.xml" position="2 1 0" rotation="0 0 0.7071067811865475 0.7071067811865476" placement="free"/></scene>"#).unwrap();
        let mut editor =
            Editor::testing(DocumentSession::open(directory.path().join("scene.xml")).unwrap());
        let source_before = std::fs::read(nested.join("system.xml")).unwrap();
        let mut second = editor.document().unwrap().definition().children()[0].clone();
        second.id = InstanceId::new("second").unwrap();
        second.pose.position = [4., 1., 0.];
        second.placement = crate::source::Placement::Fixed(crate::source::Anchor {
            endpoint: crate::source::AnchorTarget::Primary,
            pose: Pose::default(),
        });
        editor.apply(&[Edit::AddInclude(second)]).unwrap();
        let scene_before = editor.document().unwrap();
        crate::construction::select(&mut editor, ObjectId::new("module").unwrap(), false);
        crate::construction::select(&mut editor, ObjectId::new("second").unwrap(), true);
        let placements = target(&editor, stamp(&editor).unwrap()).unwrap();
        let changes = edits(
            &editor,
            &placements,
            Pose {
                position: [0.3, 0., 0.],
                ..Default::default()
            },
        )
        .unwrap();
        editor.apply(&changes).unwrap();
        for (old, new) in scene_before
            .definition()
            .children()
            .iter()
            .zip(editor.document().unwrap().definition().children())
        {
            assert!((new.pose.position[0] - old.pose.position[0] - 0.3).abs() < 1e-10);
            assert_eq!(
                old.placement, new.placement,
                "Free/Fixed support is independent of authored placement"
            );
        }
        assert_eq!(
            std::fs::read(nested.join("system.xml")).unwrap(),
            source_before
        );
        editor.session.as_mut().unwrap().undo().unwrap();
        editor.refresh().unwrap();
        assert_eq!(editor.document().unwrap().digest(), scene_before.digest());
        let scene = editor.document().unwrap().digest();
        editor.enter(&InstanceId::new("module").unwrap()).unwrap();
        editor.select(ObjectId::new("a").unwrap());
        let target = target(&editor, stamp(&editor).unwrap()).unwrap();
        let delta = Pose {
            position: [0.125, 0., 0.],
            ..Default::default()
        };
        let changes = edits(&editor, &target, delta).unwrap();
        editor.apply(&changes).unwrap();
        let Definition::Assembly(c) = editor.document().unwrap().definition().clone() else {
            panic!()
        };
        assert!((c.solids[0].pose.position[0] - 0.125).abs() < 1e-10);
        editor.back();
        assert_eq!(
            editor.document().unwrap().digest(),
            scene,
            "nested edit does not rewrite parent placement"
        );
    }
}
