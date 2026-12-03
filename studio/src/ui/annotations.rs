//! Viewport text stays out of current overlay surfaces without relocating model references.
use bevy_egui::egui;

/// Keep projected occurrence tags below the viewport's fixed status captions.
pub(crate) const TOP_CAPTION_HEIGHT: f32 = 64.;

#[derive(Clone)]
struct Region {
    painter: egui::Painter,
    shapes: std::ops::Range<usize>,
    rect: egui::Rect,
}
#[derive(Clone, Default)]
struct Frame {
    regions: Vec<Region>,
    overlays: Vec<egui::Rect>,
}
fn key(ctx: &egui::Context) -> egui::Id {
    egui::Id::new(("viewport-annotations", ctx.viewport_id()))
}
pub fn begin(ctx: &egui::Context) {
    let key = key(ctx);
    ctx.data_mut(|d| {
        d.insert_temp(key.with("active"), true);
        d.insert_temp(key, Frame::default());
    });
}
/// Paint one caption or object label normally, retaining its shapes for final occlusion.
pub fn paint<R>(painter: &egui::Painter, rect: egui::Rect, contents: impl FnOnce() -> R) -> R {
    let next = || {
        painter.ctx().graphics(|graphics| {
            graphics
                .get(painter.layer_id())
                .map_or(0, |list| list.next_idx().0)
        })
    };
    let start = next();
    let result = contents();
    let end = next();
    let key = key(painter.ctx());
    painter.ctx().data_mut(|d| {
        if d.get_temp::<bool>(key.with("active")) == Some(true) {
            d.get_temp_mut_or_default::<Frame>(key)
                .regions
                .push(Region {
                    painter: painter.clone(),
                    shapes: start..end,
                    rect,
                });
        }
    });
    result
}
/// Register an overlay after measuring it, including its first visible or moved frame.
pub fn protect(ctx: &egui::Context, rect: egui::Rect) {
    let key = key(ctx);
    ctx.data_mut(|d| {
        if d.get_temp::<bool>(key.with("active")) == Some(true) {
            d.get_temp_mut_or_default::<Frame>(key).overlays.push(rect);
        }
    });
}
pub(crate) fn overlay_bounds(ctx: &egui::Context) -> Vec<egui::Rect> {
    let key = key(ctx);
    ctx.data_mut(|data| data.get_temp_mut_or_default::<Frame>(key).overlays.clone())
}
pub fn finish(ctx: &egui::Context) {
    let key = key(ctx);
    let frame = ctx.data_mut(|d| {
        d.remove_temp::<bool>(key.with("active"));
        d.remove_temp::<Frame>(key).unwrap_or_default()
    });
    for region in frame.regions {
        if frame
            .overlays
            .iter()
            .any(|overlay| overlay.expand(2.).intersects(region.rect))
        {
            for index in region.shapes {
                region
                    .painter
                    .set(egui::layers::ShapeIdx(index), egui::Shape::Noop);
            }
        }
    }
}
