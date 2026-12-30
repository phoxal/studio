use bevy_egui::egui::{self, FontData, FontDefinitions, FontFamily, FontId};
/// Shared page hierarchy, independent of the workspace using it.
pub const PAGE_TITLE: f32 = 30.;
pub const ITEM_TITLE: f32 = 14.;
pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("Inter Semibold".into()))
}
pub fn install(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    fonts.font_data.insert(
        "Inter".into(),
        FontData::from_static(include_bytes!("../../assets/Inter-Regular.ttf")).into(),
    );
    fonts.font_data.insert(
        "Inter Semibold".into(),
        FontData::from_static(include_bytes!("../../assets/Inter-SemiBold.ttf")).into(),
    );
    let labels = fonts.families.get_mut(&FontFamily::Proportional).unwrap();
    labels.insert(0, "Inter".into());
    // egui ships Hack for readouts. Use it last for symbols that the
    // proportional faces lack, including arrows and inverse seconds.
    labels.push("Hack".into());
    let mut heading = vec!["Inter Semibold".into()];
    heading.extend_from_slice(labels);
    fonts
        .families
        .insert(FontFamily::Name("Inter Semibold".into()), heading);
    ctx.set_fonts(fonts);
}

#[test]
fn studio_symbols_survive_in_headings_labels_and_readouts() {
    let ctx = egui::Context::default();
    install(&ctx);
    ctx.run_ui(egui::RawInput::default(), |ui| {
        ui.fonts_mut(|fonts| {
            for family in [
                FontFamily::Proportional,
                semibold(14.).family,
                FontFamily::Monospace,
            ] {
                let mut font = fonts.fonts.font(&family);
                let supported = font.characters();
                for ch in "·…’°↔²×›→“”±−⁻¹–Δ³µπé⌘★↑↓≈".chars()
                {
                    assert!(supported.contains_key(&ch), "{family:?} lacks {ch}");
                }
            }
        });
    })
    .drop_without_applying_deltas();
}
