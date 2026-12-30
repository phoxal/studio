use crate::ui::{theme, widgets};
use bevy_egui::egui;

pub(crate) fn status(
    ui: &mut egui::Ui,
    heading: &str,
    subject: Option<&str>,
    detail: &str,
    title_size: f32,
) {
    ui.horizontal_wrapped(|ui| {
        ui.add(egui::Spinner::new().size(16.).color(theme::ACCENT.color()));
        ui.label(egui::RichText::new(heading).strong().size(title_size));
    });
    if let Some(subject) = subject {
        ui.add(egui::Label::new(subject).truncate())
            .on_hover_text(subject);
    }
    ui.label(egui::RichText::new(detail).weak());
}

pub(crate) fn viewport(
    ui: &egui::Ui,
    (viewport, anchor): (egui::Rect, egui::Align2),
    id: &'static str,
    heading: &str,
    subject: Option<&str>,
    detail: &str,
    cancel: Option<&str>,
) -> bool {
    if viewport.width() < 80. || viewport.height() < 80. {
        return false;
    }
    let bounds = viewport.shrink(8.);
    egui::Area::new(egui::Id::new(id))
        .order(egui::Order::Middle)
        .fixed_pos(anchor.pos_in_rect(&bounds))
        .pivot(anchor)
        .constrain_to(bounds)
        .enabled(ui.is_enabled())
        .show(ui.ctx(), |ui| {
            widgets::surface::Surface::Viewport
                .frame()
                .inner_margin(24.)
                .show(ui, |ui| {
                    ui.set_width((bounds.width() - 50.).min(320.));
                    ui.spacing_mut().item_spacing.y = 10.;
                    status(ui, heading, subject, detail, 17.);
                    if let Some(label) = cancel {
                        ui.add_space(4.);
                        return widgets::action(ui, label, widgets::Action::Ordinary, true)
                            .clicked();
                    }
                    false
                })
                .inner
        })
        .inner
}
