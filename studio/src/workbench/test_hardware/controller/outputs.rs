//! Read and present the selected test's public Controller output.

use std::time::{Duration, Instant};

use bevy_egui::egui;
use phoxal_host::management::{
    self,
    hardware::{
        self, ControllerFreshness, ControllerObservation, ControllerPortKind, HardwareRun,
        HardwareState, PublicControllerPort,
    },
};

use crate::{
    preparation::Job,
    state::HardwareHost,
    ui::{controller, theme, widgets},
};

const REFRESH: Duration = Duration::from_millis(650);

#[derive(Default)]
pub(super) struct Outputs {
    pub(super) ports: Vec<PublicControllerPort>,
    pub(super) selected: usize,
    pub(super) subscription: controller::Subscription,
    phase: Phase,
    request: Option<Request>,
    reading: Option<Reading>,
    error: Option<String>,
    refresh_after: Option<Instant>,
    received_final: bool,
    trends: std::collections::BTreeMap<usize, std::collections::VecDeque<(u64, serde_json::Value)>>,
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
            match result {
                Ok(data) => {
                    let trend = self.trends.entry(request.port).or_default();
                    if data.kind == ControllerPortKind::State
                        && let Some(sample) = data.samples.last()
                        && trend
                            .back()
                            .is_none_or(|(time, _)| *time < sample.stamp.published_at_ns)
                        && let Ok(value) = serde_json::from_str(sample.payload.get())
                    {
                        if trend.len() >= 600 {
                            trend.pop_front();
                        }
                        trend.push_back((sample.stamp.published_at_ns, value));
                    }
                    if selected {
                        self.received_final = request.phase == Phase::Ended && !data.live;
                        self.reading = Some(Reading {
                            data,
                            sent: request.sent,
                        });
                        self.error = None;
                    }
                }
                Err(error) if selected => self.error = Some(error),
                Err(_) => {}
            }
            if request.phase == phase && (selected || phase == Phase::Active) {
                self.refresh_after = Some(now + REFRESH);
            }
            self.request = None;
        }
        let Some(host) = host else {
            return;
        };
        if !matches!(phase, Phase::Active | Phase::Ended) || self.received_final {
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
        let index = if phase == Phase::Active {
            self.subscription.next(&self.ports, self.selected, None)
        } else {
            self.selected
        };
        let Some(port) = self.ports.get(index) else {
            return;
        };
        let port = port.name.clone();
        let host = host.clone();
        self.request = Some(Request {
            port: index,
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

    pub(super) fn fields(&self) -> controller::OutputTracks {
        self.trends
            .iter()
            .filter_map(|(index, samples)| {
                let port = self.ports.get(*index)?;
                let (fields, times) = controller::fields(
                    &port.payload,
                    samples.iter().map(|(time, value)| (*time, value)),
                );
                Some((port.name.clone(), fields, times))
            })
            .collect()
    }

    pub(super) fn select(&mut self, selected: usize) {
        if self.selected != selected {
            self.selected = selected;
            self.refresh_after = None;
            self.received_final = false;
            self.reading = None;
            self.error = None;
        }
    }

    pub(super) fn display(&mut self, ui: &mut egui::Ui, connected: bool) {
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
        ui.scope(|ui| {
            let Some(latest) = snapshot.samples.last() else {
                ui.weak(if self.phase == Phase::Ended && self.received_final {
                    "No samples captured during this test."
                } else {
                    "No samples received yet."
                });
                return;
            };
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(status.color(), status.label(snapshot.kind));
                if snapshot.kind == ControllerPortKind::State {
                    ui.weak(format!(
                        "Published at {}",
                        time(latest.stamp.published_at_ns)
                    ));
                    if let Some(deadline) = latest.stamp.valid_until_ns {
                        ui.weak(format!("· Valid until {}", time(deadline)));
                    }
                    if let Ok(value) = serde_json::from_str(latest.payload.get()) {
                        controller::facts(ui, &self.ports[self.selected].payload, &value);
                    }
                }
            });
            if snapshot.kind == ControllerPortKind::State {
                let port = &self.ports[self.selected];
                controller::chart(
                    ui,
                    &port.payload,
                    self.trends
                        .get(&self.selected)
                        .into_iter()
                        .flatten()
                        .map(|(time, value)| (*time, value)),
                );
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
                            |ui| {
                                if let Ok(value) = serde_json::from_str(sample.payload.get()) {
                                    controller::value(
                                        ui,
                                        &self.ports[self.selected].payload,
                                        &value,
                                    );
                                }
                            },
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
}
