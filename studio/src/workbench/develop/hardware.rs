//! Hardware authoring for the active System.
use super::*;
use crate::source::Definition;

mod gpio;
mod interfaces;
pub(super) mod target;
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
    egui::CentralPanel::default()
        .frame(widgets::surface::Surface::Canvas.frame().inner_margin(16.))
        .show(ui, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("hardware-source-scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    target::show(ui, editor, system.integration.system_host.as_ref());
                    ui.add_space(theme::GAP);
                    crate::integration_ui::system_resources(ui, editor);
                    ui.add_space(theme::SECTION_GAP);
                    ui.separator();
                    ui.add_space(theme::GAP);
                    wiring::show(ui, editor, document, wires);
                    gpio::show(ui, editor);
                    ui.add_space(theme::SECTION_GAP);
                    ui.separator();
                    interfaces::show(ui, editor, document, wires);
                });
        });
}

pub(super) fn inspect(ui: &mut egui::Ui, document: &SourceDocument, state: &mut State) {
    let Definition::Assembly(system) = document.definition() else {
        return;
    };
    if state.selection == Selection::Host {
        heading(ui, "Host");
        if let Some(host) = &system.integration.system_host {
            ui.label(host.component.to_string());
            ui.weak(host.computing.to_string());
        } else {
            ui.weak("No Host configured");
        }
    } else {
        heading(ui, "Wiring");
        let wires = system.physical_wires();
        ui.weak(format!("Physical cables · {}", wires.len()));
        for wire in wires {
            ui.add_space(theme::GAP);
            ui.label(wire.id.to_string());
            ui.weak(format!("{}  /  {}", wire.from, wire.to));
        }
    }
}
