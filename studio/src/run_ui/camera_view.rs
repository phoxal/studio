//! Read-only inspection of one sensor in the current simulation capture.
mod picture;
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

    // A run can start paused. Its first physics ticks can have a placeholder
    // reading before the sensor has reached its first delivery time.
    pub(super) fn initial_frame(
        self,
        model: &PerceptionSensor,
        time_ns: u64,
        sample: Option<&Reading<SampleValue>>,
    ) -> Option<&'static str> {
        // Sampling happens at the start of a step. An observation at exactly
        // the first deadline still describes the preceding completed step.
        if time_ns > model.period_ns.saturating_add(model.delay_ns)
            || sample.is_some_and(|s| s.validity != Validity::Unavailable)
        {
            return None;
        }
        Some(match self {
            Self::Live => "Waiting for the first camera frame.",
            Self::Paused => "Resume for the first camera frame.",
            Self::Recorded => "Before the first camera frame.",
        })
    }

    fn missing(self) -> &'static str {
        match self {
            Self::Live | Self::Paused => "Camera frame unavailable",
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
    format!(
        "Sensor view · {} · {}",
        view.prepared.object_name(view.sensor),
        view.prepared.graph.scope_name(&view.sensor.scope)
    )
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
        phase: if editor.run.replay.active() && !crate::scenario_ui::visual_active(editor) {
            Phase::Recorded
        } else {
            editor.displayed_run().mode.into()
        },
    })
}

fn empty_frame(ui: &mut egui::Ui, view: &View<'_>) {
    let sample = view.observation.powered.perception.get(view.sensor);
    if let Some(hint) = view
        .phase
        .initial_frame(view.model, view.observation.time_ns, sample)
    {
        ui.weak(hint);
        return;
    }
    let reason = match sample.map(|s| s.validity) {
        Some(Validity::Expired) => "Camera frame expired",
        Some(Validity::Unpowered) => "Camera has no power",
        Some(Validity::Unavailable | Validity::Fresh) => "Camera unavailable",
        None => view.phase.missing(),
    };
    ui.colored_label(theme::WARNING.color(), reason);
}

pub(crate) struct Preview<'a> {
    frame: &'a CameraFrame,
    phase: Phase,
    model: &'a PerceptionSensor,
    time: f64,
    pub(crate) pixel: Option<String>,
}

impl Preview<'_> {
    pub(super) fn status(&self, ui: &mut egui::Ui) {
        if let Some(pixel) = &self.pixel {
            ui.small(pixel);
            return;
        }
        let phase = match self.phase {
            Phase::Live => "Live",
            Phase::Paused => "Paused",
            Phase::Recorded => "Replay",
        };
        ui.small(format!("{phase} · {:.2} s", self.time))
            .on_hover_text(format!(
                "Simulated camera · valid range {} to {} m. The time is when this frame was sampled.",
                self.model.min_m, self.model.max_m
            ));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let size = format!("{} × {} px", self.frame.width, self.frame.height);
            ui.add(egui::Label::new(egui::RichText::new(size).small().weak()).truncate());
        });
    }
}

pub(crate) fn preview<'a>(
    ui: &mut egui::Ui,
    editor: &'a Editor,
    sensor: &'a Address,
) -> Option<Preview<'a>> {
    let Some(view) = sensor_view(editor, sensor) else {
        ui.weak("Camera unavailable");
        return None;
    };
    let Some((sample, frame)) = fresh_frame(&view) else {
        ui.centered_and_justified(|ui| empty_frame(ui, &view));
        return None;
    };
    let texture = picture::texture(ui.ctx(), &view, sample.sampled_at_ns, frame);
    Some(Preview {
        frame,
        phase: view.phase,
        model: view.model,
        time: sample.sampled_at_ns as f64 / 1e9,
        pixel: picture::fit(ui, &texture, frame),
    })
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
    let source = view.prepared.graph.scope_name(&view.sensor.scope);
    widgets::dialog::header(ui, Icon::View, &name, &format!("{context} · {source}"));
    let Some((sample, frame)) = fresh_frame(view) else {
        if let Some(sample) = view.observation.powered.perception.get(view.sensor)
            && sample.validity == Validity::Expired
        {
            timing(ui, view.phase, Some(sample));
        }
        ui.centered_and_justified(|ui| empty_frame(ui, view));
        return;
    };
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
        ui.weak(format!("{} × {} px", frame.width, frame.height));
    });
    ui.data_mut(|data| data.insert_temp(zoom_id, actual));
    ui.horizontal_wrapped(|ui| {
        ui.strong(view.phase.label());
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
    });
    if view.kind == CameraKind::Depth {
        super::physical_capabilities::depth_scale(ui, view.model.min_m, view.model.max_m);
        depth_returns(ui, frame);
    }
    ui.separator();

    let texture = picture::texture(ui.ctx(), view, sample.sampled_at_ns, frame);
    let mut available = ui.available_size();
    available.y = (available.y - 26.).max(1.);
    let pixel = ui
        .allocate_ui(available, |ui| {
            if actual {
                egui::ScrollArea::both()
                    .id_salt(("camera-scroll", view.sensor))
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let size = picture::extent(frame) / ui.ctx().pixels_per_point();
                        picture::show(ui, &texture, frame, size)
                    })
                    .inner
            } else {
                picture::fit(ui, &texture, frame)
            }
        })
        .inner;
    ui.small(
        pixel
            .as_deref()
            .unwrap_or("Point to a pixel to inspect it."),
    );
}

#[test]
fn identical_cameras_have_distinct_viewpoints_and_open_the_selected_frame() {
    use crate::{
        run::{self, Purpose, qualification_support},
        ui_qualification as ui,
    };
    use std::{fs, sync::atomic::AtomicBool};
    let (_folder, path) = run::testing::two_rovers();
    let design = path.with_file_name("system.xml");
    let xml = fs::read_to_string(&design).unwrap();
    let mut system = String::new();
    for line in xml.lines() {
        system.push_str(line);
        system.push('\n');
        if line.contains("Front camera") {
            let other = line
                .replace("Front camera", "Rear camera")
                .replace("id=\"camera\"", "id=\"rear\"")
                .replace("fit_camera", "fit_rear")
                .replace("b=\"camera.", "b=\"rear.")
                .replace("0.285 0 0.0525", "0.285 0.12 0.0525");
            system.push_str(&other);
            system.push('\n');
        }
    }
    fs::write(design, system).unwrap();
    let prepared = Prepared::capture_saved(
        crate::resolution::resolve(&path).unwrap(),
        Purpose::Manual,
        &AtomicBool::new(false),
        |_| {},
    )
    .unwrap();
    let mut editor = qualification_support::editor(prepared);
    editor
        .run
        .select_subject(phoxal::model::identity::InstanceId::new("second").unwrap())
        .unwrap();
    for _ in 0..20 {
        qualification_support::step_editor(&mut editor);
    }
    let ctx = ui::context();
    ui::frame(&ctx, &mut editor, Vec::new());
    ui::click(&ctx, &mut editor, "Front camera · Color");
    ui::click(&ctx, &mut editor, "Rear camera · Depth");
    ui::click(&ctx, &mut editor, "Open camera");
    let view = current(&editor).unwrap();
    assert_eq!(view.sensor.to_string(), "second/rear/hardware/depth");
    assert!(window_title(&view).contains("Rover · second / Rear camera"));
    assert!(fresh_frame(&view).is_some());
}
