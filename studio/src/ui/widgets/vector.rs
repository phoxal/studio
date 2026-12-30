//! Adaptive spatial groups compose the same exact-entry and scrub field as scalars.
use super::*;
pub use numeric::Edit;
const COMPONENT_WIDTH: f32 = 78.;
const COMPONENT_GAP: f32 = 6.;
pub fn edit_with_spec(
    ui: &mut egui::Ui,
    id: egui::Id,
    label: &str,
    values: &mut [String],
    spec: &numeric::Spec<'_>,
) -> Edit {
    let axes = if values.len() == 1 {
        Vec::new()
    } else {
        (0..values.len())
            .map(|index| {
                (
                    ["X", "Y", "Z", "W"][index.min(3)],
                    theme::AXES[index.min(2)],
                )
            })
            .collect()
    };
    let edit = edit_components(ui, id, label, values, spec, &axes);
    // Name the axis alongside the correction, including when the fields
    // wrap into a column or focus has moved away from the invalid value.
    if !edit.cancel
        && let Some((axis, reason)) = axes
            .iter()
            .zip(values)
            .find_map(|((axis, _), value)| spec.parse(value).err().map(|message| (axis, message)))
    {
        let group = label.strip_suffix(" XYZ").unwrap_or(label);
        ui.colored_label(theme::ERROR.color(), format!("{group} {axis} · {reason}"));
    }
    edit
}
/// Nonspatial groups supply their own neutral component labels, such as R/G/B/A.
pub fn edit_components(
    ui: &mut egui::Ui,
    id: egui::Id,
    label: &str,
    values: &mut [String],
    spec: &numeric::Spec<'_>,
    components: &[(&str, egui::Color32)],
) -> Edit {
    let mut edit = Edit::default();
    let count = values.len();
    let gap = count.saturating_sub(1) as f32 * COMPONENT_GAP;
    let horizontal = count > 1 && ui.available_width() >= count as f32 * COMPONENT_WIDTH + gap;
    let width = if horizontal {
        (ui.available_width() - gap) / count as f32
    } else {
        ui.available_width()
    };
    let mut fields = |ui: &mut egui::Ui| {
        for (index, text) in values.iter_mut().enumerate() {
            let axis = components.get(index).copied();
            let name = [label, axis.map_or("", |axis| axis.0), spec.unit]
                .into_iter()
                .filter(|part| !part.is_empty())
                .collect::<Vec<_>>()
                .join(" ");
            let field_id = if index == 0 { id } else { id.with(index) };
            edit.merge(numeric::show(ui, field_id, &name, axis, text, spec, width));
        }
    };
    if horizontal {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = COMPONENT_GAP;
            fields(ui);
        });
    } else {
        fields(ui);
    }
    edit
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn spatial_fields_adapt_without_clipping_or_changing_exact_values() {
        for width in [194., 250., 334.] {
            let ctx = egui::Context::default();
            crate::ui::install(&ctx);
            let id = egui::Id::new("adaptive-vector");
            let mut values = ["0.12345678901234567".to_owned(), "0".into(), "-9.81".into()];
            let original = values.clone();
            ctx.run_ui(
                egui::RawInput {
                    focused: true,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(width + 16., 300.),
                    )),
                    ..Default::default()
                },
                |ui| {
                    ui.set_width(width);
                    let left = ui.cursor().left();
                    edit_with_spec(
                        ui,
                        id,
                        "Gravity",
                        &mut values,
                        &numeric::Spec::new("m/s²", 0.1),
                    );
                    for index in 0..3usize {
                        let response = ui
                            .ctx()
                            .read_response(if index == 0 { id } else { id.with(index) })
                            .unwrap();
                        assert!(
                            response.rect.left() >= left
                                && response.rect.right() <= left + width + 0.1,
                            "{width}: {:?}",
                            response.rect
                        );
                    }
                },
            )
            .drop_without_applying_deltas();
            assert_eq!(values, original);
            let first = ctx.read_response(id).unwrap().rect;
            let last = ctx.read_response(id.with(2usize)).unwrap().rect;
            if width < 246. {
                assert!(last.top() > first.bottom());
            } else {
                assert!((last.top() - first.top()).abs() < 0.1);
            }
        }
    }
}
