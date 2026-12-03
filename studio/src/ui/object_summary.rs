//! Readable identity and concise saved-model context shared by physical capability views.
use super::{theme, widgets};
use crate::source::{Definition, SourceDocument};
use bevy_egui::egui;
use phoxal::model::identity::{InstanceId, ObjectId};
pub fn kind(element: &str) -> Option<&'static str> {
    match element {
        "battery" => Some("Battery"),
        "computing" => Some("Computing"),
        "charge_port" => Some("Charging port"),
        "contact_sensor" => Some("Contact sensor"),
        "range_sensor" => Some("Range sensor"),
        "camera" => Some("Camera"),
        "imu" => Some("IMU"),
        "light" => Some("Indicator Light"),
        "vacuum" => Some("Vacuum"),
        _ => None,
    }
}
pub fn plural(kind: &str) -> &str {
    match kind {
        "Battery" => "Batteries",
        "Computing" => "Computing",
        "Charging port" => "Charging ports",
        "Contact sensor" => "Contact sensors",
        "IMU" => "IMUs",
        "Indicator Light" => "Indicator Lights",
        "Vacuum" => "Vacuum grippers",
        _ => kind,
    }
}
pub fn model_details(ui: &mut egui::Ui, description: impl Into<String>) {
    ui.collapsing("Model details", |ui| {
        ui.weak(description.into());
    });
}
pub fn profile_label(name: &str) -> String {
    if name.is_empty() {
        return "Choose a virtual Board Profile".into();
    }
    crate::resources::virtual_profile(name)
        .map(|profile| {
            format!(
                "Virtual board · {} MiB · {} Drivers",
                profile.memory_bytes / (1024 * 1024),
                profile.maximum_drivers
            )
        })
        .unwrap_or_else(|_| format!("Unavailable profile · {name}"))
}
pub fn label(document: &SourceDocument, id: &ObjectId) -> String {
    let name = document.object_name(id);
    let explicitly_named = document.object_element(id.as_str()).is_some_and(|i| {
        document.syntax().elements()[i]
            .attribute("label")
            .is_some_and(|a| !a.value().is_empty())
    });
    if explicitly_named || name != id.as_str() {
        return name;
    }
    let Some(element) = document.object_element(id.as_str()) else {
        return name;
    };
    let kind = document.syntax().elements()[element].name();
    if kind == "charge_port" && name == "charge_port" {
        return "Charging port".into();
    }
    if !matches!(
        kind,
        "battery"
            | "computing"
            | "charge_port"
            | "contact_sensor"
            | "range_sensor"
            | "camera"
            | "imu"
            | "light"
            | "vacuum"
    ) {
        return name;
    }
    let (first, rest) = name.split_once('_').unwrap_or((&name, ""));
    let first = match (kind, first.to_ascii_lowercase().as_str()) {
        ("camera", "rgb") => "RGB".into(),
        ("range_sensor", "lidar") => "LiDAR".into(),
        ("imu", "imu") => "IMU".into(),
        ("light", "led") => "LED".into(),
        _ => {
            let mut chars = first.chars();
            chars.next().map_or_else(String::new, |c| {
                c.to_uppercase().collect::<String>() + chars.as_str()
            })
        }
    };
    if rest.is_empty() {
        first
    } else {
        format!("{first} {}", rest.replace('_', " "))
    }
}

pub(crate) fn captured_label(
    prepared: &crate::run::Prepared,
    scope: &[InstanceId],
    id: &ObjectId,
) -> String {
    let document = if scope.is_empty() {
        Some(prepared.root.root())
    } else {
        prepared
            .root
            .occurrences
            .iter()
            .find(|occurrence| occurrence.path.instances == scope)
            .and_then(|occurrence| prepared.root.definitions.get(&occurrence.source))
            .map(|source| source.document.as_ref())
    };
    document.map_or_else(|| id.to_string(), |document| label(document, id))
}

pub fn show(
    ui: &mut egui::Ui,
    editor: &mut crate::app::Editor,
    document: &SourceDocument,
    id: &ObjectId,
    navigable: bool,
) {
    let Definition::Assembly(component) = document.definition() else {
        return;
    };
    let mut context = None;
    if let Some(battery) = component.batteries.iter().find(|v| &v.id == id) {
        context = Some((
            battery.body.as_ref(),
            format!(
                "{} Wh capacity · {} W output · {} V",
                widgets::property_row::display_number(ui, battery.capacity_j / 3600.),
                widgets::property_row::display_number(ui, battery.maximum_w),
                widgets::property_row::display_number(ui, battery.voltage)
            ),
        ));
    } else if let Some(board) = component.computing.iter().find(|v| &v.id == id) {
        context = Some((
            board.body.as_ref(),
            if crate::resources::virtual_profile(&board.profile).is_ok() {
                profile_label(&board.profile)
            } else {
                "Profile needs attention · choose a supported virtual board".into()
            },
        ));
    } else if let Some(port) = component.charge_ports.iter().find(|v| &v.id == id) {
        let (unit, factor) = super::quantity::preferred(ui.ctx(), "m", 1.);
        context = Some((
            Some(&port.body),
            format!(
                "{} W transfer · {} {unit} reach",
                super::quantity::compact(port.maximum_w, 2),
                super::quantity::compact(port.reach / factor, 2),
            ),
        ));
    } else if let Some(sensor) = component.contact_sensors.iter().find(|v| &v.id == id) {
        let name = if sensor.force.is_some() {
            "Contact force"
        } else {
            "Collision contact"
        };
        context = Some((Some(&sensor.body), format!("{name} · sampled input")));
    } else if let Some(sensor) = component.perception_sensors.iter().find(|v| &v.id == id) {
        let detail = match sensor.camera.map(|camera| camera.kind) {
            Some(crate::source::CameraKind::Depth) => "Depth image · sampled input",
            Some(crate::source::CameraKind::Rgb) => "Color image · sampled input",
            None if sensor.rays > 1 => "Distance scan · sampled input",
            None => "Distance · sampled input",
        };
        context = Some((Some(&sensor.body), detail.into()));
    } else if let Some(sensor) = component.imus.iter().find(|v| &v.id == id) {
        context = Some((
            Some(&sensor.body),
            "Motion and angular velocity · sampled input".into(),
        ));
    } else if let Some(light) = component.lights.iter().find(|v| &v.id == id) {
        context = Some((
            Some(&light.body),
            "On/Off indicator · physical output".into(),
        ));
    } else if let Some(vacuum) = component.vacuums.iter().find(|v| &v.id == id) {
        context = Some((Some(&vacuum.body), "Suction output · grip feedback".into()));
    }
    if let Some((owner, detail)) = context {
        widgets::surface::Surface::Inset.show_full(ui, |ui| {
            if let Some(owner) = owner {
                ui.add_enabled_ui(navigable, |ui| {
                    crate::workbench::relationships::object(ui, editor, "Mounted on", owner);
                });
            } else {
                ui.weak("System resource");
            }
            ui.label(
                egui::RichText::new(detail)
                    .small()
                    .color(theme::SECONDARY.color()),
            );
        });
        ui.add_space(8.);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn capability_summary_keeps_long_relationships_inside_the_form() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("component.xml");
        std::fs::write(&path, r#"<component schema="1" uid="uid://mmjljon26etxb7l5y4yhc2n7um" name="Summary"><solid id="body" label="Housing with a deliberately long descriptive name" geometry="box" size="0.1 0.1 0.1"/><light id="led" body="body" model="indicator" color="0.1 1 0.2" power_w="1"/></component>"#).unwrap();
        let mut editor =
            crate::app::Editor::testing(crate::documents::DocumentSession::open(path).unwrap());
        let doc = editor.document().unwrap().clone();
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        for width in [282., 318.] {
            ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(350., 400.),
                    )),
                    ..Default::default()
                },
                |ui| {
                    ui.set_width(width);
                    let right = ui.min_rect().right();
                    show(ui, &mut editor, &doc, &ObjectId::new("led").unwrap(), true);
                    assert!(
                        ui.min_rect().right() <= right,
                        "Long owner names must remain within the form"
                    );
                },
            )
            .drop_without_applying_deltas();
        }
    }
}
