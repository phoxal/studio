//! One sRGB preview and exact channel editor for Solid and capability appearance.
use super::*;

#[derive(Clone, Default)]
struct HexField {
    source: String,
    baseline: Option<[String; 3]>,
}

pub(crate) fn parse_hex(input: &str) -> Option<[u8; 3]> {
    let input = input.trim();
    let input = input.strip_prefix('#').unwrap_or(input);
    if input.len() != 6 || !input.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    Some(std::array::from_fn(|i| {
        u8::from_str_radix(&input[2 * i..2 * i + 2], 16).expect("validated hexadecimal")
    }))
}

fn format_hex(bytes: [u8; 3]) -> String {
    let [red, green, blue] = bytes;
    format!("#{red:02X}{green:02X}{blue:02X}")
}

fn channel_byte(text: &str, fallback: f64, spec: &numeric::Spec<'_>) -> u8 {
    (spec.parse(text).unwrap_or(fallback).clamp(0., 1.) * 255.).round() as u8
}

pub(crate) fn edit<const N: usize>(
    ui: &mut egui::Ui,
    id: egui::Id,
    label: &str,
    values: &mut [String; N],
    fallback: &[f64; N],
    spec: &numeric::Spec<'_>,
    hex_draft: &mut Option<String>,
) -> numeric::Edit {
    assert!(N == 3 || N == 4);
    let bytes = std::array::from_fn::<_, 4, _>(|i| {
        if i < N {
            channel_byte(&values[i], fallback[i], spec)
        } else {
            255
        }
    });
    let color = egui::Color32::from_rgba_unmultiplied(bytes[0], bytes[1], bytes[2], bytes[3]);
    let hex = format_hex([bytes[0], bytes[1], bytes[2]]);
    let key = id.with("hex");
    let focus_key = key.with("focus");
    let mut field = ui
        .data_mut(|data| data.remove_temp::<HexField>(focus_key))
        .unwrap_or_default();
    let mut text = hex_draft
        .take()
        .filter(|text| field.source == hex || parse_hex(text).is_none())
        .unwrap_or_else(|| hex.clone());
    let mut next = None;
    ui.horizontal_wrapped(|ui| {
        ui.label(label);
        let response = ui.add(egui::Button::new("").min_size(egui::vec2(40., 28.)));
        egui::color_picker::show_color_at(ui.painter(), color, response.rect.shrink(4.));
        response.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::WidgetType::Button,
                ui.is_enabled(),
                format!("Choose {label}"),
            )
        });
        let response = response.on_hover_text("Choose an sRGB color preset");
        theme::focus(ui, &response);
        submenu::popup(&response, |ui| {
            for (name, rgb) in [
                ("White", [255, 255, 255]),
                ("Slate", [100, 116, 139]),
                ("Graphite", [44, 50, 60]),
                ("Teal", [45, 162, 147]),
                ("Blue", [79, 126, 208]),
                ("Orange", [230, 146, 64]),
                ("Red", [208, 85, 79]),
            ] {
                ui.horizontal(|ui| {
                    let (rect, _) =
                        ui.allocate_exact_size(egui::vec2(22., 20.), egui::Sense::hover());
                    ui.painter().rect_filled(
                        rect,
                        3.,
                        egui::Color32::from_rgb(rgb[0], rgb[1], rgb[2]),
                    );
                    if ui.button(name).clicked() {
                        next = Some(rgb);
                        ui.close();
                    }
                });
            }
        });
        if action(ui, "Copy hex", Action::Ordinary, true).clicked() {
            ui.ctx().copy_text(hex.clone());
        }
    });
    if ui.memory(|memory| memory.has_focus(key)) {
        let pasted = ui.input_mut(|input| {
            let mut color = None;
            input.events.retain(|event| {
                if let egui::Event::Paste(text) = event
                    && let Some(rgb) = parse_hex(text)
                {
                    color = Some(rgb);
                    false
                } else {
                    true
                }
            });
            color
        });
        if let Some(rgb) = pasted {
            next = Some(rgb);
            text = format_hex(rgb);
        }
    }
    let response = text_field::labeled_with(ui, "sRGB hex", &mut text, |edit| edit.id(key));
    ui.ctx().accesskit_node_builder(response.id, |node| {
        node.set_description("Enter six hexadecimal digits. Escape restores the previous color.");
    });
    if response.gained_focus() || (response.has_focus() && field.baseline.is_none()) {
        field.baseline = Some(std::array::from_fn(|i| values[i].clone()));
    }
    let mut edit = numeric::Edit::default();
    if (response.has_focus() || response.lost_focus())
        && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
    {
        if let Some(baseline) = field.baseline.take() {
            values[..3].clone_from_slice(&baseline);
            edit.changed = true;
        }
        text = format_hex(std::array::from_fn(|i| {
            channel_byte(&values[i], fallback[i], spec)
        }));
        response.surrender_focus();
    } else if let Some(rgb) =
        next.or_else(|| response.changed().then(|| parse_hex(&text)).flatten())
    {
        // Confirming the displayed color preserves exact, unrounded channels.
        let unchanged_baseline = field.baseline.as_ref().filter(|baseline| {
            baseline
                .iter()
                .zip(rgb)
                .enumerate()
                .all(|(i, (text, byte))| {
                    spec.parse(text).is_ok() && channel_byte(text, fallback[i], spec) == byte
                })
        });
        if let Some(baseline) = unchanged_baseline {
            edit.changed = values[..3] != *baseline;
            values[..3].clone_from_slice(baseline);
        } else if rgb != bytes[..3] || values[..3].iter().any(|text| spec.parse(text).is_err()) {
            for (value, byte) in values.iter_mut().zip(rgb) {
                *value = (f64::from(byte) / 255.).to_string();
            }
            edit.changed = true;
        }
        let canonical = format_hex(rgb);
        if next.is_some() || !response.has_focus() {
            text.clone_from(&canonical);
        }
        field.source = canonical;
    } else {
        field.source = hex;
    }
    if parse_hex(&text).is_none() {
        ui.painter().rect_stroke(
            response.rect,
            theme::FIELD_RADIUS,
            egui::Stroke::new(1., theme::ERROR.color()),
            egui::StrokeKind::Inside,
        );
        ui.colored_label(
            theme::ERROR.color(),
            "Enter six hexadecimal digits, for example #6688AA.",
        );
    }
    if response.has_focus() {
        ui.data_mut(|data| data.insert_temp(focus_key, field));
    }
    *hex_draft = Some(text);
    if edit.changed {
        ui.ctx().request_repaint();
    }
    if N == 4 {
        edit.merge(numeric::show(
            ui,
            id.with(3usize),
            &format!("{label} opacity"),
            Some(("Opacity", theme::SECONDARY.color())),
            &mut values[3],
            spec,
            ui.available_width(),
        ));
    }
    let invalid_rgb = values[..3].iter().any(|text| spec.parse(text).is_err());
    dialog::disclosure(ui, "Color values", id.with("channels"), invalid_rgb, |ui| {
        ui.weak("sRGB channels from 0 to 1");
        edit.merge(vector::edit_components(
            ui,
            id,
            label,
            &mut values[..3],
            spec,
            &[
                ("R", theme::SECONDARY.color()),
                ("G", theme::SECONDARY.color()),
                ("B", theme::SECONDARY.color()),
            ],
        ));
    });
    if values.iter().any(|text| spec.parse(text).is_err()) {
        ui.colored_label(theme::ERROR.color(), "Use color channels from 0 to 1.");
    }
    edit
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hexadecimal_input_requires_three_srgb_bytes() {
        assert_eq!(parse_hex(" #1aA0Ff "), Some([26, 160, 255]));
        assert_eq!(parse_hex("123456"), Some([18, 52, 86]));
        for invalid in ["abc", "#AABBCCDD", "#aab×c", "123x56"] {
            assert_eq!(parse_hex(invalid), None);
        }
    }

    #[test]
    fn color_channels_adapt_and_preserve_exact_values_and_accessible_context() {
        for width in [194., 334.] {
            let ctx = egui::Context::default();
            crate::ui::install(&ctx);
            ctx.enable_accesskit();
            let id = egui::Id::new("surface-color");
            let exact = [0.12345678901234567, 0.75, 0.2, 0.4567890123456789];
            let mut values = exact.map(|v| v.to_string());
            let original = values.clone();
            let mut spec = numeric::Spec::new("", 0.01);
            spec.hard_range = Some(0. ..=1.);
            let mut hex = None;
            let output = ctx.run_ui(
                egui::RawInput {
                    focused: true,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(width + 16., 400.),
                    )),
                    ..Default::default()
                },
                |ui| {
                    ui.set_width(width);
                    let left = ui.cursor().left();
                    dialog::reveal_disclosure(ui, id.with("channels"));
                    edit(
                        ui,
                        id,
                        "Surface color",
                        &mut values,
                        &exact,
                        &spec,
                        &mut hex,
                    );
                    for i in 0..4usize {
                        let response = ctx
                            .read_response(if i == 0 { id } else { id.with(i) })
                            .unwrap();
                        assert!(
                            response.rect.left() >= left
                                && response.rect.right() <= left + width + 0.1,
                            "{width}: {:?}",
                            response.rect
                        );
                    }
                },
            );
            let nodes = &output
                .platform_output
                .accesskit_update
                .as_ref()
                .unwrap()
                .nodes;
            assert!(
                nodes
                    .iter()
                    .any(|(_, n)| n.label() == Some("Choose Surface color"))
            );
            for label in [
                "Surface color R",
                "Surface color G",
                "Surface color B",
                "Surface color opacity",
            ] {
                let node = nodes
                    .iter()
                    .find(|(_, n)| n.label() == Some(label))
                    .unwrap();
                assert!(
                    node.1
                        .description()
                        .unwrap()
                        .starts_with("Range 0 to 1. Enter")
                );
            }
            assert_eq!(
                values, original,
                "Displaying the swatch must not quantize exact source channels"
            );
            let first = ctx.read_response(id).unwrap().rect;
            let blue = ctx.read_response(id.with(2usize)).unwrap().rect;
            assert_eq!(blue.top() > first.bottom(), width < 258.);
            output.drop_without_applying_deltas();
        }
    }
}
