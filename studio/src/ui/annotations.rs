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
/// Projected controls must stay clickable, so place them outside overlays
/// before allocating any hit targets. Passive labels can still be occluded.
pub(crate) fn obstacles(ctx: &egui::Context) -> Vec<egui::Rect> {
    let key = key(ctx);
    ctx.data_mut(|d| d.get_temp_mut_or_default::<Frame>(key).overlays.clone())
}

pub(crate) fn covered(ctx: &egui::Context, point: egui::Pos2) -> bool {
    let key = key(ctx);
    ctx.data_mut(|d| {
        d.get_temp_mut_or_default::<Frame>(key)
            .overlays
            .iter()
            .any(|rect| rect.contains(point))
    })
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

/// Find a free side of the projected object, falling back to an inset for a close-up.
pub(crate) fn position(
    body: egui::Rect,
    available: egui::Rect,
    size: egui::Vec2,
    placed: &[egui::Rect],
    focused: bool,
) -> Option<egui::Rect> {
    const GAP: f32 = 13.;
    if size.x > available.width() || size.y > available.height() {
        return None;
    }
    let x = body.center().x - size.x * 0.5;
    let y = body.center().y - size.y * 0.5;
    let at = |x: f32, y: f32| {
        egui::Rect::from_min_size(
            egui::pos2(
                x.clamp(available.left(), available.right() - size.x),
                y.clamp(available.top(), available.bottom() - size.y),
            ),
            size,
        )
    };
    [
        at(x, body.top() - size.y - GAP),
        at(x, body.bottom() + GAP),
        at(body.right() + GAP, y),
        at(body.left() - size.x - GAP, y),
    ]
    .into_iter()
    .filter(|rect| !rect.intersects(body))
    .chain(focused.then(|| at(x, body.top().max(available.top()) + GAP)))
    .find(|rect| {
        !placed
            .iter()
            .any(|other| other.expand(4.).intersects(*rect))
    })
}

/// Keep transient values by the pointer and away from the navigation controls.
/// These shapes never consume a mouse release.
pub(crate) fn feedback(
    ui: &egui::Ui,
    canvas: egui::Rect,
    at: egui::Pos2,
    headline: &str,
    detail: &str,
) {
    use crate::ui::{theme, typography, widgets};
    let painter = ui.painter().with_clip_rect(canvas);
    let available = canvas.shrink(10.);
    let width = (available.width() - 20.).clamp(48., 380.);
    let title = painter.layout(
        headline.into(),
        typography::semibold(13.),
        theme::TEXT.color(),
        width,
    );
    let help = painter.layout(
        detail.into(),
        egui::FontId::proportional(12.),
        theme::SECONDARY.color(),
        width,
    );
    let size = egui::vec2(
        title.size().x.max(help.size().x) + 20.,
        title.size().y + help.size().y + 17.,
    );
    let mut placed = obstacles(ui.ctx());
    placed.push(widgets::orientation::bounds(canvas).expand(8.));
    let Some(rect) = position(
        egui::Rect::from_center_size(at, egui::Vec2::splat(18.)),
        available,
        size,
        &placed,
        false,
    ) else {
        return;
    };
    protect(ui.ctx(), rect);
    painter.add(
        widgets::surface::Surface::Floating
            .frame()
            .inner_margin(0.)
            .paint(rect),
    );
    let start = rect.min + egui::vec2(10., 7.);
    let next = start + egui::vec2(0., title.size().y + 3.);
    painter.galley(start, title, theme::TEXT.color());
    painter.galley(next, help, theme::SECONDARY.color());
}
