//! Hardware authoring for the active System.
use super::*;
use crate::source::Definition;

mod gpio;
mod interfaces;
mod target;
mod wiring;
pub(super) use gpio::GpioRequirements;
pub(super) use interfaces::InterfaceList;
pub(super) use wiring::CableDraft;

pub(super) fn show(ui: &mut egui::Ui, editor: &mut Editor, document: &SourceDocument) {
    let Definition::Assembly(system) = document.definition() else {
        return;
    };
    let wires = system.physical_wires();
    interfaces::refresh(editor, wires);
    let wide = ui.available_width() >= 860.;
    if wide {
        egui::Panel::right("hardware-host-panel")
            .default_size(334.)
            .size_range(300.0..=430.)
            .resizable(true)
            .frame(
                widgets::surface::Surface::Properties
                    .frame()
                    .inner_margin(16.),
            )
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("hardware-host-scroll")
                    .show(ui, |ui| {
                        target::show(ui, editor, system.integration.system_host.as_ref());
                        ui.add_space(theme::SECTION_GAP);
                        ui.separator();
                        crate::integration_ui::system_resources(ui, editor);
                    });
            });
    }
    egui::CentralPanel::default()
        .frame(widgets::surface::Surface::Canvas.frame().inner_margin(16.))
        .show(ui, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("hardware-source-scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    if !wide {
                        target::show(ui, editor, system.integration.system_host.as_ref());
                        crate::integration_ui::system_resources(ui, editor);
                        ui.add_space(theme::SECTION_GAP);
                        ui.separator();
                    }
                    wiring::show(ui, editor, document, wires);
                    gpio::show(ui, editor);
                    ui.add_space(theme::SECTION_GAP);
                    ui.separator();
                    interfaces::show(ui, editor, document, wires);
                });
        });
}
