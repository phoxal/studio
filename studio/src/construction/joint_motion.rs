//! Kinematic motion for a draft Joint, drawn and evaluated in the Component viewport.
use super::{JointForm, cad_canvas, joint_anchor, joint_guide};
use crate::{
    app::Editor,
    assembly::Address,
    mechanics,
    source::{Definition, JointKind, Pose, Solid},
    ui::widgets::numeric,
    workbench::spatial,
};
use bevy::math::{DQuat, DVec3, Vec3};
use bevy_egui::egui;
use phoxal::model::identity::ObjectId;
use std::{collections::BTreeMap, ops::RangeInclusive};

pub(super) fn moving_group(editor: &Editor, a: &Solid, b: &Solid) -> BTreeMap<ObjectId, Pose> {
    let Some(graph) = &editor.graph else {
        return BTreeMap::new();
    };
    let Some(document) = editor.document() else {
        return BTreeMap::new();
    };
    let Definition::Assembly(component) = document.definition() else {
        return BTreeMap::new();
    };
    let address = |id: &ObjectId| Address {
        scope: editor.occurrence.clone(),
        object: id.clone(),
    };
    let locals = component
        .solids
        .iter()
        .map(|solid| address(&solid.id))
        .collect();
    let groups = graph.groups(&locals);
    let Some(group) = groups.iter().find(|group| group.contains(&address(&b.id))) else {
        return BTreeMap::new();
    };
    if group.contains(&address(&a.id)) {
        return BTreeMap::new();
    }
    component
        .solids
        .iter()
        .filter(|solid| group.contains(&address(&solid.id)))
        .map(|solid| (solid.id.clone(), solid.pose))
        .collect()
}

pub(super) fn range(editor: &Editor, form: &JointForm) -> Option<RangeInclusive<f64>> {
    let (preview_factor, fallback) = match form.kind {
        JointKind::Fixed => return None,
        JointKind::Rotational => (1_f64.to_radians(), -180. ..=180.),
        JointKind::Linear => (0.001, -10. ..=10.),
    };
    if form.moving_group.is_empty() || !form.axis_confirmed {
        return None;
    }
    if !form.limited {
        return Some(fallback);
    }
    let (unit, input_factor) = match form.kind {
        JointKind::Rotational if editor.preferences.angle_unit == "rad" => ("rad", 1.),
        JointKind::Rotational => ("deg", preview_factor),
        _ => super::length_display(editor),
    };
    let [minimum, maximum] = super::default_joint_limits(form.kind, 0.);
    let bound = |field, default| {
        form.fields
            .values
            .get(&format!("construction.{field}@{unit}"))
            .map_or(Some(default), |input| {
                numeric::Spec::new(unit, 0.01)
                    .parse(input)
                    .ok()
                    .map(|value| value * input_factor)
            })
            .map(|value| value / preview_factor)
    };
    let (minimum, maximum) = (bound("minimum", minimum)?, bound("maximum", maximum)?);
    (minimum.is_finite() && maximum.is_finite() && minimum <= maximum).then_some(minimum..=maximum)
}

pub(super) fn poses(editor: &Editor, form: &JointForm) -> Option<BTreeMap<ObjectId, Pose>> {
    if form.moving_group.is_empty() {
        return None;
    }
    let aligned = form.aligned.filter(|_| form.align);
    let moving = form.preview_motion.zip(range(editor, form));
    if aligned.is_none() && moving.is_none() {
        return None;
    }
    let mut pose = aligned.unwrap_or(form.b.pose);
    if let Some((amount, range)) = moving {
        let axis = direction(form)?;
        let amount = amount.clamp(*range.start(), *range.end());
        if form.kind == JointKind::Rotational {
            let anchor = DVec3::from_array(joint_anchor(editor, form));
            if !anchor.is_finite() {
                return None;
            }
            let turn = DQuat::from_axis_angle(axis, amount.to_radians());
            pose.position =
                (anchor + turn * (DVec3::from_array(pose.position) - anchor)).to_array();
            pose.rotation = (turn * DQuat::from_array(pose.rotation)).to_array();
        } else {
            pose.position = (DVec3::from_array(pose.position) + axis * (amount * 0.001)).to_array();
        }
    }
    let inverse = mechanics::source(mechanics::rigid(form.b.pose).inverse());
    let delta = mechanics::compose(pose, inverse);
    Some(
        form.moving_group
            .iter()
            .map(|(id, original)| (id.clone(), mechanics::compose(delta, *original)))
            .collect(),
    )
}

pub(super) fn direction(form: &JointForm) -> Option<DVec3> {
    DVec3::from_array(std::array::from_fn(|index| {
        form.fields
            .values
            .get(&format!("construction.axis{index}@"))
            .and_then(|input| numeric::Spec::new("", 0.01).parse(input).ok())
            .unwrap_or(f64::NAN)
    }))
    .try_normalize()
}

pub(crate) fn canvas(ui: &mut egui::Ui, editor: &mut Editor, enabled: bool) -> bool {
    let Some((anchor, axis, kind, true)) = joint_guide(editor) else {
        return false;
    };
    let Some(mut form) = editor.construction.joint.take() else {
        return false;
    };
    let blocked = render(
        ui,
        editor,
        &mut form,
        (DVec3::from_array(anchor.position), DVec3::from_array(axis)),
        kind,
        enabled,
    );
    editor.construction.joint = Some(form);
    blocked
}

fn render(
    ui: &mut egui::Ui,
    editor: &Editor,
    form: &mut JointForm,
    (anchor, axis): (DVec3, DVec3),
    kind: JointKind,
    enabled: bool,
) -> bool {
    let Some(range) = range(editor, form) else {
        return false;
    };
    let Some(axis) = axis.try_normalize() else {
        return false;
    };
    let id = egui::Id::new("joint-motion-handle");
    let value = form
        .preview_motion
        .unwrap_or(0.)
        .clamp(*range.start(), *range.end());
    let (changed, blocked) = if kind == JointKind::Linear {
        let (_, changed, blocked) = cad_canvas::length_handle(
            ui,
            editor,
            (anchor, axis),
            &mut form.motion_drag,
            cad_canvas::Control {
                id,
                label: "Drag to preview linear travel",
                value: value * 0.001,
                range: *range.start() * 0.001..=*range.end() * 0.001,
                enabled,
            },
        );
        (changed.map(|metres| metres * 1000.), blocked)
    } else {
        let Some(handle) = rotation_handle(editor, anchor, axis, value) else {
            return false;
        };
        let (_, changed, blocked) = handle.show(
            ui,
            editor,
            editor.canvas.shrink(18.),
            &mut form.motion_drag,
            cad_canvas::Control {
                id,
                label: "Drag to preview rotation",
                value,
                range,
                enabled,
            },
        );
        (changed, blocked)
    };
    if let Some(changed) = changed {
        form.preview_motion = Some(changed);
    }
    blocked
}

fn rotation_handle(
    editor: &Editor,
    anchor: DVec3,
    axis: DVec3,
    degrees: f64,
) -> Option<cad_canvas::Handle> {
    let camera = editor.view.transform();
    let toward = DVec3::from_array(crate::camera::canonical(camera.rotation * Vec3::Z));
    let radius = f64::from(
        editor.view.distance * crate::camera::VERTICAL_FACTOR * 48.
            / editor.canvas.height().max(1.),
    );
    let facing = (toward - axis * toward.dot(axis))
        .try_normalize()
        .unwrap_or_else(|| axis.any_orthonormal_vector());
    let start = DQuat::from_axis_angle(axis, std::f64::consts::FRAC_PI_4) * facing * radius;
    let point =
        |angle| spatial::project(editor, anchor + DQuat::from_axis_angle(axis, angle) * start);
    let angle = degrees.to_radians();
    let tip = point(angle)?;
    let tangent = point(angle + 0.1).map_or(egui::Vec2::ZERO, |next| next - tip);
    let path = (0..=48)
        .filter_map(|step| point(f64::from(step) / 48. * std::f64::consts::TAU))
        .collect();
    Some(cad_canvas::Handle {
        path,
        anchor: tip,
        direction: if tangent.length_sq() > 0. {
            tangent.normalized()
        } else {
            egui::Vec2::X
        },
        units_per_point: 0.1_f64.to_degrees() / f64::from(tangent.length().max(2.)),
        angle: true,
        arrow_follows_sign: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{documents::DocumentSession, ui_qualification as ui};

    #[test]
    fn joint_viewport_handles_preview_the_moving_group_within_limits_and_cancel() {
        let source = r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae" name="Link">
  <solid id="a" geometry="box" size="0.05 0.05 0.05"/>
  <solid id="b" geometry="box" size="0.05 0.05 0.05" position="0.08 0 0"/>
  <solid id="c" geometry="box" size="0.05 0.05 0.05" position="0.16 0 0"/>
  <joint id="seat" kind="fixed" a="b" b="c" frame_a="0.08 0 0"/>
  <primary body="a"/>
</component>"#;
        let [a, b, c] = ["a", "b", "c"].map(|id| ObjectId::new(id).unwrap());
        for (kind, label) in [
            (JointKind::Linear, "Drag to preview linear travel"),
            (JointKind::Rotational, "Drag to preview rotation"),
        ] {
            let directory = tempfile::tempdir().unwrap();
            let path = directory.path().join("component.xml");
            std::fs::write(&path, source).unwrap();
            let mut editor = Editor::testing(DocumentSession::open(&path).unwrap());
            let ctx = ui::context();
            let doc = editor.document().unwrap();
            let before = doc.digest();
            let Definition::Assembly(component) = doc.definition() else {
                panic!()
            };
            let starting: BTreeMap<_, _> = component
                .solids
                .iter()
                .map(|solid| (solid.id.clone(), solid.pose))
                .collect();
            super::super::begin_joint(
                &mut editor,
                component.solids[0].clone(),
                component.solids[1].clone(),
                None,
            );
            let form = editor.construction.joint.as_mut().unwrap();
            form.kind = kind;
            form.limited = true;
            form.axis_confirmed = true;
            let (axis, unit) = if kind == JointKind::Linear {
                ([1., 0., 0.], "mm")
            } else {
                ([0., 0., 1.], "deg")
            };
            for (index, value) in axis.iter().enumerate() {
                form.fields
                    .values
                    .insert(format!("construction.axis{index}@"), value.to_string());
            }
            form.fields
                .values
                .insert(format!("construction.minimum@{unit}"), "-2".into());
            form.fields
                .values
                .insert(format!("construction.maximum@{unit}"), "2".into());
            ui::frame(&ctx, &mut editor, vec![]);
            let point = ui::frame(&ctx, &mut editor, vec![])[label];
            let g = |position, pressed| egui::Event::PointerButton {
                pos: position,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            ui::frame(
                &ctx,
                &mut editor,
                vec![egui::Event::PointerMoved(point), g(point, true)],
            );
            let end = point + egui::vec2(48., -35.);
            ui::frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(end)]);
            ui::frame(&ctx, &mut editor, vec![g(end, false)]);
            let preview = editor.construction.joint_preview.as_ref().unwrap();
            assert!(!preview.contains_key(&a));
            let amount = editor
                .construction
                .joint
                .as_ref()
                .unwrap()
                .preview_motion
                .unwrap();
            assert_eq!(amount.abs(), 2.);
            assert_ne!(preview[&b], starting[&b]);
            let original_offset = mechanics::relative(starting[&b], starting[&c]);
            let preview_offset = mechanics::relative(preview[&b], preview[&c]);
            for (actual, expected) in preview_offset
                .position
                .into_iter()
                .zip(original_offset.position)
            {
                assert!((actual - expected).abs() <= 1e-10);
            }
            assert_eq!(editor.document().unwrap().digest(), before);
            ui::frame(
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
            assert!(editor.construction.joint_preview.is_none());
            assert_eq!(editor.document().unwrap().digest(), before);
            assert!(!editor.session.as_mut().unwrap().undo().unwrap());
        }
    }
}
