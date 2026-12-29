//! View-only simulation overlays. Never inject samples into the public Controller.
use super::*;
use crate::ui::theme;

pub(super) fn show(ui: &mut egui::Ui, editor: &mut Editor) -> egui::Rect {
    let canvas = editor.canvas;
    if !crate::run_ui::scene_visible(editor)
        || crate::scenario_ui::visual_active(editor)
        || canvas.height() < 100.
        || canvas.width() < 260.
    {
        return egui::Rect::NOTHING;
    }
    let Some((prepared, obs)) = editor.displayed_capture() else {
        return egui::Rect::NOTHING;
    };
    let has_scanner = prepared.root.occurrences.iter().any(|o| {
        prepared
            .graph
            .assembly(&o.path.instances)
            .is_some_and(|a| a.perception_sensors.iter().any(|s| s.camera.is_none()))
    });
    let has_joints = !prepared.graph.constraints.is_empty();
    let has_motion = !obs.joint_velocities.is_empty();
    if editor.view.ground_truth {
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
    // Keep view toggles opposite the orientation cube as the tray resizes.
    let vertical = canvas.height() >= 212.;
    let origin = canvas.left_top() + egui::vec2(10., 10.);
    let enabled = ui.is_enabled();
    let area = egui::Area::new("simulation-views".into())
        .fixed_pos(origin)
        .movable(false)
        .order(egui::Order::Middle)
        .show(ui.ctx(), |ui| {
            if !enabled {
                ui.disable();
            }
            widgets::surface::Surface::Structure
                .frame()
                .inner_margin(4.)
                .corner_radius(6.)
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(3., 3.);
                    let mut buttons = |ui: &mut egui::Ui| {
                        let view = &mut editor.view;
                        for (title, icon, value, enabled, hint) in [
                            (
                                "Truth",
                                Icon::View,
                                &mut view.ground_truth,
                                has_motion,
                                "Actual simulated joint speeds, before sensor effects",
                            ),
                            (
                                "Joints",
                                Icon::Joint,
                                &mut view.joint_markers,
                                has_joints,
                                "Show joint frames and attachments",
                            ),
                            (
                                "Contacts",
                                Icon::ContactSensor,
                                &mut view.contact_marks,
                                true,
                                "Show contact points and normals",
                            ),
                            (
                                "Rays",
                                Icon::Locate,
                                &mut view.sensor_rays,
                                has_scanner,
                                "Project fresh range scans from sensor frames",
                            ),
                        ] {
                            let color = if !enabled {
                                theme::DISABLED
                            } else if *value {
                                theme::SIMULATION_LINK
                            } else {
                                theme::TEXT
                            }
                            .color();
                            let size = if vertical {
                                egui::vec2(60., 43.)
                            } else {
                                egui::vec2(40., 30.)
                            };
                            let response = widgets::button::toolbar_glyph_button(
                                ui,
                                title,
                                Some(*value),
                                enabled,
                                size,
                                |p, center, _| {
                                    crate::ui::icons::paint(
                                        p,
                                        center - egui::vec2(0., if vertical { 8. } else { 0. }),
                                        icon,
                                        color,
                                    );
                                    if vertical {
                                        p.text(
                                            center + egui::vec2(0., 10.),
                                            egui::Align2::CENTER_CENTER,
                                            title,
                                            egui::FontId::proportional(11.),
                                            color,
                                        );
                                    }
                                },
                            );
                            if response
                                .on_hover_text(format!("{title} · {hint}"))
                                .on_disabled_hover_text(format!(
                                    "{title} unavailable for this capture"
                                ))
                                .clicked()
                            {
                                *value = !*value;
                            }
                        }
                    };
                    if vertical {
                        buttons(ui)
                    } else {
                        ui.horizontal(buttons);
                    }
                });
        });
    let rect = area.response.rect;
    ui::annotations::protect(ui.ctx(), rect);
    rect
}
