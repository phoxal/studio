//! Quiet classification, distinct from action, selection and operational feedback.
use super::*;
pub fn show(ui: &mut egui::Ui, label: &str) -> egui::Response {
    egui::Frame::new()
        .fill(theme::RAISED.color())
        .corner_radius(theme::BUTTON_RADIUS)
        .inner_margin(egui::Margin::symmetric(8, 3))
        .show(ui, |ui| {
            ui.add(
                egui::Label::new(
                    egui::RichText::new(label)
                        .small()
                        .color(theme::SECONDARY.color()),
                )
                .selectable(false),
            )
        })
        .inner
}
