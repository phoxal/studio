//! One quiet, accessible close affordance for workbench panels.
use super::*;

pub(crate) fn section(ui: &mut egui::Ui, title: &str, actions: impl FnOnce(&mut egui::Ui)) {
    let response = ui
        .allocate_ui_with_layout(
            egui::vec2(ui.available_width(), 32.),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.spacing_mut().interact_size.y = theme::COMPACT_CONTROL_HEIGHT;
                ui.label(
                    egui::RichText::new(title)
                        .font(crate::ui::typography::semibold(14.))
                        .color(theme::STRUCTURE_HEADING.color()),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), actions);
            },
        )
        .response;
    ui.painter().hline(
        response.rect.x_range(),
        response.rect.bottom() - 0.5,
        egui::Stroke::new(1., theme::DIVIDER.color()),
    );
    ui.add_space(4.);
}

pub fn show(
    ui: &mut egui::Ui,
    title: &str,
    close_label: &str,
    details: impl FnOnce(&mut egui::Ui),
) -> bool {
    ui.horizontal(|ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let close = button::toolbar_icon(ui, Icon::Close, close_label, close_label, None, true)
                .clicked();
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                if !title.is_empty() {
                    ui.add(egui::Label::new(egui::RichText::new(title).strong()).truncate());
                }
                details(ui);
            });
            close
        })
        .inner
    })
    .inner
}
