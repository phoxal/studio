//! Public Controller for the captured program run.

use super::*;
use crate::{
    powered::live,
    ui::controller::{self, Deck},
};
use phoxal::model::identity::ExecutionIdentity;
use phoxal_host::management::hardware::{
    ControllerDelivery, ControllerPortKind, PublicControllerPort,
};
use std::{
    collections::{BTreeMap, VecDeque},
    time::{Duration, Instant},
};
use tokio::sync::oneshot;

#[derive(Default)]
pub(crate) struct LiveControls {
    identity: Option<ExecutionIdentity>,
    selected: String,
    other_decks: BTreeMap<String, Deck>,
    deck: Deck,
    commands: Vec<PublicControllerPort>,
    outputs: Vec<PublicControllerPort>,
    owner: String,
    targets: Vec<(String, String, String)>,
    output: usize,
    polling: usize,
    pub(crate) subscription: controller::Subscription,
    readings: BTreeMap<String, Output>,
    reading: Option<oneshot::Receiver<Result<live::Receipt, String>>>,
    command: Option<oneshot::Receiver<Result<live::Receipt, String>>>,
    next_poll: Option<Instant>,
}
#[derive(Default)]
struct Output {
    samples: VecDeque<live::Sample>,
    error: Option<String>,
}

fn receive(
    receiver: &mut Option<oneshot::Receiver<Result<live::Receipt, String>>>,
) -> Option<Result<live::Receipt, String>> {
    let result = match receiver.as_mut()?.try_recv() {
        Ok(result) => result,
        Err(oneshot::error::TryRecvError::Empty) => return None,
        Err(oneshot::error::TryRecvError::Closed) => Err("The run ended before replying.".into()),
    };
    *receiver = None;
    Some(result)
}

pub(crate) fn visible(editor: &Editor) -> bool {
    scene_visible(editor)
        && !crate::scenario_ui::visual_active(editor)
        && editor.run.state.mode != Mode::Stopped
        && editor
            .displayed_capture()
            .is_some_and(|(prepared, _)| !prepared.powered.live_catalog.is_empty())
}

pub(crate) fn prepare(editor: &mut Editor) {
    if !visible(editor) {
        editor.run.live_controls.release();
        return;
    }
    let run = &editor.run.state;
    let Some((prepared, obs)) = run.prepared.as_ref().zip(run.observation.as_ref()) else {
        return;
    };
    if editor.run.live_controls.identity.as_ref() == Some(&obs.identity) {
        return;
    }
    let mut targets = vec![];
    for occurrence in &prepared.root.occurrences {
        let Some(path) =
            crate::source::RelativeOccurrencePath::from_instances(&occurrence.path.instances)
        else {
            continue;
        };
        let owner = path.to_string();
        if !prepared
            .powered
            .live_catalog
            .iter()
            .any(|p| p.target.split_once('.').is_some_and(|(id, _)| id == owner))
        {
            continue;
        }
        let doc = &prepared.root.definitions[&occurrence.source].document;
        let label = prepared
            .graph
            .named_scope(&occurrence.path.instances)
            .unwrap_or(&doc.header().name);
        let label = label.rsplit(" / ").next().unwrap_or(label);
        targets.push((
            owner.clone(),
            label.to_owned(),
            occurrence.definition.to_string(),
        ));
    }

    let mut counts = BTreeMap::new();
    for (_, label, _) in &targets {
        *counts.entry(label.clone()).or_insert(0) += 1;
    }
    for (id, label, _) in &mut targets {
        if counts[label] > 1 {
            *label = format!("{label} · {id}");
        }
    }
    let old = &editor.run.live_controls;
    let index = targets
        .iter()
        .position(|(id, _, _)| *id == old.selected)
        .unwrap_or_default();
    let mut panel = LiveControls {
        identity: Some(obs.identity.clone()),
        targets,
        ..Default::default()
    };
    panel.set_owner(index, prepared);
    editor.run.live_controls = panel;
}

impl LiveControls {
    pub(crate) fn holding(&self) -> bool {
        self.deck.holding()
    }

    pub(crate) fn release(&mut self) {
        self.deck.release();
    }

    fn set_owner(&mut self, index: usize, prepared: &crate::run::Prepared) {
        let Some((id, _, owner)) = self.targets.get(index) else {
            return;
        };
        if !self.selected.is_empty() {
            self.deck.release();
            self.other_decks.insert(
                std::mem::take(&mut self.selected),
                std::mem::take(&mut self.deck),
            );
        }
        self.selected = id.clone();
        self.owner = owner.clone();
        (self.commands, self.outputs) = controller::ports(
            prepared
                .powered
                .live_catalog
                .iter()
                .filter(|p| p.target.split_once('.').is_some_and(|(n, _)| n == id))
                .map(|p| p.contract.clone())
                .collect(),
        );
        self.deck = self.other_decks.remove(id).unwrap_or_else(|| {
            let mut deck = Deck::default();
            deck.output = self
                .outputs
                .iter()
                .position(|p| p.kind == ControllerPortKind::State)
                .unwrap_or_default();
            deck
        });
        self.reset_output();
    }
    fn target(&self, port: &PublicControllerPort) -> String {
        format!("{}.{}", self.selected, port.name)
    }
    fn reset_output(&mut self) {
        self.reading = None;
        self.next_poll = None;
        self.output = self.deck.output;
    }
}

pub(super) fn browser(ui: &mut egui::Ui, editor: &mut Editor, query: &str) -> usize {
    if !visible(editor) {
        return 0;
    }
    let panel = &mut editor.run.live_controls;
    if panel.targets.is_empty() {
        return 0;
    }
    let current = panel
        .targets
        .iter()
        .position(|(id, _, _)| *id == panel.selected)
        .unwrap_or_default();
    if panel.targets.len() > 1 {
        let mut index = current;
        ui.add_enabled_ui(panel.command.is_none(), |ui| {
            widgets::form::choice(
                ui,
                "controller-target",
                "Controller",
                &panel.targets[current].1,
                |ui| {
                    for (i, (_, name, _)) in panel.targets.iter().enumerate() {
                        widgets::form::menu_choice(ui, &mut index, i, name);
                    }
                },
            )
        });
        if index != current
            && let Some(prepared) = editor.run.state.prepared.as_ref()
        {
            panel.set_owner(index, prepared);
        }
    } else {
        ui.weak(&panel.targets[0].1);
    }
    let (clicked, count) = panel
        .deck
        .browser(ui, &panel.commands, &panel.outputs, query);
    if clicked {
        if panel.deck.output != panel.output {
            panel.reset_output();
        }
        if panel.deck.input.is_some() && !editor.run.replay.active() {
            crate::workbench::show_controller_commands(editor);
        }
        crate::workbench::show_controller_data(editor);
    }
    ui.separator();
    count
}

pub(crate) fn has_commands(editor: &Editor) -> bool {
    !editor.run.live_controls.commands.is_empty()
}

pub(crate) fn has_outputs(editor: &Editor) -> bool {
    !editor.run.live_controls.outputs.is_empty()
}

pub(crate) fn panel(
    root: &mut egui::Ui,
    editor: &mut Editor,
    rect: egui::Rect,
    data: Option<&mut egui::Rect>,
) {
    if !visible(editor) {
        return;
    }
    let Some((prepared, obs)) = editor.displayed_capture() else {
        return;
    };
    let identity = obs.identity.clone();
    let ttl = 250.max(prepared.environment.step_ns.div_ceil(1_000_000) + 1);
    let ready = editor.run.state.mode == Mode::Running
        && !editor.run.state.resetting
        && !editor.run.preparing;
    let mut panel = std::mem::take(&mut editor.run.live_controls);
    if let Some(result) = receive(&mut panel.command) {
        if let Ok(receipt) = &result
            && !panel.deck.renewing(&panel.commands, receipt.time_ns)
        {
            editor
                .run
                .replay
                .mark(receipt.time_ns, format!("Command · {}", receipt.target));
        }
        panel.deck.resolve(result.map(|receipt| receipt.time_ns));
    }
    if !ready {
        // Drop queued reads on Pause, retaining the last actual publication or fault.
        panel.reading = None;
        panel.next_poll = None;
    }
    if let Some(result) = receive(&mut panel.reading) {
        if let Some(port) = panel.outputs.get(panel.polling) {
            let target = panel.target(port);
            panel.readings.entry(target).or_default().error = result.as_ref().err().cloned();
        }
        if let Ok(live::Receipt {
            target,
            result:
                live::ResultValue::Observed {
                    sample: Some(sample),
                },
            ..
        }) = result
        {
            let samples = &mut panel.readings.entry(target).or_default().samples;
            if panel
                .outputs
                .get(panel.polling)
                .is_some_and(|port| port.kind == ControllerPortKind::Event)
                || samples
                    .back()
                    .is_none_or(|entry| entry.stamp != sample.stamp)
            {
                if samples.len() >= 1200 {
                    samples.pop_front();
                }
                if panel
                    .outputs
                    .get(panel.polling)
                    .is_some_and(|p| p.kind == ControllerPortKind::Event)
                {
                    editor.run.replay.mark(
                        sample.stamp.published_at_ns,
                        format!("Event · {}", panel.outputs[panel.polling].name),
                    );
                }
                samples.push_back(sample);
            }
        }
    }
    let request = |target, action| {
        let (reply, receive) = oneshot::channel();
        editor.run.queue_public_port(
            identity.clone(),
            crate::powered::live::Source::Desktop,
            live::Call { target, action },
            Instant::now() + Duration::from_millis(300),
            reply,
        );
        receive
    };

    let system = panel
        .targets
        .iter()
        .find(|(id, _, _)| id == &panel.selected)
        .map(|(_, label, _)| label.clone())
        .unwrap_or_default();
    if editor.run.replay.active()
        || panel.commands.is_empty()
        || !controller::floating(root, rect, data, &system, |ui| {
            if let Some(command) = panel.deck.show(
                ui,
                &panel.commands,
                &mut editor.preferences,
                &panel.owner,
                (!ready).then_some(if editor.run.state.mode == Mode::Paused {
                    "Resume to use the Controller."
                } else {
                    "Playback inactive."
                }),
                ttl,
            ) {
                panel.deck.submitted(&command.port.name, &command.value);
                panel.command = Some(request(
                    panel.target(command.port),
                    live::Operation::Send {
                        payload: command.value,
                        valid_for_ms: command.ttl_ms,
                        continuous: command.port.delivery == Some(ControllerDelivery::Continuous),
                    },
                ));
            }
        })
    {
        panel.deck.release();
    }
    let now = Instant::now();
    if ready
        && panel.reading.is_none()
        && panel.command.is_none()
        && panel.next_poll.is_none_or(|next| now >= next)
        && panel.output < panel.outputs.len()
    {
        panel.polling =
            panel
                .subscription
                .next(&panel.outputs, panel.output, Some(&panel.selected));
        let port = &panel.outputs[panel.polling];
        panel.reading = Some(request(
            panel.target(port),
            live::Operation::Read {
                event: port.kind == ControllerPortKind::Event,
            },
        ));
        panel.next_poll = Some(now + Duration::from_millis(32));
    }
    if panel.command.is_some() || panel.reading.is_some() {
        root.ctx().request_repaint_after(Duration::from_millis(32));
    }
    if std::mem::take(&mut panel.deck.reveal) {
        crate::workbench::show_controller_data(editor);
    }
    editor.run.live_controls = panel;
}

pub(crate) fn fields(editor: &Editor) -> controller::OutputTracks {
    let panel = &editor.run.live_controls;
    panel
        .outputs
        .iter()
        .filter(|p| p.kind == ControllerPortKind::State)
        .filter_map(|port| {
            let target = panel.target(port);
            let samples = &panel.readings.get(&target)?.samples;
            let (fields, times) = controller::fields(
                &port.payload,
                samples
                    .iter()
                    .map(|s| (s.stamp.published_at_ns, &s.payload)),
            );
            Some((target, fields, times))
        })
        .collect()
}

pub(crate) fn picker(ui: &mut egui::Ui, editor: &mut Editor) {
    let panel = &mut editor.run.live_controls;
    panel.deck.picker(ui, &panel.commands, &panel.outputs);
    if panel.deck.output != panel.output {
        panel.reset_output();
    }
}

pub(crate) fn data(ui: &mut egui::Ui, editor: &mut Editor) {
    let cursor = editor.run.replay.time();
    let time = editor
        .displayed_run()
        .observation
        .as_ref()
        .map_or(0, |obs| obs.time_ns);
    let panel = &mut editor.run.live_controls;
    egui::ScrollArea::vertical()
        .id_salt((
            "public-signals",
            &panel.selected,
            &panel.deck.input,
            panel.output,
        ))
        .auto_shrink([false, false])
        .show(ui, |ui| {
            if panel
                .deck
                .history(ui, &panel.commands, "Simulation time", cursor)
            {
                return;
            }
            let Some(port) = panel.outputs.get(panel.output) else {
                return;
            };
            let reading = panel.readings.get(&panel.target(port));
            let error = reading
                .filter(|_| cursor.is_none())
                .and_then(|r| r.error.as_deref());
            let Some(samples) = reading.map(|r| &r.samples).filter(|s| !s.is_empty()) else {
                if let Some(error) = error {
                    ui.colored_label(theme::WARNING.color(), error);
                    return;
                }
                ui.weak(if editor.run.state.mode == Mode::Paused {
                    "Resume playback to sample this output."
                } else {
                    "Awaiting a publication"
                });
                return;
            };
            let samples = samples
                .iter()
                .filter(|s| cursor.is_none_or(|t| s.stamp.published_at_ns <= t));
            let Some(latest) = samples.clone().next_back() else {
                ui.weak("No sample at this time.");
                return;
            };
            if port.kind == ControllerPortKind::Event {
                if let Some(error) = error {
                    ui.colored_label(theme::WARNING.color(), error);
                }
                for (i, sample) in samples.rev().take(24).enumerate() {
                    ui.push_id(i, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.weak(format!(
                                "{:.3} s",
                                sample.stamp.published_at_ns as f64 / 1e9
                            ));
                            controller::value(ui, &port.payload, &sample.payload);
                        });
                    });
                }
            } else {
                let stale = latest
                    .stamp
                    .valid_until_ns
                    .is_some_and(|until| time >= until);
                let (status, color) = if cursor.is_some() {
                    ("Replay", theme::WARNING.color())
                } else if stale {
                    ("Stale", theme::WARNING.color())
                } else if editor.run.state.mode == Mode::Running && error.is_none() {
                    ("Live", theme::SUCCESS.color())
                } else {
                    ("Last received", theme::SECONDARY.color())
                };
                ui.horizontal_wrapped(|ui| {
                    if let Some(error) = error {
                        ui.colored_label(theme::WARNING.color(), "Output unavailable")
                            .on_hover_text(error);
                        ui.separator();
                    }
                    ui.colored_label(color, status);
                    ui.weak(format!(
                        "{:.3} s",
                        latest.stamp.published_at_ns as f64 / 1e9
                    ));
                    controller::facts(ui, &port.payload, &latest.payload);
                });
                controller::chart(
                    ui,
                    &port.payload,
                    samples.map(|sample| (sample.stamp.published_at_ns, &sample.payload)),
                );
            }
        });
}
