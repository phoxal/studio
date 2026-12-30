//! Shared presentation for the public Rust Controller in Hardware and Simulate.

mod deck;
mod payload;
pub(crate) use deck::Deck;

use bevy_egui::egui;
use phoxal_host::management::hardware::{
    ControllerDelivery, ControllerPortKind, PublicControllerPort,
};
use serde_json::Value;
use std::time::{Duration, Instant};

use super::{theme, widgets};

#[derive(Default)]
pub(crate) struct CommandForm {
    payload: Option<payload::Payload>,
    held: Option<(PressSource, Value)>,
    renew: Option<Instant>,
}

pub(crate) struct Command<'a> {
    pub port: &'a PublicControllerPort,
    pub value: Value,
    pub ttl_ms: u64,
}

/// Keep the same movable palette and gesture boundaries in both workspaces.
pub(crate) fn floating(
    root: &egui::Ui,
    canvas: egui::Rect,
    data: Option<&mut egui::Rect>,
    system: &str,
    content: impl FnOnce(&mut egui::Ui),
) -> bool {
    use super::panels::{self, WorkspacePanel};
    if canvas.width() < 220. || canvas.height() < 78. {
        return false;
    }
    let ctx = root.ctx();
    let key = root.id().with("controller-folded");
    let mut folded = ctx.data(|d| d.get_temp::<bool>(key)).unwrap_or_default();
    let (rect, shown) = WorkspacePanel::Controller {
        folded,
        data: data.as_deref().copied(),
    }
    .show(
        ctx,
        canvas,
        egui::Id::new(("controller", system)),
        root.is_enabled(),
        |ui| {
            ui.spacing_mut().item_spacing.y = 5.;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 7.;
                let (grip, _) = ui.allocate_exact_size(egui::vec2(10., 22.), egui::Sense::hover());
                for x in [-2., 2.] {
                    for y in [-5., 0., 5.] {
                        ui.painter().circle_filled(
                            grip.center() + egui::vec2(x, y),
                            1.2,
                            theme::SECONDARY.color(),
                        );
                    }
                }
                ui.strong("Controller");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let label = if folded {
                        "Expand Controller"
                    } else {
                        "Collapse Controller"
                    };
                    if widgets::button::toolbar_glyph(
                        ui,
                        label,
                        label,
                        None,
                        true,
                        egui::Vec2::splat(widgets::button::TOOLBAR_ICON_SIZE),
                        |p, center, color| {
                            let stroke = egui::Stroke::new(1.6, color);
                            p.hline(center.x - 6. ..=center.x + 6., center.y, stroke);
                            if folded {
                                p.vline(center.x, center.y - 6. ..=center.y + 6., stroke);
                            }
                        },
                    )
                    .clicked()
                    {
                        folded = !folded;
                        ctx.data_mut(|d| d.insert_temp(key, folded));
                    }
                    ui.add(egui::Label::new(egui::RichText::new(system).weak()).truncate())
                        .on_hover_text(system);
                });
            });
            if !folded {
                ui.separator();
                panels::fitted_body(ui, "controller-inputs", 0., content);
            }
            !folded
        },
    );
    if let Some(column) = data
        && column.contains_rect(rect)
        && rect.bottom() <= column.bottom() - 120.
    {
        column.min.y = rect.bottom() + 4.;
    }
    super::annotations::protect(ctx, rect);
    shown
}

/// Hardware advertises ports in name order. Use the same order, initial
/// inputs and output selection for a capture of the same System.
pub(crate) fn ports(
    mut catalog: Vec<PublicControllerPort>,
) -> (Vec<PublicControllerPort>, Vec<PublicControllerPort>) {
    catalog.sort_by(|a, b| a.name.cmp(&b.name));
    catalog
        .into_iter()
        .partition(|p| p.kind == ControllerPortKind::Command)
}

pub(crate) fn display_name(key: &str) -> String {
    let mut name = key.replace('_', " ").replace('.', " › ");
    if let Some(first) = name.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    name
}

impl CommandForm {
    pub(crate) fn release(&mut self) {
        self.held = None;
        self.renew = None;
    }

    fn show<'a>(
        &mut self,
        ui: &mut egui::Ui,
        port: &'a PublicControllerPort,
        (unavailable, status, staged): (Option<&str>, Option<&str>, Option<&Value>),
        pending: bool,
        ttl_ms: u64,
    ) -> Option<Command<'a>> {
        let payload = self
            .payload
            .get_or_insert_with(|| payload::Payload::from_schema(&port.payload));
        if port.delivery == Some(ControllerDelivery::Discrete)
            && let Some(switch) = payload.switch(ui, unavailable.is_none() && !pending, staged)
        {
            let payload::Switch::Ready(value) = switch else {
                ui.weak(unavailable.unwrap_or("Complete the fields to enable the switch."));
                return None;
            };
            feedback(ui, unavailable, status, "Applies immediately");
            return value.map(|value| Command {
                port,
                value,
                ttl_ms,
            });
        }
        payload.show(ui, "Value");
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
        let continuous = port.delivery == Some(ControllerDelivery::Continuous);
        let response = if continuous {
            widgets::button::hold_action(
                ui,
                "Hold to apply",
                widgets::Action::Primary,
                reason.is_none(),
                ui.available_width(),
            )
        } else {
            let label = if matches!(payload, payload::Payload::Unit) {
                "Run"
            } else {
                "Apply"
            };
            widgets::button::action_with_min_width(
                ui,
                label,
                widgets::Action::Primary,
                reason.is_none() && !pending,
                ui.available_width(),
            )
        };
        let response =
            response.on_disabled_hover_text(reason.unwrap_or("Waiting for a command receipt."));
        let send = if continuous {
            let previous = self.held.as_ref().map(|(source, _)| *source);
            let Some(source) = held_input(ui, &response, previous).filter(|_| reason.is_none())
            else {
                self.release();
                feedback(ui, reason, status, "Release to stop sending.");
                return None;
            };
            ui.weak("Holding · Release to stop sending");
            let (_, held) = self.held.get_or_insert((source, value?));
            ui.ctx().request_repaint_after(Duration::from_millis(32));
            let now = Instant::now();
            if !pending && self.renew.is_none_or(|next| now >= next) {
                self.renew = Some(now + Duration::from_millis(65));
                Some(held.clone())
            } else {
                None
            }
        } else {
            feedback(ui, reason, status, "One-time command");
            value.filter(|_| response.clicked())
        };
        send.map(|value| Command {
            port,
            value,
            ttl_ms,
        })
    }
}

fn feedback(ui: &mut egui::Ui, unavailable: Option<&str>, status: Option<&str>, hint: &str) {
    if let Some(message) = unavailable {
        ui.weak(message);
    } else if let Some(status) = status {
        ui.weak(status).on_hover_text(
            "The input was accepted for delivery. Check the robot’s readings for its response.",
        );
    } else {
        ui.weak(hint);
    }
}

/// A held control ends when the initiating input is released. Another key,
/// keyboard repeat, or focus returning to the same button cannot take it over.
#[derive(Clone, Copy)]
pub(crate) enum PressSource {
    Pointer,
    Key(egui::Key),
}

pub(crate) fn held_input(
    ui: &egui::Ui,
    response: &egui::Response,
    previous: Option<PressSource>,
) -> Option<PressSource> {
    if !response.enabled()
        || !ui.is_rect_visible(response.rect)
        || egui::Popup::is_any_open(ui.ctx())
    {
        return None;
    }
    let pointer = response.is_pointer_button_down_on();
    let focused = response.has_focus();
    ui.input(|input| {
        if !input.focused || input.key_pressed(egui::Key::Escape) {
            return None;
        }
        let source = previous.or_else(|| {
            if pointer && input.pointer.primary_pressed() {
                return Some(PressSource::Pointer);
            }
            input.events.iter().find_map(|event| match event {
                egui::Event::Key {
                    key: key @ (egui::Key::Space | egui::Key::Enter),
                    pressed: true,
                    repeat: false,
                    modifiers,
                    ..
                } if focused && modifiers.is_none() => Some(PressSource::Key(*key)),
                _ => None,
            })
        })?;
        let held = match source {
            PressSource::Pointer => pointer && input.pointer.primary_down(),
            PressSource::Key(key) => focused && input.modifiers.is_none() && input.key_down(key),
        };
        held.then_some(source)
    })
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

pub(crate) fn chart<'a>(
    ui: &mut egui::Ui,
    schema: &Value,
    samples: impl Iterator<Item = (u64, &'a Value)>,
) {
    let (series, times) = fields(schema, samples);
    crate::analysis_ui::controller_charts(ui, &series, &times);
}

/// Poll the selected port and every State mounted as an independent chart.
/// Never drain an unselected event queue. One outstanding read per target
/// keeps chart count from multiplying the request rate.
#[derive(Default)]
pub(crate) struct Subscription {
    views: Vec<String>,
    last: Option<usize>,
}
impl Subscription {
    pub fn update(&mut self, views: &[String]) {
        self.views = views
            .iter()
            .filter(|v| v.starts_with("output/"))
            .cloned()
            .collect();
    }
    pub fn next(
        &mut self,
        ports: &[PublicControllerPort],
        selected: usize,
        owner: Option<&str>,
    ) -> usize {
        let first = self.last.map_or(selected, |i| i + 1);
        let port = (first..first + ports.len())
            .map(|i| i % ports.len())
            .find(|&i| {
                if i == selected {
                    return true;
                }
                let p = &ports[i];
                p.kind == ControllerPortKind::State
                    && self.views.iter().any(|key| {
                        let Some(path) = key.strip_prefix("output/") else {
                            return false;
                        };
                        let path = match owner {
                            Some(prefix) => {
                                path.strip_prefix(prefix).and_then(|s| s.strip_prefix('.'))
                            }
                            None => Some(path),
                        };
                        path.is_some_and(|s| {
                            s.strip_prefix(&p.name).is_some_and(|s| s.starts_with('/'))
                        })
                    })
            })
            .unwrap_or(selected);
        self.last = Some(port);
        port
    }
}
pub(crate) type OutputTracks = Vec<(String, Fields, Vec<u64>)>;
pub(crate) type Fields = std::collections::BTreeMap<String, Vec<(u64, f64)>>;
pub(crate) fn fields<'a>(
    schema: &Value,
    samples: impl Iterator<Item = (u64, &'a Value)>,
) -> (Fields, Vec<u64>) {
    let mut series = Fields::new();
    let mut times = Vec::new();
    for (time, sample) in samples {
        times.push(time);
        numeric_fields(&mut series, schema, sample, "", time);
    }
    (series, times)
}

/// Numeric fields already have a readout in the plot header. Keep any
/// other values (including structured data) visible alongside the status.
pub(crate) fn facts(ui: &mut egui::Ui, schema: &Value, payload: &Value) {
    if let Some(fields) = payload.as_object() {
        for (name, child) in fields {
            let shape = schema["variants"]
                .get(name)
                .unwrap_or(&schema["fields"][name]);
            if numeric(shape, child).is_some() {
                continue;
            }
            ui.weak(display_name(name));
            value(ui, shape, child);
        }
    } else if numeric(schema, payload).is_none() {
        value(ui, schema, payload);
    }
}

fn numeric(schema: &Value, payload: &Value) -> Option<f64> {
    match schema["type"].as_str() {
        Some("integer" | "float" | "quantity") => payload.as_f64(),
        _ => None,
    }
}

// Walk the same record and enum contracts used by the typed command editor.
// Do not turn missing fields or other variants into zero-valued samples.
fn numeric_fields(
    series: &mut std::collections::BTreeMap<String, Vec<(u64, f64)>>,
    schema: &Value,
    value: &Value,
    path: &str,
    time: u64,
) {
    if let Some(fields) = value.as_object() {
        for (key, child) in fields {
            let shape = schema["variants"]
                .get(key)
                .unwrap_or(&schema["fields"][key]);
            let label = if path.is_empty() {
                key.to_string()
            } else {
                format!("{path} › {key}")
            };
            numeric_fields(series, shape, child, &label, time);
        }
    } else if let Some(number) = numeric(schema, value) {
        let mut label = if path.is_empty() {
            "Value".to_owned()
        } else {
            path.to_owned()
        };
        if let Some(unit) = schema["unit"].as_str() {
            label.push(' ');
            label.push_str(unit);
        }
        series.entry(label).or_default().push((time, number));
    }
}

fn command_summary(ui: &mut egui::Ui, schema: &Value, payload: &Value) {
    if let Some(fields) = payload.as_object()
        && let Some(variants) = schema["variants"].as_object()
    {
        for (name, child) in fields {
            ui.strong(name);
            value(ui, &variants[name], child);
        }
    } else {
        value(ui, schema, payload);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_chart_tracks_variant_fields_and_ignores_absent_values() {
        let schema = serde_json::json!({"type":"enum","variants":{"Motion":{"type":"record","fields":{"speed":{"type":"quantity","unit":"m/s"}}},"Stop":{"type":"unit"}}});
        let mut history = std::collections::BTreeMap::new();
        numeric_fields(
            &mut history,
            &schema,
            &serde_json::json!({"Motion":{"speed":1.5}}),
            "",
            15,
        );
        numeric_fields(&mut history, &schema, &serde_json::json!("Stop"), "", 20);
        assert_eq!(history["Motion › speed m/s"], [(15, 1.5)]);
    }

    #[test]
    fn held_action_captures_a_stationary_press_across_the_click_timeout() {
        let ctx = egui::Context::default();
        crate::ui::typography::install(&ctx);
        let mut held = None;
        let mut frame = |time, events| {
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
                        0.,
                    );
                    held = held_input(ui, &response, held);
                    observed = Some((response.rect.center(), held.is_some()));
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

#[cfg(test)]
#[test]
fn subscriptions_keep_plotted_states_live_without_consuming_other_events() {
    let ports = ["status", "status.more", "alarm", "spare"].map(|name| PublicControllerPort {
        kind: if name == "alarm" {
            ControllerPortKind::Event
        } else {
            ControllerPortKind::State
        },
        name: name.into(),
        delivery: None,
        payload: Value::Null,
    });
    let mut reads = Subscription::default();
    for owner in [Some("bench"), None] {
        let prefix = owner.map_or("", |_| "bench.");
        reads.update(&[
            format!("output/{prefix}status.more/value"),
            format!("output/{prefix}alarm/count"),
            "output/other.spare/field".into(),
        ]);
        let indices: Vec<_> = (0..4).map(|_| reads.next(&ports, 0, owner)).collect();
        assert_eq!(indices, [0, 1, 0, 1]);
        reads.update(&[]);
        assert_eq!(reads.next(&ports, 2, owner), 2);
        assert_eq!(reads.next(&ports, 2, owner), 2);
    }
}
