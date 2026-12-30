//! Read the composed viewport or a temporary independent camera through the Studio renderer.
use bevy::ecs::{observer::On, system::SystemParam};
use bevy::prelude::*;
use bevy::render::view::screenshot::{Screenshot, ScreenshotCaptured};
use bevy::window::PrimaryWindow;
use bevy_egui::{EguiZoomFactor, PrimaryEguiContext};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::time::{Duration, Instant};
use tokio::sync::oneshot;

use super::{Session, hex};
use crate::{
    app::Editor,
    viewport::{self, SceneCamera, independent, png},
};

const READBACK_TIMEOUT: Duration = Duration::from_secs(4);
const OVERLAY_TIMEOUT: Duration = Duration::from_secs(12);

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Header {
    pub(super) entry: PathBuf,
    pub(super) document_revision: String,
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) bytes: usize,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub(super) view: Option<independent::View>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub(super) attachment_fit: Option<independent::FitSummary>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Crop {
    position: UVec2,
    size: UVec2,
    window: UVec2,
}

pub(super) struct Capture {
    pub(super) entry: PathBuf,
    pub(super) view: Option<independent::View>,
    pub(super) reply: oneshot::Sender<Result<Frame, String>>,
}

pub(super) struct Frame {
    image: Image,
    crop: Crop,
    session: Session,
    view: Option<independent::View>,
    attachment_fit: Option<independent::FitSummary>,
}

enum Source {
    Current {
        canvas: bevy_egui::egui::Rect,
    },
    Independent {
        scene: independent::Scene,
        view: independent::View,
        warmup_frames: u8,
    },
}

struct Pending {
    screenshot: Option<Entity>,
    crop: Crop,
    source: Source,
    started: Instant,
    active: Option<PathBuf>,
    session: Session,
    reply: oneshot::Sender<Result<Frame, String>>,
}

#[derive(Default, Resource)]
pub(crate) struct State(Option<Pending>);

impl State {
    pub(crate) fn pending(&self) -> bool {
        self.0.is_some()
    }
}

#[derive(SystemParam)]
pub(super) struct Renderer<'w, 's> {
    commands: Commands<'w, 's>,
    state: ResMut<'w, State>,
    window: Query<'w, 's, &'static Window, With<PrimaryWindow>>,
    camera: Query<'w, 's, &'static Camera, With<SceneCamera>>,
    zoom: Query<'w, 's, &'static EguiZoomFactor, With<PrimaryEguiContext>>,
    independent: independent::Renderer<'w, 's>,
}

impl Renderer<'_, '_> {
    pub(super) fn advance(&mut self) {
        let expired = self.state.0.as_ref().is_some_and(|pending| {
            let limit = match &pending.source {
                Source::Independent { view, .. } if view.overlay.is_some() => OVERLAY_TIMEOUT,
                _ => READBACK_TIMEOUT,
            };
            pending.reply.is_closed() || pending.started.elapsed() >= limit
        });
        if expired {
            self.reject("Studio could not read the viewport in time".into());
            return;
        }
        if let Some(pending) = self.state.0.as_mut()
            && pending.screenshot.is_none()
            && let Source::Independent {
                scene,
                warmup_frames,
                ..
            } = &mut pending.source
        {
            match scene.poll_fit(&mut self.commands) {
                Ok(true) => {}
                Ok(false) => return,
                Err(error) => {
                    self.reject(error);
                    return;
                }
            }
            if *warmup_frames == 0 {
                pending.screenshot = Some(
                    self.commands
                        .spawn(Screenshot::image(scene.target.clone()))
                        .observe(ready)
                        .id(),
                );
            } else {
                *warmup_frames -= 1;
                crate::preparation::wake();
            }
        }
    }

    fn reject(&mut self, reason: String) {
        let Some(pending) = self.state.0.take() else {
            return;
        };
        if let Some(entity) = pending.screenshot {
            self.commands.entity(entity).try_despawn();
        }
        if let Source::Independent { scene, .. } = pending.source {
            self.commands.entity(scene.root).try_despawn();
        }
        let _ = pending.reply.send(Err(reason));
    }

    pub(super) fn capture(&mut self, editor: &Editor, session: Option<Session>, request: Capture) {
        if request.reply.is_closed() {
            return;
        }
        match self.start(editor, session, &request.entry, request.view) {
            Ok((session, source, screenshot, crop)) => {
                self.state.0 = Some(Pending {
                    screenshot,
                    crop,
                    source,
                    started: Instant::now(),
                    active: editor.active.clone(),
                    session,
                    reply: request.reply,
                });
                crate::preparation::wake();
            }
            Err(error) => {
                let _ = request.reply.send(Err(error));
            }
        }
    }

    fn start(
        &mut self,
        editor: &Editor,
        session: Option<Session>,
        entry: &std::path::Path,
        view: Option<independent::View>,
    ) -> Result<(Session, Source, Option<Entity>, Crop), String> {
        editor.require_no_design_draft()?;
        let session = session
            .filter(|session| session.entry.as_path() == entry)
            .ok_or("Studio switched to another Project before capture")?;
        if self.state.pending() {
            return Err("Studio is already capturing the viewport".into());
        }
        if !crate::workbench::has_model_viewport(editor) {
            return Err("Open a model viewport in the selected Studio session".into());
        }
        if let Some(view) = view {
            let scene = self.independent.spawn(
                &mut self.commands,
                editor,
                &view,
                independent::SIZE,
                None,
            )?;
            let crop = Crop {
                position: UVec2::ZERO,
                size: independent::SIZE,
                window: independent::SIZE,
            };
            // Give Bevy a normal draw before installing the one-frame screenshot attachment.
            let warmup_frames = if view.overlay.is_some() { 3 } else { 1 };
            let source = Source::Independent {
                scene,
                view,
                warmup_frames,
            };
            return Ok((session, source, None, crop));
        }
        let crop = self.crop(editor)?;
        let screenshot = self
            .commands
            .spawn(Screenshot::primary_window())
            .observe(ready)
            .id();
        let source = Source::Current {
            canvas: editor.canvas,
        };
        Ok((session, source, Some(screenshot), crop))
    }

    fn crop(&self, editor: &Editor) -> Result<Crop, String> {
        let window = self
            .window
            .single()
            .map_err(|_| "Studio has no primary window")?;
        let size = window.physical_size();
        if u64::from(size.x) * u64::from(size.y) > png::MAX_WINDOW_PIXELS as u64 {
            return Err("The Studio window exceeds the viewport capture size limit".into());
        }
        let scale = window.scale_factor() * self.zoom.single().map_or(1., |zoom| zoom.zoom_factor);
        let current = viewport::canvas_viewport(editor.canvas, scale, size)
            .ok_or("The selected Studio viewport has no visible area")?;
        let rendered = self
            .camera
            .single()
            .ok()
            .and_then(|camera| camera.viewport.as_ref())
            .ok_or("The Studio camera is still preparing")?;
        if rendered.physical_position != current.physical_position
            || rendered.physical_size != current.physical_size
        {
            return Err("The Studio viewport layout changed. Retry capture.".into());
        }
        Ok(Crop {
            position: current.physical_position,
            size: current.physical_size,
            window: size,
        })
    }
}

fn ready(
    mut event: On<ScreenshotCaptured>,
    mut state: ResMut<State>,
    editor: Res<Editor>,
    mut commands: Commands,
) {
    if state
        .0
        .as_ref()
        .is_none_or(|pending| pending.screenshot != Some(event.entity))
    {
        return;
    }
    let pending = state.0.take().unwrap();
    let (view, attachment_fit, same_view) = match pending.source {
        Source::Current { canvas } => (
            None,
            None,
            editor.active == pending.active
                && editor.canvas == canvas
                && crate::workbench::has_model_viewport(&editor),
        ),
        Source::Independent { scene, view, .. } => {
            commands.entity(scene.root).try_despawn();
            (Some(view), scene.fit, true)
        }
    };
    if pending.reply.is_closed() {
        return;
    }
    if let Err(error) = editor.require_no_design_draft() {
        let _ = pending.reply.send(Err(error));
        return;
    }
    let same_source = editor.session.as_ref().is_some_and(|session| {
        session.entry == pending.session.entry.as_path()
            && hex(session.root().digest().as_bytes()) == pending.session.document_revision
    });
    if !same_source || !same_view {
        let _ = pending.reply.send(Err(
            "The Studio view changed during capture. Retry capture.".into(),
        ));
        return;
    }
    let frame = Frame {
        image: std::mem::take(&mut event.event_mut().image),
        crop: pending.crop,
        session: pending.session,
        view,
        attachment_fit,
    };
    let _ = pending.reply.send(Ok(frame));
}

impl Frame {
    pub(super) fn encode(self) -> Result<(Header, Vec<u8>), String> {
        let (width, height) = (self.crop.size.x, self.crop.size.y);
        let png = encode(self.image, self.crop)?;
        let header = Header {
            entry: self.session.entry,
            document_revision: self.session.document_revision,
            width,
            height,
            bytes: png.len(),
            view: self.view,
            attachment_fit: self.attachment_fit,
        };
        Ok((header, png))
    }
}

fn encode(image: Image, crop: Crop) -> Result<Vec<u8>, String> {
    let image = image
        .try_into_dynamic()
        .map_err(|error| error.to_string())?;
    if (image.width(), image.height()) != (crop.window.x, crop.window.y) {
        return Err("The Studio window resized during capture. Retry capture.".into());
    }
    let end = crop.position.saturating_add(crop.size);
    if crop.size.x == 0 || crop.size.y == 0 || end.x > crop.window.x || end.y > crop.window.y {
        return Err("The requested viewport lies outside the rendered window".into());
    }
    let region = image
        .crop_imm(crop.position.x, crop.position.y, crop.size.x, crop.size.y)
        .into_rgb8();
    png::encode(&region)
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::asset::RenderAssetUsages;
    use image::{DynamicImage, Rgba, RgbaImage};

    #[test]
    fn crops_the_composited_window_to_physical_viewport_pixels() {
        let image = Image::from_dynamic(
            DynamicImage::ImageRgba8(RgbaImage::from_fn(8, 6, |x, y| {
                Rgba([x as u8, y as u8, 200, 255])
            })),
            true,
            RenderAssetUsages::MAIN_WORLD,
        );
        let crop = Crop {
            position: UVec2::new(2, 3),
            size: UVec2::new(4, 2),
            window: UVec2::new(8, 6),
        };
        let encoded = encode(image.clone(), crop).unwrap();
        let decoded = image::load_from_memory(&encoded).unwrap().into_rgb8();
        assert_eq!(decoded.dimensions(), (4, 2));
        assert_eq!(decoded.get_pixel(0, 0).0, [2, 3, 200]);
        assert_eq!(decoded.get_pixel(3, 1).0, [5, 4, 200]);
        assert!(
            encode(
                image,
                Crop {
                    window: UVec2::new(9, 6),
                    ..crop
                }
            )
            .unwrap_err()
            .contains("resized")
        );
    }
}
