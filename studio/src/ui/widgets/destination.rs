//! Destination previews keep package creation clear without exposing extra setup steps.
use super::*;
pub fn show(ui: &mut egui::Ui, path: &std::path::Path, relative_to: &std::path::Path) {
    surface::Surface::Inset.show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        let display = path.strip_prefix(relative_to).unwrap_or(path).display();
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(egui::vec2(18., 20.), egui::Sense::hover());
            icons::paint(
                ui.painter(),
                rect.center(),
                Icon::Folder,
                theme::ACCENT.color(),
            );
            ui.add(egui::Label::new(display.to_string()).truncate())
                .on_hover_text(path.display().to_string());
        });
    });
}
