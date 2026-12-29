//! Read-only inspection of one sensor in the current simulation capture.
use crate::{
    app::Editor,
    assembly::Address,
    powered::Reading,
    run::{Mode, Observation, Prepared},
    run_observation::camera::DepthReturns,
    source::{CameraKind, PerceptionSensor},
    ui::{
        icons::Icon,
        panels, theme, widgets,
        widgets::inspector::{caption, readout, styled_readout},
    },
};
use bevy_egui::egui;
use phoxal::{
    driver::SampleValue,
    model::identity::ExecutionIdentity,
    physical::{CameraFrame, CameraPixels, Validity},
};

pub(crate) const ROUTE: &str = "camera-frame";

pub(crate) struct Target {
    capture: ExecutionIdentity,
    sensor: Address,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Phase {
    Live,
    Paused,
    Recorded,
}

impl From<Mode> for Phase {
    fn from(mode: Mode) -> Self {
        match mode {
            Mode::Running => Self::Live,
            Mode::Paused => Self::Paused,
            Mode::Stopped | Mode::Faulted => Self::Recorded,
        }
    }
}

impl Phase {
    fn label(self) -> &'static str {
        match self {
            Self::Live => "Live frame",
            Self::Paused => "Paused frame",
            Self::Recorded => "Recorded frame",
        }
    }

    fn validity(self, validity: Validity) -> &'static str {
        match (self, validity) {
            (Self::Recorded, Validity::Fresh) => "Fresh at capture",
            (Self::Recorded, Validity::Expired) => "Expired at capture",
            (Self::Paused, Validity::Fresh) => "Fresh when paused",
            (_, Validity::Fresh) => "Fresh",
            (_, Validity::Expired) => "Expired",
            (_, Validity::Unpowered) => "Unpowered",
            (_, Validity::Unavailable) => "Unavailable",
        }
    }

    fn validity_color(self, validity: Validity) -> egui::Color32 {
        match (self, validity) {
            (Self::Live, Validity::Fresh) => theme::SUCCESS.color(),
            (_, Validity::Fresh) => theme::SECONDARY.color(),
            _ => theme::WARNING.color(),
        }
    }

    fn missing(self) -> &'static str {
        match self {
            Self::Live => "Awaiting the first camera frame",
            Self::Paused => "No frame was available when paused",
            Self::Recorded => "No frame was recorded",
        }
    }
}

pub(super) fn timing(ui: &mut egui::Ui, phase: Phase, sample: Option<&Reading<SampleValue>>) {
    caption(ui, phase.label());
    if let Some(sample) = sample {
        styled_readout(
            ui,
            "Validity",
            phase.validity(sample.validity),
            "",
            phase.validity_color(sample.validity),
        );
        super::physical_capabilities::sample_times(ui, sample);
    } else {
        caption(ui, phase.missing());
    }
}

pub(super) fn depth_returns(ui: &mut egui::Ui, frame: &CameraFrame) {
    let Some(returns) = DepthReturns::from_frame(frame) else {
        return;
    };
    if returns.valid_pixels == 0 {
        styled_readout(
            ui,
            "Depth returns",
            "No returns",
            "",
            theme::WARNING.color(),
        );
    } else {
        readout(
            ui,
            "Depth returns",
            &format!("{} of {}", returns.valid_pixels, returns.total_pixels),
            "px",
        );
    }
}

pub(super) fn open(editor: &mut Editor, capture: &ExecutionIdentity, sensor: &Address) {
    editor.analysis.camera = Some(Target {
        capture: capture.clone(),
        sensor: sensor.clone(),
    });
    editor
        .preferences
        .panel_layouts
        .update(ROUTE, |layout| layout.detached = true);
}

pub(crate) fn reconcile(ctx: &egui::Context, editor: &mut Editor, simulation_visible: bool) {
    if simulation_visible
        && let Some(view) = current(editor)
        && panels::request(ctx, ROUTE, &window_title(&view))
    {
        return;
    }
    if editor.analysis.camera.take().is_some() {
        editor
            .preferences
            .panel_layouts
            .update(ROUTE, |layout| layout.detached = false);
    }
}

fn window_title(view: &View<'_>) -> String {
    format!("Sensor view · {}", view.prepared.object_name(view.sensor))
}

struct View<'a> {
    prepared: &'a Prepared,
    observation: &'a Observation,
    sensor: &'a Address,
    model: &'a PerceptionSensor,
    kind: CameraKind,
    phase: Phase,
}

fn current(editor: &Editor) -> Option<View<'_>> {
    let target = editor.analysis.camera.as_ref()?;
    let view = sensor_view(editor, &target.sensor)?;
    (view.observation.identity == target.capture).then_some(view)
}
fn sensor_view<'a>(editor: &'a Editor, sensor: &'a Address) -> Option<View<'a>> {
    let (prepared, observation) = super::inspection::capture(editor)?;
    let model = prepared
        .graph
        .assembly(&sensor.scope)?
        .perception_sensors
        .iter()
        .find(|model| model.id == sensor.object)?;
    Some(View {
        prepared,
        observation,
        sensor,
        model,
        kind: model.camera?.kind,
        phase: editor.displayed_run().mode.into(),
    })
}

pub(crate) fn preview(ui: &mut egui::Ui, editor: &Editor, sensor: &Address) {
    let Some(view) = sensor_view(editor, sensor) else {
        ui.weak("Camera unavailable");
        return;
    };
    let Some((sample, frame)) = fresh_frame(&view) else {
        ui.centered_and_justified(|ui| ui.weak("Waiting for camera frame"));
        return;
    };
    let texture = texture(ui.ctx(), &view, sample.sampled_at_ns, frame);
    let native = egui::vec2(f32::from(frame.width), f32::from(frame.height));
    let size = ui.available_size();
    let scale = (size.x / native.x).min(size.y / native.y);
    if scale > 0. {
        ui.centered_and_justified(|ui| image(ui, &texture, native * scale));
    }
}

fn fresh_frame<'a>(view: &View<'a>) -> Option<(&'a Reading<SampleValue>, &'a CameraFrame)> {
    let sample = view.observation.powered.perception.get(view.sensor)?;
    let SampleValue::Camera(frame) = sample.value.as_ref()? else {
        return None;
    };
    (sample.validity == Validity::Fresh && frame.valid()).then_some((sample, frame))
}

pub(crate) fn detached(ctx: &egui::Context, editor: &Editor) {
    let Some(view) = current(editor) else {
        return;
    };
    let mut root = egui::Ui::new(
        ctx.clone(),
        "detached-camera".into(),
        egui::UiBuilder::new().max_rect(ctx.viewport_rect()),
    );
    if crate::ui::modal::blocks_owner(editor) {
        root.disable();
    }
    egui::CentralPanel::default()
        .frame(
            widgets::surface::Surface::Analysis
                .frame()
                .inner_margin(12.),
        )
        .show(&mut root, |ui| content(ui, &view));
}

fn content(ui: &mut egui::Ui, view: &View<'_>) {
    let name = view.prepared.object_name(view.sensor);
    let context = match view.kind {
        CameraKind::Rgb => "Simulated RGB camera",
        CameraKind::Depth => "Simulated depth camera",
    };
    widgets::dialog::header(ui, Icon::View, &name, context);
    let sample = view.observation.powered.perception.get(view.sensor);
    let frame = fresh_frame(view);
    let zoom_id = ui.make_persistent_id(("camera-zoom", view.sensor));
    let mut actual = ui
        .data(|data| data.get_temp::<bool>(zoom_id))
        .unwrap_or(false);
    ui.horizontal_wrapped(|ui| {
        if widgets::tabs::button(ui, !actual, "Fit").clicked() {
            actual = false;
        }
        if widgets::tabs::button(ui, actual, "1:1 pixels")
            .on_hover_text("Show one camera pixel per display pixel. Scroll to inspect the rest.")
            .clicked()
        {
            actual = true;
        }
        if let Some((_, frame)) = frame {
            ui.weak(format!("{} × {} px", frame.width, frame.height));
        }
    });
    ui.data_mut(|data| data.insert_temp(zoom_id, actual));
    ui.horizontal_wrapped(|ui| {
        ui.strong(view.phase.label());
        if let Some(sample) = sample {
            ui.colored_label(
                view.phase.validity_color(sample.validity),
                view.phase.validity(sample.validity),
            );
            caption(
                ui,
                format!("Sample {:.3} s", sample.sampled_at_ns as f64 / 1e9),
            );
            if sample.delivered_at_ns != sample.sampled_at_ns {
                caption(
                    ui,
                    format!("Delivered {:.3} s", sample.delivered_at_ns as f64 / 1e9),
                );
            }
            caption(
                ui,
                format!("Valid until {:.3} s", sample.valid_until_ns as f64 / 1e9),
            );
        } else {
            caption(ui, view.phase.missing());
        }
    });
    if view.kind == CameraKind::Depth {
        super::physical_capabilities::depth_scale(ui, view.model.min_m, view.model.max_m);
        if let Some((_, frame)) = frame {
            depth_returns(ui, frame);
        }
    }
    ui.separator();

    let Some((sample, frame)) = frame else {
        ui.centered_and_justified(|ui| ui.weak("No frame to display"));
        return;
    };
    let texture = texture(ui.ctx(), view, sample.sampled_at_ns, frame);
    let native_pixels = egui::vec2(f32::from(frame.width), f32::from(frame.height));
    if actual {
        egui::ScrollArea::both()
            .id_salt(("camera-scroll", view.sensor))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                image(ui, &texture, native_pixels / ui.ctx().pixels_per_point());
            });
    } else {
        let available = ui.available_size();
        let scale = (available.x / native_pixels.x).min(available.y / native_pixels.y);
        if scale > 0. {
            ui.centered_and_justified(|ui| image(ui, &texture, native_pixels * scale));
        }
    }
}

fn image(ui: &mut egui::Ui, texture: &egui::TextureHandle, size: egui::Vec2) {
    ui.add(egui::Image::new((texture.id(), size)).alt_text("Full-resolution camera frame"));
}

#[derive(Clone)]
struct Texture {
    capture: ExecutionIdentity,
    sensor: Address,
    sampled_at_ns: u64,
    handle: egui::TextureHandle,
}

fn texture(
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
                .map(|&depth| super::physical_capabilities::depth_pixel(depth, view.model.max_m))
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
