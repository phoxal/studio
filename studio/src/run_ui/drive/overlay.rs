//! The manual simulation panels live in the canvas. Use stable IDs and fixed
//! footprints so the first press survives changes to the run state and camera.
use super::{egui, widgets};
use crate::ui::{annotations, icons};

const INSET: f32 = 14.;
pub(super) const WIDTH: f32 = 268.;
const TOP: f32 = 46.;

pub(super) struct Panel {
    pub rect: egui::Rect,
    pub folded: bool,
    key: egui::Id,
    collapsible: bool,
}

impl Panel {
    pub fn drive(ui: &egui::Ui, key: egui::Id, canvas: egui::Rect, extra: f32) -> Option<Self> {
        let mut space = canvas.shrink(INSET);
        // Keep the bottom navigation available with an attached inspector.
        if space.width() < 2. * WIDTH + 244. {
            space.max.y -= 48.;
        }
        Self::new(ui, key, space, extra, true)
    }

    pub fn camera(ui: &egui::Ui, key: egui::Id, canvas: egui::Rect, bottom: f32) -> Option<Self> {
        let mut space = canvas.shrink(INSET);
        space.max.y = bottom - INSET;
        if space.width() < WIDTH + 130. {
            space.max.x -= 112.;
        }
        let preview = (space.height() - TOP).clamp(96., 168.);
        Self::new(ui, key, space, preview, false)
    }

    fn new(
        ui: &egui::Ui,
        key: egui::Id,
        space: egui::Rect,
        extra: f32,
        bottom: bool,
    ) -> Option<Self> {
        if space.height() < TOP || space.width() < 214. {
            return None;
        }
        let collapsible = extra > 0. && space.height() >= TOP + extra;
        let folded = !collapsible || ui.data(|d| d.get_temp(key).unwrap_or(false));
        let size = egui::vec2(
            space.width().min(WIDTH),
            TOP + if folded { 0. } else { extra },
        );
        let origin = if bottom {
            space.left_bottom() - egui::vec2(0., size.y)
        } else {
            space.left_top()
        };
        let rect = egui::Rect::from_min_size(origin, size);
        Some(Self {
            rect,
            folded,
            key,
            collapsible,
        })
    }

    pub fn show(
        &self,
        parent: &mut egui::Ui,
        name: &str,
        title: impl FnOnce(&mut egui::Ui),
    ) -> egui::Ui {
        let rect = self.rect;
        let mut child = parent.new_child(
            egui::UiBuilder::new()
                .id(self.key)
                .max_rect(rect.shrink2(egui::vec2(10., 8.)))
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        let ui = &mut child;
        ui.spacing_mut().item_spacing = egui::vec2(5., 5.);
        ui.interact(
            rect,
            self.key.with("background"),
            egui::Sense::click_and_drag(),
        );
        ui.painter().add(
            widgets::surface::Surface::Viewport
                .frame()
                .inner_margin(0.)
                .paint(rect),
        );
        ui.set_clip_rect(ui.clip_rect().intersect(rect));
        annotations::protect(ui.ctx(), rect);
        ui.horizontal(|ui| {
            let width = ui.available_width() - if self.collapsible { 34. } else { 0. };
            ui.allocate_ui_with_layout(
                egui::vec2(width, 30.),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.set_min_size(egui::vec2(width, 30.));
                    title(ui);
                },
            );
            if !self.collapsible {
                return;
            }
            let label = format!("{} {name}", if self.folded { "Show" } else { "Hide" });
            if widgets::button::toolbar_glyph(
                ui,
                &label,
                &label,
                None,
                true,
                egui::Vec2::splat(28.),
                |p, c, color| {
                    if self.folded {
                        icons::paint(p, c, icons::Icon::Plus, color);
                    } else {
                        p.hline(c.x - 5. ..=c.x + 5., c.y, egui::Stroke::new(1.7, color));
                    }
                },
            )
            .clicked()
            {
                ui.data_mut(|d| d.insert_temp(self.key, !self.folded));
            }
        });
        child
    }

    pub fn unfold(&self, ui: &egui::Ui) {
        ui.data_mut(|d| d.insert_temp(self.key, false));
    }

    pub fn blocks(&self, ui: &egui::Ui) -> bool {
        ui.input(|i| {
            i.pointer
                .interact_pos()
                .is_some_and(|p| self.rect.contains(p))
        })
    }
}
