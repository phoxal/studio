//! Read-only System bill of materials from the current authored source.

use super::{Form, Task, begin, can_open_task, cancel};
use crate::{
    app::Editor,
    ui::{icons::Icon, theme, widgets},
};
use bevy_egui::egui;
use phoxal_tooling::bom::{self, SystemBom};
use phoxal_tooling::source::Procurement;

pub(crate) const ROUTE: &str = "system-bom";

pub(crate) fn open(editor: &mut Editor) {
    if !can_open_task(editor) {
        return;
    }
    let Some(root) = &editor.resolved else {
        return;
    };
    let report = bom::derive(root).map(|mut report| {
        // Keep the identity order for equal names.
        report
            .items
            .sort_by(|left, right| left.name.cmp(&right.name));
        report
    });
    cancel(editor);
    begin(editor, Task::BillOfMaterials(report));
}

pub(super) fn show(ctx: &egui::Context, editor: &mut Editor, form: Form) {
    let Task::BillOfMaterials(report) = &form.task else {
        return;
    };
    let title = "Bill of Materials";
    let mut open = true;
    let mut close = false;
    widgets::dialog::task_window(ctx, title)
        .route(ROUTE)
        .id(egui::Id::new(("bill-of-materials", &form.source)))
        .open(&mut open)
        .show(ctx, |ui| {
            widgets::dialog::header(ui, Icon::Box, title, &form.document.header().name);
            widgets::dialog::body(ui, "system-bill-of-materials", |ui| match report {
                Ok(report) if report.items.is_empty() => {
                    ui.weak("This System has no installed Components.");
                }
                Ok(report) => table(ui, report),
                Err(error) => widgets::dialog::notice(
                    ui,
                    widgets::dialog::Tone::Error,
                    "Resolve the System source to view its bill of materials",
                    error,
                ),
            });
            close = widgets::dialog::Footer {
                accept: "",
                enabled: false,
                dismiss: "Close",
                remove: None,
            }
            .show(ui)
            .dismiss;
        });
    if open && !close {
        editor.integration.form = Some(form);
    }
}

fn table(ui: &mut egui::Ui, report: &SystemBom) {
    let gap = 14.;
    let width = (ui.available_width() - 2. * gap).max(0.);
    let quantity = width.min(76.);
    let component = (width - quantity) * 0.63;
    let material = width - quantity - component;
    ui.spacing_mut().item_spacing.x = gap;
    ui.horizontal_top(|ui| {
        for (heading, width) in [
            ("Component", component),
            ("Qty", quantity),
            ("Modeled materials", material),
        ] {
            cell(ui, width, |ui| {
                ui.strong(heading);
            });
        }
    });
    for item in &report.items {
        let name = if item.name.is_empty() {
            item.definition.uid.as_str()
        } else {
            &item.name
        };
        ui.separator();
        ui.horizontal_top(|ui| {
            cell(ui, component, |ui| {
                ui.strong(name).on_hover_text(format!(
                    "{} · {}",
                    item.definition.uid, item.definition.version
                ));
                procurement(ui, item.procurement.as_ref());
            });
            cell(ui, quantity, |ui| {
                ui.label(item.quantity().to_string()).on_hover_text(
                    item.occurrences
                        .iter()
                        .map(|scope| {
                            scope
                                .iter()
                                .map(|id| id.as_str())
                                .collect::<Vec<_>>()
                                .join("/")
                        })
                        .collect::<Vec<_>>()
                        .join("\n"),
                );
            });
            cell(ui, material, |ui| {
                for material in &item.modeled_materials {
                    let label = ui.label(&material.name);
                    if let Some(provenance) = &material.provenance {
                        label.on_hover_text(provenance);
                    }
                }
                if item.uses_default_material {
                    ui.weak("Default simulation material");
                } else if item.modeled_materials.is_empty() {
                    ui.weak("Material unavailable");
                }
            });
        });
    }
    ui.add_space(theme::SECTION_GAP);
}

fn cell(ui: &mut egui::Ui, width: f32, draw: impl FnOnce(&mut egui::Ui)) {
    ui.allocate_ui_with_layout(
        egui::vec2(width, 0.),
        egui::Layout::top_down(egui::Align::Min),
        |ui| {
            ui.set_width(width);
            ui.spacing_mut().item_spacing.y = 2.;
            draw(ui);
        },
    );
}

fn procurement(ui: &mut egui::Ui, procurement: Option<&Procurement>) {
    match procurement {
        Some(Procurement::Purchased {
            manufacturer,
            part_number,
            product_url,
        }) => {
            ui.spacing_mut().interact_size.y = 14.;
            ui.horizontal_wrapped(|ui| {
                let source = manufacturer.as_ref().map_or_else(
                    || "Purchased".to_owned(),
                    |manufacturer| format!("Purchased · {manufacturer}"),
                );
                ui.label(
                    egui::RichText::new(source)
                        .small()
                        .color(theme::SECONDARY.color()),
                );
                if let Some(url) = product_url {
                    let label = part_number.as_deref().unwrap_or("Product reference");
                    ui.hyperlink_to(egui::RichText::new(label).small(), url)
                        .on_hover_text("Open product reference");
                } else if let Some(part_number) = part_number {
                    ui.small(part_number);
                }
            });
        }
        Some(Procurement::Manufactured { material }) => {
            let source = material.as_ref().map_or_else(
                || "Manufactured · Material unspecified".to_owned(),
                |material| format!("Manufactured · {material}"),
            );
            ui.label(
                egui::RichText::new(source)
                    .small()
                    .color(theme::SECONDARY.color()),
            );
        }
        None => {
            ui.label(
                egui::RichText::new("Procurement unspecified")
                    .small()
                    .color(theme::SECONDARY.color()),
            );
        }
    }
}
