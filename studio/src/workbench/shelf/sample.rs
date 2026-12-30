//! Small, legible silhouettes at the size of the shelf, independent of the scene camera.
use super::{Device, Part, RoomPart, egui};
use egui::{Color32 as Color, Stroke, pos2, vec2};

pub(super) fn paint(ui: &egui::Ui, center: egui::Pos2, part: Part, scale: f32) {
    match part {
        Part::Room(part) => block(ui, center, part, scale),
        Part::Device(Device::Motor) => motor(ui.painter(), center),
        Part::Device(Device::Camera) => camera(ui.painter(), center),
    }
}

fn motor(p: &egui::Painter, c: egui::Pos2) {
    let edge = Stroke::new(1., Color::from_rgb(79, 98, 109));
    for n in 0..=6 {
        let color = Color::from_gray(20 + n * 3);
        p.circle(
            c + vec2(f32::from(n) - 3., 0.),
            18.5,
            color,
            if n == 0 { edge } else { Stroke::NONE },
        );
    }
    let center = c + vec2(3., 0.);
    for n in 0..20 {
        let axis = egui::Vec2::angled(n as f32 * std::f32::consts::TAU / 20.);
        p.line_segment(
            [center + 14. * axis, center + 18. * axis],
            Stroke::new(1.7, Color::from_gray(63)),
        );
    }
    p.circle(center, 13., Color::from_rgb(69, 82, 91), edge);
    p.circle(
        center,
        10.,
        Color::from_rgb(113, 131, 141),
        Stroke::new(0.9, Color::from_gray(169)),
    );
    p.circle(center, 5., Color::from_rgb(53, 66, 79), edge);
    p.circle_filled(center, 2., Color::from_gray(157));
    for n in 0..6 {
        p.circle_filled(
            center + egui::Vec2::angled(n as f32 * std::f32::consts::TAU / 6.) * 7.5,
            1.1,
            Color::from_gray(39),
        );
    }
}

fn camera(p: &egui::Painter, c: egui::Pos2) {
    let front = egui::Rect::from_center_size(c + vec2(-1., 1.5), vec2(58., 16.));
    p.rect_filled(
        front.translate(vec2(3., -4.)),
        7,
        Color::from_rgb(162, 181, 190),
    );
    p.rect_filled(front, 7, Color::from_gray(228));
    p.rect_filled(front.shrink(1.5), 6, Color::from_rgb(22, 31, 37));
    for x in [-20., -7., 6., 20.] {
        let center = pos2(front.center().x + x, front.center().y);
        let lens = if x == -7. { 2.3 } else { 3.8 };
        p.circle(
            center,
            lens,
            Color::from_rgb(19, 38, 53),
            Stroke::new(0.9, Color::from_gray(98)),
        );
        p.circle_filled(center, 1.9, Color::from_rgb(43, 82, 111));
        p.circle_filled(center - vec2(0.7, 0.7), 0.8, Color::from_rgb(134, 211, 245));
    }
}
/// An axonometric view of the same dimensions and color used for the physical part.
fn block(ui: &egui::Ui, center: egui::Pos2, part: RoomPart, scale: f32) {
    let [x, y, z] = part.size().map(|n| n as f32);
    let unit = scale
        * match part {
            RoomPart::Box => 80.,
            RoomPart::Chassis => 163.,
        };
    let u = egui::vec2(0.9, 0.42) * (x * unit);
    let v = egui::vec2(-0.88, 0.42) * (y * unit);
    let w = egui::vec2(0., z * unit);
    let a = center - (u + v + w) * 0.5;
    let (b, c, d) = (a + u, a + u + v, a + v);
    for (points, shade) in [
        ([d, c, c + w, d + w], 0.87),
        ([c, b, b + w, c + w], 0.68),
        ([a, b, c, d], 1.22),
    ] {
        let color = part.color().map(|n| (n * shade * 255.) as u8);
        ui.painter().add(egui::Shape::convex_polygon(
            points.into(),
            egui::Color32::from_rgb(color[0], color[1], color[2]),
            egui::Stroke::new(0.8, egui::Color32::from_white_alpha(66)),
        ));
    }
}
