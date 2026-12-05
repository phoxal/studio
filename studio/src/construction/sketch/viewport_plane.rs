//! Orthographic sketch coordinates in the existing Design viewport.

use bevy::math::{DQuat, DVec3};
use bevy_egui::egui;

use crate::{
    app::Editor,
    camera::{self, View},
    source::Pose,
};

pub(super) fn align(view: &mut View, frame: Pose) {
    let rotation = DQuat::from_array(frame.rotation);
    let normal = rotation * DVec3::Z;
    view.yaw = normal.y.atan2(normal.x) as f32;
    view.pitch = normal.z.atan2(normal.x.hypot(normal.y)) as f32;
    view.roll = 0.;
    view.pivot = [0.; 3];
    let right = camera::point((rotation * DVec3::X).to_array());
    let right = view.transform().rotation.inverse() * right;
    view.roll = right.y.atan2(right.x);
    view.pivot = frame.position;
    view.orthographic = true;
}

pub(super) fn orient_preview(view: &mut View, frame: Pose) {
    let direction = DQuat::from_array(frame.rotation) * DVec3::new(1., -1., 0.85);
    view.yaw = direction.y.atan2(direction.x) as f32;
    view.pitch = direction.z.atan2(direction.x.hypot(direction.y)) as f32;
    view.roll = 0.;
    view.orthographic = false;
}

pub(super) fn project(editor: &Editor, frame: Pose, [x, y]: [f64; 2]) -> Option<egui::Pos2> {
    projector(editor, frame)?(DVec3::new(x, y, 0.))
}

pub(super) fn projector(
    editor: &Editor,
    frame: Pose,
) -> Option<impl Fn(DVec3) -> Option<egui::Pos2> + use<>> {
    let (view, origin) = relative_view(editor, frame)?;
    let rotation = DQuat::from_array(frame.rotation);
    let canvas = editor.canvas;
    Some(move |point| {
        crate::workbench::spatial::project_view(&view, canvas, origin + rotation * point)
    })
}

pub(super) fn unproject(editor: &Editor, frame: Pose, cursor: egui::Pos2) -> Option<[f64; 2]> {
    let (view, frame_origin) = relative_view(editor, frame)?;
    let (origin, direction) = view.ray(editor.canvas, cursor);
    let inverse = DQuat::from_array(frame.rotation).conjugate();
    let origin = inverse * (DVec3::from_array(camera::canonical(origin)) - frame_origin);
    let direction = inverse * DVec3::from_array(camera::canonical(direction));
    if direction.z.abs() <= 1e-6 {
        return None;
    }
    let depth = -origin.z / direction.z;
    let point = origin + direction * depth;
    (depth >= 0. && point.is_finite()).then_some([point.x, point.y])
}

fn relative_view(editor: &Editor, frame: Pose) -> Option<(View, DVec3)> {
    if !editor.canvas.is_finite() || !editor.canvas.is_positive() {
        return None;
    }
    // Subtract the pivot before passing through the renderer's f32 transforms.
    let mut view = editor.view.clone();
    let origin = DVec3::from_array(frame.position) - DVec3::from_array(view.pivot);
    view.pivot = [0.; 3];
    Some((view, origin))
}
