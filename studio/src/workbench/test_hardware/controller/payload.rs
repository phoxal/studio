//! Edit common Rust payload shapes inline and retain JSON input for structured values.

use bevy_egui::egui;
use serde_json::{Number, Value};

use crate::ui::widgets;

pub(super) enum Payload {
    Unit,
    Boolean(Option<bool>),
    Integer { signed: bool, input: String },
    Number { unit: Option<String>, input: String },
    Text(String),
    Record(Vec<(String, Payload)>),
    Json { shape: &'static str, input: String },
}

impl Payload {
    pub fn from_schema(schema: &Value) -> Self {
        let input = String::new();
        match schema["type"].as_str() {
            Some("unit") => Self::Unit,
            Some("boolean") => Self::Boolean(None),
            Some("integer") => Self::Integer {
                signed: schema["signed"].as_bool().unwrap_or(false),
                input,
            },
            Some("float" | "quantity") => Self::Number {
                unit: schema["unit"].as_str().map(str::to_owned),
                input,
            },
            Some("string") => Self::Text(input),
            Some("record") => Self::Record(
                schema["fields"]
                    .as_object()
                    .into_iter()
                    .flatten()
                    .map(|(name, shape)| (name.clone(), Self::from_schema(shape)))
                    .collect(),
            ),
            shape => Self::Json {
                shape: match shape {
                    Some("enum") => "JSON variant",
                    Some("sequence" | "tuple") => "JSON array",
                    Some("optional") => "JSON value or null",
                    _ => "JSON value",
                },
                input,
            },
        }
    }

    pub fn value(&self) -> Option<Value> {
        Some(match self {
            Self::Unit => Value::Null,
            Self::Boolean(value) => Value::Bool((*value)?),
            Self::Integer {
                signed: true,
                input,
            } => Value::from(input.trim().parse::<i64>().ok()?),
            Self::Integer {
                signed: false,
                input,
            } => Value::from(input.trim().parse::<u64>().ok()?),
            Self::Number { input, .. } => {
                Value::Number(Number::from_f64(input.trim().parse().ok()?)?)
            }
            Self::Text(input) => Value::String(input.clone()),
            Self::Record(fields) => Value::Object(
                fields
                    .iter()
                    .map(|(name, field)| Some((name.clone(), field.value()?)))
                    .collect::<Option<_>>()?,
            ),
            Self::Json { input, .. } => serde_json::from_str(input).ok()?,
        })
    }

    pub fn show(&mut self, ui: &mut egui::Ui, label: &str) {
        if matches!(self, Self::Unit) {
            return;
        }
        self.field(ui, label);
    }

    fn field(&mut self, ui: &mut egui::Ui, label: &str) {
        match self {
            Self::Unit => (),
            Self::Boolean(value) => {
                let (label, false_label, true_label) = if label == "on" {
                    ("Value", "Off", "On")
                } else {
                    (label, "False", "True")
                };
                widgets::form::control_row(ui, label, |ui, label_id| {
                    ui.horizontal_wrapped(|ui| {
                        if widgets::form::toggle_choice(ui, false_label, *value == Some(false))
                            .labelled_by(label_id)
                            .clicked()
                        {
                            *value = Some(false);
                        }
                        if widgets::form::toggle_choice(ui, true_label, *value == Some(true))
                            .labelled_by(label_id)
                            .clicked()
                        {
                            *value = Some(true);
                        }
                    });
                });
            }
            Self::Integer { input, .. } => {
                let label = if label == "effect_ms" {
                    "Effect duration (ms)"
                } else {
                    label
                };
                field_text(ui, label, input, "Integer");
            }
            Self::Number { unit, input } => {
                if let Some(unit) = unit {
                    field_text(ui, &format!("{label} ({unit})"), input, "Number");
                } else {
                    field_text(ui, label, input, "Number");
                }
            }
            Self::Text(input) => field_text(ui, label, input, "Text"),
            Self::Record(fields) => {
                for (name, field) in fields {
                    ui.push_id(name.as_str(), |ui| {
                        if label == "Value" {
                            field.field(ui, name);
                        } else {
                            field.field(ui, &format!("{label}.{name}"));
                        }
                    });
                }
            }
            Self::Json { shape, input } => field_text(ui, label, input, shape),
        }
    }
}

fn field_text(ui: &mut egui::Ui, label: &str, input: &mut String, hint: &str) {
    widgets::form::control_row(ui, label, |ui, label| {
        ui.add_sized(
            [ui.available_width(), crate::ui::theme::CONTROL_HEIGHT],
            widgets::text_field::singleline(input).configure(|edit| edit.hint_text(hint)),
        )
        .labelled_by(label);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_fields_do_not_generate_a_command_and_payload_members_keep_their_types() {
        let mut payload = Payload::from_schema(&serde_json::json!({
            "type": "record",
            "fields": {
                "count": {"type": "integer", "signed": false},
                "on": {"type": "boolean"}
            }
        }));
        assert!(payload.value().is_none());
        let Payload::Record(fields) = &mut payload else {
            panic!("Expected an editable record");
        };
        fields[0].1 = Payload::Integer {
            signed: false,
            input: u64::MAX.to_string(),
        };
        fields[1].1 = Payload::Boolean(Some(false));
        assert_eq!(
            payload.value(),
            Some(serde_json::json!({"count": u64::MAX, "on": false}))
        );
    }
}
