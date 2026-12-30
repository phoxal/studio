//! A model belongs beside its installed part, in the design or in the captured run.
//! Showing its specifications must never discover, validate or start a program.
use crate::{
    resolution::ResolvedRoot,
    source::{
        Assembly, CameraKind, CameraModel, Definition, JointKind, Procurement, SourceDocument,
    },
    ui::{self, theme, widgets},
};
use bevy_egui::egui;
use phoxal::model::identity::{InstanceId, ObjectId};

pub(crate) fn capabilities(model: &Assembly) -> Vec<&'static str> {
    let mut list = Vec::new();
    if model.joints.iter().any(|j| j.actuation.is_some()) {
        list.push("Motor");
    }
    if model.joints.iter().any(|j| j.encoder.is_some()) {
        list.push("Encoder");
    }
    if model.perception_sensors.iter().any(|p| p.camera.is_some()) {
        list.push("Camera");
    }
    if model.perception_sensors.iter().any(|p| p.camera.is_none()) {
        list.push("Range");
    }
    if !model.contact_sensors.is_empty() {
        list.push("Contact");
    }
    if !model.imus.is_empty() {
        list.push("IMU");
    }
    if !model.lights.is_empty() {
        list.push("Light");
    }
    if !model.vacuums.is_empty() {
        list.push("Vacuum");
    }
    if !model.batteries.is_empty() {
        list.push("Battery");
    }
    if !model.charge_ports.is_empty() {
        list.push("Charging");
    }
    if !model.computing.is_empty() {
        list.push("Computing");
    }
    list
}

/// A packaged camera may put both streams inside one nested hardware definition.
pub(crate) fn details(ui: &mut egui::Ui, root: &ResolvedRoot, scope: &[InstanceId]) {
    let Some(part) = root.occurrences.iter().find(|o| o.path.instances == scope) else {
        return;
    };
    if root.definitions[&part.source].document.kind() != crate::source::Kind::Component {
        return;
    }
    let devices = root
        .occurrences
        .iter()
        .filter(|o| o.path.instances.starts_with(scope))
        .filter_map(|occurrence| {
            let doc = &root.definitions[&occurrence.source].document;
            let Definition::Assembly(model) = doc.definition() else {
                return None;
            };
            let features = capabilities(model);
            (!features.is_empty()).then_some((occurrence, doc, model, features.join(" · ")))
        })
        .collect::<Vec<_>>();
    let multiple = devices.len() > 1;
    for (occurrence, doc, model, features) in devices {
        let title = if multiple {
            let name = occurrence
                .label
                .as_deref()
                .or_else(|| occurrence.path.instances.last().map(InstanceId::as_str))
                .unwrap_or(&doc.header().name);
            format!("{name} · {features}")
        } else {
            features
        };
        ui.push_id(("model", &occurrence.path.instances), |ui| {
            ui.add_space(theme::GAP);
            ui.collapsing(title, |ui| {
                ui.weak(&doc.header().name);
                show_model(ui, doc, model);
            })
            .header_response
            .on_hover_text("Inspect the device model, units and operating limits.");
        });
    }
}

fn show_model(ui: &mut egui::Ui, doc: &SourceDocument, model: &Assembly) {
    if let Some(Procurement::Purchased {
        manufacturer,
        part_number,
        ..
    }) = &model.procurement
    {
        let id = [manufacturer.as_deref(), part_number.as_deref()]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · ");
        if !id.is_empty() && id.replace(" · ", " ") != doc.header().name {
            ui.label(id);
        }
    }
    for joint in &model.joints {
        if joint.actuation.is_none() && joint.encoder.is_none() && joint.brake.is_none() {
            continue;
        }
        let (position, speed, effort) = if joint.kind == JointKind::Rotational {
            ("rad", "rad/s", "N·m")
        } else {
            ("m", "m/s", "N")
        };
        widgets::inspector::caption(ui, doc.object_name(&joint.id));
        if let Some(motor) = &joint.actuation {
            let effort_label = if joint.kind == JointKind::Rotational {
                "Torque"
            } else {
                "Force"
            };
            widgets::inspector::readout(
                ui,
                "Speed limit",
                &format!("±{}", number(motor.maximum_speed)),
                speed,
            );
            widgets::inspector::readout(
                ui,
                &format!("{effort_label} limit"),
                &format!("±{}", number(motor.maximum_effort)),
                effort,
            );
            if motor.servo.is_none() {
                ui.weak("This motor has no speed controller.");
            }
            if let Some(response) = &motor.response {
                ui.weak(format!(
                    "Stall  {} {effort}     No load  {} {speed}",
                    number(response.joint_stall_effort()),
                    number(response.joint_no_load_speed())
                ));
            } else {
                ui.weak("Approximate motor. No torque or force curve is specified.");
            }
            ui.weak(format!(
                "Power  {} W idle, {} W peak",
                number(motor.idle_w),
                number(motor.maximum_w)
            ));
        }
        if let Some(encoder) = &joint.encoder {
            ui.label(format!(
                "Encoder  ·  {position} and {speed}  ·  every {} ms",
                ms(encoder.period_ns)
            ));
            if encoder.resolution > 0. {
                ui.weak(format!(
                    "Resolution  {} {position}",
                    number(encoder.resolution)
                ));
            }
            if encoder.measurement.delay_ns > 0 {
                ui.weak(format!(
                    "Reading delay  {} ms",
                    ms(encoder.measurement.delay_ns)
                ));
            }
        }
        if let Some(brake) = &joint.brake {
            ui.label(format!(
                "Brake limit  {} {effort}",
                number(brake.maximum_effort)
            ));
        }
        ui.add_space(theme::GAP);
    }
    for sensor in &model.perception_sensors {
        widgets::inspector::caption(ui, doc.object_name(&sensor.id));
        if let Some(camera) = sensor.camera {
            let format = match camera.kind {
                CameraKind::Depth => "Depth",
                CameraKind::Rgb => "RGB",
            };
            ui.label(format!(
                "{format}  ·  {} × {} px  ·  every {} ms",
                camera.width,
                camera.height,
                ms(sensor.period_ns)
            ));
        } else {
            ui.label(format!(
                "Range  ·  {} rays  ·  every {} ms",
                sensor.rays,
                ms(sensor.period_ns)
            ));
        }
        let view = match sensor.camera {
            Some(camera) => camera_view(camera),
            None if sensor.rays == 1 => "Single ray".into(),
            None => format!("{}° field of view", number(sensor.field_of_view_deg)),
        };
        ui.label(format!(
            "{} to {} m  ·  {view}",
            number(sensor.min_m),
            number(sensor.max_m)
        ));
        ui.add_space(theme::GAP);
    }
    if model
        .perception_sensors
        .iter()
        .any(|sensor| sensor.camera.is_some())
    {
        ui.weak("Simulated optics and resolution. Check alignment in the camera view.");
    }
    let mut item = |id: &ObjectId, detail: String| {
        widgets::inspector::caption(ui, doc.object_name(id));
        ui.label(detail);
        ui.add_space(theme::GAP);
    };
    for sensor in &model.contact_sensors {
        let output = sensor.force.map_or("Contact".into(), |m| {
            format!("Contact force up to {} N", number(m.range_n))
        });
        item(
            &sensor.id,
            format!("{output}  ·  every {} ms", ms(sensor.period_ns)),
        );
    }
    for sensor in &model.imus {
        item(
            &sensor.id,
            format!(
                "Rotation in rad/s and acceleration in m/s²  ·  every {} ms",
                ms(sensor.period_ns)
            ),
        );
    }
    for output in &model.lights {
        item(
            &output.id,
            format!("Switch light on or off  ·  {} W", number(output.power_w)),
        );
    }
    for vacuum in &model.vacuums {
        item(
            &vacuum.id,
            format!(
                "Vacuum grip  ·  {} N limit  ·  {} W",
                number(vacuum.max_force_n),
                number(vacuum.power_w)
            ),
        );
    }
    for battery in &model.batteries {
        item(
            &battery.id,
            format!(
                "{} V  ·  {} Wh capacity  ·  {} W limit",
                number(battery.voltage),
                number(battery.capacity_j / 3600.),
                number(battery.maximum_w)
            ),
        );
    }
    for port in &model.charge_ports {
        item(
            &port.id,
            format!(
                "Charging  ·  {} W limit  ·  {} m reach",
                number(port.maximum_w),
                number(port.reach)
            ),
        );
    }
    for board in &model.computing {
        item(
            &board.id,
            board.target.as_ref().map_or_else(
                || "Simulated computing board".into(),
                |target| ui::host_target::platform_name(target).to_string(),
            ),
        );
    }
    let notes = doc
        .materials()
        .values()
        .filter_map(|m| m.provenance.as_ref().map(|note| (&m.name, note)))
        .collect::<Vec<_>>();
    if !notes.is_empty() {
        ui.collapsing("Material assumptions", |ui| {
            for (name, note) in notes {
                ui.strong(name);
                ui.label(note);
            }
        });
    }
}

// Measure to both edges of the sensor. The principal point may be off centre.
pub(crate) fn camera_view(camera: CameraModel) -> String {
    let angle = |pixels: u16, center: f64, focal: f64| {
        ((center / focal).atan() + ((f64::from(pixels) - center) / focal).atan()).to_degrees()
    };
    let [fx, fy, cx, cy] = camera.intrinsics;
    format!(
        "{:.1}° × {:.1}° field of view",
        angle(camera.width, cx, fx),
        angle(camera.height, cy, fy)
    )
}

fn ms(ns: u64) -> String {
    number(ns as f64 / 1e6)
}
fn number(n: f64) -> String {
    if n != 0. && n.abs() < 0.0001 {
        return format!("{n:.3e}");
    }
    format!("{n:.6}")
        .trim_end_matches('0')
        .trim_end_matches('.')
        .to_string()
}

pub(crate) fn lens_picker(
    ui: &mut egui::Ui,
    key: egui::Id,
    lenses: &[std::sync::Arc<crate::viewport::optics::Lens>],
    selection: &mut usize,
    guide: &mut bool,
) {
    use crate::ui::{icons, widgets};
    let label = if *guide {
        "Hide field of view"
    } else {
        "Show field of view"
    };
    let hint = format!(
        "{} · {}. The outline shows the angle the lens covers from its current position.",
        lenses[*selection].label(),
        lenses[*selection].view
    );
    let response = widgets::button::toolbar_glyph(
        ui,
        label,
        &hint,
        Some(*guide),
        true,
        egui::Vec2::splat(28.),
        |p, c, color| icons::paint(p, c, icons::Icon::View, color),
    );
    if response.clicked() {
        *guide = !*guide;
    }
    match lenses {
        [one] => {
            ui.strong(format!("{} camera", one.label()));
        }
        [color, depth]
            if color.color() && !depth.color() && color.address.scope == depth.address.scope =>
        {
            if ui.available_width() >= 176. {
                ui.add(egui::Label::new(
                    egui::RichText::new("Camera").font(crate::ui::typography::semibold(14.)),
                ));
            }
            for (i, lens) in lenses.iter().enumerate() {
                ui.selectable_value(selection, i, lens.label())
                    .on_hover_text(&lens.view);
            }
        }
        _ => {
            widgets::form::combo(ui, key, &lenses[*selection].name, |ui| {
                ui.set_max_width(320.);
                for (i, lens) in lenses.iter().enumerate() {
                    widgets::form::menu_choice(ui, selection, i, &lens.name);
                }
            });
        }
    }
}
