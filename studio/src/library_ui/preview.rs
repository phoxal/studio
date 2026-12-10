use bevy_egui::egui;
use std::{
    io::{BufRead, BufReader, Read},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use crate::{
    preparation::Job,
    ui::{theme, widgets},
    viewport::headless::{THUMBNAIL_RENDERING, THUMBNAIL_SIZE},
};

#[derive(Default)]
pub(crate) struct Preview {
    appearance: Option<egui::Theme>,
    pending: Option<Pending>,
    result: Option<Result<egui::TextureHandle, String>>,
}

struct Pending {
    job: Job<egui::ColorImage>,
    stage: Arc<Mutex<Stage>>,
}

#[derive(Clone, Copy)]
enum Stage {
    Geometry,
    Render,
    Image,
}

impl Stage {
    fn label(self) -> &'static str {
        match self {
            Self::Geometry => "Loading model geometry…",
            Self::Render => "Rendering the isometric view…",
            Self::Image => "Finishing the preview…",
        }
    }
}

impl Preview {
    pub(crate) fn show(&mut self, ui: &mut egui::Ui, path: &Path) {
        self.show_with_placeholder(ui, path, None);
    }

    pub(crate) fn show_home(
        &mut self,
        ui: &mut egui::Ui,
        path: &Path,
        icon: crate::ui::icons::Icon,
    ) {
        self.show_with_placeholder(ui, path, Some(icon));
    }

    pub(crate) fn update(&mut self, ctx: &egui::Context, path: &Path) {
        let theme = if ctx.theme() == egui::Theme::Dark {
            egui::Theme::Dark
        } else {
            egui::Theme::Light
        };
        if self.appearance != Some(theme) {
            self.appearance = Some(theme);
            self.result = None;
            self.pending = None;
            let source = path.to_path_buf();
            let stage = Arc::new(Mutex::new(Stage::Geometry));
            let worker_stage = Arc::clone(&stage);
            let job = Job::spawn(move |cancel| {
                render(source, theme, &cancel, |stage| {
                    *worker_stage
                        .lock()
                        .unwrap_or_else(|error| error.into_inner()) = stage;
                    crate::preparation::wake();
                })
            });
            self.pending = Some(Pending { job, stage });
        }
        if let Some(result) = self.pending.as_mut().and_then(|pending| pending.job.poll()) {
            self.pending = None;
            self.result = Some(result.map(|image| {
                ctx.load_texture("library-model-preview", image, egui::TextureOptions::LINEAR)
            }));
        }
    }

    pub(crate) fn pending(&self) -> bool {
        self.pending.is_some()
    }

    pub(crate) fn texture(&self) -> Option<egui::TextureId> {
        self.result
            .as_ref()?
            .as_ref()
            .ok()
            .map(egui::TextureHandle::id)
    }

    fn show_with_placeholder(
        &mut self,
        ui: &mut egui::Ui,
        path: &Path,
        icon: Option<crate::ui::icons::Icon>,
    ) {
        self.update(ui.ctx(), path);

        let width = ui.available_width().min(416.);
        let size = egui::vec2(
            width,
            width * THUMBNAIL_SIZE.y as f32 / THUMBNAIL_SIZE.x as f32,
        );
        if let Some(Ok(texture)) = &self.result {
            ui.add(
                egui::Image::new(texture)
                    .fit_to_exact_size(size)
                    // The saved camera leaves an 11% margin around its fitted bounds.
                    .uv(egui::Rect::from_min_max(
                        egui::pos2(0.08, 0.08),
                        egui::pos2(0.92, 0.92),
                    ))
                    .corner_radius(theme::CARD_RADIUS)
                    .alt_text("Isometric preview of the authored model"),
            );
            return;
        }

        let (rect, response) = ui.allocate_exact_size(size, egui::Sense::hover());
        ui.painter()
            .rect_filled(rect, theme::CARD_RADIUS, theme::CHROME.color());
        if let Some(pending) = &self.pending {
            let stage = *pending
                .stage
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            let body = egui::Rect::from_min_max(
                egui::pos2(rect.left() + 14., rect.center().y - 21.),
                rect.right_bottom() - egui::vec2(14., 4.),
            );
            let mut status = ui.new_child(egui::UiBuilder::new().max_rect(body));
            status.set_clip_rect(ui.clip_rect().intersect(rect));
            widgets::progress::status(
                &mut status,
                "Preparing model preview",
                None,
                stage.label(),
                14.,
            );
        } else if let Some(icon) = icon {
            let center = rect.center();
            ui.painter()
                .circle_filled(center, 28., theme::INPUT.color());
            crate::ui::icons::paint_sized(
                ui.painter(),
                center,
                icon,
                theme::SECONDARY.color(),
                26.,
            );
        } else {
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                "Model preview unavailable",
                egui::TextStyle::Body.resolve(ui.style()),
                theme::SECONDARY.color(),
            );
        }
        if let Some(Err(error)) = &self.result {
            response.widget_info(|| {
                egui::WidgetInfo::labeled(
                    egui::WidgetType::Label,
                    true,
                    "Model preview unavailable",
                )
            });
            response.on_hover_text(error);
        }
    }
}

fn render(
    source: PathBuf,
    theme: egui::Theme,
    cancel: &AtomicBool,
    progress: impl Fn(Stage) + Sync,
) -> Result<egui::ColorImage, String> {
    let temp = tempfile::tempdir().map_err(|error| error.to_string())?;
    let path = temp.path().join("preview.png");
    let diagnostics = temp.path().join("diagnostics");
    let log = std::fs::File::create(&diagnostics).map_err(|error| error.to_string())?;
    let executable = std::env::current_exe().map_err(|error| error.to_string())?;
    let mut command = Command::new(executable);
    command
        .args(["viewport", "thumbnail"])
        .arg(source)
        .arg("--output")
        .arg(&path)
        .arg("--progress")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(log);
    if theme == egui::Theme::Light {
        command.arg("--light");
    }
    // The short-lived process owns its renderer and leaves the active Studio viewport alone.
    let mut child = command.spawn().map_err(|error| error.to_string())?;
    let pipe = child.stdout.take().expect("piped thumbnail progress");
    let status = std::thread::scope(|scope| {
        scope.spawn(|| {
            let mut reader = BufReader::new(pipe.take(64));
            let mut message = String::new();
            if reader.read_line(&mut message).is_ok() && message.trim_end() == THUMBNAIL_RENDERING {
                progress(Stage::Render);
            }
        });
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            match child.try_wait() {
                Ok(Some(status)) => break Ok(status),
                Ok(None) if !cancel.load(Ordering::Acquire) && Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(32));
                }
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    break Err("Model preview rendering stopped before completion.");
                }
            }
        }
    })?;
    if !status.success() {
        return Err(crate::file_io::read(&diagnostics, 8192)
            .ok()
            .and_then(|bytes| String::from_utf8(bytes).ok())
            .filter(|message| !message.trim().is_empty())
            .unwrap_or_else(|| "Studio could not render this model.".into()));
    }
    progress(Stage::Image);
    let bytes = crate::file_io::read(&path, 4 * 1024 * 1024).map_err(|error| error.to_string())?;
    let image = image::load_from_memory_with_format(&bytes, image::ImageFormat::Png)
        .map_err(|error| error.to_string())?
        .into_rgba8();
    if image.dimensions() != (THUMBNAIL_SIZE.x, THUMBNAIL_SIZE.y) {
        return Err("The viewport returned an unexpected model preview size.".into());
    }
    Ok(egui::ColorImage::from_rgba_unmultiplied(
        [THUMBNAIL_SIZE.x as usize, THUMBNAIL_SIZE.y as usize],
        image.as_raw(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pending_preview_reserves_the_full_thumbnail_height() {
        let ctx = crate::ui_qualification::context();
        let (_hold, worker) = std::sync::mpsc::channel::<()>();
        let mut preview = Preview {
            appearance: None,
            pending: Some(Pending {
                job: Job::spawn(move |_| {
                    let _ = worker.recv();
                    Err("Test preview finished".into())
                }),
                stage: Arc::new(Mutex::new(Stage::Geometry)),
            }),
            result: None,
        };
        ctx.run_ui(egui::RawInput::default(), |ui| {
            ui.set_width(310.);
            let width = ui.available_width().min(416.);
            let bottom =
                ui.cursor().top() + width * THUMBNAIL_SIZE.y as f32 / THUMBNAIL_SIZE.x as f32;
            preview.appearance = Some(if ui.visuals().dark_mode {
                egui::Theme::Dark
            } else {
                egui::Theme::Light
            });
            preview.show(ui, Path::new("unused"));
            assert!(
                ui.cursor().top() >= bottom,
                "metadata overlaps the thumbnail"
            );
        })
        .drop_without_applying_deltas();
    }
}
