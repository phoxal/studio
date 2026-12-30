//! Direct manipulation and the precision handles share one authoring transaction.
use super::*;

pub(super) enum Track {
    Axis(f64),
    Plane(DVec3),
    Arc(DVec3),
    Slide { last: DVec3, edge: Option<DVec3> },
    Lift { y: f32, scale: f64 },
    Turn(f32),
}

impl Drag {
    pub(super) fn direct(&self) -> bool {
        matches!(
            self.track,
            Track::Slide { .. } | Track::Lift { .. } | Track::Turn(_)
        )
    }

    pub(super) fn handle(
        editor: &Editor,
        target: Arc<Target>,
        pivot: DVec3,
        index: usize,
        frame: DQuat,
        position: egui::Pos2,
        staged: Pose,
    ) -> Option<Self> {
        let (origin, direction) = ray(editor, position);
        let normal = frame * axis(index % 3);
        let track = match index {
            0..3 => Track::Axis(parameter(origin, direction, pivot, normal)?),
            3..6 => Track::Plane(plane_point(origin, direction, pivot, normal)?),
            _ => Track::Arc(rotation_direction(
                editor,
                position,
                pivot,
                normal,
                gizmo_radius(editor, pivot),
            )?),
        };
        Some(Self::new(target, pivot, index, track, frame, staged))
    }

    fn new(
        target: Arc<Target>,
        pivot: DVec3,
        index: usize,
        track: Track,
        frame: DQuat,
        delta: Pose,
    ) -> Self {
        Self {
            target,
            pivot,
            axis: index,
            track,
            frame,
            amount: 0.,
            translation: DVec3::ZERO,
            delta,
            edits: Vec::new(),
        }
    }

    pub(super) fn advance(
        &mut self,
        editor: &Editor,
        position: egui::Pos2,
        normal: DVec3,
        fine: f64,
    ) {
        let (origin, direction) = ray(editor, position);
        match &mut self.track {
            Track::Axis(last) => {
                if let Some(value) = parameter(origin, direction, self.pivot, normal) {
                    self.amount += (value - *last) * fine;
                    *last = value;
                    self.translation = normal * self.amount;
                }
            }
            Track::Plane(last) => {
                if let Some(value) = plane_point(origin, direction, self.pivot, normal) {
                    self.translation += (value - *last) * fine;
                    *last = value;
                }
            }
            Track::Arc(last) => {
                if let Some(value) = rotation_direction(
                    editor,
                    position,
                    self.pivot,
                    normal,
                    gizmo_radius(editor, self.pivot),
                ) {
                    self.amount += normal.dot(last.cross(value)).atan2(last.dot(value)) * fine;
                    *last = value;
                }
            }
            Track::Slide { last, edge } => {
                // Pick the plane through the grabbed surface. In an edge-on view
                // only movement along the visible edge can be determined.
                let next = if let Some(tangent) = *edge {
                    parameter(origin, direction, *last, tangent).map(|d| *last + tangent * d)
                } else if direction.dot(normal).abs() >= 0.045 {
                    plane_point(origin, direction, *last, normal)
                } else {
                    None
                };
                if let Some(value) = next {
                    let step = value - *last;
                    self.translation += (step - step.dot(normal) * normal) * fine;
                    *last = value;
                }
            }
            Track::Lift { y, scale } => {
                self.translation += normal * f64::from(*y - position.y) * *scale * fine;
                *y = position.y;
            }
            Track::Turn(x) => {
                self.amount += f64::from(position.x - *x).to_radians() * fine;
                *x = position.x;
            }
        }
    }
}

pub(in crate::workbench) fn enabled(editor: &Editor) -> bool {
    editor.spatial.tool == Tool::Direct
        && editor.editable()
        && !editor.edit_in_progress_except_occurrence_inspection()
        && !editor.viewport_command_active()
        && !crate::viewport::runtime(editor)
        && super::super::viewport_tools::authoring(editor)
        && !super::super::viewport_tools::task_active(editor)
        && !crate::ui::modal::blocks_owner(editor)
        && editor.error.is_none()
        && editor.recovery.is_none()
}

/// Only a placement attachment has a freely adjustable child. Explicit joints
/// and precision connections keep their existing connected-group behavior.
pub(in crate::workbench) fn mounted(editor: &Editor, id: &ObjectId) -> bool {
    editor.construction.additional.is_empty()
        && editor.document().is_some_and(|doc| {
            doc.definition().attachments().iter().any(|a| {
                a.method == crate::source::AttachmentMethod::Placement
                    && a.b
                        .child()
                        .is_some_and(|child| child.as_str() == id.as_str())
            })
        })
}

pub(in crate::workbench) enum Gesture {
    Slide([f64; 3]),
    Lift,
    Turn,
}

pub(in crate::workbench) fn start(editor: &mut Editor, position: egui::Pos2, gesture: Gesture) {
    let plane = crate::assembly_ui::placement_slide(editor);
    if plane.is_none() {
        if !enabled(editor) {
            return;
        }
        super::super::object_editor::keep_on_canvas(editor);
    }
    let target = match stamp(editor).and_then(|s| target(editor, s)) {
        Ok(target) => Arc::new(target),
        Err(error) => {
            editor.fail(error);
            return;
        }
    };
    let attached =
        matches!(&target.owner, Owner::Assembly(_)) && mounted(editor, &target.stamp.selection);
    let frame = plane.unwrap_or(if attached {
        target.orientation
    } else {
        DQuat::IDENTITY
    });
    let pivot = if attached {
        DVec3::from_array(target.initial_pose.position)
    } else {
        target.pivot
    };
    let (index, track) = match gesture {
        Gesture::Slide(point) => {
            // Slide on the fitted face, or parallel to the floor in free space.
            // In a side elevation of a free part use the visible plane.
            let (_, ray) = ray(editor, position);
            let local = frame.inverse() * ray;
            let edge_on = local.z.abs() < 0.18;
            let constrained = attached || plane.is_some();
            let normal = if edge_on && !constrained {
                usize::from(local.y.abs() > local.x.abs())
            } else {
                2
            };
            let edge = (edge_on && constrained).then(|| (frame * DVec3::Z).cross(ray).normalize());
            (
                normal + 3,
                Track::Slide {
                    last: DVec3::from_array(point),
                    edge,
                },
            )
        }
        Gesture::Lift => (
            2,
            Track::Lift {
                y: position.y,
                scale: gizmo_radius(editor, pivot) / f64::from(HANDLE_PIXELS),
            },
        ),
        Gesture::Turn => (8, Track::Turn(position.x)),
    };
    editor.spatial.cached = Some((target.stamp.clone(), Ok(target.clone())));
    editor.spatial.drag = Some(Drag::new(
        target,
        pivot,
        index,
        track,
        frame,
        Pose::default(),
    ));
    editor.spatial.message = None;
}

/// Decide once at the original press. A camera gesture may cross a body without
/// picking it up, even after a long stationary press.
#[derive(Clone)]
enum Primary {
    Camera,
    Slide(ObjectId, [f64; 3]),
    Preview(ObjectId, [f64; 3]),
}

pub(in crate::workbench) fn primary(
    editor: &mut Editor,
    response: &egui::Response,
    allowed: bool,
) -> bool {
    let ctx = &response.ctx;
    let key = response.id.with("canvas-press");
    let (fresh, origin, ok) = ctx.input(|i| {
        (
            i.pointer.primary_pressed(),
            i.pointer.press_origin(),
            i.focused
                && i.pointer.primary_down()
                && !i.modifiers.alt
                && !i.key_pressed(egui::Key::Escape)
                && !i.pointer.secondary_down()
                && !i.pointer.middle_down()
                && !i
                    .events
                    .iter()
                    .any(|e| matches!(e, egui::Event::PointerGone)),
        )
    });
    let mut gesture = ctx.data_mut(|d| d.remove_temp::<Option<Primary>>(key).flatten());
    if !ok || !allowed || ctx.text_edit_focused() || editor.run.grab_tool || super::dragging(editor)
    {
        return false;
    }
    let Some(origin) = origin else { return false };
    if fresh {
        let placing = crate::assembly_ui::placement_slide(editor).is_some();
        if !response.is_pointer_button_down_on()
            || !editor.canvas.contains(origin)
            || !(enabled(editor) || placing || crate::viewport::runtime(editor))
        {
            return false;
        }
        gesture = match crate::viewport::surface(editor, origin) {
            None => Some(Primary::Camera),
            Some(hit)
                if placing
                    && crate::assembly_ui::placement_child(editor)
                        .is_some_and(|child| child.as_str() == hit.id.as_str()) =>
            {
                Some(Primary::Preview(hit.id, hit.position))
            }
            Some(hit) if enabled(editor) => Some(Primary::Slide(hit.id, hit.position)),
            _ => None,
        };
    }
    let Some(gesture) = gesture else { return false };
    let threshold = ctx.options(|o| o.input_options.max_click_dist);
    if !response.dragged_by(egui::PointerButton::Primary)
        || !response
            .interact_pointer_pos()
            .is_some_and(|p| origin.distance(p) > threshold)
    {
        ctx.data_mut(|d| d.insert_temp(key, Some(gesture)));
        return false;
    }
    match gesture {
        Primary::Preview(id, point)
            if crate::assembly_ui::placement_slide(editor).is_some()
                && crate::assembly_ui::placement_child(editor)
                    .is_some_and(|child| child.as_str() == id.as_str()) =>
        {
            start(editor, origin, Gesture::Slide(point));
            false
        }
        Primary::Slide(id, point) if enabled(editor) => {
            if !crate::construction::selected(editor, &id) {
                crate::construction::select(editor, id, false);
            }
            start(editor, origin, Gesture::Slide(point));
            false
        }
        Primary::Camera => {
            super::super::navigation::drag_blank(editor, response);
            ctx.data_mut(|d| d.insert_temp(key, Some(gesture)));
            true
        }
        _ => false,
    }
}
