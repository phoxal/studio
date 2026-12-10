//! Edit the types and units declared by a Rust settings record.
use super::*;
use crate::powered::build::composition::{CheckedSetting, SettingShape as Shape};
use crate::ui::quantity;
use serde_json::value::RawValue;

#[derive(Clone)]
pub(super) enum Input {
    Text(String),
    Length {
        text: String,
        initial: String,
        canonical: String,
        unit: LengthDisplayUnit,
    },
    Boolean(Option<bool>),
    Optional {
        set: bool,
        input: Box<Self>,
    },
    Array(Vec<Self>),
}

impl Input {
    pub(super) fn is_text(&self) -> bool {
        matches!(self, Self::Text(_) | Self::Length { .. })
    }

    pub(super) fn text_field(
        &mut self,
        ui: &mut egui::Ui,
        shape: &Shape,
        name: &str,
        configure: impl FnOnce(egui::TextEdit<'_>) -> egui::TextEdit<'_>,
    ) -> Option<egui::Response> {
        let (input, label) = match self {
            Self::Length { text, unit, .. } => (text, format!("{name} ({})", unit.as_str())),
            Self::Text(text) => {
                let label = match shape {
                    Shape::Quantity(unit) => format!("{name} ({unit})"),
                    Shape::Advanced => format!("{name} (JSON)"),
                    _ => name.to_owned(),
                };
                (text, label)
            }
            _ => return None,
        };
        let length = matches!(shape, Shape::Quantity(unit) if unit == "m");
        let response = widgets::text_field::labeled_with(ui, &label, input, configure);
        Some(if length {
            response
                .on_hover_text("Enter a length in the displayed unit, or include an explicit unit.")
        } else {
            response
        })
    }

    pub(super) fn measured_length(metres: f64, unit: LengthDisplayUnit) -> Self {
        let initial = quantity::compact_trimmed(metres / unit.metres_per_unit(), 8);
        Self::Length {
            text: initial.clone(),
            initial,
            canonical: metres.to_string(),
            unit,
        }
    }

    pub(super) fn new(shape: &Shape, json: &str, unit: LengthDisplayUnit) -> Self {
        match shape {
            Shape::Boolean => Self::Boolean(serde_json::from_str(json).ok()),
            Shape::Text => Self::Text(serde_json::from_str(json).unwrap_or_default()),
            Shape::Optional(item) => Self::Optional {
                set: !matches!(json.trim(), "" | "null"),
                input: Box::new(Self::new(item, json, unit)),
            },
            Shape::Array { length, item } => {
                let values: Vec<&RawValue> = serde_json::from_str(json).unwrap_or_default();
                Self::Array(
                    (0..*length)
                        .map(|index| {
                            Self::new(item, values.get(index).map_or("", |v| v.get()), unit)
                        })
                        .collect(),
                )
            }
            Shape::Quantity(measure) if measure == "m" => {
                let initial = json.trim().parse::<f64>().map_or_else(
                    |_| json.into(),
                    |metres| (metres * unit.metres_per_unit().recip()).to_string(),
                );
                Self::Length {
                    text: initial.clone(),
                    initial,
                    canonical: json.into(),
                    unit,
                }
            }
            _ => Self::Text(json.into()),
        }
    }

    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        shape: &Shape,
        label: &str,
        focus: bool,
    ) -> bool {
        match (self, shape) {
            (Self::Boolean(value), _) => {
                let label = ui.label(label);
                ui.horizontal(|ui| {
                    for (candidate, text) in [(true, "True"), (false, "False")] {
                        if widgets::form::toggle_choice(ui, text, *value == Some(candidate))
                            .labelled_by(label.id)
                            .clicked()
                        {
                            *value = Some(candidate);
                            return true;
                        }
                    }
                    false
                })
                .inner
            }
            (Self::Optional { set, input }, Shape::Optional(item)) => {
                let toggle = ui.checkbox(set, format!("Set {label}"));
                let changed = *set && input.show(ui, item, label, focus);
                toggle.changed() || changed
            }
            (Self::Array(values), Shape::Array { item, .. }) => {
                let mut changed = false;
                for (index, input) in values.iter_mut().enumerate() {
                    let label = format!("{label} {}", index + 1);
                    changed |= ui
                        .push_id(index, |ui| {
                            input.show(ui, item, &label, focus && index == 0)
                        })
                        .inner;
                }
                changed
            }
            (input @ (Self::Length { .. } | Self::Text(_)), shape) => {
                let response = input
                    .text_field(ui, shape, label, |edit| edit)
                    .expect("text input");
                if focus {
                    response.request_focus();
                }
                response.changed()
            }
            _ => false,
        }
    }

    pub(super) fn json(&self, shape: &Shape) -> Result<String, String> {
        match (self, shape) {
            (Self::Boolean(Some(value)), _) => Ok(value.to_string()),
            (Self::Boolean(None), _) => Err("Choose True or False.".into()),
            (Self::Optional { set: false, .. }, _) => Ok("null".into()),
            (Self::Optional { input, .. }, Shape::Optional(item)) => input.json(item),
            (Self::Array(values), Shape::Array { item, .. }) => {
                let values = values
                    .iter()
                    .enumerate()
                    .map(|(index, input)| {
                        input
                            .json(item)
                            .map_err(|error| format!("Value {}. {error}", index + 1))
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(format!("[{}]", values.join(",")))
            }
            (
                Self::Length {
                    text,
                    initial,
                    canonical,
                    unit,
                },
                _,
            ) => {
                if text.trim() == initial
                    && number(canonical, 64).is_ok()
                    && let Ok(json) = raw_json(canonical)
                {
                    // Display conversion can round, so return the unedited source value exactly.
                    return Ok(json);
                }
                let metres = quantity::parse(text, unit.as_str())? / unit.metres_per_unit().recip();
                number(&metres.to_string(), 64)
            }
            (Self::Text(text), Shape::Text) => {
                serde_json::to_string(text).map_err(|e| e.to_string())
            }
            (Self::Text(text), Shape::Integer { bits, signed }) => integer(text, *bits, *signed),
            (Self::Text(text), Shape::Float { bits }) => number(text, *bits),
            (Self::Text(text), Shape::Quantity(_)) => number(text, 64),
            (Self::Text(text), Shape::Advanced) => raw_json(text),
            _ => Err("Edit this value as JSON.".into()),
        }
    }
}

fn integer(text: &str, bits: u8, signed: bool) -> Result<String, String> {
    let text = text.trim();
    let shift = 128u32.saturating_sub(u32::from(bits));
    if signed {
        let min = i128::MIN >> shift;
        let max = i128::MAX >> shift;
        text.parse::<i128>()
            .ok()
            .filter(|value| (min..=max).contains(value))
            .map(|value| value.to_string())
            .ok_or_else(|| format!("Enter a whole number between {min} and {max}."))
    } else {
        let max = u128::MAX >> shift;
        text.parse::<u128>()
            .ok()
            .filter(|value| *value <= max)
            .map(|value| value.to_string())
            .ok_or_else(|| format!("Enter a whole number between 0 and {max}."))
    }
}

fn number(text: &str, bits: u8) -> Result<String, String> {
    text.trim()
        .parse::<f64>()
        .ok()
        .filter(|value| value.is_finite() && (bits != 32 || (*value as f32).is_finite()))
        .map(|value| value.to_string())
        .ok_or_else(|| "Enter a finite number.".into())
}

pub(super) fn raw_json(text: &str) -> Result<String, String> {
    let text = text.trim();
    serde_json::from_str::<&RawValue>(text)
        .map(|value| value.get().into())
        .map_err(|_| "Enter valid JSON, such as a number, quoted string, or boolean.".into())
}

pub(super) fn check_json(
    field: &CheckedSetting,
    json: &str,
    unit: LengthDisplayUnit,
) -> Result<(), String> {
    check_shape(&field.shape, json.trim())?;
    if let Some((min, max)) = field.range
        && !json
            .parse::<f64>()
            .is_ok_and(|value| (min..=max).contains(&value))
    {
        let range = display_range(&field.shape, min, max, unit);
        return Err(format!("Enter a value from {range}."));
    }
    Ok(())
}

fn check_shape(shape: &Shape, json: &str) -> Result<(), String> {
    match shape {
        Shape::Advanced => Ok(()),
        Shape::Boolean if matches!(json, "true" | "false") => Ok(()),
        Shape::Boolean => Err("Enter true or false.".into()),
        Shape::Integer { bits, signed } => integer(json, *bits, *signed).map(drop),
        Shape::Float { bits } => number(json, *bits).map(drop),
        Shape::Quantity(_) => number(json, 64).map(drop),
        Shape::Text => serde_json::from_str::<String>(json)
            .map(drop)
            .map_err(|_| "Put double quotes around the text.".into()),
        Shape::Optional(_) if json == "null" => Ok(()),
        Shape::Optional(item) => check_shape(item, json),
        Shape::Array { length, item } => {
            let values = serde_json::from_str::<Vec<&RawValue>>(json)
                .ok()
                .filter(|values| values.len() == *length)
                .ok_or_else(|| format!("Enter an array of {length} values."))?;
            for (index, value) in values.iter().enumerate() {
                check_shape(item, value.get())
                    .map_err(|error| format!("Value {}. {error}", index + 1))?;
            }
            Ok(())
        }
    }
}

pub(super) fn display(shape: &Shape, json: &str, ctx: &egui::Context) -> String {
    match shape {
        Shape::Quantity(unit) if unit == "m" => json.trim().parse::<f64>().map_or_else(
            |_| json.into(),
            |metres| quantity::display_length(ctx, metres),
        ),
        Shape::Quantity(unit) => json
            .parse::<f64>()
            .map_or_else(|_| json.into(), |number| format!("{number} {unit}")),
        Shape::Text => serde_json::from_str(json).unwrap_or_else(|_| json.into()),
        Shape::Boolean if json == "true" => "True".into(),
        Shape::Boolean if json == "false" => "False".into(),
        Shape::Optional(_) if json == "null" => "Unset".into(),
        Shape::Optional(item) => display(item, json, ctx),
        Shape::Array { item, .. } => serde_json::from_str::<Vec<&RawValue>>(json)
            .map(|values| {
                values
                    .iter()
                    .map(|value| display(item, value.get(), ctx))
                    .collect::<Vec<_>>()
                    .join(" · ")
            })
            .unwrap_or_else(|_| json.into()),
        _ => json.into(),
    }
}

pub(super) fn length_json(shape: &Shape) -> bool {
    match shape {
        Shape::Quantity(unit) => unit == "m",
        Shape::Optional(item) | Shape::Array { item, .. } => length_json(item),
        _ => false,
    }
}

pub(super) fn display_range(shape: &Shape, min: f64, max: f64, unit: LengthDisplayUnit) -> String {
    if matches!(shape, Shape::Quantity(measure) if measure == "m") {
        let scale = unit.metres_per_unit().recip();
        format!("{} to {} {}", min * scale, max * scale, unit.as_str())
    } else {
        format!("{min} to {max}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn length_fields_keep_canonical_json_and_accept_display_units() {
        let shape = Shape::Quantity("m".into());
        let precise = "0.05035000000000001";
        for (unit, entry) in [
            (LengthDisplayUnit::Millimetres, "40 + 30"),
            (LengthDisplayUnit::Metres, "0.07"),
            (LengthDisplayUnit::Metres, "7 cm"),
            (LengthDisplayUnit::Millimetres, "0.07 m"),
        ] {
            let mut input = Input::new(&shape, precise, unit);
            assert_eq!(input.json(&shape).unwrap(), precise);
            if let Input::Length { text, .. } = &mut input {
                *text = entry.into();
            }
            assert_eq!(input.json(&shape).unwrap(), "0.07");
            if let Input::Length { text, .. } = &mut input {
                *text = "70 s".into();
            }
            assert!(input.json(&shape).is_err());
        }
        assert_eq!(
            display_range(&shape, 0.02, 0.08, LengthDisplayUnit::Millimetres),
            "20 to 80 mm"
        );
        assert_eq!(
            display_range(&shape, 0.02, 0.08, LengthDisplayUnit::Metres),
            "0.02 to 0.08 m"
        );
        let mut input = Input::new(&shape, "0.07", LengthDisplayUnit::Millimetres);
        let Input::Length { text, .. } = &mut input else {
            panic!("expected length setting");
        };
        *text = "72".into();
        assert_eq!(input.json(&shape).unwrap(), "0.072");
    }

    #[test]
    fn arrays_and_optional_settings_convert_each_length_independently() {
        let shape = Shape::Optional(Box::new(Shape::Array {
            length: 2,
            item: Box::new(Shape::Quantity("m".into())),
        }));
        let mut input = Input::new(&shape, "[0.05,0.06]", LengthDisplayUnit::Millimetres);
        assert_eq!(input.json(&shape).unwrap(), "[0.05,0.06]");
        let Input::Optional { input: inner, .. } = &mut input else {
            panic!("expected optional setting");
        };
        let Input::Array(values) = inner.as_mut() else {
            panic!("expected array setting");
        };
        let Input::Length { text, .. } = &mut values[1] else {
            panic!("expected length setting");
        };
        *text = "70".into();
        assert_eq!(input.json(&shape).unwrap(), "[0.05,0.07]");
    }
}
