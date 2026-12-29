//! An installed model and its physical capabilities, one occurrence at a time.
use super::*;
use crate::{
    integration_ui,
    source::{Assembly, CameraKind, CameraModel, Definition, JointKind, Procurement},
};
use std::sync::Arc;

pub(super) struct Device {
    pub path: Vec<InstanceId>,
    pub name: String,
    pub source: PathBuf,
    pub document: Arc<SourceDocument>,
}

fn capabilities(model: &Assembly) -> Vec<&'static str> {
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
    if list.is_empty()
        && ((model.kind() == Kind::Component && model.has_physical_connectivity())
            || model.integration.driver.is_some())
    {
        list.push("Interface");
    }
    list
}

pub(super) fn devices(editor: &Editor, doc: &Arc<SourceDocument>) -> Vec<Device> {
    let Some(root) = editor.resolved.as_ref() else {
        return Vec::new();
    };
    let mut devices = Vec::new();
    if let Some(source) = editor.active.clone()
        && let Definition::Assembly(model) = doc.definition()
        && !capabilities(model).is_empty()
    {
        devices.push(Device {
            path: Vec::new(),
            name: doc.header().name.clone(),
            source,
            document: doc.clone(),
        });
    }
    for occurrence in &root.occurrences {
        let Some(path) = occurrence
            .path
            .instances
            .strip_prefix(editor.occurrence.as_slice())
        else {
            continue;
        };
        if path.is_empty() {
            continue;
        }
        let document = &root.definitions[&occurrence.source].document;
        let Definition::Assembly(model) = document.definition() else {
            continue;
        };
        if capabilities(model).is_empty() {
            continue;
        }
        let name = editor
            .graph
            .as_ref()
            .and_then(|g| g.named_scope(&occurrence.path.instances))
            .unwrap_or_else(|| root.occurrence_name(occurrence));
        devices.push(Device {
            path: path.to_vec(),
            name: name.to_string(),
            source: occurrence.source.clone(),
            document: document.clone(),
        });
    }
    devices
}

pub(super) fn follow(editor: &Editor, devices: &[Device], state: &mut State) {
    let selected = editor.selected().map(ObjectId::as_str);
    let matches = |item: &Device| item.path.first().map(InstanceId::as_str) == selected;
    let preferred = devices.iter().find(|item| matches(item));
    if let Selection::Device(path) = &state.selection
        && devices
            .iter()
            .any(|d| d.path == *path && (matches(d) || preferred.is_none()))
    {
        return;
    }
    state.selection = preferred
        .or_else(|| devices.first())
        .map_or(Selection::Overview, |d| Selection::Device(d.path.clone()));
}

impl Device {
    pub(super) fn location(&self) -> String {
        self.path
            .iter()
            .map(InstanceId::as_str)
            .collect::<Vec<_>>()
            .join(" / ")
    }
}

pub(super) fn browser(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    devices: &[Device],
    state: &mut State,
    query: &str,
) -> usize {
    let mut count = 0;
    widgets::tree::scroll(ui, "installed-devices", |ui| {
        if query.is_empty() {
            widgets::inspector::caption(ui, "Installed devices");
        }
        for item in devices {
            let Definition::Assembly(model) = item.document.definition() else {
                continue;
            };
            let title = &item.document.header().name;
            let subtitle = capabilities(model).join(" · ");
            let detail = if &item.name == title {
                subtitle.clone()
            } else {
                title.clone()
            };
            let path = item.location();
            if !workspace::matches(query, &format!("{} {title} {subtitle} {path}", item.name)) {
                continue;
            }
            count += 1;
            let selection = Selection::Device(item.path.clone());
            let response = ui
                .push_id(&item.path, |ui| {
                    widgets::tree::TreeRow {
                        label: &item.name,
                        icon: Icon::definition(Kind::Component),
                        icon_color: theme::document(Kind::Component).color(),
                        selected: state.selection == selection && state.page != Page::Hardware,
                        muted: false,
                    }
                    .editable_wrapped(ui, &detail, false)
                    .response
                })
                .inner;
            if response
                .on_hover_text(format!("{title}\n{subtitle}\n{path}"))
                .clicked()
            {
                state.select(editor, selection);
                if state.page == Page::Hardware {
                    state.page = Page::Capabilities;
                }
            }
        }
        if query.is_empty() {
            if count == 0 {
                ui.weak("No devices installed.");
            }
            if editor
                .document()
                .is_some_and(|doc| doc.can_include_components())
                && editor.editable()
            {
                ui.add_space(theme::GAP);
                if widgets::button::icon_action(
                    ui,
                    Icon::Plus,
                    "Add from Library…",
                    widgets::Action::Ordinary,
                    !editor.navigation_has_edit(),
                )
                .clicked()
                {
                    Activity::Design.switch_here(editor);
                    if Activity::current(editor) == Activity::Design {
                        crate::library_ui::open(editor, crate::library_ui::Mode::AddComponent);
                    }
                }
            }
        }
    });
    count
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
        heading(ui, &doc.object_name(&joint.id));
        if let Some(motor) = &joint.actuation {
            ui.label(if motor.servo.is_some() {
                "Speed and effort control"
            } else {
                "Effort control"
            });
            ui.label(format!(
                "Speed limit  ±{} {speed}     Effort limit  ±{} {effort}",
                number(motor.maximum_speed),
                number(motor.maximum_effort)
            ));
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
        heading(ui, &doc.object_name(&sensor.id));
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
            ui.weak(
                "Simulated optics and resolution. Check the image before relying on alignment.",
            );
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
    let mut item = |id: &ObjectId, detail: String| {
        heading(ui, &doc.object_name(id));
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
fn camera_view(camera: CameraModel) -> String {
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

pub(super) fn detail(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    doc: &SourceDocument,
    devices: &[Device],
    state: &mut State,
) {
    let item = devices
        .iter()
        .find(|d| state.selection == Selection::Device(d.path.clone()));
    if let Some(d) = item
        && let Definition::Assembly(model) = d.document.definition()
    {
        ui.heading(&d.name);
        let mut labels = vec![];
        if d.name != d.document.header().name {
            labels.push(d.document.header().name.clone());
        }
        if !d.path.is_empty() && d.location() != d.name {
            labels.push(d.location());
        }
        if !labels.is_empty() {
            ui.weak(labels.join(" · "));
        }
        ui.add_space(theme::SECTION_GAP);
        show_model(ui, &d.document, model);
    } else {
        ui.heading(&doc.header().name);
        ui.label(
            "Add a motor, sensor or other device to see its limits and test it in simulation.",
        );
    }
    ui.add_space(theme::GAP);
    if let Some(root) = editor.resolved.as_ref() {
        let step = integration_ui::timing::Context::for_editor(editor).step_ns;
        let plan = crate::resources::Plan::devices(root, step);
        let issues = plan
            .issues
            .iter()
            .filter(|issue| issue.scope.starts_with(&editor.occurrence))
            .collect::<Vec<_>>();
        if !issues.is_empty() {
            heading(ui, "Check the assembly");
            for issue in issues {
                ui.colored_label(
                    theme::WARNING.color(),
                    integration_ui::issue_label(editor, issue),
                );
                ui.label(&issue.message);
                if ui.button(integration_ui::issue_action(issue)).clicked() {
                    integration_ui::open_issue(editor, issue);
                }
            }
        } else if plan.external_power.contains(&editor.occurrence) {
            ui.weak("External power is supplied in simulation.");
        }
    }
    if item.is_some() {
        ui.add_space(theme::GAP);
        ui.separator();
        ui.add_space(theme::GAP);
        ui.label("Choose Try manually to test the assembly with its programs off.");
        ui.weak("Check direction, alignment and stopping in simulation. Verify estimates on the physical device.");
    }
}
