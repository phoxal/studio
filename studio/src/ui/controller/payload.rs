//! Editors for the declared Rust Controller payload shapes.

use bevy_egui::egui;
use serde_json::{Number, Value};

use crate::ui::widgets;

pub(super) enum Payload {
    Unit,
    Boolean(Option<bool>),
    Integer {
        signed: bool,
        input: String,
    },
    Number {
        unit: Option<String>,
        input: String,
    },
    Text(String),
    Record(Vec<(String, Payload)>),
    Optional {
        enabled: bool,
        value: Box<Payload>,
    },
    Tuple(Vec<Payload>),
    Sequence {
        fixed: bool,
        schema: Value,
        items: Vec<Payload>,
    },
    Enum {
        selected: Option<usize>,
        variants: Vec<(String, Payload)>,
    },
    Unsupported,
}

impl Payload {
    pub fn from_schema(schema: &Value) -> Self {
        Self::bounded(schema, &mut 256)
    }

    fn bounded(schema: &Value, remaining: &mut usize) -> Self {
        let Some(next) = remaining.checked_sub(1) else {
            return Self::Unsupported;
        };
        *remaining = next;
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
                    .map(|(name, shape)| (name.clone(), Self::bounded(shape, remaining)))
                    .collect(),
            ),
            Some("optional") => Self::Optional {
                enabled: false,
                value: Box::new(Self::bounded(&schema["item"], remaining)),
            },
            Some("tuple") => Self::Tuple(
                schema["items"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|schema| Self::bounded(schema, remaining))
                    .collect(),
            ),
            Some("sequence") => {
                let item = &schema["item"];
                let length = schema["length"].as_u64();
                if length.is_some_and(|length| length > 64) {
                    return Self::Unsupported;
                }
                Self::Sequence {
                    fixed: length.is_some(),
                    schema: item.clone(),
                    items: (0..length.unwrap_or_default())
                        .map(|_| Self::bounded(item, remaining))
                        .collect(),
                }
            }
            Some("enum") => Self::Enum {
                selected: None,
                variants: schema["variants"]
                    .as_object()
                    .into_iter()
                    .flatten()
                    .map(|(name, shape)| {
                        (
                            name.clone(),
                            if shape.is_null() {
                                Self::Unit
                            } else {
                                Self::bounded(shape, remaining)
                            },
                        )
                    })
                    .collect(),
            },
            _ => Self::Unsupported,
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
            Self::Optional { enabled, value } => {
                if *enabled {
                    value.value()?
                } else {
                    Value::Null
                }
            }
            Self::Tuple(items) | Self::Sequence { items, .. } => {
                Value::Array(items.iter().map(Self::value).collect::<Option<_>>()?)
            }
            Self::Enum { selected, variants } => {
                let (tag, payload) = variants.get((*selected)?)?;
                if matches!(payload, Self::Unit) {
                    Value::String(tag.clone())
                } else {
                    serde_json::json!({ tag: payload.value()? })
                }
            }
            Self::Unsupported => return None,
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
            Self::Optional { enabled, value } => {
                ui.checkbox(enabled, format!("Include {label}"));
                if *enabled {
                    value.field(ui, label);
                }
            }
            Self::Tuple(items) => {
                for (i, item) in items.iter_mut().enumerate() {
                    ui.push_id(i, |ui| item.field(ui, &format!("{label} {}", i + 1)));
                }
            }
            Self::Sequence {
                fixed,
                schema,
                items,
            } => {
                for (i, item) in items.iter_mut().enumerate() {
                    ui.push_id(i, |ui| item.field(ui, &format!("{label} {}", i + 1)));
                }
                if !*fixed {
                    ui.horizontal_wrapped(|ui| {
                        if ui
                            .add_enabled(items.len() < 64, egui::Button::new("Add item"))
                            .clicked()
                        {
                            items.push(Self::from_schema(schema));
                        }
                        if ui
                            .add_enabled(!items.is_empty(), egui::Button::new("Remove last"))
                            .clicked()
                        {
                            items.pop();
                        }
                    });
                }
            }
            Self::Enum { selected, variants } => {
                let chosen = selected.map_or("Choose a variant", |i| variants[i].0.as_str());
                widgets::form::choice(ui, "enum", label, chosen, |ui| {
                    for (i, (name, _)) in variants.iter().enumerate() {
                        ui.selectable_value(selected, Some(i), name);
                    }
                });
                if let Some(i) = selected {
                    ui.push_id(*i, |ui| variants[*i].1.field(ui, label));
                }
            }
            Self::Unsupported => {
                ui.weak("This payload shape is unavailable in Studio.");
            }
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
