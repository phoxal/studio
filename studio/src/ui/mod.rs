//! Shared graphite/teal visual grammar. Document owners retain editable drafts.
pub mod annotations;
pub(crate) mod controller;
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
        d.insert_temp(egui::Id::new("display-mass-unit"), preferences.mass_unit);
        d.insert_temp(egui::Id::new("display-decimals"), preferences.decimals);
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
    let texture = brand_texture(
        ui.ctx(),
        "Phoxal symbol",
        include_bytes!("../../assets/phoxal-icon.png"),
    );
    ui.add(
        egui::Image::new(&texture)
            .uv(egui::Rect::from_min_max(
                egui::pos2(0.1, 0.1),
                egui::pos2(0.9, 0.9),
            ))
            .fit_to_exact_size(egui::Vec2::splat(size)),
    );
}

pub(crate) fn startup(ctx: &egui::Context) {
    egui::CentralPanel::default()
        .frame(egui::Frame::NONE.fill(theme::CHROME.color()))
        .show(
            &mut egui::Ui::new(
                ctx.clone(),
                egui::Id::new("startup"),
                egui::UiBuilder::new()
                    .layer_id(egui::LayerId::background())
                    .max_rect(ctx.viewport_rect()),
            ),
            |ui| {
                let card =
                    egui::Rect::from_center_size(ui.max_rect().center(), egui::vec2(260., 118.));
                ui.scope_builder(
                    egui::UiBuilder::new()
                        .max_rect(card)
                        .layout(egui::Layout::top_down(egui::Align::Center)),
                    |ui| {
                        let (logo, tint) = wordmark(ui.ctx());
                        ui.add(
                            egui::Image::new(&logo)
                                .max_width(210.)
                                .tint(tint)
                                .alt_text("Phoxal"),
                        );
                        ui.label(egui::RichText::new("STUDIO").font(typography::semibold(14.)));
                        ui.add_space(12.);
                        ui.spinner();
                        ui.weak("Starting Studio…");
                    },
                );
            },
        );
}

pub(crate) fn wordmark(ctx: &egui::Context) -> (egui::TextureHandle, egui::Color32) {
    let texture = brand_texture(
        ctx,
        "Phoxal wordmark",
        include_bytes!("../../assets/phoxal-wordmark-transparent.png"),
    );
    let tint = if theme::is_dark() {
        egui::Color32::WHITE
    } else {
        egui::Color32::from_gray(76)
    };
    (texture, tint)
}

fn brand_texture(ctx: &egui::Context, name: &str, bytes: &[u8]) -> egui::TextureHandle {
    let id = egui::Id::new(name);
    ctx.data(|d| d.get_temp::<egui::TextureHandle>(id))
        .unwrap_or_else(|| {
            let image = image::load_from_memory(bytes)
                .expect("embedded Phoxal branding")
                .to_rgba8();
            let texture = ctx.load_texture(
                name,
                egui::ColorImage::from_rgba_unmultiplied(
                    [image.width() as usize, image.height() as usize],
                    image.as_raw(),
                ),
                egui::TextureOptions::LINEAR,
            );
            ctx.data_mut(|d| d.insert_temp(id, texture.clone()));
            texture
        })
}
