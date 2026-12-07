//! Composable Inspector typography and read-only values. No selection or runtime ownership.
use super::*;

pub fn caption(ui: &mut egui::Ui, label: impl Into<String>) -> egui::Response {
    ui.label(
        egui::RichText::new(label.into())
            .small()
            .color(theme::SECONDARY.color()),
    )
}
pub fn fixed_alignment(ui: &mut egui::Ui, first: crate::source::Pose, second: crate::source::Pose) {
    let gap =
        glam::DVec3::from_array(first.position).distance(glam::DVec3::from_array(second.position));
    let angle = glam::DQuat::from_array(first.rotation)
        .angle_between(glam::DQuat::from_array(second.rotation))
        .abs();
    readout(
        ui,
        "Anchor separation",
        &format!("{:.3}", gap * 1000.),
        "mm",
    )
    .on_hover_text(format!("{gap} m"));
    numeric_readout(ui, "Rotation error", angle, "rad");
}

/// Bounded label/value columns keep long content inside the panel; hover reveals full text.
pub fn readout(ui: &mut egui::Ui, label: &str, value: &str, unit: &str) -> egui::Response {
    styled_readout(ui, label, value, unit, theme::TEXT.color())
}

pub(crate) fn styled_readout(
    ui: &mut egui::Ui,
    label: &str,
    value: &str,
    unit: &str,
    color: egui::Color32,
) -> egui::Response {
    let font = egui::TextStyle::Body.resolve(ui.style());
    let label_width = ui
        .painter()
        .layout_no_wrap(label.into(), font, theme::SECONDARY.color())
        .size()
        .x
        .min(ui.available_width() * 0.45);
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(
            egui::vec2(label_width, ui.text_style_height(&egui::TextStyle::Body)),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.add(
                    egui::Label::new(egui::RichText::new(label).color(theme::SECONDARY.color()))
                        .truncate(),
                )
                .on_hover_text(label)
            },
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if !unit.is_empty() {
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(unit)
                            .small()
                            .color(theme::SECONDARY.color()),
                    )
                    .truncate(),
                )
                .on_hover_text(unit);
            }
            ui.add(egui::Label::new(egui::RichText::new(value).strong().color(color)).truncate())
                .on_hover_text(value)
        })
        .inner
    })
    .inner
}
/// Reported vectors measure formatted text before choosing compact or stacked rows.
/// They stay noneditable at every precision and never touch the domain value.
pub fn vector(ui: &mut egui::Ui, label: &str, unit: &str, values: [f64; 3]) {
    vector_with_format(ui, label, unit, values, property_row::measurement);
}

pub(crate) fn vector_with_format(
    ui: &mut egui::Ui,
    label: &str,
    unit: &str,
    values: [f64; 3],
    format: impl FnMut(f64) -> String,
) {
    let canonical = values;
    let (unit, factor) = crate::ui::quantity::preferred(ui.ctx(), unit, 1.);
    let values = values.map(|v| v / factor);
    let unit = crate::ui::quantity::symbol(unit);
    caption(
        ui,
        if unit.is_empty() {
            label.into()
        } else {
            format!("{label} ({unit})")
        },
    );
    let text = values.map(format);
    let font = egui::TextStyle::Body.resolve(ui.style());
    let width = |text: &str| {
        ui.painter()
            .layout_no_wrap(text.into(), font.clone(), theme::TEXT.color())
            .size()
            .x
    };
    let column_width = text
        .iter()
        .map(|text| width(text) + width("X") + ui.spacing().item_spacing.x + 8.)
        .fold(0., f32::max);
    let axis = |ui: &mut egui::Ui, i: usize| {
        let axis = ["X", "Y", "Z"][i];
        let response = readout(ui, axis, &text[i], "");
        response.context_menu(|ui| {
            if ui.button("Copy displayed value").clicked() {
                ui.ctx().copy_text(values[i].to_string());
                ui.close();
            }
            if ui.button("Copy exact SI value").clicked() {
                ui.ctx().copy_text(canonical[i].to_string());
                ui.close();
            }
        });
        ui_numeric_label(ui, &response, &format!("{label} {axis}"), values[i]);
    };
    let gap = ui.spacing().item_spacing.x.max(theme::SECTION_GAP);
    if ui.available_width() >= column_width * 3. + gap * 2. {
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            ui.columns(3, |columns| {
                for (i, column) in columns.iter_mut().enumerate() {
                    axis(column, i);
                }
            });
        });
    } else {
        for i in 0..3 {
            axis(ui, i);
        }
    }
}

fn ui_numeric_label(ui: &egui::Ui, response: &egui::Response, label: &str, value: f64) {
    ui.ctx().accesskit_node_builder(response.id, |node| {
        node.set_role(egui::accesskit::Role::Label);
        node.set_label(label);
        node.set_numeric_value(value);
    });
}

pub fn numeric_readout(ui: &mut egui::Ui, label: &str, value: f64, unit: &str) {
    let (display_unit, factor) = crate::ui::quantity::preferred(ui.ctx(), unit, 1.);
    let shown = value / factor;
    let response = readout(
        ui,
        label,
        &property_row::measurement(shown),
        crate::ui::quantity::symbol(display_unit),
    );
    response
        .clone()
        .on_hover_text(format!("Canonical value: {value} {unit}"));
    response.context_menu(|ui| {
        if ui.button("Copy displayed value").clicked() {
            ui.ctx().copy_text(shown.to_string());
            ui.close();
        }
        if ui.button("Copy exact SI value").clicked() {
            ui.ctx().copy_text(value.to_string());
            ui.close();
        }
    });
}
