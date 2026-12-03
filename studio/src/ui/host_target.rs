//! Presentation of authored Host targets in the Component editor and System Inspector.
use super::{theme, widgets};
use crate::{powered::build::HostPlatform, source::HostTarget};
use bevy_egui::egui;

pub(crate) fn platform_name(target: &HostTarget) -> &str {
    HostPlatform::for_target(target).map_or_else(
        || match target.environment.as_str() {
            "ubuntu-24-04" => "Ubuntu 24.04",
            environment => environment,
        },
        |platform| platform.label,
    )
}

pub(crate) fn platform_picker(ui: &mut egui::Ui, target: &mut Option<HostTarget>) {
    let selected = target
        .as_ref()
        .map_or("Simulation only", platform_name)
        .to_owned();
    widgets::form::control_row(ui, "Platform", |ui, label| {
        widgets::form::combo(ui, "host-platform", &selected, |ui| {
            widgets::form::menu_choice(ui, target, None, "Simulation only");
            for platform in HostPlatform::SUPPORTED {
                widgets::form::menu_choice(
                    ui,
                    target,
                    Some(platform.authored_target()),
                    platform.label,
                );
            }
        })
        .labelled_by(label);
    });
}

pub(crate) fn system_and_architecture(ui: &mut egui::Ui, target: &HostTarget) {
    let os = match target.os.as_str() {
        "linux" => "Linux",
        os => os,
    };
    let architecture = match target.arch.as_str() {
        "aarch64" => "ARM64",
        "armv7" => "ARM32 (ARMv7)",
        "x86_64" => "x86-64",
        architecture => architecture,
    };
    widgets::inspector::readout(ui, "Operating system", os, "");
    widgets::inspector::readout(ui, "Architecture", architecture, "");
}

pub(crate) fn compiler_details(ui: &mut egui::Ui, target: &HostTarget) {
    let details = ui.collapsing("Build details", |ui| {
        widgets::inspector::caption(ui, "Rust target");
        ui.add(
            egui::Label::new(
                egui::RichText::new(target.rust_target.as_str())
                    .monospace()
                    .color(theme::TEXT.color()),
            )
            .selectable(true)
            .wrap(),
        );
    });
    if details.header_response.clicked() && widgets::dialog::is_native(ui.ctx()) {
        widgets::dialog::refit(ui.ctx());
    }
}
