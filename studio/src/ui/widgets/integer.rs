//! Exact typed integer editing shares numeric chrome without a floating point conversion.
use super::*;
use std::{fmt::Display, str::FromStr};
// Decimal unit conversion remains integer-exact, including sub-millisecond/ns source values.
struct Scaled<const SCALE: u64>(u64);
impl<const SCALE: u64> Display for Scaled<SCALE> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0 / SCALE)?;
        let mut remainder = self.0 % SCALE;
        if remainder != 0 {
            write!(f, ".")?;
        }
        while remainder != 0 {
            let digit = u128::from(remainder) * 10;
            write!(f, "{}", digit / u128::from(SCALE))?;
            remainder = (digit % u128::from(SCALE)) as u64;
        }
        Ok(())
    }
}
impl<const SCALE: u64> FromStr for Scaled<SCALE> {
    type Err = ();
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let s = s.trim();
        let (whole, fraction) = s.split_once('.').unwrap_or((s, ""));
        if whole.is_empty()
            || !whole.bytes().all(|b| b.is_ascii_digit())
            || !fraction.bytes().all(|b| b.is_ascii_digit())
        {
            return Err(());
        }
        let whole = whole
            .parse::<u64>()
            .map_err(|_| ())?
            .checked_mul(SCALE)
            .ok_or(())?;
        let denominator = 10u128
            .checked_pow(fraction.len().try_into().map_err(|_| ())?)
            .ok_or(())?;
        let numerator = if fraction.is_empty() {
            0
        } else {
            fraction.parse::<u128>().map_err(|_| ())?
        }
        .checked_mul(u128::from(SCALE))
        .ok_or(())?;
        if numerator % denominator != 0 {
            return Err(());
        }
        Ok(Self(
            whole
                .checked_add((numerator / denominator).try_into().map_err(|_| ())?)
                .ok_or(())?,
        ))
    }
}
pub fn edit_scaled<const SCALE: u64>(
    ui: &mut egui::Ui,
    label: &str,
    unit: &str,
    value: &mut u64,
    validate: impl Fn(&u64) -> bool,
) -> bool {
    let mut scaled = Scaled::<SCALE>(*value);
    let valid = edit(ui, label, unit, &mut scaled, |v| validate(&v.0));
    *value = scaled.0;
    valid
}
#[derive(Clone)]
struct Draft {
    text: String,
    start: String,
    editing: bool,
    invalid: bool,
}
pub fn edit<T: FromStr + Display>(
    ui: &mut egui::Ui,
    label: &str,
    unit: &str,
    value: &mut T,
    validate: impl Fn(&T) -> bool,
) -> bool {
    let id = ui.make_persistent_id(("exact-integer", label));
    let current = value.to_string();
    let mut draft = ui
        .ctx()
        .data_mut(|d| d.get_temp::<Draft>(id))
        .unwrap_or(Draft {
            text: current.clone(),
            start: current.clone(),
            editing: false,
            invalid: false,
        });
    if !draft.editing {
        draft.text = current.clone();
        draft.start = current;
    }
    let response = form::control_row(ui, label, |ui, label_id| {
        quantity::field(ui, unit, Some(ui.available_width()), 80., |ui, width| {
            ui.add(text_field::singleline(&mut draft.text).configure(|e| {
                e.id(id)
                    .frame(egui::Frame::NONE)
                    .desired_width(width)
                    .margin(egui::Margin::ZERO)
            }))
        })
        .labelled_by(label_id)
    });
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, ui.is_enabled(), label)
    });
    if !unit.is_empty() {
        ui.ctx().accesskit_node_builder(response.id, |node| {
            node.set_description(format!("Unit: {unit}"))
        });
    }

    if response.gained_focus() {
        draft.editing = true;
    }
    if ui.is_enabled()
        && response.has_focus()
        && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
    {
        draft.text = draft.start.clone();
        draft.invalid = false;
        if let Ok(start) = draft.start.parse() {
            *value = start;
        }
        draft.editing = false;
        response.surrender_focus();
    } else if ui.is_enabled() && response.changed() {
        draft.editing = true;
        if let Ok(parsed) = draft.text.parse::<T>()
            && validate(&parsed)
        {
            *value = parsed;
            draft.invalid = false;
        } else {
            draft.invalid = true;
        }
    }
    if draft.invalid {
        ui.colored_label(
            theme::ERROR.color(),
            "Enter a whole number within the declared range",
        );
        if response.lost_focus() {
            response.request_focus();
        }
    } else if response.lost_focus() {
        draft.editing = false;
    }
    response.context_menu(|ui| {
        if ui.button("Copy exact value").clicked() {
            ui.ctx().copy_text(value.to_string());
            ui.close();
        }
    });
    let valid = !draft.invalid;
    ui.ctx().data_mut(|d| d.insert_temp(id, draft));
    valid
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn integer_inputs_fill_the_shared_form_column() {
        for width in [245., 620.] {
            let ctx = egui::Context::default();
            crate::ui::install(&ctx);
            ctx.enable_accesskit();
            let mut value = 131072;
            let output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(width + 16., 200.),
                    )),
                    ..Default::default()
                },
                |ui| {
                    ui.set_width(width);
                    assert!(edit_scaled::<1024>(
                        ui,
                        "Memory budget",
                        "KiB",
                        &mut value,
                        |v| *v > 0
                    ));
                },
            );
            let nodes = &output
                .platform_output
                .accesskit_update
                .as_ref()
                .unwrap()
                .nodes;
            let field = nodes
                .iter()
                .find(|(_, node)| node.role() == egui::accesskit::Role::TextInput)
                .unwrap();
            let bounds = field.1.bounds().unwrap();
            assert!(
                bounds.width() > f64::from(width - 205.),
                "{width}: {bounds:?}"
            );
            assert!(bounds.x1 <= f64::from(width + 8.), "{width}: {bounds:?}");
            output.drop_without_applying_deltas();
        }
    }
    #[test]
    fn scaled_units_round_trip_exact_source_integers_without_float_loss() {
        for value in [1, 1023, 1024, 65_537, u64::MAX] {
            let text = Scaled::<1024>(value).to_string();
            assert_eq!(text.parse::<Scaled<1024>>().unwrap().0, value);
            let text = Scaled::<1_000_000>(value).to_string();
            assert_eq!(text.parse::<Scaled<1_000_000>>().unwrap().0, value);
        }
        assert_eq!("0.000001".parse::<Scaled<1_000_000>>().unwrap().0, 1);
        assert!("0.0000001".parse::<Scaled<1_000_000>>().is_err());
        assert!("0.1".parse::<Scaled<1024>>().is_err());
        assert!("18446744073709551615.1".parse::<Scaled<1024>>().is_err());
    }
}
