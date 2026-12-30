//! View-only simulation overlays. Never inject samples into the public Controller.
use super::*;
use crate::ui::theme;

pub(super) fn truth(ui: &egui::Ui, editor: &Editor) {
    if !editor.view.ground_truth
        || !crate::run_ui::scene_visible(editor)
        || crate::scenario_ui::visual_active(editor)
    {
        return;
    }
    let canvas = editor.canvas;
    let Some((prepared, obs)) = editor.displayed_capture() else {
        return;
    };
    {
        let painter = ui.painter_at(canvas);
        let mut occupied = vec![];
        for joint in &prepared.graph.constraints {
            let Some((pose, speed)) = obs
                .poses
                .get(&joint.a)
                .zip(obs.joint_velocities.get(&joint.address))
            else {
                continue;
            };
            let pose = crate::mechanics::compose(*pose, joint.frame_a);
            let Some(anchor) =
                spatial::project(editor, bevy::math::DVec3::from_array(pose.position))
            else {
                continue;
            };
            if !canvas.contains(anchor) {
                continue;
            }
            let unit = if joint
                .joint
                .as_ref()
                .is_some_and(|j| j.kind == crate::source::JointKind::Linear)
            {
                "m/s"
            } else {
                "rad/s"
            };
            let text = format!("Truth  {speed:.2} {unit}");
            let color = theme::SIMULATION_LINK.color();
            let galley = painter.layout_no_wrap(text, egui::FontId::proportional(12.), color);
            let offset = if anchor.x < canvas.center().x {
                -1.
            } else {
                1.
            };
            let Some(bounds) = (0..6).find_map(|i| {
                let center = anchor
                    + egui::vec2(offset * (galley.size().x / 2. + 25.), -36. - i as f32 * 28.);
                let rect =
                    egui::Rect::from_center_size(center, galley.size() + egui::vec2(16., 8.));
                (canvas.contains_rect(rect) && !occupied.iter().any(|r| rect.intersects(*r)))
                    .then_some(rect)
            }) else {
                continue;
            };
            occupied.push(bounds);
            painter.line_segment([anchor, bounds.center()], egui::Stroke::new(1., color));
            painter.rect_filled(bounds, 4., theme::CHROME.color());
            painter.galley(bounds.min + egui::vec2(8., 4.), galley, color);
            if occupied.len() >= 12 {
                break;
            }
        }
    }
}

pub(super) fn view_options(ui: &mut egui::Ui, editor: &mut Editor) {
    if !crate::run_ui::scene_visible(editor) || crate::scenario_ui::visual_active(editor) {
        return;
    }
    let Some((prepared, obs)) = editor.displayed_capture() else {
        return;
    };
    let has_scanner = prepared.root.occurrences.iter().any(|o| {
        prepared
            .graph
            .assembly(&o.path.instances)
            .is_some_and(|a| a.perception_sensors.iter().any(|s| s.camera.is_none()))
    });
    let has_joints = !prepared.graph.constraints.is_empty();
    let has_motion = !obs.joint_velocities.is_empty();
    widgets::submenu::section(ui, "Physics overlays");
    let view = &mut editor.view;
    for (available, label, icon, enabled, hint) in [
        (
            has_motion,
            "Joint speeds",
            Icon::View,
            &mut view.ground_truth,
            "Show simulated speeds before sensor effects.",
        ),
        (
            has_joints,
            "Joints",
            Icon::Joint,
            &mut view.joint_markers,
            "Show joint frames and attachments.",
        ),
        (
            true,
            "Contacts",
            Icon::ContactSensor,
            &mut view.contact_marks,
            "Show contact points and normals.",
        ),
        (
            has_scanner,
            "Sensor rays",
            Icon::Locate,
            &mut view.sensor_rays,
            "Show fresh range scans from sensor positions.",
        ),
    ] {
        if available {
            widgets::submenu::toggle(ui, icon, label, enabled, hint);
        }
    }
}
