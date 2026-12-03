//! Read and present the selected test's public Controller output.

use std::time::{Duration, Instant};

use bevy_egui::egui;
use phoxal_host::management::{
    self,
    hardware::{
        self, ControllerFreshness, ControllerObservation, ControllerPortKind, ControllerSample,
        HardwareRun, HardwareState, PublicControllerPort,
    },
};

use crate::{
    preparation::Job,
    state::HardwareHost,
    ui::{theme, widgets},
};

const REFRESH: Duration = Duration::from_millis(650);

#[derive(Default)]
pub(super) struct Outputs {
    ports: Vec<PublicControllerPort>,
    selected: usize,
    phase: Phase,
    request: Option<Request>,
    reading: Option<Reading>,
    error: Option<String>,
    refresh_after: Option<Instant>,
    received_final: bool,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Phase {
    #[default]
    Waiting,
    Active,
    Stopping,
    Ended,
}

struct Request {
    port: usize,
    phase: Phase,
    sent: Instant,
    job: Job<ControllerObservation>,
}

struct Reading {
    data: ControllerObservation,
    sent: Instant,
}

impl Outputs {
    pub(super) fn set_ports(&mut self, ports: Vec<PublicControllerPort>) {
        self.selected = ports
            .iter()
            .position(|port| port.kind == ControllerPortKind::State)
            .unwrap_or_default();
        self.ports = ports;
    }

    pub(super) fn has_ports(&self) -> bool {
        !self.ports.is_empty()
    }

    pub(super) fn poll(
        &mut self,
        run: &HardwareRun,
        host: Option<&HardwareHost>,
        visible: bool,
        ctx: &egui::Context,
    ) {
        let phase = match run.state {
            HardwareState::Active { .. } => Phase::Active,
            HardwareState::Stopping => Phase::Stopping,
            HardwareState::Stopped { .. } | HardwareState::Faulted { .. } => Phase::Ended,
            _ => Phase::Waiting,
        };
        if self.phase != phase {
            self.phase = phase;
            self.refresh_after = None;
        }
        let now = Instant::now();
        if let Some(request) = &mut self.request
            && let Some(result) = request.job.poll()
        {
            let selected = request.port == self.selected;
            if selected {
                match result {
                    Ok(data) => {
                        self.received_final = request.phase == Phase::Ended && !data.live;
                        self.reading = Some(Reading {
                            data,
                            sent: request.sent,
                        });
                        self.error = None;
                    }
                    Err(error) => self.error = Some(error),
                }
                if request.phase == phase {
                    self.refresh_after = Some(now + REFRESH);
                }
            }
            self.request = None;
        }
        let Some((host, port)) = host.zip(self.ports.get(self.selected)) else {
            return;
        };
        if !visible || !matches!(phase, Phase::Active | Phase::Ended) || self.received_final {
            return;
        }
        if self.request.is_some() {
            ctx.request_repaint_after(Duration::from_millis(55));
            return;
        }
        if let Some(after) = self.refresh_after.filter(|&after| after > now) {
            ctx.request_repaint_after(after - now);
            return;
        }
        let id = run.id.clone();
        let port = port.name.clone();
        let host = host.clone();
        self.request = Some(Request {
            port: self.selected,
            phase,
            sent: now,
            job: Job::spawn(move |_| {
                management::runtime()?.block_on(hardware::observe(
                    &host.enrollment,
                    host.address,
                    &id,
                    &port,
                ))
            }),
        });
        ctx.request_repaint_after(Duration::from_millis(55));
    }

    pub(super) fn show(&mut self, ui: &mut egui::Ui, connected: bool) {
        let mut selected = self.selected;
        widgets::form::choice(
            ui,
            "controller-output",
            "Output",
            &port_label(&self.ports[selected]),
            |ui| {
                for (index, port) in self.ports.iter().enumerate() {
                    widgets::form::menu_choice(ui, &mut selected, index, &port_label(port));
                }
            },
        );
        if self.selected != selected {
            self.selected = selected;
            self.refresh_after = None;
            self.received_final = false;
            self.reading = None;
            self.error = None;
            ui.ctx().request_repaint();
        }
        if !connected {
            ui.colored_label(theme::WARNING.color(), "Output connection lost");
        } else if let Some(error) = &self.error {
            ui.colored_label(theme::WARNING.color(), "Couldn’t refresh this output");
            widgets::diagnostics::disclosure(ui, "Details", error);
        }
        let Some(reading) = &self.reading else {
            if connected && self.error.is_none() {
                ui.weak(match self.phase {
                    Phase::Waiting => "Controller samples appear once the test runs.",
                    Phase::Active => "Waiting for the first sample…",
                    Phase::Stopping => "Waiting for the Host to finish stopping…",
                    Phase::Ended => "Loading samples from the completed test…",
                });
            }
            return;
        };
        let snapshot = &reading.data;
        let now = Instant::now();
        let status = reading.status(self.phase, connected && self.error.is_none(), now);
        if status == Status::Live
            && let Some(deadline) = snapshot
                .samples
                .last()
                .and_then(|sample| sample.stamp.valid_until_ns)
        {
            ui.ctx().request_repaint_after(Duration::from_nanos(
                deadline.saturating_sub(reading.estimated_host_time(now)),
            ));
        }
        ui.add_space(4.);
        widgets::surface::Surface::Card
            .frame()
            .inner_margin(12.)
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                let Some(latest) = snapshot.samples.last() else {
                    ui.weak(if self.phase == Phase::Ended && self.received_final {
                        "No samples captured during this test."
                    } else {
                        "No samples received yet."
                    });
                    return;
                };
                ui.colored_label(status.color(), status.label(snapshot.kind));
                ui.add_space(3.);
                if snapshot.kind == ControllerPortKind::State {
                    state_value(ui, latest);
                    ui.horizontal_wrapped(|ui| {
                        ui.weak(format!(
                            "Published at {}",
                            time(latest.stamp.published_at_ns)
                        ));
                        if let Some(deadline) = latest.stamp.valid_until_ns {
                            ui.weak(format!("· Valid until {}", time(deadline)));
                        }
                    });
                } else {
                    if snapshot.evicted != 0 {
                        ui.weak(format!("{} older events dropped", snapshot.evicted));
                    }
                    ui.add_space(4.);
                    event_row(ui, egui::RichText::new("Time").weak(), |ui| {
                        ui.weak("Value");
                    });
                    for sample in snapshot.samples.iter().rev() {
                        ui.push_id(sample.sequence, |ui| {
                            event_row(
                                ui,
                                egui::RichText::new(time(sample.stamp.published_at_ns)).monospace(),
                                |ui| event_value(ui, sample),
                            );
                        });
                    }
                }
            });
        if snapshot.capture_omitted != 0 {
            ui.colored_label(
                theme::WARNING.color(),
                format!(
                    "{} transfers missed across all outputs",
                    snapshot.capture_omitted
                ),
            );
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Status {
    Live,
    Stale,
    RecentEvents,
    Retained,
    LastReceived,
}

impl Status {
    fn label(&self, kind: ControllerPortKind) -> &'static str {
        match self {
            Self::Live => "Live",
            Self::Stale => "Stale",
            Self::RecentEvents => "Recent events",
            Self::Retained if kind == ControllerPortKind::Event => "Retained events",
            Self::Retained => "Retained value",
            Self::LastReceived if kind == ControllerPortKind::Event => "Last received events",
            Self::LastReceived => "Last received value",
        }
    }

    fn color(&self) -> egui::Color32 {
        match self {
            Self::Live => theme::SUCCESS.color(),
            Self::Stale | Self::LastReceived => theme::WARNING.color(),
            _ => theme::SECONDARY.color(),
        }
    }
}

impl Reading {
    fn status(&self, phase: Phase, connected: bool, now: Instant) -> Status {
        if phase == Phase::Ended && !self.data.live {
            return Status::Retained;
        }
        if phase != Phase::Active || !connected || !self.data.live {
            return Status::LastReceived;
        }
        if self.data.kind == ControllerPortKind::Event {
            return Status::RecentEvents;
        }
        let estimated = self.estimated_host_time(now);
        if self.data.samples.last().is_some_and(|sample| {
            sample.freshness == ControllerFreshness::Fresh && sample.stamp.live_at(estimated)
        }) {
            Status::Live
        } else {
            Status::Stale
        }
    }

    fn estimated_host_time(&self, now: Instant) -> u64 {
        // The Host sampled between the request and its reply. Use the send time
        // to avoid carrying a fresh label past the earliest possible expiration.
        let elapsed =
            u64::try_from(now.saturating_duration_since(self.sent).as_nanos()).unwrap_or(u64::MAX);
        self.data
            .observed_at_ns
            .unwrap_or_default()
            .saturating_add(elapsed)
    }
}

fn port_label(port: &PublicControllerPort) -> String {
    let kind = if port.kind == ControllerPortKind::Event {
        "Event"
    } else {
        "State"
    };
    format!("{} · {kind}", port.name)
}

fn state_value(ui: &mut egui::Ui, sample: &ControllerSample) {
    if let Some(fields) = scalar_fields(sample.payload.get()) {
        egui::Grid::new("controller-state-fields")
            .spacing([18., 3.])
            .show(ui, |ui| {
                for (name, value) in fields {
                    ui.weak(name);
                    ui.monospace(value);
                    ui.end_row();
                }
            });
    } else {
        raw_value(ui, sample);
    }
}

fn event_value(ui: &mut egui::Ui, sample: &ControllerSample) {
    if let Some(fields) = scalar_fields(sample.payload.get()).filter(|fields| fields.len() == 1) {
        let (name, value) = &fields[0];
        ui.monospace(format!("{name} = {value}"));
    } else {
        raw_value(ui, sample);
    }
}

fn event_row(ui: &mut egui::Ui, time: egui::RichText, value: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal_top(|ui| {
        ui.allocate_ui_with_layout(
            egui::vec2(92., 0.),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.set_min_width(92.);
                ui.add(egui::Label::new(time).wrap_mode(egui::TextWrapMode::Extend));
            },
        );
        ui.add_space(10.);
        ui.vertical(value);
    });
}

fn scalar_fields(payload: &str) -> Option<Vec<(String, String)>> {
    if payload.len() > 160 {
        return None;
    }
    let serde_json::Value::Object(fields) = serde_json::from_str(payload).ok()? else {
        return None;
    };
    if fields.is_empty() || fields.len() > 6 {
        return None;
    }
    fields
        .into_iter()
        .map(|(name, value)| {
            if name.chars().count() > 24 || value.is_object() || value.is_array() {
                return None;
            }
            let value = value.to_string();
            (value.chars().count() <= 32).then_some((name, value))
        })
        .collect()
}

fn raw_value(ui: &mut egui::Ui, sample: &ControllerSample) {
    let value = sample.payload.get();
    if value.chars().count() <= 30 {
        ui.monospace(value);
        return;
    }
    egui::CollapsingHeader::new("Payload details")
        .id_salt(sample.sequence)
        .show(ui, |ui| {
            ui.monospace(value);
        });
}

fn time(ns: u64) -> String {
    format!("{:.3} s", Duration::from_nanos(ns).as_secs_f64())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state_reading(at: Instant) -> Reading {
        let report = serde_json::json!({
            "schema": 1,
            "test": "test",
            "port": "requested",
            "kind": "state",
            "live": true,
            "observed_at_ns": 10,
            "evicted": 0,
            "capture_omitted": 0,
            "samples": [{
                "sequence": 1,
                "stamp": { "epoch": { "run": 1, "host": 1 }, "published_at_ns": 5, "valid_until_ns": 15 },
                "freshness": "fresh",
                "payload": { "on": true },
            }],
        });
        Reading {
            data: serde_json::from_str(&report.to_string()).unwrap(),
            sent: at,
        }
    }

    #[test]
    fn expiry_disconnect_and_release_have_distinct_status() {
        let sent = Instant::now();
        let mut reading = state_reading(sent);
        assert_eq!(
            reading.status(Phase::Active, true, sent + Duration::from_nanos(4)),
            Status::Live
        );
        assert_eq!(
            reading.status(Phase::Active, true, sent + Duration::from_nanos(5)),
            Status::Stale
        );
        assert_eq!(
            reading.status(Phase::Active, false, sent),
            Status::LastReceived
        );
        assert_eq!(
            reading.status(Phase::Stopping, true, sent),
            Status::LastReceived
        );
        assert_eq!(
            reading.status(Phase::Ended, true, sent),
            Status::LastReceived
        );
        reading.data.live = false;
        assert_eq!(reading.status(Phase::Ended, true, sent), Status::Retained);
    }

    #[test]
    fn scalar_previews_preserve_values_and_keep_complex_payloads_for_inspection() {
        assert_eq!(
            scalar_fields(r#"{"on":true,"power":0.25}"#).unwrap(),
            vec![
                ("on".into(), "true".into()),
                ("power".into(), "0.25".into())
            ]
        );
        assert!(scalar_fields(r#"{"axes":[1,2,3]}"#).is_none());
        assert!(
            scalar_fields(r#"{"label":"a field too long to use inline without wrapping"}"#)
                .is_none()
        );
    }
}
