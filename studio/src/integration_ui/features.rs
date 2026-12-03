//! One selected physical feature, with task-local drafts and the existing source transaction owner.
use super::*;

#[derive(Clone, Copy, Default)]
pub(super) struct ComputingView {
    pub(super) performance: bool,
    pub(super) power: bool,
}

#[derive(Default)]
pub(super) enum Draft {
    #[default]
    None,
    Battery(Battery),
    Computing(Computing),
    Dock(Box<DockDraft>),
    Contact(Box<ContactDraft>),
    Perception(Box<PerceptionDraft>),
}
pub(super) struct DockDraft {
    value: ChargePort,
    fields: Fields,
    frame_valid: bool,
}
pub(super) struct OptionalModel {
    enabled: bool,
    initially_enabled: bool,
    fields: Fields,
}
pub(super) struct PerceptionDraft {
    value: PerceptionSensor,
    stereo: OptionalModel,
}
pub(super) struct ContactDraft {
    id: ObjectId,
    against: Option<ObjectId>,
    force: OptionalModel,
}
impl OptionalModel {
    fn new(enabled: bool) -> Self {
        Self {
            enabled,
            initially_enabled: enabled,
            fields: Fields::default(),
        }
    }

    fn has_changes(&self) -> bool {
        self.enabled != self.initially_enabled || (self.enabled && self.fields.has_changes())
    }

    fn valid(&self) -> bool {
        !self.enabled || (self.fields.valid && self.fields.all_valid())
    }
}
impl Draft {
    pub(super) fn has_changes(&self, document: &SourceDocument) -> bool {
        let Definition::Assembly(component) = document.definition() else {
            return false;
        };
        match self {
            Self::None => false,
            Self::Contact(draft) => {
                draft.force.has_changes()
                    || component
                        .contact_sensors
                        .iter()
                        .find(|sensor| sensor.id == draft.id)
                        .is_none_or(|sensor| sensor.against != draft.against)
            }
            Self::Perception(draft) => draft.stereo.has_changes(),
            Self::Battery(value) => component
                .batteries
                .iter()
                .find(|battery| battery.id == value.id)
                .is_none_or(|original| original != value),
            Self::Computing(value) => component
                .computing
                .iter()
                .find(|c| c.id == value.id)
                .is_none_or(|original| original != value),
            Self::Dock(draft) => {
                draft.fields.has_changes()
                    || component
                        .charge_ports
                        .iter()
                        .find(|p| p.id == draft.value.id)
                        .is_none_or(|original| original != &draft.value)
            }
        }
    }
}

fn camera_fields(
    ui: &mut egui::Ui,
    fields: &mut Fields,
    prefix: &str,
    camera: &mut CameraModel,
    stereo: &mut OptionalModel,
) -> bool {
    widgets::dialog::section(ui, "Image");
    let pixel_limit = phoxal::physical::MAX_NATIVE_CAMERA_PIXELS;
    ui.columns(2, |columns| {
        camera.width = fields.count(
            &mut columns[0],
            &format!("{prefix}_width"),
            "Width",
            camera.width,
            "px",
            1..=u16::MAX,
        );
        camera.height = fields.count(
            &mut columns[1],
            &format!("{prefix}_height"),
            "Height",
            camera.height,
            "px",
            1..=u16::MAX,
        );
    });
    let pixels = camera.pixel_count();
    let pixel_count_valid = (1..=pixel_limit).contains(&pixels);
    if !pixel_count_valid {
        ui.colored_label(
            theme::WARNING.color(),
            format!("Image exceeds the {pixel_limit}-pixel limit."),
        );
    }
    widgets::dialog::disclosure(
        ui,
        "Camera calibration",
        egui::Id::new(("camera-calibration", prefix)),
        false,
        |ui| {
            for (row, labels) in [
                ["Focal length X", "Focal length Y"],
                ["Principal point X", "Principal point Y"],
            ]
            .into_iter()
            .enumerate()
            {
                ui.columns(2, |columns| {
                    for (axis, label) in labels.into_iter().enumerate() {
                        let index = row * 2 + axis;
                        camera.intrinsics[index] = fields.number(
                            &mut columns[axis],
                            &format!("{prefix}_intrinsic_{index}"),
                            label,
                            camera.intrinsics[index],
                            ("px", 1.),
                            row == 0,
                        );
                    }
                });
            }
        },
    );
    let mut stereo_geometry_valid = true;
    if camera.kind == CameraKind::Depth {
        widgets::choice_card::toggle(ui, &mut stereo.enabled, "Model stereo disparity");
        if stereo.enabled {
            let mut geometry = camera.stereo.unwrap_or(StereoDepth {
                baseline_m: 0.05,
                focal_px: 450.,
                disparity_step_px: 0.03125,
            });
            stereo.fields.valid = true;
            ui.columns(2, |columns| {
                geometry.baseline_m = stereo.fields.number(
                    &mut columns[0],
                    &format!("{prefix}_stereo_baseline"),
                    "Stereo baseline",
                    geometry.baseline_m,
                    ("m", 1.),
                    true,
                );
                geometry.focal_px = stereo.fields.number(
                    &mut columns[1],
                    &format!("{prefix}_stereo_focal"),
                    "Native focal length",
                    geometry.focal_px,
                    ("px", 1.),
                    true,
                );
            });
            geometry.disparity_step_px = stereo.fields.number_with_spec(
                ui,
                &format!("{prefix}_disparity_step"),
                "Native disparity step",
                geometry.disparity_step_px,
                ("px", 1.),
                |spec| {
                    spec.precision = 6;
                    spec.step = 0.001;
                    spec.hard_range = Some(0.000001..=1.);
                },
            );
            camera.stereo = Some(geometry);
            stereo_geometry_valid = geometry.valid();
            if !stereo_geometry_valid {
                ui.colored_label(theme::WARNING.color(), "Use a 1 mm to 2 m baseline, a 1 to 1,000,000 px focal length, and a disparity step from 0.000001 to 1 px.");
            }
        } else {
            camera.stereo = None;
        }
    }
    let camera_valid = camera.valid();
    if pixel_count_valid && stereo_geometry_valid && !camera_valid {
        ui.colored_label(
            theme::WARNING.color(),
            "Check the focal lengths and keep the principal point inside the image.",
        );
    }
    camera_valid && stereo.valid()
}

pub(super) fn battery_fields(ui: &mut egui::Ui, fields: &mut Fields, battery: &mut Battery) {
    fields.valid = true;
    widgets::dialog::section(ui, "Electrical limits");
    let prefix = battery.id.to_string();
    battery.capacity_j = fields.number(
        ui,
        &format!("{prefix}_capacity"),
        "Capacity",
        battery.capacity_j,
        ("Wh", 3600.),
        false,
    );
    battery.initial_j = fields.number(
        ui,
        &format!("{prefix}_initial"),
        "Initial energy",
        battery.initial_j,
        ("Wh", 3600.),
        false,
    );
    if !(0. ..=battery.capacity_j).contains(&battery.initial_j) {
        fields.valid = false;
        ui.colored_label(
            theme::WARNING.color(),
            "Initial energy must be between zero and capacity.",
        );
    }
    battery.maximum_w = fields.number(
        ui,
        &format!("{prefix}_maximum"),
        "Maximum output",
        battery.maximum_w,
        ("W", 1.),
        false,
    );
    battery.voltage = fields.number(
        ui,
        &format!("{prefix}_voltage"),
        "Voltage",
        battery.voltage,
        ("V", 1.),
        false,
    );
    if [battery.capacity_j, battery.maximum_w, battery.voltage]
        .iter()
        .any(|value| !value.is_finite() || *value <= 0.)
    {
        fields.valid = false;
        ui.colored_label(
            theme::WARNING.color(),
            "Capacity, maximum output, and voltage must be above zero.",
        );
    }
    widgets::choice_card::toggle(
        ui,
        &mut battery.configurable,
        "Allow per-installation charge and capacity",
    )
    .on_hover_text("Each occurrence can set its own starting charge and usable capacity.");
}

fn physical_fields(
    ui: &mut egui::Ui,
    editor: &Editor,
    form: &mut Form,
    selected: &ObjectId,
) -> Option<(Vec<Edit>, bool)> {
    let mut candidate = None;
    let document = form.document.clone();
    let timing_context = form.timing_review.map_or_else(
        || timing::Context::for_editor(editor),
        |review| review.context,
    );
    let timing_focus = form
        .timing_review
        .as_mut()
        .and_then(|review| review.take_focus(ui));
    if let Definition::Assembly(c) = document.definition() {
        for battery in c.batteries.iter().filter(|value| selected == &value.id) {
            let mut b = match std::mem::take(&mut form.feature) {
                Draft::Battery(value) => value,
                _ => battery.clone(),
            };
            battery_fields(ui, &mut form.fields, &mut b);
            form.feature = Draft::Battery(b.clone());
            candidate = Some((vec![Edit::SetBattery(b.clone())], form.fields.valid));
        }
        for port in c.charge_ports.iter().filter(|value| selected == &value.id) {
            let mut draft = match std::mem::take(&mut form.feature) {
                Draft::Dock(draft) => draft,
                _ => Box::new(DockDraft {
                    value: port.clone(),
                    fields: Fields::default(),
                    frame_valid: true,
                }),
            };
            let value = &mut draft.value;
            let fields = &mut draft.fields;
            crate::ui::object_summary::model_details(
                ui,
                "Charging needs a Battery, compatible dock geometry, matching voltage and an available peer.",
            );
            widgets::form::choice(
                ui,
                ("dock_role", &port.id),
                "Role",
                match value.role {
                    ChargeRole::Source => "Energy source",
                    ChargeRole::Receiver => "Energy receiver",
                },
                |ui| {
                    ui.selectable_value(&mut value.role, ChargeRole::Source, "Energy source");
                    ui.selectable_value(&mut value.role, ChargeRole::Receiver, "Energy receiver");
                },
            );
            widgets::form::choice(
                ui,
                ("dock_body", &port.id),
                "Supporting Solid",
                &form.document.object_name(&value.body),
                |ui| {
                    for solid in &c.solids {
                        ui.selectable_value(
                            &mut value.body,
                            solid.id.clone(),
                            form.document.object_name(&solid.id),
                        );
                    }
                },
            );
            widgets::form::choice(
                ui,
                ("dock_battery", &port.id),
                "Battery",
                &match &value.storage {
                    ChargeStorage::SystemPower => "System battery".into(),
                    ChargeStorage::Local(battery) => {
                        crate::ui::object_summary::label(&form.document, battery)
                    }
                    ChargeStorage::Integrated => "Chosen in containing assembly".into(),
                },
                |ui| {
                    ui.selectable_value(
                        &mut value.storage,
                        ChargeStorage::SystemPower,
                        "System battery",
                    );
                    ui.selectable_value(
                        &mut value.storage,
                        ChargeStorage::Integrated,
                        "Battery chosen in containing assembly",
                    );
                    for battery in &c.batteries {
                        ui.selectable_value(
                            &mut value.storage,
                            ChargeStorage::Local(battery.id.clone()),
                            crate::ui::object_summary::label(&form.document, &battery.id),
                        );
                    }
                },
            );
            fields.valid = true;
            let prefix = port.id.to_string();
            value.maximum_w = fields.number(
                ui,
                &format!("{prefix}_w"),
                "Dock transfer limit",
                value.maximum_w,
                ("W", 1.),
                true,
            );
            value.reach = fields.number(
                ui,
                &format!("{prefix}_reach"),
                "Dock reach",
                value.reach,
                ("m", 1.),
                true,
            );
            value.alignment = fields.number(
                ui,
                &format!("{prefix}_alignment"),
                "Dock alignment tolerance",
                value.alignment,
                ("rad", 1.),
                false,
            );
            value.maximum_speed = fields.number(
                ui,
                &format!("{prefix}_speed"),
                "Dock approach limit",
                value.maximum_speed,
                ("m/s", 1.),
                false,
            );
            let limits_valid = (1e-9..=1.).contains(&value.reach)
                && (0. ..=std::f64::consts::FRAC_PI_2).contains(&value.alignment)
                && (0. ..=1.).contains(&value.maximum_speed);
            fields.valid &= limits_valid;
            if !limits_valid {
                let (length, scale) = crate::ui::quantity::preferred(ui.ctx(), "m", 1.);
                let (angle, factor) = crate::ui::quantity::preferred(ui.ctx(), "rad", 1.);
                ui.colored_label(
                    theme::WARNING.color(),
                    format!(
                        "Reach: {} to {} {length}. Alignment: 0 to {} {}. Approach: 0 to 1 m/s.",
                        crate::ui::quantity::compact(1e-9 / scale, 4),
                        crate::ui::quantity::compact(1. / scale, 2),
                        crate::ui::quantity::compact(std::f64::consts::FRAC_PI_2 / factor, 2),
                        crate::ui::quantity::symbol(angle)
                    ),
                );
            }
            ui.label(
                egui::RichText::new("Dock axis: +Z · orange source, cyan receiver")
                    .small()
                    .color(theme::SECONDARY.color()),
            );
            let frame = ui.collapsing(
                format!(
                    "{} · dock frame",
                    crate::ui::object_summary::label(&form.document, &port.id)
                ),
                |ui| {
                    let outer_valid = fields.valid;
                    fields.valid = true;
                    crate::mechanism_edit::pose(ui, editor, fields, &prefix, &mut value.pose);
                    let frame_valid = fields.valid;
                    fields.valid = outer_valid;
                    frame_valid
                },
            );
            if let Some(valid) = frame.body_returned {
                draft.frame_valid = valid;
            }
            fields.valid &= draft.frame_valid;
            if !draft.frame_valid {
                ui.colored_label(
                    theme::WARNING.color(),
                    "Expand the dock frame and correct unfinished numeric fields before Apply.",
                );
            }
            candidate = Some((vec![Edit::SetChargePort(value.clone())], fields.valid));

            form.feature = Draft::Dock(draft);
        }
        for light in c.lights.iter().filter(|value| selected == &value.id) {
            let mut value = light.clone();
            crate::ui::object_summary::model_details(
                ui,
                format!(
                    "On/Off output on {}. {}",
                    form.document.object_name(&light.body),
                    if light.beam.is_some() {
                        "Direct light emits along the local +Z axis."
                    } else {
                        "Position the marker at the visible LED location."
                    },
                ),
            );
            form.fields.valid = true;
            let prefix = light.id.to_string();
            crate::mechanism_edit::pose(ui, editor, &mut form.fields, &prefix, &mut value.pose);
            value.color = form.fields.color(
                ui,
                &format!("{prefix}_color_"),
                "Indicator color",
                light.color,
            );
            value.power_w = form.fields.number(
                ui,
                &format!("{prefix}_power"),
                "Power when on",
                light.power_w,
                ("W", 1.),
                true,
            );
            let mut valid_beam = true;
            if let Some(beam) = &mut value.beam {
                widgets::dialog::section(ui, "Direct light");
                for (field, label, quantity, unit, positive) in [
                    ("peak", "Peak intensity", &mut beam.peak_cd, "cd", true),
                    (
                        "half_angle",
                        "Half-intensity angle",
                        &mut beam.half_intensity_deg,
                        "deg",
                        true,
                    ),
                    ("range", "Light range", &mut beam.range_m, "m", true),
                    (
                        "aperture",
                        "Emitter radius",
                        &mut beam.emitter_radius_m,
                        "m",
                        false,
                    ),
                ] {
                    *quantity = form.fields.number(
                        ui,
                        &format!("{prefix}_{field}"),
                        label,
                        *quantity,
                        (unit, 1.),
                        positive,
                    );
                }
                valid_beam =
                    (1. ..=40.).contains(&beam.half_intensity_deg) && beam.emitter_radius_m >= 0.;
                if !valid_beam {
                    ui.colored_label(
                        theme::WARNING.color(),
                        "Use a half-intensity angle of 1–40° and a nonnegative emitter radius.",
                    );
                }
            }
            let valid = form.fields.valid
                && valid_beam
                && value.color.iter().all(|v| (0. ..=1.).contains(v))
                && value.power_w > 0.;
            if value.color.iter().any(|v| !(0. ..=1.).contains(v)) || value.power_w <= 0. {
                ui.colored_label(
                    theme::WARNING.color(),
                    "Use RGB values from 0 to 1 and positive On power.",
                );
            }
            candidate = Some((vec![Edit::SetLight(value.clone())], valid));
        }
        for vacuum in c.vacuums.iter().filter(|value| selected == &value.id) {
            let mut value = vacuum.clone();
            widgets::dialog::section(ui, "Cup geometry");
            crate::ui::object_summary::model_details(
                ui,
                "The suction cup faces along its local +Z axis and needs contact to grip.",
            );
            form.fields.valid = true;
            let prefix = vacuum.id.as_str();
            crate::mechanism_edit::pose(ui, editor, &mut form.fields, prefix, &mut value.pose);
            value.radius = form.fields.number(
                ui,
                &format!("{prefix}_radius"),
                "Cup radius",
                value.radius,
                ("m", 1.),
                true,
            );

            widgets::dialog::section(ui, "Simulation model");
            ui.weak("Approximate settings for simulated holding and pump power.");
            for (field, label, quantity, unit) in [
                (
                    "force",
                    "Maximum holding force",
                    &mut value.max_force_n,
                    "N",
                ),
                ("power", "Power while active", &mut value.power_w, "W"),
            ] {
                *quantity = form.fields.number(
                    ui,
                    &format!("{prefix}_{field}"),
                    label,
                    *quantity,
                    (unit, 1.),
                    true,
                );
            }
            value.engage_ns = form.fields.duration_ms(
                ui,
                &format!("{prefix}_engagement"),
                "Engagement delay",
                vacuum.engage_ns,
                false,
            );
            let within_limits = value.radius <= Vacuum::MAX_RADIUS_M
                && value.max_force_n <= Vacuum::MAX_FORCE_N
                && value.power_w <= Vacuum::MAX_POWER_W
                && value.engage_ns <= Vacuum::MAX_ENGAGE_NS;
            if !within_limits {
                ui.colored_label(
                    theme::WARNING.color(),
                    format!(
                        "Limits are {} m radius, {} N force, {} W power, and {} s delay.",
                        Vacuum::MAX_RADIUS_M,
                        Vacuum::MAX_FORCE_N,
                        Vacuum::MAX_POWER_W,
                        Vacuum::MAX_ENGAGE_NS / 1_000_000_000,
                    ),
                );
            }
            candidate = Some((
                vec![Edit::SetVacuum(value)],
                form.fields.valid && within_limits,
            ));
        }
        for sensor in c.imus.iter().filter(|value| selected == &value.id) {
            let mut value = sensor.clone();
            crate::ui::object_summary::model_details(
                ui,
                format!(
                    "Six-axis sample in the authored frame on {}. Angular velocity [rad/s] and boundary-average specific force [m/s²].",
                    form.document.object_name(&sensor.body)
                ),
            );
            form.fields.valid = true;
            let prefix = sensor.id.to_string();
            crate::mechanism_edit::pose(ui, editor, &mut form.fields, &prefix, &mut value.pose);
            if timing_focus == Some(timing::Focus::Period) {
                ui.scroll_to_cursor(Some(egui::Align::Min));
            }
            widgets::dialog::section(ui, "Sampling and power");
            let timing_valid = timing::sample_fields(
                ui,
                &mut form.fields,
                [&format!("{prefix}_period"), &format!("{prefix}_freshness")],
                &mut value.period_ns,
                &mut value.freshness_ns,
                value.measurement.delay_ns,
                timing_context,
            );
            value.power_w = form.fields.number(
                ui,
                &format!("{prefix}_power"),
                "IMU power",
                sensor.power_w,
                ("W", 1.),
                false,
            );
            if timing_focus == Some(timing::Focus::DeliveryDelay) {
                widgets::dialog::reveal_disclosure(ui, egui::Id::new("imu-measurement"));
            }
            crate::mechanism_edit::measurement_fields(
                ui,
                &mut form.fields,
                "imu-measurement",
                &mut value.measurement,
                [
                    ("Gyroscope X", "rad/s"),
                    ("Gyroscope Y", "rad/s"),
                    ("Gyroscope Z", "rad/s"),
                    ("Accelerometer X", "m/s²"),
                    ("Accelerometer Y", "m/s²"),
                    ("Accelerometer Z", "m/s²"),
                ],
                [value.period_ns, value.freshness_ns],
                timing_context,
            );
            let valid = form.fields.valid && timing_valid;
            candidate = Some((vec![Edit::SetImu(value.clone())], valid));
        }
        for sensor in c
            .perception_sensors
            .iter()
            .filter(|value| selected == &value.id)
        {
            let mut draft = match std::mem::take(&mut form.feature) {
                Draft::Perception(draft) => draft,
                _ => Box::new(PerceptionDraft {
                    value: sensor.clone(),
                    stereo: OptionalModel::new(
                        sensor.camera.is_some_and(|camera| camera.stereo.is_some()),
                    ),
                }),
            };
            let value = &mut draft.value;
            let prefix = sensor.id.to_string();
            form.fields.valid = true;
            let mut scan_valid = true;
            let fields = &mut form.fields;
            if let Some(camera) = &mut value.camera {
                scan_valid = camera_fields(ui, fields, &prefix, camera, &mut draft.stereo);
            }
            let detection_top = ui.next_widget_position();
            widgets::dialog::section(ui, "Detection range");
            ui.columns(2, |columns| {
                value.min_m = fields.number(
                    &mut columns[0],
                    &format!("{prefix}_min_m"),
                    "Minimum distance",
                    value.min_m,
                    ("m", 1.),
                    false,
                );
                value.max_m = fields.number(
                    &mut columns[1],
                    &format!("{prefix}_max_m"),
                    "Maximum distance",
                    value.max_m,
                    ("m", 1.),
                    true,
                );
            });
            if sensor.rays > 1 {
                widgets::dialog::section(ui, "Scan pattern");
                ui.columns(2, |columns| {
                    value.field_of_view_deg = fields
                        .number(
                            &mut columns[0],
                            &format!("{prefix}_fov"),
                            "Field of view",
                            value.field_of_view_deg.to_radians(),
                            ("deg", std::f64::consts::PI / 180.),
                            true,
                        )
                        .to_degrees();
                    value.rays = fields.count(
                        &mut columns[1],
                        &format!("{prefix}_rays"),
                        "Rays per scan",
                        value.rays,
                        "",
                        2..=phoxal::physical::MAX_SCAN_RAYS as u16,
                    );
                });
                scan_valid = (0. < value.field_of_view_deg && value.field_of_view_deg <= 360.)
                    && (2..=phoxal::physical::MAX_SCAN_RAYS).contains(&usize::from(value.rays));
                if !scan_valid {
                    ui.colored_label(
                        theme::WARNING.color(),
                        "Use a field of view above 0° and at most 360°.",
                    );
                }
            }
            let sampling_id = egui::Id::new(("range-sampling", &sensor.id));
            if timing_focus == Some(timing::Focus::Period) {
                widgets::dialog::reveal_disclosure(ui, sampling_id);
            }
            let sampling =
                widgets::dialog::disclosure(ui, "Sampling and power", sampling_id, false, |ui| {
                    timing::sample_fields(
                        ui,
                        fields,
                        [&format!("{prefix}_period"), &format!("{prefix}_freshness")],
                        &mut value.period_ns,
                        &mut value.freshness_ns,
                        value.delay_ns,
                        timing_context,
                    );
                    value.power_w = fields.number(
                        ui,
                        &format!("{prefix}_power"),
                        "Sampling power",
                        value.power_w,
                        ("W", 1.),
                        false,
                    );
                });
            widgets::dialog::disclosure(
                ui,
                "Mounting frame",
                egui::Id::new(("range-frame", &sensor.id)),
                false,
                |ui| {
                    ui.weak("The sensor faces along its local +Z axis. Its rays skip the Solid it is mounted on.");
                    crate::mechanism_edit::pose(ui, editor, fields, &prefix, &mut value.pose);
                },
            );
            let measurement_id = egui::Id::new(("range-measurement", &sensor.id));
            if timing_focus == Some(timing::Focus::DeliveryDelay) {
                widgets::dialog::reveal_disclosure(ui, measurement_id);
            }
            let measurement =
                widgets::dialog::disclosure(ui, "Measurement model", measurement_id, false, |ui| {
                    value.delay_ns = timing::delivery_delay(
                        ui,
                        fields,
                        &format!("{prefix}_delay"),
                        value.delay_ns,
                        value.period_ns,
                        value.freshness_ns,
                        timing_context,
                    );
                    let delay_bottom = ui.next_widget_position().y;
                    if value.camera.is_none() {
                        for (name, value, unit) in [
                            (
                                "Distance resolution",
                                &mut value.range_measurement.resolution_m,
                                ("m", 1.),
                            ),
                            (
                                "Absolute error",
                                &mut value.range_measurement.error_m,
                                ("m", 1.),
                            ),
                            (
                                "Relative error",
                                &mut value.range_measurement.error_ratio,
                                ("%", 0.01),
                            ),
                        ] {
                            *value = fields.number(
                                ui,
                                &format!("{prefix}_{name}"),
                                name,
                                *value,
                                unit,
                                false,
                            );
                        }
                        ui.weak(
                            "The larger error bound sets the seeded variation before quantization.",
                        );
                    }
                    delay_bottom
                });
            if timing_focus == Some(timing::Focus::DeliveryDelay)
                && let Some(delay_bottom) = measurement.body_returned
            {
                let context = egui::Rect::from_min_max(
                    detection_top,
                    egui::pos2(ui.max_rect().right(), delay_bottom),
                );
                if context.height() <= ui.clip_rect().height() {
                    // Keep the preceding range values paired with their labels when the fix fits.
                    ui.scroll_to_rect(context, Some(egui::Align::Min));
                }
            }
            let range_limit = if value
                .camera
                .is_some_and(|camera| camera.kind == CameraKind::Depth)
            {
                65.
            } else {
                2000.
            };
            let range_valid =
                0. <= value.min_m && value.min_m < value.max_m && value.max_m <= range_limit;
            let timing_valid = value.period_ns > 0 && value.freshness_ns >= value.period_ns;
            let delay_valid = value.period_ns > 0
                && value.delay_ns < value.freshness_ns
                && value.delay_ns / value.period_ns < 32;
            if !range_valid {
                ui.colored_label(theme::WARNING.color(), {
                    let (unit, factor) = crate::ui::quantity::preferred(ui.ctx(), "m", 1.);
                    format!(
                        "Minimum distance must be below maximum. Use 0 to {} {unit}.",
                        crate::ui::quantity::compact(range_limit / factor, 2)
                    )
                });
            }
            if !timing_valid && sampling.body_returned.is_none() {
                ui.colored_label(theme::ERROR.color(), "Open Sampling and power. Maximum sample age must be at least one sample period.");
            }
            if sampling.body_returned.is_none()
                && let Some(message) = timing_context.period_problem(value.period_ns)
            {
                ui.colored_label(theme::WARNING.color(), message);
            }
            if measurement.body_returned.is_none()
                && let Some(message) = timing_context.delay_problem(value.delay_ns)
            {
                ui.colored_label(theme::WARNING.color(), message);
            }
            if !delay_valid {
                ui.colored_label(theme::ERROR.color(), "Delivery delay must be shorter than the maximum sample age and less than 32 sample periods.");
            }
            let measurement_valid = value.range_measurement.valid(value.max_m);
            if !measurement_valid {
                ui.colored_label(theme::WARNING.color(), "Use range resolution and absolute error within the maximum distance, and relative error from 0% to 100%.");
            }
            candidate = Some((
                vec![Edit::SetPerceptionSensor(value.clone())],
                fields.valid
                    && scan_valid
                    && range_valid
                    && timing_valid
                    && delay_valid
                    && measurement_valid,
            ));
            form.feature = Draft::Perception(draft);
        }
        for sensor in c
            .contact_sensors
            .iter()
            .filter(|value| selected == &value.id)
        {
            let mut value = sensor.clone();
            let button_ports = c
                .simulation_mappings
                .iter()
                .filter_map(|mapping| match &mapping.provider {
                    crate::source::SimulationProvider::ButtonContact(target)
                        if target == &sensor.id =>
                    {
                        Some(mapping.port.as_str())
                    }
                    _ => None,
                })
                .collect::<Vec<_>>();
            let mapped_to_button = !button_ports.is_empty();
            crate::ui::object_summary::model_details(
                ui,
                format!(
                    "Local Solid: {} · sampled at completed physics boundaries.",
                    form.document.object_name(&sensor.body)
                ),
            );
            form.fields.valid = true;
            let prefix = sensor.id.to_string();
            let mut draft = match std::mem::take(&mut form.feature) {
                Draft::Contact(draft) if draft.id == sensor.id => draft,
                _ => Box::new(ContactDraft {
                    id: sensor.id.clone(),
                    against: sensor.against.clone(),
                    force: OptionalModel::new(sensor.force.is_some()),
                }),
            };
            let selected = draft.against.as_ref().map_or_else(
                || "Any contact".to_owned(),
                |body| form.document.object_name(body),
            );
            widgets::form::choice(
                ui,
                (&prefix, "against"),
                "Measure against",
                &selected,
                |ui| {
                    if !mapped_to_button {
                        widgets::form::menu_choice(ui, &mut draft.against, None, "Any contact");
                    }
                    for solid in c.solids.iter().filter(|solid| solid.id != sensor.body) {
                        widgets::form::menu_choice(
                            ui,
                            &mut draft.against,
                            Some(solid.id.clone()),
                            &form.document.object_name(&solid.id),
                        );
                    }
                },
            )
            .on_hover_text("Choose any contact or a specific Solid in this Component.");
            value.against = draft.against.clone();
            let pair_valid = draft
                .against
                .as_ref()
                .is_none_or(|against| !c.excludes_local_contact(&sensor.body, against));
            if !pair_valid {
                ui.colored_label(
                    theme::WARNING.color(),
                    "Enable collision on the Joint connecting these Solids.",
                );
            }
            let force = &mut draft.force;
            if mapped_to_button {
                ui.weak(format!("Button output · {}", button_ports.join(", ")))
                    .on_hover_text("The Driver reads binary contact between these two Solids.");
            } else {
                widgets::choice_card::toggle(ui, &mut force.enabled, "Measure force along an axis");
            }
            force.fields.valid = true;
            value.force = (force.enabled && !mapped_to_button).then(|| {
                let mut model = value.force.unwrap_or(ContactForce { axis: [0., 0., 1.], range_n: 100. });
                ui.weak("Reports signed force along the Solid-local axis in newtons. This changes the Driver binding.");
                let axis = force.fields.vector(ui, &format!("{prefix}_axis"), "Sensing axis", model.axis, ("", 1.), false);
                let length = axis.iter().map(|component| component * component).sum::<f64>().sqrt();
                if length.is_finite() && length > 1e-9 {
                    if axis != model.axis {
                        model.axis = axis.map(|component| component / length);
                    }
                } else {
                    force.fields.valid = false;
                    ui.colored_label(theme::WARNING.color(), "Enter a nonzero sensing axis.");
                }
                model.range_n = force.fields.number(ui, &format!("{prefix}_range"), "Force range", model.range_n, ("N", 1.), true);
                model
            });
            let force_valid = force.valid();
            let button_valid = !mapped_to_button || value.against.is_some();
            form.feature = Draft::Contact(draft);
            if timing_focus == Some(timing::Focus::Period) {
                ui.scroll_to_cursor(Some(egui::Align::Min));
            }
            widgets::dialog::section(ui, "Sampling and power");
            let timing_valid = timing::sample_fields(
                ui,
                &mut form.fields,
                [&format!("{prefix}_period"), &format!("{prefix}_freshness")],
                &mut value.period_ns,
                &mut value.freshness_ns,
                0,
                timing_context,
            );
            value.power_w = form.fields.number(
                ui,
                &format!("{prefix}_power"),
                "Contact sensor power",
                sensor.power_w,
                ("W", 1.),
                false,
            );
            candidate = Some((
                vec![Edit::SetContactSensor(value)],
                form.fields.valid && timing_valid && force_valid && pair_valid && button_valid,
            ));
        }
        for computer in c.computing.iter().filter(|value| selected == &value.id) {
            let mut value = computer.clone();
            if let Draft::Computing(draft) = &form.feature {
                value.clone_from(draft);
            }

            widgets::dialog::section(ui, "Physical target");
            crate::ui::host_target::platform_picker(ui, &mut value.target);
            if let Some(target) = &value.target {
                crate::ui::host_target::system_and_architecture(ui, target);
                crate::ui::host_target::compiler_details(ui, target);
            } else {
                ui.weak("Select a platform to build for physical hardware.");
            }

            widgets::dialog::section(ui, "Simulation model");
            let profile_valid = crate::resources::virtual_profile(&value.profile).is_ok();
            if !profile_valid || value.profile != computer.profile {
                ui.label("Board Profile");
                ui.weak(crate::ui::object_summary::profile_label(&value.profile));
                if !profile_valid && widgets::button::icon_action(ui, crate::ui::icons::Icon::Host, "Use virtual Board Profile", widgets::Action::Ordinary, true)
                    .on_hover_text("Use the supported virtual board: 16 MiB and up to 128 Drivers. Apply to keep this model change.").clicked() {
                    value.profile = "phoxal.virtual.v1".into();
                }
            }
            form.feature = Draft::Computing(value.clone());
            candidate = Some((
                vec![Edit::SetComputing(value.clone())],
                crate::resources::virtual_profile(&value.profile).is_ok(),
            ));

            if value.profile != computer.profile {
                ui.weak("Profile selection is a draft until Apply.");
            }
            match crate::resources::virtual_profile(&value.profile) {
                Ok(profile) => {
                    widgets::dialog::tracked_disclosure(
                        ui,
                        "Power model",
                        egui::Id::new(("computing-power-model", &value.id)),
                        &mut form.computing_view.power,
                        |ui| {
                            ui.weak(format!("This Computing board uses the System battery. Idle load is {} W. Dispatched callbacks also consume a conservative {} nJ per reserved fuel unit.",profile.idle_w,profile.joules_per_reserved_fuel*1e9));
                        },
                    );
                }
                Err(error) => {
                    ui.colored_label(crate::ui::theme::WARNING.color(), error);
                }
            }
        }
    }
    candidate
}

pub(super) fn show(ctx: &egui::Context, editor: &mut Editor, mut form: Form) {
    let Task::Feature(id) = form.task.clone() else {
        return;
    };
    if form.camera.is_none() {
        form.camera = Some(crate::viewport::EditorFraming::new(editor));
    }
    let mut open = true;
    let mut close = false;
    let mut remove = false;
    let mut action = None;
    let mut candidate = None;
    let mut navigation = None;
    let computing = tasks::supply::is_computing(&form.document, &id);
    let source_current = editor.active.as_ref() == Some(&form.source)
        && editor
            .document()
            .is_some_and(|d| d.digest() == form.revision);
    let title = form
        .document
        .object_element(id.as_str())
        .map(|i| form.document.syntax().elements()[i].name())
        .and_then(crate::ui::object_summary::kind)
        .unwrap_or("Physical feature")
        .to_owned();
    let name = crate::ui::object_summary::label(&form.document, &id);
    let title = if name == title {
        title
    } else {
        format!("{name} · {title}")
    };
    let window = widgets::dialog::object_editor(ctx, title)
        .route("integration-editor")
        .id(egui::Id::new(("physical-feature", &editor.active, &id)))
        .open(&mut open)
        .show(ctx, |ui| {
            let footer = if source_current && form.error.is_none() { 48. } else { 112. };
            widgets::dialog::body_with_footer(ui, "selected-physical-feature", footer, |ui| {
                if !computing {
                    crate::ui::object_summary::show(ui, editor, &form.document, &id, source_current);
                }
                candidate = ui
                    .add_enabled_ui(editor.editable(), |ui| physical_fields(ui, editor, &mut form, &id))
                    .inner;
                if computing {
                    crate::ui::object_summary::show(ui, editor, &form.document, &id, source_current);
                    navigation = tasks::supply::computing_usage(
                        ui,
                        editor,
                        &id,
                        source_current && !form.has_draft(),
                        &mut form.computing_view.performance,
                    );
                }
            });
            if !source_current {
                ui.colored_label(
                    theme::WARNING.color(),
                    "Source changed; close and reopen this task before applying or navigating.",
                );
            }
            if let Some(error) = &form.error {
                ui.colored_label(theme::ERROR.color(), error);
            }
            let draft = form.has_draft();
            let actions = widgets::dialog::Footer {
                accept: if draft { "Apply" } else { "" },
                enabled: editor.editable()
                        && source_current
                        && candidate.as_ref().is_some_and(|(_, valid)| *valid)
                        && form.fields.all_valid(),
                dismiss: if draft { "Cancel" } else { "Done" },
                remove: (editor.editable() && source_current && !draft).then_some(widgets::dialog::Removal {label: "Remove", enabled: true, help: "Review this feature's relationships before removing it. Undo restores it."}),
            }.show_with_status(ui, draft.then_some("Unapplied changes"));
            if actions.accept { action = candidate.take().map(|(edits, _)| edits); }
            close = actions.dismiss;
            remove = actions.remove;
        });
    if remove {
        close = true;
        if let Err(error) = crate::assembly_ui::remove(editor, id.clone()) {
            editor.fail(error);
        }
    }
    if let Some(window) = window
        && let Some(camera) = &mut form.camera
    {
        camera.update_panel(editor, window.response.rect);
    }
    if let Some(edits) = action
        && apply(editor, &mut form, &edits)
    {
        close = true;
    }
    if open && !close {
        editor.integration.form = Some(form);
        use tasks::supply::ComputingNavigation;
        match navigation {
            Some(ComputingNavigation::Power(issue)) if source_current && !has_draft(editor) => {
                tasks::open_issue(editor, &issue);
            }
            Some(ComputingNavigation::DriverLimits(scope))
                if source_current && !has_draft(editor) =>
            {
                tasks::open_driver_configuration(editor, &scope);
            }
            Some(ComputingNavigation::SystemHost(scope))
                if source_current && !has_draft(editor) =>
            {
                if let Err(error) = tasks::open_system_host(editor, &scope) {
                    editor.fail(error);
                }
            }
            _ => {}
        }
    } else if let Some(camera) = form.camera {
        camera.restore(editor);
    }
}

pub(super) fn default_battery(document: &SourceDocument, body: Option<&ObjectId>) -> Battery {
    Battery {
        id: unique(document, "battery"),
        body: body.cloned(),
        capacity_j: 72_000.,
        initial_j: 72_000.,
        maximum_w: 60.,
        voltage: 12.,
        configurable: false,
    }
}

pub(super) fn virtual_board(document: &SourceDocument, body: Option<&ObjectId>) -> Computing {
    Computing {
        id: unique(document, "computer"),
        body: body.cloned(),
        profile: "phoxal.virtual.v1".into(),
        target: None,
    }
}

/// Creation writes only the explicitly selected capability, with visible model defaults.
/// Execution and dock storage can be configured through their setup tasks.
pub(crate) fn add_feature_menu(ui: &mut egui::Ui, editor: &mut Editor, body: Option<&ObjectId>) {
    if has_draft(editor)
        || crate::construction::has_draft(editor)
        || crate::mechanism_edit::has_draft(editor)
    {
        ui.weak("Apply or cancel the current draft first");
        return;
    }
    let Some(document) = editor.document() else {
        return;
    };
    if document.kind() != Kind::Component || document.is_composite_component() {
        return;
    }
    let mut add = None;
    if widgets::submenu::command(
        ui,
        crate::ui::icons::Icon::Host,
        "Computing",
        "",
        true,
        "Add Computing and choose its supported Board Profile.",
    ) {
        let board = virtual_board(&document, body);
        add = Some((board.id.clone(), Edit::SetComputing(board)));
    }
    if let Some(body) = body {
        if widgets::submenu::command(
            ui,
            crate::ui::icons::Icon::Battery,
            "Integrated Battery",
            "",
            true,
            "Install battery storage on this Solid. Use a separate Component for a removable pack.",
        ) {
            let battery = default_battery(&document, Some(body));
            add = Some((battery.id.clone(), Edit::SetBattery(battery)));
        }

        for (label, stem, rays, field_of_view_deg, camera) in [
            ("Distance sensor", "distance", 1, 0., None),
            ("LiDAR", "lidar", 9, 90., None),
            (
                "Depth camera",
                "depth_camera",
                1,
                0.,
                Some(CameraKind::Depth),
            ),
            ("RGB camera", "rgb_camera", 1, 0., Some(CameraKind::Rgb)),
        ] {
            if widgets::submenu::command(
                ui,
                crate::ui::icons::Icon::ContactSensor,
                label,
                "",
                true,
                "Add a powered ray-based sensor to the selected Solid.",
            ) {
                let id = unique(&document, stem);
                add = Some((
                    id.clone(),
                    Edit::SetPerceptionSensor(PerceptionSensor {
                        id,
                        body: body.clone(),
                        pose: Pose::default(),
                        period_ns: 20_000_000,
                        freshness_ns: 40_000_000,
                        power_w: 0.05,
                        min_m: 0.,
                        max_m: 10.,
                        rays,
                        field_of_view_deg,
                        delay_ns: 0,
                        range_measurement: Default::default(),
                        camera: camera.map(|kind| CameraModel {
                            kind,
                            width: 16,
                            height: 12,
                            intrinsics: [14., 14., 8., 6.],
                            stereo: None,
                        }),
                    }),
                ));
            }
        }
        if widgets::submenu::command(
            ui,
            crate::ui::icons::Icon::ContactSensor,
            "Contact sensor",
            "",
            true,
            "Sample actual collider contact while powered; configure availability and freshness.",
        ) {
            let id = unique(&document, "contact");
            add = Some((
                id.clone(),
                Edit::SetContactSensor(ContactSensor {
                    id,
                    body: body.clone(),
                    against: None,
                    period_ns: 10_000_000,
                    freshness_ns: 20_000_000,
                    power_w: 0.01,
                    force: None,
                }),
            ));
        }
        if widgets::submenu::command(
            ui,
            crate::ui::icons::Icon::Imu,
            "IMU",
            "",
            true,
            "Add the supported ideal six-axis sensor and configure its frame and sampling.",
        ) {
            let id = unique(&document, "imu");
            add = Some((
                id.clone(),
                Edit::SetImu(Imu {
                    id,
                    body: body.clone(),
                    pose: Pose::default(),
                    period_ns: 10_000_000,
                    freshness_ns: 20_000_000,
                    power_w: 0.01,
                    measurement: Default::default(),
                }),
            ));
        }
        if widgets::submenu::command(
            ui,
            crate::ui::icons::Icon::Light,
            "Indicator Light",
            "",
            true,
            "Add a powered visual indicator output, without a fabricated LightSensor.",
        ) {
            let id = unique(&document, "light");
            add = Some((
                id.clone(),
                Edit::SetLight(Light {
                    id,
                    body: body.clone(),
                    pose: Pose::default(),
                    color: [0.1, 1., 0.2],
                    power_w: 0.02,
                    beam: None,
                }),
            ));
        }
        if widgets::submenu::command(
            ui,
            crate::ui::icons::Icon::Actuation,
            "Vacuum",
            "",
            true,
            "Mount a powered suction cup on this Solid.",
        ) {
            let id = unique(&document, "vacuum");
            add = Some((
                id.clone(),
                Edit::SetVacuum(Vacuum {
                    id,
                    body: body.clone(),
                    pose: Pose::default(),
                    radius: 0.025,
                    max_force_n: 30.,
                    engage_ns: 20_000_000,
                    power_w: 4.,
                }),
            ));
        }
        for (role, label) in [
            (ChargeRole::Source, "Charging port · source"),
            (ChargeRole::Receiver, "Charging port · receiver"),
        ] {
            if widgets::submenu::command(
                ui,
                crate::ui::icons::Icon::ChargePort,
                label,
                "",
                true,
                "Add an explicitly modeled charging interface and choose its Battery storage in the owning assembly.",
            ) {
                let id = unique(&document, "dock");
                add = Some((
                    id.clone(),
                    Edit::SetChargePort(ChargePort {
                        id,
                        body: body.clone(),
                        storage: ChargeStorage::SystemPower,
                        role,
                        pose: Pose::default(),
                        maximum_w: 10.,
                        reach: 0.01,
                        alignment: 0.1,
                        maximum_speed: 0.02,
                    }),
                ));
            }
        }
    }
    if let Some((id, edit)) = add {
        match editor.apply(&[edit]) {
            Ok(()) => {
                open_feature(editor, id);
                ui.close();
            }
            Err(error) => editor.fail(error),
        }
    }
}
