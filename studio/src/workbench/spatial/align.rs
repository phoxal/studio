//! Align authored origins or surface points without changing mechanical relationships.

mod plane;

use super::{
    Address, Editor, FrameControl, FrameManipulator, Graph, Pose, Stamp, axis, egui, mechanics,
    stamp, theme,
};
use crate::{
    source::{Definition, Edit, SourceDocument},
    ui::widgets,
};
use bevy::math::{DQuat, DVec3};
use phoxal::model::identity::{InstanceId, ObjectId};
use std::collections::{BTreeMap, BTreeSet};

const AXES: [&str; 3] = ["X", "Y", "Z"];
const POSITION_TOLERANCE_M: f64 = 1e-9;
pub(crate) const ROUTE: &str = "alignment-editor";

pub(super) struct Task {
    stamp: Stamp,
    mode: Mode,
    offset: f64,
    fields: crate::construction::Fields,
    review: Option<Review>,
    notice: Option<String>,
    manipulator: FrameManipulator,
    handle: Option<Pose>,
}

enum Mode {
    Origins { fixed: ObjectId, axis: usize },
    Plane(Box<plane::Selection>),
}

impl Mode {
    fn title(&self) -> &'static str {
        match self {
            Self::Origins { .. } => "Align Origins",
            Self::Plane(_) => "Align to Plane",
        }
    }

    fn is_plane(&self) -> bool {
        matches!(self, Self::Plane(_))
    }
}

struct Review {
    graph: Graph,
    movement: Movement,
}

struct Movement {
    edits: Vec<Edit>,
    moved: BTreeSet<Address>,
    direction: DVec3,
    reference: DVec3,
}

type AlignmentPoint<'a> = (&'a ObjectId, &'a Address, DVec3);

pub(crate) struct SurfaceWitness<T> {
    pub(crate) body: Address,
    pub(crate) id: ObjectId,
    pub(crate) value: T,
}

struct Alignment<'a> {
    fixed: AlignmentPoint<'a>,
    moving: Vec<AlignmentPoint<'a>>,
    direction: DVec3,
}

impl Task {
    fn current(&self, editor: &Editor) -> bool {
        available(editor, self.mode.is_plane())
            && stamp(editor).is_ok_and(|stamp| stamp == self.stamp)
    }

    fn picking(&self) -> bool {
        matches!(&self.mode, Mode::Plane(selection) if !selection.ready(&self.stamp))
    }

    pub(super) fn graph(&self) -> Option<&Graph> {
        self.review.as_ref().map(|review| &review.graph)
    }

    pub(super) fn highlighted(&self, address: &Address) -> bool {
        self.review
            .as_ref()
            .is_some_and(|review| review.movement.moved.contains(address))
    }

    fn preview(&mut self, editor: &Editor) -> Result<(), String> {
        let movement = plan(editor, &self.stamp, &self.mode, self.offset)?;
        self.handle = Some(Pose {
            position: (movement.reference + movement.direction * self.offset).to_array(),
            rotation: DQuat::from_rotation_arc(DVec3::Z, movement.direction).to_array(),
        });
        if movement.edits.is_empty() {
            self.notice = Some("The selected points already align at this offset.".into());
        } else {
            self.review = Some(Review {
                graph: super::preview(editor, &movement.edits)?,
                movement,
            });
        }
        Ok(())
    }
}

pub(super) fn available(editor: &Editor, plane: bool) -> bool {
    (plane || !editor.construction.additional.is_empty())
        && crate::workbench::activity::design_active(editor)
        && editor.editable()
        && !editor.has_active_editor_draft()
        && editor.construction.placing.is_none()
        && !super::connecting(editor)
        && !crate::viewport::runtime(editor)
        && editor.document().is_some_and(|doc| {
            doc.kind().is_assembly()
                && editor
                    .selected()
                    .is_some_and(|id| super::selected_pose(doc.definition(), id).is_some())
        })
        && editor.graph.is_some()
}

pub(super) fn begin(editor: &mut Editor, plane: bool) {
    if !available(editor, plane) {
        return;
    }
    match stamp(editor) {
        Ok(stamp) => {
            super::cancel(editor);
            crate::viewport::measurement::cancel(editor);
            crate::construction::cancel(editor);
            crate::mechanism_edit::cancel(editor);
            crate::assembly_ui::cancel(editor);
            crate::integration_ui::cancel(editor);
            let mode = if plane {
                Mode::Plane(Default::default())
            } else {
                Mode::Origins {
                    fixed: stamp.selection.clone(),
                    axis: 0,
                }
            };
            editor.spatial.alignment = Some(Task {
                stamp,
                mode,
                offset: 0.,
                fields: Default::default(),
                review: None,
                notice: None,
                manipulator: FrameManipulator::default(),
                handle: None,
            });
        }
        Err(error) => editor.fail(error),
    }
}

pub(in crate::workbench) fn picking(editor: &Editor) -> bool {
    editor.spatial.alignment.as_ref().is_some_and(Task::picking)
}

pub(in crate::workbench) fn active(editor: &Editor) -> bool {
    editor.spatial.alignment.is_some()
}

pub(in crate::workbench) fn poll(editor: &mut Editor) {
    if let Some(task) = &mut editor.spatial.alignment
        && let Mode::Plane(selection) = &mut task.mode
    {
        selection.poll();
    }
}

pub(in crate::workbench) fn properties_route(editor: &Editor) -> Option<&'static str> {
    editor
        .spatial
        .alignment
        .as_ref()
        .filter(|task| !task.picking())
        .map(|_| ROUTE)
}

pub(in crate::workbench) fn frame(editor: &mut Editor, previous_canvas: egui::Rect) {
    if editor.canvas.is_positive()
        && previous_canvas.width() > editor.canvas.width() + 1.
        && let Some(task) = &editor.spatial.alignment
        && let Mode::Plane(selection) = &task.mode
        && selection.ready(&task.stamp)
    {
        let parts = std::iter::once(selection.fixed().body.clone())
            .chain(selection.points().iter().map(|point| point.body.clone()))
            .collect();
        crate::viewport::fit_bodies(editor, parts);
    }
}

pub(in crate::workbench) fn toolbar(ui: &mut egui::Ui, editor: &mut Editor) -> bool {
    if !picking(editor) {
        return false;
    }
    let task = editor.spatial.alignment.take().unwrap();
    if !task.current(editor) {
        editor.fail("Source or selection changed. Reopen Align to Plane.".into());
        return false;
    }
    let Mode::Plane(selection) = &task.mode else {
        unreachable!("only plane alignment uses viewport picking");
    };
    if !selection.toolbar(ui, editor, &task.stamp) {
        editor.spatial.alignment = Some(task);
    }
    true
}

pub(in crate::workbench) fn indicators(ui: &egui::Ui, editor: &Editor) {
    if let Some(task) = &editor.spatial.alignment
        && let Mode::Plane(selection) = &task.mode
    {
        selection.indicators(ui, editor, task.graph());
    }
}

pub(crate) fn hovered_boundary(editor: &Editor) -> &[Vec<[f64; 3]>] {
    let Some(task) = &editor.spatial.alignment else {
        return &[];
    };
    match &task.mode {
        Mode::Plane(selection) if task.picking() => selection.hovered_boundary(),
        _ => &[],
    }
}

pub(in crate::workbench) fn input(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    response: &egui::Response,
    allowed: bool,
) -> bool {
    let Some(mut task) = editor.spatial.alignment.take() else {
        return false;
    };
    let ctx = ui.ctx();
    let click = allowed && response.clicked() && !crate::ui::click_modifiers(ctx, response).alt;
    let mut consumed = false;
    if task.picking()
        && (!click || task.current(editor))
        && let Mode::Plane(selection) = &mut task.mode
    {
        if click && let Some(pointer) = response.interact_pointer_pos() {
            selection.pick(editor, &task.stamp, pointer);
            ctx.request_repaint();
        } else {
            let hover = allowed && !response.dragged() && !ctx.input(|input| input.modifiers.alt);
            let pointer = hover.then(|| response.hover_pos()).flatten();
            selection.hover(ui, editor, &task.stamp, pointer);
        }
    } else if let Some(handle) = task.handle {
        let (changed, owns) = task.manipulator.show(
            ui,
            editor,
            handle,
            FrameControl::Slide,
            allowed && task.current(editor) && task.fields.all_valid(),
        );
        consumed = owns;
        if let Some(pose) = changed {
            let direction = DQuat::from_array(handle.rotation) * DVec3::Z;
            task.offset += direction
                .dot(DVec3::from_array(pose.position) - DVec3::from_array(handle.position));
            task.fields = Default::default();
            task.review = None;
            task.notice = None;
            if let Err(error) = task.preview(editor) {
                task.notice = Some(error);
                task.handle = Some(pose);
            }
            editor.revision = editor.revision.wrapping_add(1);
            ui.ctx().request_repaint();
        }
    }
    editor.spatial.alignment = Some(task);
    consumed
}

pub(super) fn show(ctx: &egui::Context, editor: &mut Editor, mut task: Task) {
    if task.picking() {
        if task.current(editor) {
            editor.spatial.alignment = Some(task);
        } else {
            editor.fail("Source or selection changed. Reopen Align to Plane.".into());
        }
        return;
    }
    let current = task.current(editor);
    let mut preview_changed = false;
    if !current {
        preview_changed = task.review.take().is_some();
        task.handle = None;
        task.notice = Some(format!(
            "Source or selection changed. Reopen {}.",
            task.mode.title()
        ));
    }
    let mut open = true;
    let mut actions = widgets::dialog::FooterResponse::default();
    let mut repeat = false;
    let (unit, factor) = crate::construction::length_display(editor);
    let id = egui::Id::new((task.mode.title(), &task.stamp.source, &task.stamp.scope));
    widgets::dialog::object_editor(ctx, task.mode.title())
        .route(ROUTE)
        .id(id)
        .open(&mut open)
        .show(ctx, |ui| {
            widgets::dialog::body(ui, "align-fields", |ui| {
                let before_offset = task.offset;
                let mut inputs_changed = false;
                ui.add_enabled_ui(current, |ui| {
                    match &mut task.mode {
                        Mode::Origins { fixed, axis } => {
                            inputs_changed = origin_fields(ui, editor, &task.stamp, fixed, axis);
                        }
                        Mode::Plane(selection) => {
                            let fixed = &selection.fixed().id;
                            ui.weak("Fixed plane");
                            ui.strong(part_label(editor, fixed))
                                .on_hover_text(fixed.as_str());
                            ui.add_space(theme::GAP);
                        }
                    }
                    task.fields.valid = true;
                    task.offset = task.fields.number_with_spec(
                        ui,
                        "align.offset",
                        "Offset",
                        task.offset,
                        (unit, factor),
                        |spec| {
                            if spec.unit == "m" {
                                spec.step = 0.001;
                            }
                        },
                    );
                    if task.mode.is_plane() {
                        ui.weak("Positive offset follows the face normal.");
                        repeat = widgets::action(
                            ui,
                            "Pick References Again…",
                            widgets::Action::Ordinary,
                            true,
                        )
                        .clicked();
                    }
                });
                if inputs_changed || task.offset != before_offset || !task.fields.all_valid() {
                    preview_changed |= task.review.take().is_some();
                    task.handle = None;
                    task.manipulator = FrameManipulator::default();
                    if current {
                        task.notice = None;
                    }
                }
                if let Some(review) = &task.review {
                    show_movement(ui, editor, &review.movement, task.mode.is_plane());
                }
                if task.handle.is_some() {
                    ui.weak("Drag the viewport arrow to adjust the offset.");
                    ui.weak(
                        "Applying the alignment moves the parts and preserves their connections.",
                    );
                }
                if let Some(notice) = &task.notice {
                    ui.colored_label(theme::SECONDARY.color(), notice);
                }
            });
            actions = widgets::dialog::Footer {
                accept: if task.review.is_some() {
                    "Apply Alignment"
                } else {
                    "Preview Alignment"
                },
                enabled: current && task.fields.all_valid() && widgets::numeric::form_valid(ctx),
                dismiss: "Cancel",
                remove: None,
            }
            .show(ui);
        });
    if !open || actions.dismiss {
        editor.revision = editor.revision.wrapping_add(1);
        return;
    }
    if repeat {
        task.mode = Mode::Plane(Default::default());
        task.review = None;
        task.handle = None;
        task.manipulator = FrameManipulator::default();
        task.notice = None;
        editor.spatial.alignment = Some(task);
        editor.revision = editor.revision.wrapping_add(1);
        return;
    }
    if actions.accept && current {
        if let Some(review) = task.review.take() {
            match editor.apply(&review.movement.edits) {
                Ok(()) => {
                    crate::construction::refresh_clean(editor);
                    return;
                }
                Err(error) => {
                    task.notice = Some(error);
                    preview_changed = true;
                }
            }
        } else {
            task.notice = None;
            if let Err(error) = task.preview(editor) {
                task.notice = Some(error);
            }
            preview_changed |= task.review.is_some();
        }
    }
    editor.spatial.alignment = Some(task);
    if preview_changed {
        editor.revision = editor.revision.wrapping_add(1);
    }
}

fn selected(stamp: &Stamp) -> impl Iterator<Item = &ObjectId> {
    std::iter::once(&stamp.selection).chain(&stamp.additional)
}

fn part_label(editor: &Editor, id: &ObjectId) -> String {
    editor
        .document()
        .map_or_else(|| id.to_string(), |doc| doc.object_name(id))
}

fn name(editor: &Editor, id: &ObjectId) -> String {
    let name = part_label(editor, id);
    if name == id.as_str() {
        name
    } else {
        format!("{name} ({id})")
    }
}

fn show_movement(ui: &mut egui::Ui, editor: &Editor, movement: &Movement, plane: bool) {
    let Some(document) = editor.document() else {
        return;
    };
    ui.add_space(theme::GAP);
    ui.strong(if plane {
        "Movement along the face normal"
    } else {
        "Movement along the axis"
    });
    for edit in &movement.edits {
        if let Edit::SetPose { id, pose } = edit
            && let Some(before) = super::selected_pose(document.definition(), id)
        {
            let displacement =
                DVec3::from_array(pose.position) - DVec3::from_array(before.position);
            let distance = movement.direction.dot(displacement);
            let length = crate::ui::quantity::display_length(ui.ctx(), distance);
            let positive = if distance > 0. { "+" } else { "" };
            widgets::inspector::readout(
                ui,
                &part_label(editor, id),
                &format!("{positive}{length}"),
                "",
            )
            .on_hover_text(id.as_str());
        }
    }
}

fn origin_fields(
    ui: &mut egui::Ui,
    editor: &Editor,
    stamp: &Stamp,
    fixed: &mut ObjectId,
    axis: &mut usize,
) -> bool {
    let before = (fixed.clone(), *axis);
    widgets::form::stacked_choice(
        ui,
        "align-reference",
        "Fixed reference",
        &name(editor, fixed),
        |ui| {
            for id in selected(stamp) {
                widgets::form::menu_choice(ui, fixed, id.clone(), &name(editor, id));
            }
        },
    );
    ui.horizontal(|ui| {
        ui.label("Axis in this definition");
        for (index, label) in AXES.into_iter().enumerate() {
            ui.selectable_value(axis, index, label);
        }
    });
    fixed != &before.0 || *axis != before.1
}

fn plan(editor: &Editor, selection: &Stamp, mode: &Mode, offset: f64) -> Result<Movement, String> {
    let document = editor.document().ok_or("No authored definition.")?;
    let graph = editor
        .graph
        .as_ref()
        .ok_or("Resolve the mechanical assembly first.")?;
    let scope = &selection.scope;
    let base = alignment_frame(graph, scope, offset)?;
    match mode {
        Mode::Origins { fixed, axis: index } => {
            let alignment = origin_alignment(
                graph,
                document.definition(),
                scope,
                base,
                fixed,
                selected(selection).filter(|id| *id != fixed),
                axis(*index),
            )?;
            alignment_edits(graph, &document, scope, base, alignment, offset)
        }
        Mode::Plane(picked) => plane_movement(
            graph,
            &document,
            scope,
            base,
            picked.fixed(),
            picked.points(),
            offset,
        ),
    }
}

/// Align evaluated surface witnesses in the active assembly frame.
pub(crate) fn align_surface_points(
    graph: &Graph,
    owner: &SourceDocument,
    fixed: &SurfaceWitness<Pose>,
    moving: &[SurfaceWitness<[f64; 3]>],
    offset_m: f64,
) -> Result<Vec<Edit>, String> {
    let base = alignment_frame(graph, &[], offset_m)?;
    plane_movement(graph, owner, &[], base, fixed, moving, offset_m).map(|movement| movement.edits)
}

fn plane_movement(
    graph: &Graph,
    owner: &SourceDocument,
    scope: &[InstanceId],
    base: Pose,
    fixed: &SurfaceWitness<Pose>,
    moving: &[SurfaceWitness<[f64; 3]>],
    offset: f64,
) -> Result<Movement, String> {
    let alignment = Alignment {
        fixed: (
            &fixed.id,
            &fixed.body,
            DVec3::from_array(fixed.value.position),
        ),
        moving: moving
            .iter()
            .map(|point| (&point.id, &point.body, DVec3::from_array(point.value)))
            .collect(),
        direction: DQuat::from_array(fixed.value.rotation) * DVec3::Z,
    };
    alignment_edits(graph, owner, scope, base, alignment, offset)
}

/// Align named direct Component occurrence origins along an axis of the containing assembly.
pub(crate) fn align_component_origins(
    graph: &Graph,
    owner: &SourceDocument,
    scope: &[InstanceId],
    fixed: &InstanceId,
    moving: &[InstanceId],
    axis_index: usize,
    offset_m: f64,
) -> Result<Vec<Edit>, String> {
    let definition = owner.definition();
    if !owner.kind().is_assembly() {
        return Err("Aligning Components requires their containing assembly.".into());
    }
    if axis_index >= AXES.len() {
        return Err("Choose X, Y or Z for the alignment axis.".into());
    }
    let mut selected = BTreeSet::from([fixed]);
    if moving.is_empty() || !moving.iter().all(|id| selected.insert(id)) {
        return Err(
            "Choose a fixed occurrence and at least one distinct moving occurrence.".into(),
        );
    }
    let direct = |id: &InstanceId| {
        if !definition.children().iter().any(|child| &child.id == id) {
            return Err(format!("No direct Component occurrence '{id}'."));
        }
        ObjectId::new(id.as_str()).map_err(|error| error.to_string())
    };
    let fixed = direct(fixed)?;
    let moving = moving.iter().map(direct).collect::<Result<Vec<_>, _>>()?;
    let base = alignment_frame(graph, scope, offset_m)?;
    let alignment = origin_alignment(
        graph,
        definition,
        scope,
        base,
        &fixed,
        &moving,
        axis(axis_index),
    )?;
    alignment_edits(graph, owner, scope, base, alignment, offset_m).map(|movement| movement.edits)
}

fn alignment_frame(graph: &Graph, scope: &[InstanceId], offset: f64) -> Result<Pose, String> {
    let base = *graph
        .placements
        .get(scope)
        .ok_or("The active coordinate frame is unresolved.")?;
    if !offset.is_finite() {
        return Err("Enter a finite alignment offset.".into());
    }
    Ok(base)
}

fn origin_alignment<'a>(
    graph: &'a Graph,
    definition: &Definition,
    scope: &[InstanceId],
    base: Pose,
    fixed: &'a ObjectId,
    moving: impl IntoIterator<Item = &'a ObjectId>,
    direction: DVec3,
) -> Result<Alignment<'a>, String> {
    let origin = |id: &'a ObjectId| {
        pick_origin(graph, definition, scope, id).map(|(body, pose)| {
            (
                id,
                body,
                DVec3::from_array(mechanics::relative(base, pose).position),
            )
        })
    };
    Ok(Alignment {
        fixed: origin(fixed)?,
        moving: moving.into_iter().map(origin).collect::<Result<_, _>>()?,
        direction,
    })
}

fn alignment_edits(
    graph: &Graph,
    document: &SourceDocument,
    scope: &[InstanceId],
    base: Pose,
    alignment: Alignment<'_>,
    offset: f64,
) -> Result<Movement, String> {
    let definition = document.definition();
    let (fixed, fixed_body, reference) = alignment.fixed;
    let direction = alignment.direction;
    let groups = movement_groups(graph, definition, scope);
    let group_for = |body: &Address| {
        groups
            .iter()
            .position(|group| group.contains(body))
            .ok_or("The selected point has no mechanical group.")
    };
    let fixed_group = group_for(fixed_body)?;
    let mut translations = BTreeMap::new();
    for (moving, body, position) in alignment.moving {
        let group = group_for(body)?;
        let amount = offset + direction.dot(reference - position);
        if !amount.is_finite() {
            return Err("The alignment would move a placement out of range.".into());
        }
        if group == fixed_group && amount.abs() > POSITION_TOLERANCE_M {
            return Err(format!(
                "{} is connected to the fixed reference {}. Use a different reference or edit the connection first.",
                document.object_name(moving),
                document.object_name(fixed)
            ));
        }
        if let Some((previous, first)) = translations.get(&group) {
            if f64::abs(amount - previous) > POSITION_TOLERANCE_M {
                return Err(format!(
                    "{} and {} are connected and need different movements. Choose one reference from their group.",
                    document.object_name(first),
                    document.object_name(moving)
                ));
            }
        } else {
            translations.insert(group, (amount, moving.clone()));
        }
    }
    let world_axis = DQuat::from_array(base.rotation) * direction;
    let mut edits = Vec::new();
    let mut moved = BTreeSet::new();
    for (group, (amount, _)) in translations {
        if amount.abs() <= POSITION_TOLERANCE_M {
            continue;
        }
        let delta = Pose {
            position: (world_axis * amount).to_array(),
            ..Pose::default()
        };
        edits.extend(crate::mechanism_edit::group_edits(
            graph,
            definition,
            scope,
            &groups[group],
            delta,
        )?);
        moved.extend(groups[group].iter().cloned());
    }
    Ok(Movement {
        edits,
        moved,
        direction,
        reference,
    })
}

fn movement_groups(
    graph: &Graph,
    definition: &Definition,
    scope: &[InstanceId],
) -> Vec<BTreeSet<Address>> {
    let mut groups = graph.groups(&graph.bodies.keys().cloned().collect());
    for child in definition.children() {
        // A direct occurrence has one authored placement, including disconnected bodies in its package.
        let child_scope = crate::assembly::child_scope(scope, &child.id);
        let mut combined = BTreeSet::new();
        groups.retain(|group| {
            if group
                .iter()
                .any(|body| body.scope.starts_with(&child_scope))
            {
                combined.extend(group.iter().cloned());
                false
            } else {
                true
            }
        });
        if !combined.is_empty() {
            groups.push(combined);
        }
    }
    groups
}

fn pick_origin<'a>(
    graph: &'a Graph,
    definition: &Definition,
    scope: &[InstanceId],
    id: &ObjectId,
) -> Result<(&'a Address, Pose), String> {
    if let Some(child) = definition
        .children()
        .iter()
        .find(|child| child.id.as_str() == id.as_str())
    {
        let child_scope = crate::assembly::child_scope(scope, &child.id);
        if let Some(body) = graph
            .bodies
            .keys()
            .find(|address| address.scope.starts_with(&child_scope))
            && let Some(pose) = graph.placements.get(&child_scope)
        {
            return Ok((body, *pose));
        }
    } else if let Some((address, body)) = graph.bodies.get_key_value(&Address {
        scope: scope.to_vec(),
        object: id.clone(),
    }) {
        return Ok((address, body.pose));
    }
    Err(format!(
        "{id} has no resolved physical origin in this definition."
    ))
}
