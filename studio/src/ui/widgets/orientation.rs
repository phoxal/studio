//! Persistent camera orientation reference with selection-independent input ownership.
use crate::ui::theme::AXES;
use crate::{
    camera::{self, View},
    ui::theme,
};
use bevy::prelude::*;
use bevy_egui::egui;

pub fn bounds(viewport: egui::Rect) -> egui::Rect {
    egui::Rect::from_min_size(
        viewport.right_top() + egui::vec2(-115., 16.),
        egui::vec2(108., 121.),
    )
}
pub fn show(ui: &mut egui::Ui, view: &mut View, viewport: egui::Rect) -> bool {
    let painter = ui.painter().with_clip_rect(viewport);
    draw(ui, view, &painter, bounds(viewport), true)
}

pub(crate) fn show_axes(ui: &mut egui::Ui, view: &mut View, viewport: egui::Rect) -> bool {
    let painter = ui.painter().with_clip_rect(viewport);
    draw(ui, view, &painter, bounds(viewport), false)
}

pub(crate) fn projection_button(ui: &mut egui::Ui, view: &mut View) {
    let response = super::button::action(ui, projection_name(view), super::Action::Ordinary, true);
    response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Button,
            response.enabled(),
            "Toggle perspective and orthographic projection",
        )
    });
    if response
        .on_hover_text("Switch between perspective depth and parallel orthographic projection.")
        .clicked()
    {
        view.orthographic = !view.orthographic;
    }
}
fn axis_name(axis: usize, sign: f32) -> &'static str {
    match (axis, sign > 0.) {
        (0, true) => "Front view (+X)",
        (0, false) => "Rear view (-X)",
        (1, true) => "Left view (+Y)",
        (1, false) => "Right view (-Y)",
        (2, true) => "Top view (+Z)",
        _ => "Bottom view (-Z)",
    }
}
fn click_sign(view: &View, axis: usize, sign: f32) -> f32 {
    let direction = Vec3::new(
        view.pitch.cos() * view.yaw.cos(),
        view.pitch.cos() * view.yaw.sin(),
        view.pitch.sin(),
    );
    if direction[axis] * sign > 0.99999 {
        -sign
    } else {
        sign
    }
}
fn projection_name(view: &View) -> &'static str {
    if view.orthographic {
        "Orthographic"
    } else {
        "Perspective"
    }
}

fn draw(
    ui: &mut egui::Ui,
    view: &mut View,
    painter: &egui::Painter,
    rect: egui::Rect,
    with_projection: bool,
) -> bool {
    let enabled = ui.is_enabled();
    let center = egui::pos2(rect.center().x, rect.top() + 47.);
    let response = ui.interact(
        egui::Rect::from_center_size(center, egui::vec2(94., 94.)),
        ui.id().with("orientation-orbit"),
        egui::Sense::click_and_drag(),
    );
    if response.hovered() || response.dragged() {
        painter.circle_filled(
            center,
            45.,
            egui::Color32::from_rgba_unmultiplied(26, 32, 41, 180),
        );
    }
    let rotation = view.transform().rotation.inverse();
    let mut axes = Vec::new();
    for axis in 0..3 {
        for sign in [-1., 1.] {
            let v = rotation * camera::basis() * [Vec3::X, Vec3::Y, Vec3::Z][axis] * sign;
            axes.push((v.z, axis, sign, center + egui::vec2(v.x, -v.y) * 31.));
        }
    }
    axes.sort_by(|a, b| a.0.total_cmp(&b.0));
    let pointer = ui.input(|i| i.pointer.hover_pos());
    let hovered = axes.iter().rposition(|(_, _, _, p)| {
        enabled && pointer.is_some_and(|pointer| pointer.distance(*p) < 12.)
    });
    let mut axis_drag = None;
    let mut clicked_axis = None;
    for (i, (_, axis, sign, p)) in axes.iter().enumerate() {
        let destination = click_sign(view, *axis, *sign);
        let name = if destination == *sign {
            axis_name(*axis, destination).to_owned()
        } else {
            format!("Flip to {}", axis_name(*axis, destination))
        };
        let axis_response = ui.interact(
            egui::Rect::from_center_size(*p, egui::vec2(24., 24.)),
            ui.id().with(("view-axis", *axis, *sign > 0.)),
            egui::Sense::click_and_drag(),
        );
        axis_response
            .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, &name));
        if axis_response.clicked() && hovered == Some(i) {
            clicked_axis = Some((*axis, destination));
        }
        if axis_response.drag_started() {
            ui.ctx()
                .data_mut(|d| d.insert_temp(response.id.with("start"), view.clone()));
        }
        if axis_response.dragged() {
            axis_drag = Some(ui.input(|i| i.pointer.delta()));
        }
        let highlighted = hovered == Some(i) || enabled && axis_response.has_focus();
        theme::focus(ui, &axis_response);
        axis_response.on_hover_text(format!(
            "Use an orthographic axis view; click the aligned color again for the opposite view. Drag to orbit. {name}"
        ));
        let color = AXES[*axis];
        if *sign > 0. {
            painter.line_segment(
                [center, *p],
                egui::Stroke::new(2., color.gamma_multiply(0.9)),
            );
        }
        painter.circle(
            *p,
            if highlighted { 12. } else { 10. },
            if *sign > 0. {
                color
            } else {
                egui::Color32::from_rgb(color.r() / 2, color.g() / 2, color.b() / 2)
            },
            egui::Stroke::new(1.5, color),
        );
        if *sign > 0. || highlighted {
            painter.text(
                *p,
                egui::Align2::CENTER_CENTER,
                format!(
                    "{}{}",
                    if *sign < 0. { "-" } else { "" },
                    ["X", "Y", "Z"][*axis]
                ),
                egui::FontId::proportional(12.),
                if highlighted {
                    egui::Color32::WHITE
                } else {
                    egui::Color32::from_rgb(25, 29, 36)
                },
            );
        }
    }
    if response.clicked()
        && clicked_axis.is_none()
        && let Some(i) = hovered
    {
        clicked_axis = Some((axes[i].1, click_sign(view, axes[i].1, axes[i].2)));
    }
    if response.drag_started() {
        ui.ctx()
            .data_mut(|d| d.insert_temp(response.id.with("start"), view.clone()));
    }
    if let Some((axis, sign)) = clicked_axis {
        view.axis(axis, sign);
    } else if response.dragged() || axis_drag.is_some() {
        if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            if let Some(start) = ui
                .ctx()
                .data(|d| d.get_temp::<View>(response.id.with("start")))
            {
                *view = start;
            }
        } else {
            view.orbit(axis_drag.unwrap_or_else(|| ui.input(|i| i.pointer.delta())));
        }
    }
    let orbiting = response.hovered() || response.dragged() || axis_drag.is_some();
    if !with_projection {
        return enabled && orbiting;
    }
    let label = egui::Rect::from_center_size(center + egui::vec2(0., 61.), egui::vec2(108., 26.));
    let response_label = ui.interact(label, ui.id().with("projection"), egui::Sense::click());
    painter.rect_filled(
        label.shrink2(egui::vec2(7., 2.)),
        theme::BUTTON_RADIUS,
        if response_label.hovered() {
            theme::HOVER.color()
        } else {
            theme::CHROME.color()
        },
    );
    painter.text(
        label.center(),
        egui::Align2::CENTER_CENTER,
        projection_name(view),
        egui::FontId::proportional(12.),
        theme::TEXT.color(),
    );
    response_label.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Button,
            enabled,
            "Toggle perspective and orthographic projection",
        )
    });
    theme::focus(ui, &response_label);
    response_label
        .clone()
        .on_hover_text("Switch between perspective depth and parallel orthographic projection.");
    if response_label.clicked() {
        view.orthographic = !view.orthographic;
    }
    enabled && (orbiting || response_label.hovered())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn orientation_dots_flip_each_aligned_axis_and_always_restore_orthographic() {
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        let viewport = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(600., 500.));
        let center = bounds(viewport).min + egui::vec2(47., 47.);
        let frame = |view: &mut View, events| {
            ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(viewport),
                    focused: true,
                    events,
                    ..Default::default()
                },
                |ui| {
                    show(ui, view, viewport);
                },
            )
            .drop_without_applying_deltas();
        };
        let click = |view: &mut View, point| {
            for pressed in [true, false] {
                frame(
                    view,
                    vec![
                        egui::Event::PointerMoved(point),
                        egui::Event::PointerButton {
                            pos: point,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                );
            }
            // The next paint updates dot depth/order after the camera changes.
            frame(view, vec![]);
        };
        for axis in 0..3 {
            for sign in [-1., 1.] {
                let mut view = View {
                    pivot: [0.2, 0.3, 0.4],
                    distance: 2.,
                    ..Default::default()
                };
                frame(&mut view, vec![]);
                let direction = [Vec3::X, Vec3::Y, Vec3::Z][axis] * sign;
                let local = view.transform().rotation.inverse() * camera::basis() * direction;
                click(&mut view, center + egui::vec2(local.x, -local.y) * 31.);
                let facing = |view: &View| {
                    (view.transform().translation - camera::point(view.pivot))
                        .normalize()
                        .dot(camera::point(direction.to_array().map(f64::from)))
                };
                assert!(view.orthographic, "{axis} {sign} must enter orthographic");
                assert!(facing(&view) > 0.9999);
                click(&mut view, center);
                assert!(view.orthographic);
                assert!(
                    facing(&view) < -0.9999,
                    "same-color click must flip {axis} {sign}"
                );
                view.orthographic = false;
                click(&mut view, center);
                assert!(
                    view.orthographic,
                    "axis clicks also replace aligned perspective: {axis} {sign}"
                );
                assert!(facing(&view) > 0.9999);
                assert_eq!(view.pivot, [0.2, 0.3, 0.4]);
                assert_eq!(view.distance, 2.);
            }
        }
    }
    #[test]
    fn restored_orientation_dots_snap_and_drag_without_changing_the_working_pivot() {
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        ctx.enable_accesskit();
        let mut view = View {
            pivot: [0.2, 0.3, 0.4],
            ..Default::default()
        };
        let pivot = view.pivot;
        let distance = view.distance;
        let viewport = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(600., 500.));
        let frame = |view: &mut View, events| {
            ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(viewport),
                    focused: true,
                    events,
                    ..Default::default()
                },
                |ui| {
                    show(ui, view, viewport);
                },
            )
        };
        frame(&mut view, vec![]).drop_without_applying_deltas();
        let output = frame(&mut view, vec![]);
        let nodes = &output
            .platform_output
            .accesskit_update
            .as_ref()
            .unwrap()
            .nodes;
        let projection = nodes
            .iter()
            .find(|(_, n)| n.label() == Some("Toggle perspective and orthographic projection"))
            .unwrap()
            .1
            .bounds()
            .unwrap();
        assert!(bounds(viewport).contains_rect(egui::Rect::from_min_max(
            egui::pos2(projection.x0 as f32, projection.y0 as f32),
            egui::pos2(projection.x1 as f32, projection.y1 as f32),
        )));
        let node = &nodes
            .iter()
            .find(|(_, n)| n.label() == Some("Top view (+Z)"))
            .unwrap()
            .1;
        let rect = node.bounds().unwrap();
        let top = egui::pos2(
            ((rect.x0 + rect.x1) / 2.) as f32,
            ((rect.y0 + rect.y1) / 2.) as f32,
        );
        output.drop_without_applying_deltas();
        for pressed in [true, false] {
            frame(
                &mut view,
                vec![
                    egui::Event::PointerMoved(top),
                    egui::Event::PointerButton {
                        pos: top,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            )
            .drop_without_applying_deltas();
        }
        assert!(view.orthographic);
        let direction = (view.transform().translation - camera::point(pivot)).normalize();
        assert!(direction.dot(camera::point([0., 0., 1.])) > 0.999);
        let start = bounds(viewport).min + egui::vec2(80., 80.);
        frame(
            &mut view,
            vec![
                egui::Event::PointerMoved(start),
                egui::Event::PointerButton {
                    pos: start,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        )
        .drop_without_applying_deltas();
        let end = start + egui::vec2(20., 12.);
        frame(&mut view, vec![egui::Event::PointerMoved(end)]).drop_without_applying_deltas();
        frame(
            &mut view,
            vec![egui::Event::PointerButton {
                pos: end,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        )
        .drop_without_applying_deltas();
        assert!(!view.orthographic, "orbiting leaves the aligned projection");
        assert_eq!(view.pivot, pivot);
        assert_eq!(view.distance, distance);
    }
}
