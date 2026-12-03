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
    if !theme::is_dark() {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.;
            brand_symbol(ui, (width / 3.).min(28.));
            ui.label(
                egui::RichText::new("PHOXAL")
                    .font(typography::semibold(14.))
                    .color(theme::TEXT.color()),
            );
            if product {
                ui.label(
                    egui::RichText::new("STUDIO")
                        .small()
                        .color(theme::SECONDARY.color()),
                );
            }
        });
        return;
    }
    let id = egui::Id::new("phoxal-wordmark-texture");
    let texture = ui
        .ctx()
        .data_mut(|d| d.get_temp::<egui::TextureHandle>(id))
        .unwrap_or_else(|| {
            let decoded =
                image::load_from_memory(include_bytes!("../../assets/phoxal-wordmark.png"))
                    .expect("embedded Phoxal wordmark")
                    .resize_exact(864, 288, image::imageops::FilterType::Lanczos3)
                    .to_rgba8();
            let image = egui::ColorImage::from_rgba_unmultiplied(
                [decoded.width() as usize, decoded.height() as usize],
                decoded.as_raw(),
            );
            let texture = ui.ctx().load_texture(
                "Phoxal Kinetic wordmark",
                image,
                egui::TextureOptions::LINEAR,
            );
            ui.ctx().data_mut(|d| d.insert_temp(id, texture.clone()));
            texture
        });
    ui.horizontal(|ui| {
        ui.add(egui::Image::new(&texture).fit_to_exact_size(egui::vec2(width, width / 3.)))
            .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Image, true, "Phoxal"));
        if product {
            ui.label(
                egui::RichText::new("STUDIO")
                    .small()
                    .color(theme::SECONDARY.color()),
            );
        }
    });
}

/// Compact product signature, shared by entry and other non-document surfaces.
pub fn brand(ui: &mut egui::Ui) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 10.;
        brand_symbol(ui, 32.);
        ui.label(egui::RichText::new("PHOXAL").font(typography::semibold(21.)));
        ui.label(
            egui::RichText::new("STUDIO")
                .small()
                .color(theme::SECONDARY.color()),
        );
    });
}
pub(crate) fn brand_symbol(ui: &mut egui::Ui, size: f32) {
    let id = egui::Id::new("phoxal-brand-symbol");
    let texture = ui
        .ctx()
        .data_mut(|d| d.get_temp::<egui::TextureHandle>(id))
        .unwrap_or_else(|| {
            let image = image::load_from_memory(include_bytes!("../../assets/phoxal-icon.png"))
                .expect("embedded Phoxal symbol")
                .to_rgba8();
            let texture = ui.ctx().load_texture(
                "Phoxal symbol",
                egui::ColorImage::from_rgba_unmultiplied(
                    [image.width() as usize, image.height() as usize],
                    image.as_raw(),
                ),
                egui::TextureOptions::LINEAR,
            );
            ui.ctx().data_mut(|d| d.insert_temp(id, texture.clone()));
            texture
        });
    ui.add(
        egui::Image::new(&texture)
            .uv(egui::Rect::from_min_max(
                egui::pos2(0.1, 0.1),
                egui::pos2(0.9, 0.9),
            ))
            .fit_to_exact_size(egui::Vec2::splat(size)),
    );
}
