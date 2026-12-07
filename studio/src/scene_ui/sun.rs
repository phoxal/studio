//! Direction control and shaded reference sphere for the authored world sun.
use crate::{source::WorldLighting, ui::theme, viewport::lighting::sun_direction};
use bevy::math::Vec3;
use bevy_egui::egui::{self, Align2, Color32, FontId, Pos2, Stroke, Vec2, pos2, vec2};

pub(super) const GLOBE_WIDTH: f32 = 108.;

pub(super) fn globe(ui: &mut egui::Ui, light: &mut WorldLighting) {
    let (rect, mut response) =
        ui.allocate_exact_size(Vec2::splat(GLOBE_WIDTH), egui::Sense::click_and_drag());
    if response.clicked() {
        response.request_focus();
    }
    let mut motion = pointer_motion(ui, &response);
    if response.has_focus() {
        ui.memory_mut(|memory| {
            memory.set_focus_lock_filter(
                response.id,
                egui::EventFilter {
                    horizontal_arrows: true,
                    vertical_arrows: true,
                    ..Default::default()
                },
            );
        });
        motion += ui.input_mut(|input| {
            let mut delta = Vec2::ZERO;
            for (key, step) in [
                (egui::Key::ArrowLeft, vec2(-1., 0.)),
                (egui::Key::ArrowRight, vec2(1., 0.)),
                (egui::Key::ArrowUp, vec2(0., -1.)),
                (egui::Key::ArrowDown, vec2(0., 1.)),
            ] {
                if input.consume_key(egui::Modifiers::NONE, key) {
                    delta += step;
                }
            }
            delta
        });
    }
    if motion != Vec2::ZERO {
        rotate(light, motion);
        response.mark_changed();
    }

    let painter = ui.painter_at(rect);
    let border = if response.hovered() || response.dragged() {
        theme::BORDER.color()
    } else {
        theme::DIVIDER.color()
    };
    painter.rect(
        rect,
        theme::BUTTON_RADIUS,
        theme::INPUT.color(),
        Stroke::new(1., border),
        egui::StrokeKind::Inside,
    );
    paint_world(&painter, rect.center() - vec2(0., 6.), *light);
    painter.text(
        rect.center_bottom() - vec2(0., 7.),
        Align2::CENTER_BOTTOM,
        "Drag to aim",
        FontId::proportional(10.),
        theme::SECONDARY.color(),
    );
    response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Other,
            ui.is_enabled(),
            "Sun direction preview",
        )
    });
    ui.ctx().accesskit_node_builder(response.id, |node| {
        node.set_description("Drag horizontally to change azimuth and vertically to change elevation. Arrow keys adjust the focused globe.");
    });
    theme::focus(ui, &response);
    response.on_hover_and_drag_cursor(egui::CursorIcon::Grab);
}

#[derive(Clone, Copy, Default)]
struct GlobeDrag {
    last: Pos2,
    moved: bool,
}

fn pointer_motion(ui: &egui::Ui, response: &egui::Response) -> Vec2 {
    let id = response.id.with("globe-drag");
    let prior = ui.data_mut(|data| data.remove_temp::<GlobeDrag>(id));
    let (press, release, pointer, down, focused) = crate::ui::panels::primary_pointer(ui);
    if !response.enabled() || !focused || egui::Popup::is_any_open(ui.ctx()) {
        return Vec2::ZERO;
    }
    let drag = match press {
        Some(at) => (response.interact_rect.contains(at)
            && ui.ctx().layer_id_at(at) == Some(response.layer_id))
        .then_some(GlobeDrag {
            last: at,
            moved: false,
        }),
        None => prior,
    };
    let (Some(mut drag), Some(pointer)) = (drag, release.or(pointer)) else {
        return Vec2::ZERO;
    };
    // Use the release position too, including when motion and release share a frame.
    let delta = pointer - drag.last;
    drag.moved |= delta.length_sq() >= 9.;
    if drag.moved {
        drag.last = pointer;
    }
    if down && release.is_none() {
        ui.data_mut(|data| data.insert_temp(id, drag));
    }
    if drag.moved { delta } else { Vec2::ZERO }
}

fn rotate(light: &mut WorldLighting, motion: Vec2) {
    if motion.x != 0. {
        light.azimuth_deg =
            (light.azimuth_deg + f64::from(motion.x) + 180.).rem_euclid(360.) - 180.;
    }
    light.elevation_deg = (light.elevation_deg - f64::from(motion.y)).clamp(-90., 90.);
}

fn paint_world(painter: &egui::Painter, center: Pos2, light: WorldLighting) {
    const RADIUS: f32 = 36.;
    const RINGS: u32 = 16;
    const SIDES: u32 = 64;
    let front = Vec3::new(-2., -2., 1.).normalize();
    let right = Vec3::Z.cross(front).normalize();
    let up = front.cross(right);
    let project = |normal: Vec3| center + RADIUS * vec2(normal.dot(right), -normal.dot(up));
    let sun = Vec3::from_array(sun_direction(light).map(|v| v as f32));

    let mut sphere = egui::Mesh::default();
    for ring in 0..=RINGS {
        let (radial, depth) = (ring as f32 / RINGS as f32 * std::f32::consts::FRAC_PI_2).sin_cos();
        for side in 0..SIDES {
            let (y, x) = (side as f32 / SIDES as f32 * std::f32::consts::TAU).sin_cos();
            let normal = front * depth + (right * x + up * y) * radial;
            let diffuse = normal.dot(sun).max(0.);
            let color = Color32::from_rgb(
                (30. + 170. * diffuse) as u8,
                (43. + 147. * diffuse) as u8,
                (58. + 104. * diffuse) as u8,
            );
            sphere.colored_vertex(center + radial * RADIUS * vec2(x, -y), color);
            if ring > 0 {
                let a = (ring - 1) * SIDES + side;
                let b = (ring - 1) * SIDES + (side + 1) % SIDES;
                sphere.add_triangle(a, b, a + SIDES);
                sphere.add_triangle(b, b + SIDES, a + SIDES);
            }
        }
    }
    painter.add(egui::Shape::mesh(sphere));

    let equator = |t: f32| Vec3::new(t.cos(), t.sin(), 0.);
    let meridian = |t: f32| Vec3::new(t.cos(), 0., t.sin());
    for circle in [equator as fn(f32) -> Vec3, meridian] {
        let mut previous = circle(0.);
        for segment in 1..=64 {
            let next = circle(segment as f32 / 64. * std::f32::consts::TAU);
            if previous.dot(front) >= 0. && next.dot(front) >= 0. {
                painter.line_segment(
                    [project(previous), project(next)],
                    Stroke::new(1., Color32::from_white_alpha(58)),
                );
            }
            previous = next;
        }
    }
    painter.circle_stroke(center, RADIUS, Stroke::new(1., theme::BORDER.color()));

    let marker = project(sun);
    let on_near_side = sun.dot(front) >= 0.;
    let gold = theme::PIVOT;
    painter.circle_filled(marker, 8., theme::INPUT.color());
    painter.circle(
        marker,
        4.5,
        if on_near_side {
            gold
        } else {
            theme::INPUT.color()
        },
        Stroke::new(1.2, gold),
    );
    for ray in 0..8 {
        let (y, x) = (ray as f32 * std::f32::consts::FRAC_PI_4).sin_cos();
        let direction = vec2(x, y);
        painter.line_segment(
            [marker + direction * 6.2, marker + direction * 9.],
            Stroke::new(1., gold),
        );
    }
    painter.text(
        pos2(center.x, center.y - RADIUS - 4.),
        Align2::CENTER_CENTER,
        "+Z",
        FontId::proportional(9.),
        theme::SECONDARY.color(),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn globe_gestures_update_the_draft_angles() {
        let ctx = egui::Context::default();
        let mut light = WorldLighting {
            azimuth_deg: 0.,
            elevation_deg: 20.,
            ..WorldLighting::default()
        };
        let mut frame = |events| {
            ctx.run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| {
                    globe(ui, &mut light);
                },
            )
            .drop_without_applying_deltas();
            (light.azimuth_deg, light.elevation_deg)
        };
        let start = pos2(60., 60.);
        let end = start + vec2(30., -10.);
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(vec![]);
        frame(vec![egui::Event::PointerMoved(start), button(start, true)]);
        assert_eq!(frame(vec![egui::Event::PointerMoved(end)]), (30., 30.));
        frame(vec![button(end, false)]);
        frame(vec![button(end, true)]);
        frame(vec![button(end, false)]);
        assert_eq!(
            frame(vec![egui::Event::Key {
                key: egui::Key::ArrowDown,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }]),
            (30., 29.)
        );
        assert_eq!(
            frame(vec![
                egui::Event::PointerMoved(start),
                button(start, true),
                egui::Event::PointerMoved(end),
                button(end, false),
            ]),
            (60., 39.)
        );
        frame(vec![egui::Event::PointerMoved(end), button(end, true)]);
        assert_eq!(
            frame(vec![egui::Event::PointerMoved(start), button(start, false)]),
            (30., 29.)
        );
    }

    #[test]
    fn dragging_the_globe_wraps_azimuth_and_limits_elevation_at_the_poles() {
        let mut light = WorldLighting {
            azimuth_deg: 175.,
            elevation_deg: 80.,
            ..WorldLighting::default()
        };
        rotate(&mut light, vec2(20., -30.));
        assert_eq!((light.azimuth_deg, light.elevation_deg), (-165., 90.));
        rotate(&mut light, vec2(-20., 190.));
        assert_eq!((light.azimuth_deg, light.elevation_deg), (175., -90.));
        rotate(&mut light, vec2(0., -90.));
        assert_eq!((light.azimuth_deg, light.elevation_deg), (175., 0.));
    }
}
