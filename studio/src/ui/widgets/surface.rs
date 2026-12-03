//! Shared surface recipes. Compose these around content; do not copy frames into panels.
use super::*;

#[derive(Clone, Copy)]
pub enum Surface {
    /// Unframed application background.
    Canvas,
    /// Bounded content group, shared by welcome, task and setup surfaces.
    Card,
    Chrome,
    Structure,
    Properties,
    Analysis,
    Console,
    /// A viewport palette or other transient control surface.
    Floating,
    /// A single translucent surface over the model, without a nested inner frame.
    Viewport,
    /// Dismissible viewport introduction, with a separately blurred live backdrop.
    Frosted,
    /// Requested input, visually separate from reported values.
    Inset,
}
impl Surface {
    pub fn frame(self) -> egui::Frame {
        match self {
            Self::Card => egui::Frame::new()
                .fill(theme::SURFACE.color())
                .stroke(egui::Stroke::new(1., theme::DIVIDER.color()))
                .corner_radius(theme::CARD_RADIUS)
                .inner_margin(20.),
            Self::Canvas => egui::Frame::NONE.fill(theme::CANVAS.color()),
            Self::Chrome => egui::Frame::NONE.fill(theme::CHROME.color()),
            Self::Structure => egui::Frame::NONE.fill(theme::STRUCTURE.color()),
            Self::Properties => egui::Frame::NONE.fill(theme::PROPERTIES.color()),
            Self::Analysis => egui::Frame::NONE.fill(theme::ANALYSIS.color()),
            Self::Console => egui::Frame::NONE.fill(theme::CONSOLE.color()),
            Self::Inset => egui::Frame::new()
                .fill(theme::INPUT.color())
                .corner_radius(theme::BUTTON_RADIUS)
                .inner_margin(10.),
            Self::Frosted => egui::Frame::new()
                .fill(theme::VIEWPORT_SURFACE.color())
                .stroke(egui::Stroke::new(
                    1.,
                    theme::BORDER.color().gamma_multiply(0.5),
                ))
                .corner_radius(theme::CARD_RADIUS)
                .inner_margin(24.)
                .shadow(egui::epaint::Shadow {
                    offset: [0, 8],
                    blur: 32,
                    spread: 0,
                    color: egui::Color32::from_black_alpha(56),
                }),
            Self::Viewport => egui::Frame::new()
                .fill(theme::VIEWPORT_SURFACE.color())
                .stroke(egui::Stroke::new(1., theme::VIEWPORT_EDGE.color()))
                .corner_radius(12)
                .inner_margin(4.)
                .shadow(egui::epaint::Shadow {
                    offset: [0, 5],
                    blur: 20,
                    spread: 0,
                    color: egui::Color32::from_black_alpha(70),
                }),
            Self::Floating => egui::Frame::new()
                .fill(theme::VIEWPORT_SURFACE.color())
                .stroke(egui::Stroke::new(1., theme::VIEWPORT_EDGE.color()))
                .corner_radius(8)
                .inner_margin(6.)
                .shadow(egui::epaint::Shadow {
                    offset: [0, 4],
                    blur: 18,
                    spread: 0,
                    color: egui::Color32::from_black_alpha(100),
                }),
        }
    }
    pub fn show<R>(
        self,
        ui: &mut egui::Ui,
        contents: impl FnOnce(&mut egui::Ui) -> R,
    ) -> egui::InnerResponse<R> {
        self.frame().show(ui, contents)
    }

    pub fn show_full<R>(
        self,
        ui: &mut egui::Ui,
        contents: impl FnOnce(&mut egui::Ui) -> R,
    ) -> egui::InnerResponse<R> {
        self.show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            contents(ui)
        })
    }
}

/// The background is painted once; child content adds spacing, never a second surface.
pub fn viewport<R>(
    ui: &mut egui::Ui,
    padding: f32,
    contents: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::InnerResponse<R> {
    Surface::Viewport
        .frame()
        .show(ui, |ui| viewport_body(ui, padding, contents).inner)
}
pub fn viewport_body<R>(
    ui: &mut egui::Ui,
    padding: f32,
    contents: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::InnerResponse<R> {
    egui::Frame::NONE.inner_margin(padding).show(ui, contents)
}

/// Restrained application backdrop. This is UI chrome, independent of any physical world.
pub fn backdrop(ui: &egui::Ui, rect: egui::Rect) {
    ui.painter().rect_filled(rect, 0., theme::CANVAS.color());
}
