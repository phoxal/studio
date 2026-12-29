use bevy_egui::egui;

use crate::powered::build::composition::{CheckedPayload, PayloadShape};

pub(super) fn show(ui: &mut egui::Ui, payload: &CheckedPayload) {
    if has_children(&payload.shape) {
        egui::CollapsingHeader::new(payload.label())
            .id_salt("payload")
            .show(ui, |ui| children(ui, &payload.shape));
    } else {
        ui.label(payload.label());
    }
}

fn has_children(shape: &PayloadShape) -> bool {
    match shape {
        PayloadShape::Optional(_) | PayloadShape::Sequence { .. } => true,
        PayloadShape::Tuple(items) => !items.is_empty(),
        PayloadShape::Record(fields) => !fields.is_empty(),
        PayloadShape::Enum(variants) => !variants.is_empty(),
        _ => false,
    }
}

fn children(ui: &mut egui::Ui, shape: &PayloadShape) {
    match shape {
        PayloadShape::Optional(item) => field(ui, "Value", item),
        PayloadShape::Sequence { item, .. } => field(ui, "Item", item),
        PayloadShape::Tuple(items) => {
            for (index, item) in items.iter().enumerate() {
                field(ui, &format!("Item {}", index + 1), item);
            }
        }
        PayloadShape::Record(fields) => {
            for (name, value) in fields {
                field(ui, name, value);
            }
        }
        PayloadShape::Enum(variants) => {
            for (name, value) in variants {
                if let Some(value) = value {
                    field(ui, name, value);
                } else {
                    ui.label(name);
                }
            }
        }
        _ => {}
    }
}

fn field(ui: &mut egui::Ui, name: &str, shape: &PayloadShape) {
    if has_children(shape) {
        egui::CollapsingHeader::new(name).show(ui, |ui| {
            ui.weak(shape.label());
            children(ui, shape);
        });
    } else {
        ui.horizontal_wrapped(|ui| {
            ui.label(name);
            ui.weak(format!("· {}", shape.label()));
        });
    }
}
