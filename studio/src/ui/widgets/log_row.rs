//! Compact, keyboard-accessible disclosure rows for diagnostic streams.
use super::*;

pub struct LogRow<'a> {
    pub message: &'a str,
    pub color: egui::Color32,
    pub icon: Option<Icon>,
    pub occurrences: usize,
    pub expanded: bool,
}
impl LogRow<'_> {
    pub fn show(self, ui: &mut egui::Ui) -> egui::Response {
        let background = ui.painter().add(egui::Shape::Noop);
        let glyph = ui.next_auto_id().with("severity");
        let mut atoms = egui::Atoms::default();
        if self.icon.is_some() {
            atoms.push_right(egui::Atom::custom(glyph, egui::vec2(20., 20.)));
        }
        atoms.push_right(
            egui::RichText::new(self.message)
                .monospace()
                .color(self.color),
        );
        atoms.push_right(egui::Atom::grow());
        if self.occurrences > 1 {
            atoms.push_right(
                egui::RichText::new(format!("×{}", self.occurrences))
                    .small()
                    .color(theme::SECONDARY.color()),
            );
        }
        let button = egui::Button::new(atoms)
            .frame(false)
            .gap(8.)
            .min_size(egui::vec2(ui.available_width(), 24.))
            .wrap()
            .atom_ui(ui);
        let response = button.response.clone();
        if self.expanded || response.hovered() {
            ui.painter().set(
                background,
                egui::Shape::rect_filled(
                    response.rect,
                    3,
                    if response.hovered() {
                        theme::HOVER.color()
                    } else {
                        theme::RAISED.color()
                    },
                ),
            );
        }
        if let (Some(icon), Some(rect)) = (self.icon, button.rect(glyph)) {
            icons::paint(ui.painter(), rect.center(), icon, self.color);
        }
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), self.message)
        });
        ui.ctx()
            .accesskit_node_builder(response.id, |node| node.set_expanded(self.expanded));
        theme::focus(ui, &response);
        response.on_hover_text(if self.expanded {
            "Hide message details"
        } else {
            "Show message details · click or press Enter"
        })
    }
}
