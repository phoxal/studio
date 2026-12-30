//! Read-only observations for the small qualified physical capability catalog.
use super::*;
use crate::{
    assembly::Address,
    ui::widgets::inspector::{caption, numeric_readout, readout, styled_readout, vector},
};
use crate::{
    resources::Origin,
    source::{CameraKind, ChargeRole, Pose},
};
use phoxal::physical::Validity;

pub(super) fn row(
    ui: &mut egui::Ui,
    label: String,
    kind: &str,
    icon: Icon,
    selection: Selection,
    selected: &mut Option<Selection>,
) {
    let detail = if label.eq_ignore_ascii_case(kind) {
        ""
    } else {
        kind
    };
    if (widgets::tree::TreeRow {
        label: &label,
        icon,
        icon_color: theme::SECONDARY.color(),
        selected: selected.as_ref() == Some(&selection),
        muted: false,
    })
    .show_with_detail(ui, detail, None)
    .clicked()
    {
        *selected = Some(selection);
    }
}
fn title(ui: &mut egui::Ui, prepared: &crate::run::Prepared, id: &Address, kind: &str) {
    let name = crate::ui::object_summary::captured_label(prepared, &id.scope, &id.object);
    ui.strong(if name.eq_ignore_ascii_case(kind) {
        name
    } else {
        format!("{name} · {kind}")
    });
    caption(ui, id.to_string());
}
fn target(
    ui: &mut egui::Ui,
    prepared: &crate::run::Prepared,
    id: &Address,
    body: &phoxal::model::identity::ObjectId,
) {
    readout(
        ui,
        "Body",
        &object_name(
            prepared,
            &Address {
                scope: id.scope.clone(),
                object: body.clone(),
            },
        ),
        "",
    );
}
fn unavailable(ui: &mut egui::Ui) {
    ui.colored_label(
        theme::WARNING.color(),
        "Capability unavailable in this capture",
    );
}
fn timing<T>(ui: &mut egui::Ui, sample: Option<&crate::powered::Reading<T>>) {
    if let Some(sample) = sample {
        validity(ui, sample.validity);
        sample_times(ui, sample);
    } else {
        caption(ui, "Awaiting first sampling boundary");
    }
}
pub(super) fn sample_times<T>(ui: &mut egui::Ui, sample: &crate::powered::Reading<T>) {
    numeric_readout(ui, "Sample time", sample.sampled_at_ns as f64 / 1e9, "s");
    if sample.delivered_at_ns != sample.sampled_at_ns {
        numeric_readout(ui, "Delivered at", sample.delivered_at_ns as f64 / 1e9, "s");
    }
    numeric_readout(ui, "Valid until", sample.valid_until_ns as f64 / 1e9, "s");
}
fn validity(ui: &mut egui::Ui, validity: Validity) {
    let color = if validity == Validity::Fresh {
        theme::SUCCESS.color()
    } else {
        theme::WARNING.color()
    };
    styled_readout(ui, "Validity", &format!("{validity:?}"), "", color);
}
fn binary(
    ui: &mut egui::Ui,
    name: &str,
    sample: Option<&crate::powered::Reading>,
    yes: &str,
    no: &str,
) {
    let value = sample
        .filter(|s| s.validity == Validity::Fresh)
        .and_then(|s| s.value);
    readout(
        ui,
        name,
        value
            .map(|value| if value == 1. { yes } else { no })
            .unwrap_or("Unavailable"),
        "",
    );
    timing(ui, sample);
}
fn sensor_model(ui: &mut egui::Ui, period: u64, freshness: u64, watts: f64) {
    readout(ui, "Sampling period", &period.to_string(), "ns");
    readout(ui, "Freshness", &freshness.to_string(), "ns");
    numeric_readout(ui, "Sampling demand", watts, "W");
}
fn frame(ui: &mut egui::Ui, pose: Pose) {
    vector(ui, "Body-local frame position", "m", pose.position);
    caption(
        ui,
        format!("Body-local frame quaternion XYZW · {:?}", pose.rotation),
    );
}
fn interval(ui: &mut egui::Ui, start: u64, duration: u64, mode: Mode) {
    caption(
        ui,
        format!(
            "{} · {:.6} to {:.6} s",
            if mode == Mode::Faulted {
                "Last attempted interval"
            } else {
                "Last physical interval"
            },
            start as f64 / 1e9,
            (start + duration) as f64 / 1e9
        ),
    );
}

pub(super) fn contact(
    ui: &mut egui::Ui,
    prepared: &crate::run::Prepared,
    obs: &crate::run::Observation,
    id: &Address,
) {
    let Some(model) = prepared
        .graph
        .assembly(&id.scope)
        .and_then(|c| c.contact_sensors.iter().find(|m| m.id == id.object))
    else {
        unavailable(ui);
        return;
    };
    title(
        ui,
        prepared,
        id,
        if model.force.is_some() {
            "Contact force sensor"
        } else {
            "Contact sensor"
        },
    );
    target(ui, prepared, id, &model.body);
    let against = model.against.as_ref().map_or_else(
        || "Any contact".to_owned(),
        |solid| {
            object_name(
                prepared,
                &Address {
                    scope: id.scope.clone(),
                    object: solid.clone(),
                },
            )
        },
    );
    readout(ui, "Measure against", &against, "");
    let sample = obs.powered.contacts.get(id);
    if let Some(force) = model.force {
        if let Some(value) = sample
            .filter(|s| s.validity == Validity::Fresh)
            .and_then(|s| s.value)
        {
            numeric_readout(ui, "Step-averaged normal force", value, "N");
        } else {
            readout(ui, "Step-averaged normal force", "Unavailable", "");
        }
        timing(ui, sample);
        vector(ui, "Solid-local sensing axis", "", force.axis);
        numeric_readout(ui, "Absolute force range", force.range_n, "N");
    } else {
        binary(ui, "Contact state", sample, "Detected", "Clear");
        caption(ui, "Sampled from the preceding completed physics state.");
    }
    ui.collapsing("Captured contact model", |ui| {
        sensor_model(ui, model.period_ns, model.freshness_ns, model.power_w)
    });
}

pub(super) fn range(
    ui: &mut egui::Ui,
    prepared: &crate::run::Prepared,
    obs: &crate::run::Observation,
    id: &Address,
    phase: super::camera_view::Phase,
) -> bool {
    let Some(model) = prepared
        .graph
        .assembly(&id.scope)
        .and_then(|c| c.perception_sensors.iter().find(|m| m.id == id.object))
    else {
        unavailable(ui);
        return false;
    };
    title(ui, prepared, id, model.label());
    target(ui, prepared, id, &model.body);
    let sample = obs.powered.perception.get(id);
    let fresh = sample
        .filter(|sample| sample.validity == Validity::Fresh)
        .and_then(|sample| sample.value.as_ref());
    if let Some(phoxal::driver::SampleValue::Range(scan)) = fresh {
        if model.rays == 1 {
            if let Some(distance) = scan.returns[0] {
                numeric_readout(ui, "Distance", distance.0, "m");
            } else {
                readout(ui, "Distance", "No return in range", "");
            }
        } else {
            let returns = scan.returns.iter().flatten().count();
            readout(ui, "Returns", &format!("{returns} of {}", model.rays), "");
            ui.collapsing("Scan distances", |ui| {
                for (index, distance) in scan.returns.iter().enumerate() {
                    let angle = scan.first_angle.0 + index as f64 * scan.angle_step.0;
                    let title = format!("{:.1}°", angle.to_degrees());
                    if let Some(distance) = distance {
                        numeric_readout(ui, &title, distance.0, "m");
                    } else {
                        readout(ui, &title, "No return", "");
                    }
                }
            });
        }
    }
    let mut expand = false;
    if let Some(camera) = model.camera {
        let frame = match fresh {
            Some(phoxal::driver::SampleValue::Camera(image)) if image.valid() => Some(image),
            _ => None,
        };
        ui.horizontal_wrapped(|ui| {
            ui.strong(match camera.kind {
                CameraKind::Rgb => "Simulated RGB frame",
                CameraKind::Depth => "Simulated depth frame",
            });
            expand = widgets::button::icon_action(
                ui,
                Icon::Maximize,
                "Expand frame",
                widgets::Action::Ordinary,
                frame.is_some(),
            )
            .on_hover_text("Inspect the full-resolution frame in a separate window.")
            .clicked();
        });
        if let Some(image) = frame {
            let details = |ui: &mut egui::Ui| {
                readout(
                    ui,
                    "Resolution",
                    &format!("{} × {}", image.width, image.height),
                    "px",
                );
                super::camera_view::depth_returns(ui, image);
                super::camera_view::timing(ui, phase, sample);
            };
            let depth = (camera.kind == CameraKind::Depth).then_some((model.min_m, model.max_m));
            let preview = |ui: &mut egui::Ui| {
                camera_preview(ui, image, model.max_m);
                if let Some((near, far)) = depth {
                    depth_scale(ui, near, far);
                }
            };
            if ui.available_width() >= 530. {
                ui.horizontal_top(|ui| {
                    ui.vertical(preview);
                    ui.add_space(12.);
                    ui.vertical(details);
                });
            } else {
                preview(ui);
                details(ui);
            }
        } else if let Some(hint) = phase.initial_frame(model, obs.time_ns, sample) {
            caption(ui, hint);
        } else {
            super::camera_view::timing(ui, phase, sample);
        }
    } else {
        timing(ui, sample);
    }
    ui.collapsing("Captured sensor model", |ui| {
        frame(ui, model.pose);
        sensor_model(ui, model.period_ns, model.freshness_ns, model.power_w);
        numeric_readout(ui, "Minimum distance", model.min_m, "m");
        numeric_readout(ui, "Maximum distance", model.max_m, "m");
        numeric_readout(ui, "Delivery delay", model.delay_ns as f64 / 1e6, "ms");
        if model.camera.is_none() {
            let accuracy = model.range_measurement;
            numeric_readout(ui, "Distance resolution", accuracy.resolution_m, "m");
            numeric_readout(ui, "Absolute error", accuracy.error_m, "m");
            numeric_readout(ui, "Relative error", 100. * accuracy.error_ratio, "%");
        }
        if let Some(camera) = model.camera {
            for (label, value) in [
                "Focal length X",
                "Focal length Y",
                "Principal point X",
                "Principal point Y",
            ]
            .into_iter()
            .zip(camera.intrinsics)
            {
                numeric_readout(ui, label, value, "px");
            }
            if let Some(stereo) = camera.stereo {
                numeric_readout(ui, "Stereo baseline", stereo.baseline_m, "m");
                numeric_readout(ui, "Native focal length", stereo.focal_px, "px");
                numeric_readout(ui, "Native disparity step", stereo.disparity_step_px, "px");
            }
        }
    });
    expand
}

fn camera_preview(ui: &mut egui::Ui, frame: &phoxal::physical::CameraFrame, max_m: f64) {
    use phoxal::physical::CameraPixels;
    let (width, height) = (f32::from(frame.width), f32::from(frame.height));
    let scale = (ui.available_width().min(284.) / width).min(144. / height);
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(width * scale, height * scale),
        egui::Sense::hover(),
    );
    let painter = ui.painter();
    // Sample at the displayed size. The captured reading retains its full resolution.
    let source_width = usize::from(frame.width);
    let source_height = usize::from(frame.height);
    let columns = (rect.width().ceil() as usize).clamp(1, source_width.min(256));
    let rows = (rect.height().ceil() as usize).clamp(1, source_height.min(144));
    let pixel_width = rect.width() / columns as f32;
    let pixel_height = rect.height() / rows as f32;
    let mut row = Vec::with_capacity(columns);
    for y in 0..rows {
        let source_row = (2 * y + 1) * source_height / (2 * rows);
        row.clear();
        row.extend((0..columns).map(|x| {
            let source_column = (2 * x + 1) * source_width / (2 * columns);
            let index = source_row * source_width + source_column;
            match &frame.pixels {
                CameraPixels::Rgb(values) => {
                    let [r, g, b] = values[index];
                    egui::Color32::from_rgb(r, g, b)
                }
                CameraPixels::Depth(values) => depth_pixel(values[index], max_m),
            }
        }));
        let mut left = rect.left();
        let top = rect.top() + y as f32 * pixel_height;
        for span in row.chunk_by(|a, b| a == b) {
            let right = left + span.len() as f32 * pixel_width;
            painter.rect_filled(
                egui::Rect::from_min_max(
                    egui::pos2(left, top),
                    egui::pos2(right, top + pixel_height),
                ),
                0.,
                span[0],
            );
            left = right;
        }
    }
    painter.rect_stroke(
        rect,
        0.,
        egui::Stroke::new(1., theme::DIVIDER.color()),
        egui::StrokeKind::Outside,
    );
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Image, true, "Simulated camera frame")
    });
}

fn depth_shade(metres: f64, far: f64) -> egui::Color32 {
    egui::Color32::from_gray((240. - 200. * (metres / far).clamp(0., 1.)) as u8)
}

pub(super) fn depth_pixel(depth_mm: u16, max_m: f64) -> egui::Color32 {
    if depth_mm == 0 {
        egui::Color32::BLACK
    } else {
        depth_shade(f64::from(depth_mm) / 1000., max_m)
    }
}

pub(super) fn depth_scale(ui: &mut egui::Ui, near: f64, far: f64) {
    ui.horizontal_wrapped(|ui| {
        let (bar, response) = ui.allocate_exact_size(egui::vec2(48., 10.), egui::Sense::hover());
        const STEPS: usize = 12;
        let width = bar.width() / STEPS as f32;
        for index in 0..STEPS {
            let distance = near + (far - near) * index as f64 / (STEPS - 1) as f64;
            let rect = egui::Rect::from_min_size(
                bar.min + egui::vec2(index as f32 * width, 0.),
                egui::vec2(width, bar.height()),
            );
            ui.painter()
                .rect_filled(rect, 0., depth_shade(distance, far));
        }
        response.on_hover_text("Lighter values are closer. Black pixels have no valid return.");
        caption(ui, format!("{near}–{far} m"));
        caption(ui, "Black · no return");
    });
}

pub(super) fn imu(
    ui: &mut egui::Ui,
    prepared: &crate::run::Prepared,
    obs: &crate::run::Observation,
    id: &Address,
) {
    title(ui, prepared, id, "IMU");
    let Some(model) = prepared
        .graph
        .assembly(&id.scope)
        .and_then(|c| c.imus.iter().find(|m| m.id == id.object))
    else {
        unavailable(ui);
        return;
    };
    target(ui, prepared, id, &model.body);
    caption(
        ui,
        "Six-axis measurement in the authored sensor frame. Specific force is sensor-origin acceleration minus gravity.",
    );
    let sample = obs.powered.imus.get(id);
    timing(ui, sample);
    if let Some(value) = sample
        .filter(|s| s.validity == Validity::Fresh)
        .and_then(|s| s.value)
    {
        vector(
            ui,
            "Angular velocity",
            "rad/s",
            value.angular_velocity.map(|v| v.0),
        );
        vector(
            ui,
            "Specific force",
            "m/s²",
            value.specific_force.map(|v| v.0),
        );
    } else {
        readout(ui, "Six-axis measurement", "Unavailable", "");
    }
    ui.collapsing("Captured IMU model and frame", |ui| {
        sensor_model(ui, model.period_ns, model.freshness_ns, model.power_w);
        if model.measurement.delay_ns > 0 {
            numeric_readout(
                ui,
                "Delivery delay",
                model.measurement.delay_ns as f64 / 1e9,
                "s",
            );
        }
        frame(ui, model.pose);
    });
}

pub(super) fn light(
    ui: &mut egui::Ui,
    prepared: &crate::run::Prepared,
    obs: &crate::run::Observation,
    id: &Address,
    mode: Mode,
) {
    title(ui, prepared, id, "Light");
    let Some(model) = prepared
        .graph
        .assembly(&id.scope)
        .and_then(|c| c.lights.iter().find(|m| m.id == id.object))
    else {
        unavailable(ui);
        return;
    };
    target(ui, prepared, id, &model.body);
    caption(
        ui,
        if model.beam.is_some() {
            "Direct light emits along the indicator’s local +Z axis when the output is on."
        } else {
            "Reports the binary indicator output."
        },
    );
    if let Some(output) = obs.powered.lights.get(id) {
        readout(
            ui,
            "Current output",
            if output.current_on { "On" } else { "Off" },
            "",
        );
        readout(
            ui,
            "Power availability",
            if output.powered {
                "Power available"
            } else {
                "Unpowered"
            },
            "",
        );
        readout(
            ui,
            "Admitted request",
            output
                .requested_on
                .map(|on| if on { "On" } else { "Off" })
                .unwrap_or("None"),
            "",
        );
        if output.requested_on.is_some() {
            readout(
                ui,
                "Request state",
                if output.request_active {
                    "Active"
                } else {
                    "Retired or expired"
                },
                "",
            );
            readout(
                ui,
                "Request deadline",
                &crate::ui::quantity::simulation_seconds(output.valid_until_ns, 3),
                "s",
            );
        }
        interval(ui, output.started_at_ns, output.duration_ns, mode);
        numeric_readout(ui, "Applied mean output", output.mean_output, "fraction");
        numeric_readout(ui, "Indicator energy", output.energy_j, "J");
    } else {
        caption(ui, "Off · awaiting first output boundary");
    }
    ui.collapsing("Captured indicator model and frame", |ui| {
        numeric_readout(ui, "On demand", model.power_w, "W");
        vector(ui, "Indicator color RGB", "", model.color);
        if let Some(beam) = model.beam {
            numeric_readout(ui, "Peak intensity", beam.peak_cd, "cd");
            numeric_readout(ui, "Half-intensity angle", beam.half_intensity_deg, "°");
            numeric_readout(ui, "Light range", beam.range_m, "m");
        }
        frame(ui, model.pose);
    });
}

pub(super) fn grip(output: &crate::powered::VacuumStep) -> &'static str {
    use phoxal::capabilities::vacuum::GripState;
    match (output.powered, output.state) {
        (false, _) => "Unavailable",
        (true, GripState::Released) => "Released",
        (true, GripState::Engaging) => "Engaging",
        (true, GripState::Holding) => "Holding",
        (true, GripState::Failed) => "Failed",
    }
}

pub(super) fn vacuum(
    ui: &mut egui::Ui,
    prepared: &crate::run::Prepared,
    obs: &crate::run::Observation,
    id: &Address,
) {
    title(ui, prepared, id, "Vacuum");
    let Some(model) = prepared
        .graph
        .assembly(&id.scope)
        .and_then(|component| component.vacuums.iter().find(|model| model.id == id.object))
    else {
        unavailable(ui);
        return;
    };
    target(ui, prepared, id, &model.body);
    ui.strong("Simulated operation");
    if let Some(output) = obs.powered.vacuums.get(id) {
        readout(ui, "Grip state", grip(output), "");
        readout(
            ui,
            "Active engagement request",
            if output.requested { "Yes" } else { "No" },
            "",
        );
        readout(
            ui,
            "Power availability",
            if output.powered {
                "Powered"
            } else {
                "Unpowered"
            },
            "",
        );
        if !output.powered {
            caption(ui, "An unpowered cup provides no new grip samples.");
        }
        ui.strong("Last recorded interval");
        numeric_readout(ui, "Applied force", output.force_n, "N");
        numeric_readout(ui, "Energy used", output.energy_j, "J");
    } else {
        readout(ui, "Simulated output", "Unavailable", "");
        caption(ui, "Awaiting first Vacuum reading");
    }
    ui.collapsing("Captured configuration", |ui| {
        ui.strong("Cup geometry");
        numeric_readout(ui, "Cup radius", model.radius, "m");
        frame(ui, model.pose);
        ui.strong("Approximate simulation model");
        numeric_readout(ui, "Maximum holding force", model.max_force_n, "N");
        numeric_readout(ui, "Engagement delay", model.engage_ns as f64 / 1e6, "ms");
        numeric_readout(ui, "Power while active", model.power_w, "W");
    });
}

pub(super) fn charging(
    ui: &mut egui::Ui,
    prepared: &crate::run::Prepared,
    obs: &crate::run::Observation,
    id: &Address,
    mode: Mode,
) {
    title(ui, prepared, id, "Charging port");
    let Some(model) = prepared
        .graph
        .assembly(&id.scope)
        .and_then(|c| c.charge_ports.iter().find(|m| m.id == id.object))
    else {
        unavailable(ui);
        return;
    };
    target(ui, prepared, id, &model.body);
    readout(
        ui,
        "Physical role",
        if model.role == ChargeRole::Source {
            "Dock output"
        } else {
            "Dock input"
        },
        "",
    );
    if let Some(storage) = prepared.powered.plan.charging_storage.get(&Origin {
        scope: id.scope.clone(),
        capability: id.object.clone(),
    }) {
        readout(ui, "Canonical Battery", &storage.to_string(), "");
        if let Some(energy) = obs.powered.batteries.get(storage) {
            numeric_readout(ui, "Stored energy", *energy, "J");
        }
    }
    if let Some(step) = obs.charging.get(id) {
        caption(ui, step.status);
        readout(
            ui,
            "Physical peer",
            &step
                .peer
                .as_ref()
                .map(ToString::to_string)
                .unwrap_or_else(|| "No qualified mate".into()),
            "",
        );
        interval(ui, step.started_at_ns, step.duration_ns, mode);
        numeric_readout(
            ui,
            if model.role == ChargeRole::Source {
                "Drawn from storage"
            } else {
                "Received by storage"
            },
            if model.role == ChargeRole::Source {
                step.drawn_j
            } else {
                step.received_j
            },
            "J",
        );
    } else {
        caption(ui, "Awaiting first docking interval");
    }
    caption(
        ui,
        "Transfer requires compatible geometry at both step boundaries, matching voltage and a unique physical mate. No Scene wiring or Driver storage access.",
    );
    ui.collapsing("Captured dock model and frame", |ui| {
        numeric_readout(ui, "Transfer limit", model.maximum_w, "W");
        numeric_readout(ui, "Reach", model.reach, "m");
        numeric_readout(ui, "Alignment tolerance", model.alignment, "rad");
        numeric_readout(ui, "Relative speed limit", model.maximum_speed, "m/s");
        caption(ui, "The body's local +Z port normal faces its mate.");
        frame(ui, model.pose);
    });
}
