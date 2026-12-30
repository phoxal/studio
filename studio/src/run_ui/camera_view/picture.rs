//! Draw sensor pixels using the same fitted rectangle for texture and picking.
use super::{Address, CameraFrame, CameraPixels, ExecutionIdentity, View, egui};
use crate::ui::quantity;

pub(super) fn fit(
    ui: &mut egui::Ui,
    texture: &egui::TextureHandle,
    frame: &CameraFrame,
) -> Option<String> {
    let size = ui.available_size();
    let native = extent(frame);
    let scale = (size.x / native.x).min(size.y / native.y);
    if scale <= 0. {
        return None;
    }
    ui.centered_and_justified(|ui| show(ui, texture, frame, native * scale))
        .inner
}

pub(super) fn extent(frame: &CameraFrame) -> egui::Vec2 {
    egui::vec2(f32::from(frame.width), f32::from(frame.height))
}

pub(super) fn show(
    ui: &mut egui::Ui,
    texture: &egui::TextureHandle,
    frame: &CameraFrame,
    size: egui::Vec2,
) -> Option<String> {
    let (image, response) = ui.allocate_exact_size(size, egui::Sense::hover());
    response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Image,
            true,
            "Full-resolution camera frame",
        )
    });
    egui::Image::new((texture.id(), size)).paint_at(ui, image);
    if !ui.is_enabled() || !ui.rect_contains_pointer(image) {
        return None;
    }
    let position = ui.input(|input| input.pointer.hover_pos())?;
    let (x, y) = pixel(image, extent(frame), position)?;
    let index = usize::from(y) * usize::from(frame.width) + usize::from(x);
    let value = match &frame.pixels {
        CameraPixels::Rgb(rgb) => {
            let [r, g, b] = rgb[index];
            format!("RGB {r}, {g}, {b}")
        }
        CameraPixels::Depth(mm) => match mm[index] {
            0 => "No depth return".into(),
            z => format!(
                "Depth {}",
                quantity::display_length(ui.ctx(), f64::from(z) / 1000.)
            ),
        },
    };

    let step = image.size() / extent(frame);
    if step.min_elem() >= 5. {
        let start = image.min + step * egui::vec2(f32::from(x), f32::from(y));
        let rect = egui::Rect::from_min_size(start, step);
        let painter = ui.painter_at(image);
        for (color, kind) in [
            (egui::Color32::BLACK, egui::StrokeKind::Outside),
            (egui::Color32::WHITE, egui::StrokeKind::Inside),
        ] {
            painter.rect_stroke(rect, 0, (1., color), kind);
        }
    }
    Some(format!("Pixel {x}, {y}   {value}"))
}

// The right and bottom edges belong to the padding, not the next row.
fn pixel(image: egui::Rect, native: egui::Vec2, position: egui::Pos2) -> Option<(u16, u16)> {
    if !image.is_positive() || !image.contains(position) {
        return None;
    }
    let at = (position - image.min) / image.size() * native;
    (at.x < native.x && at.y < native.y).then_some((at.x as u16, at.y as u16))
}

#[test]
fn picking_has_the_same_top_left_origin_as_the_raw_sensor() {
    let image = egui::Rect::from_min_size(egui::pos2(-10., 25.), egui::vec2(247., 145.));
    let native = egui::vec2(29., 17.);
    let at = |point| pixel(image, native, point);
    assert_eq!(at(image.min), Some((0, 0)));
    assert_eq!(at(image.center()), Some((14, 8)));
    assert_eq!(at(image.max - egui::Vec2::splat(0.1)), Some((28, 16)));
    for point in [
        image.max,
        image.right_top(),
        image.left_bottom(),
        image.min - egui::Vec2::splat(0.1),
    ] {
        assert_eq!(at(point), None);
    }
}

#[derive(Clone)]
struct Texture {
    capture: ExecutionIdentity,
    sensor: Address,
    sampled_at_ns: u64,
    handle: egui::TextureHandle,
}

pub(super) fn texture(
    ctx: &egui::Context,
    view: &View<'_>,
    sampled_at_ns: u64,
    frame: &CameraFrame,
) -> egui::TextureHandle {
    let key = egui::Id::new(("camera-frame-texture", view.sensor));
    let cached = ctx.data(|data| data.get_temp::<Texture>(key));
    if let Some(cached) = &cached
        && cached.capture == view.observation.identity
        && cached.sensor == *view.sensor
        && cached.sampled_at_ns == sampled_at_ns
    {
        return cached.handle.clone();
    }
    let size = [usize::from(frame.width), usize::from(frame.height)];
    let pixels = match &frame.pixels {
        CameraPixels::Rgb(values) => egui::ColorImage::from_rgb(size, values.as_flattened()),
        CameraPixels::Depth(values) => egui::ColorImage::new(
            size,
            values
                .iter()
                .map(|&depth| {
                    crate::run_ui::physical_capabilities::depth_pixel(depth, view.model.max_m)
                })
                .collect(),
        ),
    };
    let handle = if let Some(cached) = cached {
        let mut handle = cached.handle;
        // Full replacements allocate a new Bevy image before the render
        // thread can bind it. Keep the existing GPU resource for a stream.
        if handle.size() == size {
            handle.set_partial([0, 0], pixels, egui::TextureOptions::NEAREST);
        } else {
            handle.set(pixels, egui::TextureOptions::NEAREST);
        }
        handle
    } else {
        ctx.load_texture("Sensor frame", pixels, egui::TextureOptions::NEAREST)
    };
    ctx.data_mut(|data| {
        data.insert_temp(
            key,
            Texture {
                capture: view.observation.identity.clone(),
                sensor: view.sensor.clone(),
                sampled_at_ns,
                handle: handle.clone(),
            },
        )
    });
    handle
}
