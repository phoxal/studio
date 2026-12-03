//! Render the saved document through the independent viewport camera without a window.
use super::{independent, png, section::SavedSection};
use crate::app::Editor;
use bevy::{
    ecs::observer::On,
    prelude::*,
    render::{
        RenderApp, RenderPlugin,
        pipelined_rendering::PipelinedRenderingPlugin,
        render_resource::{PipelineCache, PollType},
        renderer::RenderDevice,
        view::screenshot::{Screenshot, ScreenshotCaptured},
    },
    window::ExitCondition,
    winit::WinitPlugin,
};
use serde::Serialize;
use std::{
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

const TIMEOUT: Duration = Duration::from_secs(20);
pub(crate) const THUMBNAIL_SIZE: UVec2 = UVec2::new(640, 360);
pub(crate) const THUMBNAIL_RENDERING: &str = "rendering";

#[derive(Serialize)]
pub(crate) struct View {
    #[serde(rename = "view")]
    pub camera: independent::View,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub section: Option<SavedSection>,
}

#[derive(Serialize)]
pub(crate) struct Report {
    path: PathBuf,
    entry: PathBuf,
    document_revision: String,
    width: u32,
    height: u32,
    #[serde(flatten)]
    view: View,
    #[serde(skip_serializing_if = "Option::is_none")]
    attachment_fit: Option<independent::FitSummary>,
}

#[derive(Resource)]
struct Capture {
    size: UVec2,
    view: Option<independent::View>,
    prepared_fit: Option<crate::assets::attachment_fit::Inspection>,
    scene: Option<independent::Scene>,
    ready: bool,
    result: Option<Result<Image, String>>,
}

pub(crate) fn render(
    source: &Path,
    output: &Path,
    view: View,
    cancel: &AtomicBool,
) -> Result<Report, String> {
    render_saved(source, output, view, independent::SIZE, None, cancel, || {})
}

pub(crate) fn render_thumbnail(
    source: &Path,
    output: &Path,
    light: bool,
    geometry_ready: impl FnOnce(),
) -> Result<(), String> {
    use bevy_egui::egui::Theme;
    render_saved(
        source,
        output,
        View {
            camera: independent::View {
                preset: independent::Preset::Isometric,
                target: None,
                isolate: false,
                overlay: None,
            },
            section: None,
        },
        THUMBNAIL_SIZE,
        Some(if light { Theme::Light } else { Theme::Dark }),
        &AtomicBool::new(false),
        geometry_ready,
    )?;
    Ok(())
}

fn render_saved(
    source: &Path,
    output: &Path,
    mut view: View,
    size: UVec2,
    theme: Option<bevy_egui::egui::Theme>,
    cancel: &AtomicBool,
    geometry_ready: impl FnOnce(),
) -> Result<Report, String> {
    png::require_new(output)?;
    let mut editor = Editor::saved_view(source, cancel)?;
    if let Some(section) = &mut view.section {
        section.configure(&mut editor, cancel)?;
    }
    let prepared_fit = independent::prepare_fit(&editor, &view.camera, cancel)?;
    geometry_ready();
    let root = editor.session.as_ref().expect("saved view has a source");
    let entry = root.entry.clone();
    let document_revision = root
        .root()
        .digest()
        .as_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let mut app = App::new();
    if let Some(theme) = theme {
        app.insert_resource(super::lighting::ViewportTheme(theme));
    }
    app.insert_resource(editor)
        .insert_resource(Capture {
            size,
            view: Some(view.camera.clone()),
            prepared_fit,
            scene: None,
            ready: false,
            result: None,
        })
        .insert_resource(bevy_egui::EguiGlobalSettings {
            auto_create_primary_context: false,
            ..default()
        })
        .add_plugins(
            DefaultPlugins
                .build()
                .disable::<bevy::log::LogPlugin>()
                .disable::<WinitPlugin>()
                .disable::<PipelinedRenderingPlugin>()
                .set(WindowPlugin {
                    primary_window: None,
                    exit_condition: ExitCondition::DontExit,
                    ..default()
                })
                .set(RenderPlugin {
                    synchronous_pipeline_compilation: true,
                    ..default()
                }),
        )
        .add_plugins(bevy_egui::EguiPlugin {
            bindless_mode_array_size: if cfg!(target_os = "macos") {
                None
            } else {
                bevy_egui::EguiPlugin::default().bindless_mode_array_size
            },
        })
        .init_resource::<super::ProjectionCache>()
        .add_systems(Startup, super::setup_scene)
        .add_systems(
            Update,
            (
                super::project,
                super::lighting::update_world,
                super::lighting::update_emitters,
            )
                .chain(),
        )
        .add_systems(Last, advance);
    independent::install(&mut app);
    app.finish();
    app.cleanup();

    let started = Instant::now();
    let mut settled_frames = 0;
    let mut readback_started = false;
    loop {
        if cancel.load(Ordering::Acquire) {
            return Err("Viewport rendering cancelled".into());
        }
        if started.elapsed() >= TIMEOUT {
            return Err("Studio could not complete the saved viewport render in time".into());
        }
        app.update();
        app.world()
            .resource::<RenderDevice>()
            .wgpu_device()
            .poll(PollType::Poll)
            .map_err(|error| error.to_string())?;
        let mut capture = app.world_mut().resource_mut::<Capture>();
        if let Some(result) = capture.result.take() {
            let image = result?
                .try_into_dynamic()
                .map_err(|error| error.to_string())?;
            let fit = capture.scene.as_mut().and_then(|scene| scene.fit.take());
            let (width, height) = (image.width(), image.height());
            if (width, height) != (size.x, size.y) {
                return Err("Unexpected size for the rendered viewport".into());
            }
            let png = png::encode(&image.into_rgb8())?;
            if cancel.load(Ordering::Acquire) {
                return Err("Viewport rendering cancelled".into());
            }
            png::publish(output, &png)?;
            return Ok(Report {
                path: output.to_path_buf(),
                entry,
                document_revision,
                width,
                height,
                view,
                attachment_fit: fit,
            });
        }
        if capture.ready && !readback_started {
            let settled = app
                .sub_app(RenderApp)
                .world()
                .resource::<PipelineCache>()
                .waiting_pipelines()
                .next()
                .is_none();
            settled_frames = if settled { settled_frames + 1 } else { 0 };
            if settled_frames == 3 {
                let target = app
                    .world()
                    .resource::<Capture>()
                    .scene
                    .as_ref()
                    .expect("ready camera")
                    .target
                    .clone();
                app.world_mut()
                    .spawn(Screenshot::image(target))
                    .observe(readback);
                readback_started = true;
            }
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn advance(
    editor: Res<Editor>,
    mut renderer: independent::Renderer,
    mut commands: Commands,
    mut capture: ResMut<Capture>,
) {
    if let Some(view) = capture.view.take() {
        let size = capture.size;
        match renderer.spawn(
            &mut commands,
            &editor,
            &view,
            size,
            capture.prepared_fit.take(),
        ) {
            Ok(scene) => capture.scene = Some(scene),
            Err(error) => capture.result = Some(Err(error)),
        }
    }
    if !capture.ready
        && let Some(scene) = &mut capture.scene
    {
        match scene.poll_fit(&mut commands) {
            Ok(ready) => capture.ready = ready,
            Err(error) => capture.result = Some(Err(error)),
        }
    }
}

fn readback(mut event: On<ScreenshotCaptured>, mut capture: ResMut<Capture>) {
    capture.result = Some(Ok(std::mem::take(&mut event.event_mut().image)));
}
