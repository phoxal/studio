//! Direct primitive placement on the construction plane or a visible Solid face.

use super::{DQuat, DVec3, Editor, Geometry, Pose, Solid, egui, theme, widgets};
use crate::source::{CadBase, CadGeometry, Collider};
use crate::{camera, viewport, workbench::spatial};

const MIN_LENGTH: f64 = 1e-6;
const MAX_LENGTH: f64 = 1e3;

#[derive(Clone, Copy)]
struct Anchor {
    point: DVec3,
    normal: DVec3,
    snapped: bool,
}

#[derive(Clone, Copy)]
enum Kind {
    Box,
    Sphere,
    Cylinder,
}

pub(super) struct Task {
    kind: Kind,
    anchor: Option<Anchor>,
    fields: [String; 3],
    focused_dimension: Option<usize>,
    preferred_dimension: usize,
    handles: [super::cad_canvas::Drag; 3],
}

impl Task {
    pub(super) fn new(geometry: &Geometry) -> Option<Self> {
        let kind = match geometry {
            Geometry::Box(_) => Kind::Box,
            Geometry::Sphere(_) => Kind::Sphere,
            Geometry::Cylinder { .. } => Kind::Cylinder,
            _ => return None,
        };
        Some(Self {
            kind,
            anchor: None,
            fields: Default::default(),
            focused_dimension: None,
            preferred_dimension: 0,
            handles: Default::default(),
        })
    }

    pub(super) fn prompt(&self) -> &'static str {
        if self.anchor.is_some() {
            "Drag a handle · Tab for exact input · Return to create"
        } else {
            "Pick a face or plane point · Esc to cancel"
        }
    }
}

impl Kind {
    fn maximum(self, index: usize) -> f64 {
        if matches!(self, Self::Cylinder) && index == 0 {
            MAX_LENGTH / 2.
        } else {
            MAX_LENGTH
        }
    }

    fn labels(self) -> &'static [&'static str] {
        match self {
            Self::Box => &["Width", "Depth", "Height"],
            Self::Sphere => &["Radius"],
            Self::Cylinder => &["Radius", "Length"],
        }
    }

    fn create_label(self) -> &'static str {
        match self {
            Self::Box => "Create Box",
            Self::Sphere => "Create Sphere",
            Self::Cylinder => "Create Cylinder",
        }
    }

    fn dimensions(self, geometry: &Geometry) -> Option<[f64; 3]> {
        match (self, geometry) {
            (Self::Box, Geometry::Box(size)) => Some(*size),
            (Self::Sphere, Geometry::Sphere(radius)) => Some([*radius, 0., 0.]),
            (Self::Cylinder, Geometry::Cylinder { radius, length }) => Some([*radius, *length, 0.]),
            _ => None,
        }
    }

    fn position(self, solid: &mut Solid, anchor: Anchor, values: [f64; 3]) {
        let [first, second, third] = values;
        let (geometry, height) = match self {
            Self::Box => (Geometry::Box(values), third),
            Self::Sphere => (Geometry::Sphere(first), first * 2.),
            Self::Cylinder => (
                Geometry::Cylinder {
                    radius: first,
                    length: second,
                },
                second,
            ),
        };
        solid.geometry = geometry;
        solid.pose = Pose {
            position: (anchor.point + anchor.normal * height * 0.5).to_array(),
            rotation: DQuat::from_rotation_arc(DVec3::Z, anchor.normal).to_array(),
        };
    }

    fn controls(
        self,
        editor: &Editor,
        solid: &Solid,
        anchor: Anchor,
        dimensions: [f64; 3],
    ) -> [(DVec3, DVec3); 3] {
        let frame = DQuat::from_array(solid.pose.rotation);
        let [radius, length, height] = dimensions;
        let axis = anchor.normal;
        match self {
            Self::Box => {
                let top = anchor.point + axis * height;
                [
                    (top, frame * DVec3::X * 0.5),
                    (top, frame * DVec3::Y * 0.5),
                    (anchor.point, axis),
                ]
            }
            Self::Cylinder => {
                let top = anchor.point + axis * length;
                let radial = screen_right(editor, top, radius, frame, &[DVec3::X, DVec3::Y])
                    .unwrap_or(frame * DVec3::X);
                [(top, radial), (anchor.point, axis), Default::default()]
            }
            Self::Sphere => {
                let center = anchor.point + axis * radius;
                let radial = screen_right(
                    editor,
                    center,
                    radius,
                    frame,
                    &[DVec3::X, DVec3::Y, DVec3::Z],
                )
                .unwrap_or(frame * DVec3::X);
                [(center, radial), Default::default(), Default::default()]
            }
        }
    }
}

fn screen_right(
    editor: &Editor,
    center: DVec3,
    radius: f64,
    frame: DQuat,
    axes: &[DVec3],
) -> Option<DVec3> {
    axes.iter()
        .flat_map(|axis| [frame * *axis, frame * -*axis])
        .filter_map(|axis| Some((axis, spatial::project(editor, center + radius * axis)?)))
        .max_by(|(_, a), (_, b)| a.x.total_cmp(&b.x))
        .map(|(axis, _)| axis)
}

pub(super) fn initial_extent(editor: &Editor) -> f64 {
    let bodies = viewport::bodies(editor);
    let extent = bodies
        .iter()
        .filter_map(|body| viewport::body_bounds(editor, body))
        .map(|(low, high)| (DVec3::from_array(high) - DVec3::from_array(low)).max_element())
        .fold(0., f64::max);
    if extent > 0. {
        (extent * 0.2).clamp(0.0001, 100.)
    } else {
        0.02
    }
}

fn placement(editor: &Editor, pointer: egui::Pos2) -> Option<Anchor> {
    if let Some(hit) = viewport::surface(editor, pointer)
        && let Some(body) = viewport::bodies(editor)
            .into_iter()
            .find(|body| body.address == hit.body)
    {
        let normal = DVec3::from_array(hit.normal).try_normalize()?;
        let point = DVec3::from_array(hit.position);
        let mut anchor = Anchor {
            point,
            normal,
            snapped: false,
        };
        if let Some((low, high)) = viewport::body_bounds(editor, &body) {
            let local_center = (DVec3::from_array(low) + DVec3::from_array(high)) * 0.5;
            let center = DVec3::from_array(body.pose.position)
                + DQuat::from_array(body.pose.rotation) * local_center;
            let candidate = center + normal * (point - center).dot(normal);
            if let Some(screen) = spatial::project(editor, candidate)
                && screen.distance(pointer) <= 24.
                && let Some(proof) = viewport::surface(editor, screen)
                && proof.body == hit.body
                && DVec3::from_array(proof.normal).dot(normal) > 0.999
                && (DVec3::from_array(proof.position) - candidate).length() < 1e-5
            {
                anchor.point = candidate;
                anchor.snapped = true;
            }
        }
        return Some(anchor);
    }
    let (origin, ray) = editor.view.ray(editor.canvas, pointer);
    let origin = DVec3::from_array(camera::canonical(origin));
    let ray = DVec3::from_array(camera::canonical(ray));
    if ray.z.abs() < 1e-9 {
        return None;
    }
    let distance = -origin.z / ray.z;
    (distance >= 0.).then(|| Anchor {
        point: origin + ray * distance,
        normal: DVec3::Z,
        snapped: false,
    })
}

pub(crate) fn canvas(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    canvas: &egui::Response,
    enabled: bool,
) -> bool {
    let Some(mut task) = editor.construction.primitive.take() else {
        return false;
    };
    let Some(mut solid) = editor.construction.placing.clone() else {
        return false;
    };
    let Some(dimensions) = task.kind.dimensions(&solid.geometry) else {
        return false;
    };
    let labels = task.kind.labels();
    let ctx = ui.ctx().clone();
    let mut accept = false;
    let mut cancel = enabled
        && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
    if let Some(anchor) = task.anchor {
        let (unit, factor) = super::length_display(editor);
        let mut spec = widgets::numeric::Spec::for_geometry(&ctx, unit, 0.1);
        spec.show_unit = true;
        let spec = |index| widgets::numeric::Spec {
            hard_range: Some(MIN_LENGTH / factor..=task.kind.maximum(index) / factor),
            ..spec.clone()
        };
        let controls = task.kind.controls(editor, &solid, anchor, dimensions);
        if let Some(tip) = spatial::project(editor, DVec3::from_array(solid.pose.position))
            .or_else(|| spatial::project(editor, anchor.point))
        {
            for (index, label) in labels.iter().enumerate() {
                let (_, changed, _) = super::cad_canvas::length_handle(
                    ui,
                    editor,
                    controls[index],
                    &mut task.handles[index],
                    super::cad_canvas::Control {
                        id: canvas.id.with(("primitive-handle", index)),
                        label,
                        value: dimensions[index],
                        range: MIN_LENGTH..=task.kind.maximum(index),
                        enabled,
                    },
                );
                if task.handles[index].active() {
                    task.preferred_dimension = index;
                }
                if let Some(changed) = changed {
                    task.fields[index] = (changed / factor).to_string();
                }
            }
            let mut safe = editor.canvas.shrink(10.);
            if let Some(navigation) = ctx.memory(|memory| {
                memory.area_rect(egui::Id::new(crate::ui::panels::VIEWPORT_NAVIGATION_ID))
            }) {
                safe.max.y = safe.max.y.min(navigation.top() - 8.);
            }
            let (field_accept, field_cancel) =
                egui::Area::new(canvas.id.with("primitive-dimensions"))
                    .fixed_pos(tip + egui::vec2(24., 26.))
                    .constrain_to(safe)
                    .default_width(210.)
                    .enabled(enabled || ctx.text_edit_focused())
                    .show(&ctx, |ui| {
                        ui.set_width(210.);
                        widgets::surface::Surface::Floating
                            .frame()
                            .inner_margin(8.)
                            .show(ui, |ui| {
                                let ids = [0, 1, 2]
                                    .map(|index| canvas.id.with(("primitive-field", index)));
                                let ids = &ids[..labels.len()];
                                super::cad_canvas::cycle_dimensions(
                                    ui,
                                    ids,
                                    task.focused_dimension,
                                    task.preferred_dimension,
                                );
                                let mut cancel = false;
                                let mut apply = false;
                                for (index, label) in labels.iter().enumerate() {
                                    ui.horizontal(|ui| {
                                        ui.add_sized([44., 22.], egui::Label::new(*label));
                                        let edit = widgets::numeric::show(
                                            ui,
                                            ids[index],
                                            label,
                                            None,
                                            &mut task.fields[index],
                                            &spec(index),
                                            104.,
                                        );
                                        apply |= edit.apply && !edit.drag_stopped;
                                        cancel |= edit.cancel;
                                        if let Some(response) = edit.response
                                            && response.gained_focus()
                                        {
                                            widgets::tree::select_name(
                                                &response,
                                                &task.fields[index],
                                            );
                                        }
                                    });
                                }
                                task.focused_dimension =
                                    super::cad_canvas::lock_dimension_focus(ui, ids);
                                let error = labels.iter().zip(&task.fields).enumerate().find_map(
                                    |(index, (label, field))| {
                                        spec(index)
                                            .parse(field)
                                            .err()
                                            .map(|error| format!("{label} · {error}"))
                                    },
                                );
                                if let Some(error) = &error {
                                    ui.colored_label(theme::ERROR.color(), error);
                                }
                                let actions = super::cad_task::actions(
                                    ui,
                                    task.kind.create_label(),
                                    error.is_none(),
                                );
                                (actions.accept || apply, actions.cancel || cancel)
                            })
                            .inner
                    })
                    .inner;
            cancel |= field_cancel;
            accept = field_accept
                || (enabled
                    && ctx.input_mut(|input| {
                        input.consume_key(egui::Modifiers::NONE, egui::Key::Enter)
                    }));
        }
        let mut next = dimensions;
        for (index, field) in task.fields[..labels.len()].iter().enumerate() {
            match spec(index).parse(field) {
                Ok(value) => next[index] = value * factor,
                Err(_) => accept = false,
            }
        }
        task.kind.position(&mut solid, anchor, next);
    } else if enabled {
        let anchor = canvas
            .hover_pos()
            .and_then(|pointer| placement(editor, pointer))
            .or_else(|| {
                ctx.input(|input| input.key_pressed(egui::Key::Enter))
                    .then_some(Anchor {
                        point: DVec3::ZERO,
                        normal: DVec3::Z,
                        snapped: false,
                    })
            });
        if let Some(anchor) = anchor {
            task.kind.position(&mut solid, anchor, dimensions);
            if let Some(point) = spatial::project(editor, anchor.point) {
                ui.painter()
                    .circle_stroke(point, 6., egui::Stroke::new(2., theme::ACCENT.color()));
                if anchor.snapped {
                    ui.painter().text(
                        point + egui::vec2(12., -12.),
                        egui::Align2::LEFT_CENTER,
                        "Face center",
                        egui::FontId::proportional(12.),
                        theme::TEXT.color(),
                    );
                }
            }
            if (canvas.clicked() && !ctx.input(|input| input.modifiers.alt))
                || ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Enter))
            {
                task.anchor = Some(anchor);
                let factor = super::length_display(editor).1;
                task.fields =
                    dimensions.map(|value| crate::ui::quantity::compact_trimmed(value / factor, 8));
            }
        }
    }
    if cancel {
        super::cancel_placement(editor);
    } else {
        if accept {
            let id = || super::ObjectId::new("stock").expect("valid CAD base identifier");
            let base = match solid.geometry {
                Geometry::Box(size) => Some(CadBase::Box { id: id(), size }),
                Geometry::Cylinder { radius, length } => Some(CadBase::Cylinder {
                    id: id(),
                    radius,
                    length,
                }),
                _ => None,
            };
            if let Some(base) = base {
                solid.geometry = Geometry::Cad(Box::new(CadGeometry {
                    parameters: Vec::new(),
                    base,
                    features: Vec::new(),
                }));
                solid.collider = Collider::Convex;
            }
        }
        if editor.construction.placing.as_ref() != Some(&solid) {
            editor.construction.placing = Some(solid);
            editor.revision = editor.revision.wrapping_add(1);
        }
        if accept {
            super::accept_placement(editor);
        } else {
            editor.construction.primitive = Some(task);
        }
    }
    true
}

pub(super) struct Duplicate {
    pub(super) label: String,
    origin: DVec3,
    offsets: [String; 3],
    focused_dimension: Option<usize>,
    preferred_dimension: usize,
    handles: [super::cad_canvas::Drag; 3],
}

impl Duplicate {
    pub(super) fn new(label: String, pose: Pose) -> Self {
        Self {
            label,
            origin: DVec3::from_array(pose.position),
            offsets: ["0".into(), "0".into(), "0".into()],
            focused_dimension: None,
            preferred_dimension: 0,
            handles: Default::default(),
        }
    }
}

pub(crate) fn duplicate_canvas(ui: &mut egui::Ui, editor: &mut Editor, enabled: bool) -> bool {
    let Some(mut draft) = editor.construction.duplicate.take() else {
        return false;
    };
    let Some(mut solid) = editor.construction.placing.clone() else {
        return false;
    };
    let (unit, factor) = super::length_display(editor);
    let ctx = ui.ctx().clone();
    let mut spec = widgets::numeric::Spec::for_geometry(&ctx, unit, 0.1);
    spec.show_unit = true;
    spec.hard_range = Some(-1e3 / factor..=1e3 / factor);
    let mut actions = super::cad_task::Actions {
        accept: false,
        cancel: false,
    };
    let mut keyboard_submit = false;
    let mut keyboard_cancel = false;
    let origin = DVec3::from_array(solid.pose.position);
    let start = (f64::from(editor.view.distance) * 0.06).clamp(1e-5, 1.);
    for (index, (axis, label)) in [
        (DVec3::X, "Move copy on X"),
        (DVec3::Y, "Move copy on Y"),
        (DVec3::Z, "Move copy on Z"),
    ]
    .into_iter()
    .enumerate()
    {
        let value = spec.parse(&draft.offsets[index]).unwrap_or(0.) * factor;
        if let (_, Some(next), _) = super::cad_canvas::length_handle(
            ui,
            editor,
            (
                draft.origin + (origin - draft.origin).reject_from_normalized(axis),
                axis,
            ),
            &mut draft.handles[index],
            super::cad_canvas::Control {
                id: egui::Id::new(("duplicate-translation", index)),
                label,
                value: value + start,
                range: -1e3 + start..=1e3 + start,
                enabled,
            },
        ) {
            draft.offsets[index] = ((next - start) / factor).to_string();
            draft.preferred_dimension = index;
        }
    }
    let anchor = spatial::project(editor, origin);
    super::cad_canvas::anchored(
        ui,
        editor,
        "duplicate-offsets",
        anchor,
        egui::vec2(270., 128.),
        |ui| {
            ui.strong("Duplicate and move");
            let ids = [0, 1, 2].map(|index| egui::Id::new(("duplicate-offset", index)));
            super::cad_canvas::cycle_dimensions(
                ui,
                &ids,
                draft.focused_dimension,
                draft.preferred_dimension,
            );
            let axes = [("X", "Offset X"), ("Y", "Offset Y"), ("Z", "Offset Z")];
            ui.columns(axes.len(), |columns| {
                for (index, (column, (axis, label))) in columns.iter_mut().zip(axes).enumerate() {
                    let width = column.available_width();
                    let edit = widgets::numeric::show(
                        column,
                        ids[index],
                        label,
                        Some((axis, theme::AXES[index])),
                        &mut draft.offsets[index],
                        &spec,
                        width,
                    );
                    keyboard_submit |= edit.apply && !edit.drag_stopped;
                    keyboard_cancel |= edit.cancel;
                    if let Some(response) = edit.response
                        && response.gained_focus()
                    {
                        widgets::tree::select_name(&response, &draft.offsets[index]);
                    }
                }
            });
            draft.focused_dimension = super::cad_canvas::lock_dimension_focus(ui, &ids);
            let invalid = draft
                .offsets
                .iter()
                .position(|value| spec.parse(value).is_err());
            if let Some(index) = invalid {
                let axis = axes[index].0;
                ui.colored_label(
                    theme::ERROR.color(),
                    format!("Enter a valid {axis} offset."),
                );
            }
            actions = super::cad_task::actions(ui, "Create copy", invalid.is_none());
        },
    );
    let cancel = actions.cancel
        || keyboard_cancel
        || ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
    if cancel {
        super::cancel_placement(editor);
        return true;
    }
    let offsets = draft.offsets.each_ref().map(|value| spec.parse(value));
    let accept = actions.accept
        || keyboard_submit
        || ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
    if let [Ok(x), Ok(y), Ok(z)] = offsets {
        solid.pose.position = (draft.origin + DVec3::new(x, y, z) * factor).to_array();
        if editor.construction.placing.as_ref() != Some(&solid) {
            editor.construction.placing = Some(solid);
            editor.revision = editor.revision.wrapping_add(1);
        }
        if accept {
            editor.construction.duplicate = Some(draft);
            super::accept_placement(editor);
            return true;
        }
    }
    editor.construction.duplicate = Some(draft);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{documents::DocumentSession, source::Definition, ui_qualification as ui};

    fn key(ctx: &egui::Context, editor: &mut Editor, key: egui::Key) {
        ui::frame(
            ctx,
            editor,
            [true, false]
                .into_iter()
                .map(|pressed| egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                })
                .collect(),
        );
    }

    #[test]
    fn duplicate_pin_keeps_offsets_and_actions_reachable_at_minimum_size() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("component.xml");
        std::fs::write(
            &path,
            r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae" name="Motor">
  <solid id="housing" geometry="box" size="0.02 0.015 0.03"/>
  <solid id="pin" label="Terminal pin A" geometry="box" size="0.00065 0.00065 0.0066" position="-0.00127 -0.006 -0.017"/>
  <primary body="housing"/>
</component>"#,
        )
        .unwrap();
        let mut editor = Editor::testing(DocumentSession::open(path).unwrap());
        let ctx = ui::context();
        let frame = |editor: &mut Editor, events| {
            ui::frame_size(&ctx, editor, events, egui::vec2(1280., 720.))
        };
        frame(&mut editor, vec![]);
        let before = editor.document().unwrap();
        let Definition::Assembly(component) = before.definition() else {
            panic!()
        };
        let pin = component.solids[1].clone();
        super::super::duplicate_and_move(&mut editor, pin.clone(), "Terminal pin A copy".into());
        frame(&mut editor, vec![]);
        let labels = frame(&mut editor, vec![]);
        let [x, y, z] = ["Offset X", "Offset Y", "Offset Z"].map(|label| labels[label]);
        assert!(x.x < y.x && y.x < z.x);
        assert_eq!(x.y, z.y);

        let tab = |modifiers| egui::Event::Key {
            key: egui::Key::Tab,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        frame(&mut editor, vec![tab(egui::Modifiers::NONE)]);
        frame(&mut editor, vec![egui::Event::Text("bad".into())]);
        let labels = frame(&mut editor, vec![]);
        assert!(labels.contains_key("Enter a valid X offset."));
        frame(&mut editor, vec![tab(egui::Modifiers::NONE)]);
        frame(&mut editor, vec![tab(egui::Modifiers::SHIFT)]);
        frame(&mut editor, vec![egui::Event::Text("2.54 mm".into())]);
        assert_eq!(editor.document().unwrap().digest(), before.digest());

        let labels = frame(&mut editor, vec![]);
        let create = labels["Create copy"];
        assert!(create.y > labels["Offset Z"].y);
        for pressed in [true, false] {
            frame(
                &mut editor,
                vec![
                    egui::Event::PointerMoved(create),
                    egui::Event::PointerButton {
                        pos: create,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
        let after = editor.document().unwrap();
        let Definition::Assembly(component) = after.definition() else {
            panic!()
        };
        assert_eq!(component.solids.len(), 3);
        let copy = &component.solids[2];
        assert_eq!(copy.geometry, pin.geometry);
        assert!((copy.pose.position[0] - pin.pose.position[0] - 0.00254).abs() < 1e-12);
        assert_eq!(copy.pose.position[1..], pin.pose.position[1..]);
        assert!(editor.session.as_mut().unwrap().undo().unwrap());
        editor.refresh().unwrap();
        assert_eq!(editor.document().unwrap().digest(), before.digest());
    }

    #[test]
    fn primitive_dimensions_keep_footer_clear_of_navigation_at_minimum_size() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("component.xml");
        std::fs::write(
            &path,
            r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae" name="Stock"/>"#,
        )
        .unwrap();
        let mut editor = Editor::testing(DocumentSession::open(path).unwrap());
        let ctx = ui::context();
        ui::click(&ctx, &mut editor, "Solid");
        ui::click(&ctx, &mut editor, "Cylinder");
        let frame = |editor: &mut Editor, events| {
            ui::frame_size(&ctx, editor, events, egui::vec2(1280., 720.))
        };
        let click = |editor: &mut Editor, position| {
            for pressed in [true, false] {
                frame(
                    editor,
                    vec![
                        egui::Event::PointerMoved(position),
                        egui::Event::PointerButton {
                            pos: position,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                );
            }
        };
        frame(&mut editor, vec![]);
        let position = egui::pos2(editor.canvas.center().x, editor.canvas.bottom() - 70.);
        click(&mut editor, position);
        frame(&mut editor, vec![]);
        let labels = frame(&mut editor, vec![]);
        assert!(labels["Create Cylinder"].y < labels["View"].y - 24.);

        frame(
            &mut editor,
            vec![egui::Event::Key {
                key: egui::Key::Tab,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        frame(&mut editor, vec![egui::Event::Text("bad".into())]);
        let labels = frame(&mut editor, vec![]);
        assert!(labels.keys().any(|label| label.starts_with("Radius · ")));
        assert!(labels["Cancel"].y < labels["View"].y - 24.);
        click(&mut editor, labels["Cancel"]);
        assert!(editor.construction.primitive.is_none());
        assert!(!editor.dirty());
    }

    #[test]
    fn box_and_sphere_use_viewport_dimensions_and_one_undo() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("component.xml");
        std::fs::write(
            &path,
            r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae" name="Stock"/>"#,
        )
        .unwrap();
        let mut editor = Editor::testing(DocumentSession::open(path).unwrap());
        let ctx = ui::context();
        let before = editor.document().unwrap().digest();
        for (label, input, expected, center_z) in [
            (
                "Box",
                &["24 mm", "18 mm", "5 mm"][..],
                Geometry::Box([0.024, 0.018, 0.005]),
                0.0025,
            ),
            (
                "Cylinder",
                &["4 mm", "19 mm"][..],
                Geometry::Cylinder {
                    radius: 0.004,
                    length: 0.019,
                },
                0.0095,
            ),
            ("Sphere", &["3 mm"][..], Geometry::Sphere(0.003), 0.003),
        ] {
            super::super::cancel(&mut editor);
            ui::click(&ctx, &mut editor, "Solid");
            ui::click(&ctx, &mut editor, label);
            assert!(editor.construction.primitive.is_some());
            ui::frame(&ctx, &mut editor, vec![]);
            let position = (editor.canvas.center() + egui::vec2(80., 30.)).clamp(
                editor.canvas.min + egui::Vec2::splat(1.),
                editor.canvas.max - egui::Vec2::splat(1.),
            );
            for pressed in [true, false] {
                ui::frame(
                    &ctx,
                    &mut editor,
                    vec![
                        egui::Event::PointerMoved(position),
                        egui::Event::PointerButton {
                            pos: position,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                );
            }
            assert!(
                editor
                    .construction
                    .primitive
                    .as_ref()
                    .unwrap()
                    .anchor
                    .is_some()
            );
            ui::frame(&ctx, &mut editor, vec![]);
            for value in input {
                key(&ctx, &mut editor, egui::Key::Tab);
                ui::frame(&ctx, &mut editor, vec![egui::Event::Text((*value).into())]);
            }
            assert_eq!(editor.document().unwrap().digest(), before);
            key(&ctx, &mut editor, egui::Key::Enter);
            let document = editor.document().unwrap();
            let Definition::Assembly(component) = document.definition() else {
                panic!()
            };
            assert_eq!(component.solids.len(), 1);
            assert_eq!(document.object_name(&component.solids[0].id), "Solid 1");
            let solid = &component.solids[0];
            let geometry = match (&expected, &solid.geometry) {
                (Geometry::Box(_), Geometry::Cad(cad)) => {
                    let CadBase::Box { id, size } = &cad.base else {
                        panic!("direct Box should have a CAD Box base");
                    };
                    assert_eq!(id.as_str(), "stock");
                    assert!(cad.features.is_empty());
                    assert_eq!(solid.collider, Collider::Convex);
                    Geometry::Box(*size)
                }
                (Geometry::Cylinder { .. }, Geometry::Cad(cad)) => {
                    let CadBase::Cylinder { id, radius, length } = &cad.base else {
                        panic!("direct Cylinder should have a CAD Cylinder base");
                    };
                    assert_eq!(id.as_str(), "stock");
                    assert!(cad.features.is_empty());
                    assert_eq!(solid.collider, Collider::Convex);
                    Geometry::Cylinder {
                        radius: *radius,
                        length: *length,
                    }
                }
                (Geometry::Sphere(_), Geometry::Sphere(radius)) => Geometry::Sphere(*radius),
                _ => panic!("unexpected direct Solid geometry"),
            };
            let kind = Task::new(&expected).unwrap().kind;
            let dimensions = kind.dimensions(&geometry).unwrap();
            for (actual, expected) in dimensions
                .into_iter()
                .zip(kind.dimensions(&expected).unwrap())
            {
                assert!((actual - expected).abs() <= 1e-12);
            }
            assert!((component.solids[0].pose.position[2] - center_z).abs() <= 1e-12);
            assert!(editor.session.as_mut().unwrap().undo().unwrap());
            editor.refresh().unwrap();
            assert_eq!(editor.document().unwrap().digest(), before);
            assert!(!editor.session.as_mut().unwrap().undo().unwrap());
        }
    }
}
