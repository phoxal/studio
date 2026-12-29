//! AppKit may commit an intermediate window size before the renderer presents.
//! Keep the previous frame at native scale on both sides of the action bar.
use super::*;
use objc2::{
    rc::Retained,
    runtime::{NSObjectProtocol, ProtocolObject},
};
use objc2_app_kit::{NSWindow, NSWindowDidResizeNotification};
use objc2_foundation::{NSNotification, NSNotificationCenter};
use objc2_quartz_core::{CAMetalLayer, CATransaction, kCAGravityBottomLeft, kCAGravityResize};
use std::ptr::NonNull;

pub(super) fn install(app: &mut App) {
    app.init_non_send::<Observers>().add_systems(Last, sync);
}

const FOOTER: &str = "native-footer-inset";

pub(crate) fn pin_footer(ui: &egui::Ui, seam: f32) {
    let inset = (ui.ctx().viewport_rect().bottom() - seam) * ui.ctx().zoom_factor();
    ui.ctx()
        .data_mut(|d| d.insert_temp(egui::Id::new(FOOTER), inset));
}

#[derive(Default)]
struct Observers(std::collections::HashMap<Entity, Observer>);

struct Observer {
    inset: f32,
    token: Retained<ProtocolObject<dyn NSObjectProtocol>>,
}

fn sync(
    mut observers: NonSendMut<Observers>,
    mut contexts: Query<(Entity, &RenderTarget, &mut EguiContext), Without<PrimaryEguiContext>>,
) {
    observers.0.retain(|camera, _| contexts.contains(*camera));
    for (camera, target, mut ctx) in &mut contexts {
        let RenderTarget::Window(WindowRef::Entity(entity)) = target else {
            continue;
        };
        let Some(inset) = ctx
            .get_mut()
            .data(|d| d.get_temp::<f32>(egui::Id::new(FOOTER)))
        else {
            continue;
        };
        if inset > 0.
            && observers.0.get(&camera).is_none_or(|o| o.inset != inset)
            && let Some(window) = native_window(*entity)
        {
            observers.0.insert(camera, Observer::new(&window, inset));
        }
    }
}

#[allow(unsafe_code)]
impl Observer {
    fn new(window: &NSWindow, inset: f32) -> Self {
        let callback = block2::RcBlock::new(move |note: NonNull<NSNotification>| {
            // SAFETY: NotificationCenter supplies a live notification for this callback.
            let note = unsafe { note.as_ref() };
            if objc2::MainThreadMarker::new().is_some()
                && let Some(object) = note.object()
                && let Some(window) = object.downcast_ref::<NSWindow>()
            {
                update(window, f64::from(inset));
            }
        });
        // SAFETY: Only observe this NSWindow, synchronously on the posting thread.
        // The block captures a number and never borrows the Bevy world.
        let token = unsafe {
            NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
                Some(NSWindowDidResizeNotification),
                Some(window),
                None,
                &callback,
            )
        };
        Self { inset, token }
    }
}

#[allow(unsafe_code)]
impl Drop for Observer {
    fn drop(&mut self) {
        // SAFETY: This is the token returned by the same notification center.
        unsafe { NSNotificationCenter::defaultCenter().removeObserver((*self.token).as_ref()) }
    }
}

#[allow(unsafe_code)]
fn surface(window: &NSWindow) -> Option<Retained<CAMetalLayer>> {
    let root = window.contentView()?.layer()?;
    // raw-window-metal installs a direct sublayer unless the view already has
    // a Metal backing layer. Only touch Studio's drawable.
    let root = match root.downcast::<CAMetalLayer>() {
        Ok(metal) => return Some(metal),
        Err(root) => root,
    };
    // SAFETY: AppKit's main thread owns the view and its layer tree.
    unsafe { root.sublayers()? }
        .iter()
        .find_map(|layer| layer.downcast().ok())
}

#[allow(unsafe_code)]
pub(super) fn anchor(window: &NSWindow) {
    if let Some(root) = window.contentView().and_then(|view| view.layer()) {
        let [r, g, b, _] = theme::SURFACE
            .color()
            .to_array()
            .map(|n| f64::from(n) / 255.);
        root.setBackgroundColor(Some(&objc2_core_graphics::CGColor::new_srgb(r, g, b, 1.)));
    }
    if let Some(layer) = surface(window) {
        // SAFETY: This immutable constant is exported by QuartzCore. The flipped
        // Winit view places the layer's bottom-left at the visual top-left.
        layer.setContentsGravity(unsafe { kCAGravityBottomLeft });
    }
}

#[allow(unsafe_code)]
fn update(window: &NSWindow, inset: f64) {
    let Some(layer) = surface(window) else {
        return;
    };
    let frame = layer.drawableSize().height;
    let scale = layer.contentsScale();
    let target = (layer.bounds().size.height * scale).round();
    let band = stretch_band(frame, target, inset * scale);
    // AppKit commits this change with the view's bounds. The next Metal frame
    // has the target dimensions and therefore needs no stretching at all.
    CATransaction::begin();
    CATransaction::setDisableActions(true);
    if let Some((top, height)) = band {
        let mut center = layer.contentsCenter();
        center.origin.y = top;
        center.size.height = height;
        // SAFETY: Both immutable gravity constants are exported by QuartzCore.
        layer.setContentsGravity(unsafe { kCAGravityResize });
        layer.setContentsCenter(center);
    } else {
        // A width-only change must not stretch the text.
        layer.setContentsGravity(unsafe { kCAGravityBottomLeft });
    }
    CATransaction::commit();
}

// Stretch a single blank pixel above the footer when growing. When shrinking,
// collapse only the rows that just went out of view, leaving one pixel at the seam.
fn stretch_band(frame: f64, target: f64, footer: f64) -> Option<(f64, f64)> {
    if frame == target || !frame.is_finite() || !target.is_finite() {
        return None;
    }
    let end = frame - footer.round();
    let start = frame.min(target) - footer.round() - 1.;
    (start > 0. && end > start && end <= frame).then(|| (start / frame, (end - start) / frame))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fast_resize_keeps_the_header_and_buttons_at_native_scale() {
        for scale in [1., 2.] {
            for (from, to) in [
                (285., 580.),
                (580., 296.),
                (568., 240.),
                (240., 241.),
                (241., 240.),
            ] {
                for inset in [59., 62., 97.] {
                    let frame = from * scale;
                    let target = to * scale;
                    let footer = inset * scale;
                    let (top, height) = stretch_band(frame, target, footer).unwrap();
                    let fixed_top = top * frame;
                    let fixed_bottom = (1. - top - height) * frame;
                    assert!((fixed_bottom - footer).abs() < 0.001);
                    assert!((fixed_top - (frame.min(target) - footer - 1.)).abs() < 0.001);
                    assert!(target - fixed_bottom - fixed_top >= 0.999);
                }
            }
        }
        assert_eq!(stretch_band(240., 240., 62.), None);
        assert_eq!(stretch_band(240., 0., 62.), None);
        assert_eq!(stretch_band(0., 240., 62.), None);
    }
}
