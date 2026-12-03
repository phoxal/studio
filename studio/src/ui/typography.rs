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
    fonts
        .families
        .get_mut(&FontFamily::Proportional)
        .unwrap()
        .insert(0, "Inter".into());
    let mut heading = vec!["Inter Semibold".into()];
    heading.extend(fonts.families[&FontFamily::Proportional].clone());
    fonts
        .families
        .insert(FontFamily::Name("Inter Semibold".into()), heading);
    ctx.set_fonts(fonts);
}
