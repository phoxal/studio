//! Selectable plain compiler output with restrained diagnostic colors, never terminal escapes.
use super::*;

/// An expandable diagnostic inside a scrolling task or report.
pub(crate) fn disclosure(ui: &mut egui::Ui, title: &str, output: &str) {
    let response = ui.collapsing(title, |ui| {
        if ui.button("Copy diagnostic").clicked() {
            ui.ctx().copy_text(output.into());
        }
        show(ui, output);
    });
    if response.header_response.clicked() && super::dialog::is_native(ui.ctx()) {
        super::dialog::refit(ui.ctx());
    }
}

pub fn show(ui: &mut egui::Ui, output: &str) {
    let font = egui::FontId::monospace(13.);
    let mut text = egui::text::LayoutJob::default();
    for line in output.split_inclusive('\n') {
        let trimmed = line.trim_start();
        let color = if trimmed.starts_with("error") || trimmed.starts_with('^') {
            theme::ERROR.color()
        } else if trimmed.starts_with("warning") {
            theme::WARNING.color()
        } else if trimmed.starts_with("-->")
            || trimmed.starts_with("::: ")
            || trimmed.starts_with("note:")
            || trimmed.starts_with("help:")
        {
            theme::ACCENT.color()
        } else if trimmed.starts_with("Checking ")
            || trimmed.starts_with("Compiling ")
            || trimmed.starts_with("Finished ")
        {
            theme::SECONDARY.color()
        } else {
            theme::TEXT.color()
        };
        text.append(
            line,
            0.,
            egui::TextFormat {
                font_id: font.clone(),
                color,
                ..Default::default()
            },
        );
    }
    ui.add(egui::Label::new(text).selectable(true).wrap());
}
