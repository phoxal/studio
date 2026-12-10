//! Shared presentation for the public Rust Controller in Hardware and Simulate.

mod payload;

use bevy_egui::egui;
use phoxal_host::management::hardware::{
    ControllerDelivery, ControllerPortKind, PublicControllerPort,
};
use serde_json::Value;
use std::time::{Duration, Instant};

use super::{theme, widgets};

#[derive(Default)]
pub(crate) struct CommandForm {
    selected: usize,
    payload: Option<payload::Payload>,
    held: Option<Value>,
    renew: Option<Instant>,
}

pub(crate) struct Command<'a> {
    pub port: &'a PublicControllerPort,
    pub value: Value,
    pub ttl_ms: u64,
}

fn port_choice(
    ui: &mut egui::Ui,
    id: &str,
    label: &str,
    ports: &[PublicControllerPort],
    selected: &mut usize,
) {
    if ports.len() == 1 {
        ui.weak(&ports[0].name);
    } else {
        let name = ports[*selected].name.as_str();
        widgets::form::choice(ui, id, label, name, |ui| {
            for (i, port) in ports.iter().enumerate() {
                widgets::form::menu_choice(ui, selected, i, &port.name);
            }
        });
    }
}

impl CommandForm {
    pub(crate) fn release(&mut self) {
        self.held = None;
        self.renew = None;
    }

    pub(crate) fn show<'a>(
        &mut self,
        ui: &mut egui::Ui,
        ports: &'a [PublicControllerPort],
        unavailable: Option<&str>,
        pending: bool,
        ttl_ms: u64,
    ) -> Option<Command<'a>> {
        let old = self.selected;
        port_choice(ui, "command", "Command", ports, &mut self.selected);
        let port = &ports[self.selected];
        if old != self.selected || self.payload.is_none() {
            self.held = None;
            self.payload = Some(payload::Payload::from_schema(&port.payload));
        }
        let payload = self.payload.as_mut().unwrap();
        ui.push_id(self.selected, |ui| {
            payload.show(ui, "Value");
        });
        let value = payload.value();
        let reason = unavailable.or_else(|| {
            if port.delivery.is_none() {
                Some("Command delivery is unavailable.")
            } else if value.is_none() {
                Some("Complete the command fields.")
            } else {
                None
            }
        });
        if let Some(reason) = reason {
            ui.weak(reason);
        }
        let continuous = port.delivery == Some(ControllerDelivery::Continuous);
        let label = if continuous {
            "Hold to send"
        } else {
            "Send Command"
        };
        let response = if continuous {
            widgets::button::hold_action(ui, label, widgets::Action::Primary, reason.is_none())
        } else {
            widgets::action(
                ui,
                label,
                widgets::Action::Primary,
                reason.is_none() && !pending,
            )
        };
        let send = if continuous {
            let now = Instant::now();
            let held = reason.is_none() && holding(ui, &response);
            if !held {
                self.held = None;
                self.renew = None;
                None
            } else {
                if self.held.is_none() {
                    self.held = value;
                }
                ui.ctx().request_repaint_after(Duration::from_millis(32));
                if !pending && self.renew.is_none_or(|next| now >= next) {
                    self.renew = Some(now + Duration::from_millis(65));
                    self.held.clone()
                } else {
                    None
                }
            }
        } else {
            value.filter(|_| response.clicked())
        };
        send.map(|value| Command {
            port,
            value,
            ttl_ms,
        })
    }
}

/// A held action must own the press and have keyboard or pointer focus.
pub(crate) fn holding(ui: &egui::Ui, response: &egui::Response) -> bool {
    let keyboard_focus = response.has_focus();
    let pointer_focus = response.is_pointer_button_down_on();
    let (held, cancel) = ui.input(|input| {
        let held = (pointer_focus && input.pointer.primary_down())
            || (keyboard_focus
                && (input.key_down(egui::Key::Space) || input.key_down(egui::Key::Enter)));
        (held, !input.focused || input.key_pressed(egui::Key::Escape))
    });
    let key = response.id.with("hold-cancelled");
    let cancelled = ui.data_mut(|data| {
        let cancelled = held && (cancel || data.get_temp::<bool>(key).unwrap_or_default());
        data.insert_temp(key, cancelled);
        cancelled
    });
    response.enabled() && held && !cancelled
}

pub(crate) fn output_choice(
    ui: &mut egui::Ui,
    ports: &[PublicControllerPort],
    selected: &mut usize,
) {
    port_choice(ui, "output", "Output", ports, selected);
}

pub(crate) fn value(ui: &mut egui::Ui, schema: &Value, value: &Value) {
    match value {
        Value::Object(fields) => {
            let variants = schema["variants"].as_object();
            for (name, child) in fields {
                let shape = variants
                    .and_then(|variants| variants.get(name))
                    .unwrap_or(&schema["fields"][name]);
                ui.push_id(name, |ui| {
                    if child.is_object() || child.is_array() {
                        ui.collapsing(name, |ui| self::value(ui, shape, child));
                    } else {
                        ui.horizontal_wrapped(|ui| {
                            ui.weak(name);
                            self::value(ui, shape, child);
                        });
                    }
                });
            }
        }
        Value::Array(items) => {
            for (index, child) in items.iter().enumerate().take(64) {
                ui.push_id(index, |ui| {
                    self::value(
                        ui,
                        schema["items"].get(index).unwrap_or(&schema["item"]),
                        child,
                    )
                });
            }
        }
        Value::Null => {
            ui.weak("No value");
        }
        Value::Bool(v) => {
            ui.label(if *v { "True" } else { "False" });
        }
        Value::String(v) => {
            ui.label(v);
        }
        Value::Number(v) => {
            let text = if let Some(number) = v.as_f64().filter(|_| v.is_f64()) {
                if number != 0. && number.abs() < 0.001 {
                    format!("{number:.3e}")
                } else {
                    format!("{number:.3}")
                }
            } else {
                v.to_string()
            };
            ui.label(format!("{text} {}", schema["unit"].as_str().unwrap_or_default()).trim_end());
        }
    }
}

pub(crate) fn output(
    ui: &mut egui::Ui,
    port: &PublicControllerPort,
    time_ns: u64,
    payload: &Value,
) {
    if port.kind == ControllerPortKind::Event {
        ui.weak(format!("{:.3} s", time_ns as f64 / 1e9));
    }
    value(ui, &port.payload, payload);
}

pub(crate) fn chart<'a>(
    ui: &mut egui::Ui,
    schema: &Value,
    samples: impl Iterator<Item = (u64, &'a Value)> + Clone,
) {
    let fields = schema["fields"].as_object();
    let series = fields.map_or_else(
        || vec![("Value", schema)],
        |fields| {
            fields
                .iter()
                .map(|(name, schema)| (name.as_str(), schema))
                .collect()
        },
    );
    for (name, shape) in series {
        if !matches!(
            shape["type"].as_str(),
            Some("integer" | "float" | "quantity")
        ) {
            continue;
        }
        let points = samples
            .clone()
            .filter_map(|(time, value)| {
                let number = if fields.is_some() {
                    &value[name]
                } else {
                    value
                };
                Some((time, number.as_f64()?))
            })
            .collect::<Vec<_>>();
        let unit = shape["unit"].as_str().unwrap_or_default();
        trend(ui, &format!("{name} {unit}"), &points);
    }
}

pub(crate) fn trend(ui: &mut egui::Ui, label: &str, points: &[(u64, f64)]) {
    let (Some(first), Some(last)) = (points.first(), points.last()) else {
        return;
    };
    let (low, high) = points
        .iter()
        .fold((first.1, first.1), |(low, high), &(_, v)| {
            (low.min(v), high.max(v))
        });
    ui.weak(label.trim_end());
    ui.label(format!("{:.3}", last.1));
    if first.0 == last.0 {
        return;
    }
    let (rect, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 45.), egui::Sense::hover());
    let painter = ui.painter_at(rect);
    let color = theme::SECONDARY.color();
    painter.hline(
        rect.x_range(),
        rect.bottom(),
        egui::Stroke::new(1., color.gamma_multiply(0.35)),
    );
    let points = points
        .iter()
        .map(|&(time, number)| {
            egui::pos2(
                egui::lerp(
                    rect.x_range(),
                    (time - first.0) as f32 / (last.0 - first.0) as f32,
                ),
                egui::lerp(
                    rect.y_range(),
                    if high == low {
                        0.5
                    } else {
                        (1. - (number - low) / (high - low)) as f32
                    },
                ),
            )
        })
        .collect::<Vec<_>>();
    painter.add(egui::Shape::line(points, egui::Stroke::new(1.5, color)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn held_action_captures_a_stationary_press_across_the_click_timeout() {
        let ctx = egui::Context::default();
        crate::ui::typography::install(&ctx);
        let frame = |time, events| {
            let mut observed = None;
            ctx.run_ui(
                egui::RawInput {
                    time: Some(time),
                    events,
                    focused: true,
                    ..Default::default()
                },
                |ui| {
                    let response = widgets::button::hold_action(
                        ui,
                        "Hold to illuminate",
                        widgets::Action::Primary,
                        true,
                    );
                    observed = Some((response.rect.center(), holding(ui, &response)));
                },
            )
            .drop_without_applying_deltas();
            observed.unwrap()
        };
        let (at, _) = frame(0., vec![]);
        let button = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        assert!(frame(0.1, vec![egui::Event::PointerMoved(at), button(true)]).1);
        assert!(frame(0.5, vec![]).1);
        assert!(frame(1.1, vec![]).1);
        assert!(frame(3.1, vec![]).1);
        assert!(!frame(3.2, vec![button(false)]).1);
        assert!(!frame(4., vec![]).1);
    }
}
