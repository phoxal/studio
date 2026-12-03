use super::*;

/// Configured compact display precision. Editing and copying retain canonical values.
pub fn display_number(ui: &egui::Ui, value: f64) -> String {
    let decimals = ui
        .ctx()
        .data(|d| d.get_temp::<usize>(egui::Id::new("display-decimals")))
        .unwrap_or(2)
        .min(8);
    compact_number(value, decimals)
}
/// Presentation only. The exact value is used when editing or copying.
fn compact_number(value: f64, decimals: usize) -> String {
    if value == 0. {
        return format!("{:.decimals$}", 0.);
    }
    if value.abs() < 10_f64.powi(-(decimals as i32)) || value.abs() >= 1e9 {
        return format!("{value:.3e}");
    }
    format!("{value:.decimals$}")
}
pub fn measurement(value: f64) -> String {
    if value == 0. {
        return "0".into();
    }
    let magnitude = value.abs();
    if !(0.001..1e6).contains(&magnitude) {
        return format!("{value:.3e}");
    }
    let decimals = (3. - magnitude.log10().floor()).clamp(0., 6.) as usize;
    let mut text = format!("{value:.decimals$}");
    if text.contains('.') {
        while text.ends_with('0') {
            text.pop();
        }
        if text.ends_with('.') {
            text.pop();
        }
    }
    text
}
