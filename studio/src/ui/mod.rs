//! Shared graphite/teal visual grammar. Document owners retain editable drafts.
pub mod annotations;
pub mod frosted;
pub(crate) mod host_target;
pub mod icons;
pub(crate) mod material;
pub mod modal;
pub mod object_summary;
pub mod panels;
pub mod quantity;
pub mod theme;
pub mod typography;
pub mod widgets;
use bevy_egui::egui;
/// Pointer-event modifiers survive a modifier release later in the same native frame.
pub fn click_modifiers(ctx: &egui::Context, response: &egui::Response) -> egui::Modifiers {
    ctx.input(|i| {
        i.events
            .iter()
            .rev()
            .find_map(|event| match event {
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers,
                } if response.rect.contains(*pos) => Some(*modifiers),
                _ => None,
            })
            .unwrap_or(i.modifiers)
    })
}
pub fn install(ctx: &egui::Context) {
    let key = egui::Id::new("workbench-presentation");
    if !ctx.data(|d| d.get_temp::<bool>(key)).unwrap_or(false) {
        // Test other interface zoom levels before enabling interface zoom again.
        ctx.options_mut(|options| options.zoom_with_keyboard = false);
        typography::install(ctx);
        theme::install(ctx);
        ctx.data_mut(|d| d.insert_temp(key, true));
    }
}
pub fn measurements(ctx: &egui::Context, editor: &crate::app::Editor) {
    let preferences = &editor.preferences;
    ctx.data_mut(|d| {
        d.insert_temp(
            egui::Id::new("display-angle-unit"),
            preferences.angle_unit.clone(),
        );
        d.insert_temp(
            egui::Id::new("display-length-unit"),
            editor.length_unit().to_owned(),
        );
        d.insert_temp(egui::Id::new("display-decimals"), preferences.decimals);
    });
}
/// Compact Studio identity for the current appearance.
pub fn identity(ui: &mut egui::Ui, width: f32, product: bool) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.;
        wordmark(ui, width);
        if product {
            ui.label(
                egui::RichText::new("STUDIO")
                    .small()
                    .color(theme::SECONDARY.color()),
            );
        }
    });
}

pub(crate) fn startup(ctx: &egui::Context) {
    let mut root = egui::Ui::new(
        ctx.clone(),
        egui::Id::new("startup"),
        egui::UiBuilder::new()
            .layer_id(egui::LayerId::background())
            .max_rect(ctx.viewport_rect()),
    );
    egui::CentralPanel::default()
        .frame(egui::Frame::NONE.fill(theme::CHROME.color()))
        .show(&mut root, |ui| {
            let size = egui::vec2(260., 118.);
            let card = egui::Rect::from_center_size(ui.max_rect().center(), size);
            ui.scope_builder(
                egui::UiBuilder::new()
                    .max_rect(card)
                    .layout(egui::Layout::top_down(egui::Align::Center)),
                |ui| {
                    wordmark(ui, 210.);
                    ui.label(egui::RichText::new("STUDIO").font(typography::semibold(14.)));
                    ui.add_space(12.);
                    ui.spinner();
                    ui.weak("Starting Studio…");
                },
            );
        });
}

/// Compact product signature, shared by entry and other non-document surfaces.
pub fn brand(ui: &mut egui::Ui) {
    identity(ui, 110., true);
}

fn wordmark(ui: &mut egui::Ui, width: f32) {
    let id = egui::Id::new(("phoxal-wordmark", theme::is_dark()));
    let texture = ui
        .ctx()
        .data_mut(|d| d.get_temp::<egui::TextureHandle>(id))
        .unwrap_or_else(|| {
            use std::sync::OnceLock;
            static ARTWORK: OnceLock<image::RgbImage> = OnceLock::new();
            let artwork = ARTWORK.get_or_init(|| {
                image::load_from_memory(include_bytes!("../../assets/phoxal-wordmark.png"))
                    .expect("embedded Phoxal Kinetic wordmark")
                    .crop_imm(100, 150, 1972, 386)
                    .resize_exact(986, 193, image::imageops::FilterType::Lanczos3)
                    .to_rgb8()
            });
            let ink = theme::TEXT.color();
            let pixels = artwork
                .pixels()
                .map(|pixel| wordmark_pixel(pixel.0, ink))
                .collect();
            let texture = ui.ctx().load_texture(
                "Phoxal Kinetic wordmark",
                egui::ColorImage::new(
                    [artwork.width() as usize, artwork.height() as usize],
                    pixels,
                ),
                egui::TextureOptions::LINEAR,
            );
            ui.ctx().data_mut(|d| d.insert_temp(id, texture.clone()));
            texture
        });
    let height = width * texture.size_vec2().y / texture.size_vec2().x;
    ui.add(egui::Image::new(&texture).fit_to_exact_size(egui::vec2(width, height)))
        .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Image, true, "Phoxal"));
}

fn wordmark_pixel([red, green, _]: [u8; 3], ink: egui::Color32) -> egui::Color32 {
    // The website master has a graphite matte. Recover coverage using its green channel,
    // which has high contrast against both the letters and the teal link.
    let coverage = f32::from(green.saturating_sub(33));
    let teal = f32::from(green.saturating_sub(red)) > coverage * 0.45;
    let (ink, range) = if teal {
        (egui::Color32::from_rgb(28, 201, 185), 168.)
    } else {
        (ink, 207.)
    };
    let alpha = (255. * (coverage / range).min(1.)).round() as u8;
    egui::Color32::from_rgba_unmultiplied(ink.r(), ink.g(), ink.b(), alpha)
}

#[cfg(test)]
mod brand_tests {
    use super::*;

    #[test]
    fn wordmark_keeps_the_matte_transparent_in_both_appearances() {
        for ink in [egui::Color32::WHITE, egui::Color32::BLACK] {
            assert_eq!(
                wordmark_pixel([19, 28, 31], ink),
                egui::Color32::TRANSPARENT
            );
            assert_eq!(wordmark_pixel([235, 240, 240], ink), ink);
            let link = wordmark_pixel([24, 201, 188], ink);
            assert_eq!(link, egui::Color32::from_rgb(28, 201, 185));
            assert!((0..255).contains(&wordmark_pixel([110, 117, 120], ink).a()));
        }
    }
}
