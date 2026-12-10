//! Public Controller for the captured free simulation.

use super::*;
use crate::{
    powered::live,
    ui::controller::{self, CommandForm},
};
use phoxal::model::identity::ExecutionIdentity;
use phoxal_host::management::hardware::{
    ControllerDelivery, ControllerPortKind, PublicControllerPort,
};
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};
use tokio::sync::oneshot;

#[derive(Default)]
pub(crate) struct LiveControls {
    open: Option<bool>,
    identity: Option<ExecutionIdentity>,
    selected: String,
    form: CommandForm,
    output: usize,
    samples: VecDeque<live::Sample>,
    reading: Option<oneshot::Receiver<Result<live::Receipt, String>>>,
    command: Option<oneshot::Receiver<Result<live::Receipt, String>>>,
    next_poll: Option<Instant>,
    status: Option<Result<String, String>>,
    read_error: Option<String>,
}

pub(crate) fn visible(editor: &Editor) -> bool {
    scene_visible(editor)
        && !crate::scenario_ui::visual_active(editor)
        && editor.run.state.mode != Mode::Stopped
        && editor.run.live_controls.open.unwrap_or(true)
        && editor
            .displayed_capture()
            .is_some_and(|(prepared, _)| !prepared.powered.live_catalog.is_empty())
}

pub(super) fn toggle(ui: &mut egui::Ui, editor: &mut Editor) {
    if !scene_visible(editor)
        || crate::scenario_ui::visual_active(editor)
        || editor.run.state.mode == Mode::Stopped
    {
        return;
    }
    let Some((prepared, _)) = editor.displayed_capture() else {
        return;
    };
    if prepared.powered.live_catalog.is_empty() {
        return;
    }
    let open = editor.run.live_controls.open.get_or_insert(true);
    if widgets::form::toggle_choice(ui, "Controller", *open).clicked() {
        *open = !*open;
    }
}

pub(crate) fn window(ctx: &egui::Context, editor: &mut Editor) {
    if !scene_visible(editor)
        || crate::scenario_ui::visual_active(editor)
        || editor.run.state.mode == Mode::Stopped
    {
        return;
    }
    let Some((prepared, observation)) = editor.displayed_capture() else {
        return;
    };
    let catalog = prepared.powered.live_catalog.clone();
    if catalog.is_empty() {
        return;
    }
    let identity = observation.identity.clone();
    let time_ns = observation.time_ns;
    let labels: std::collections::BTreeMap<_, _> = prepared
        .root
        .occurrences
        .iter()
        .filter_map(|occurrence| {
            let path =
                crate::source::RelativeOccurrencePath::from_instances(&occurrence.path.instances)?;
            let name = prepared
                .graph
                .named_scope(&occurrence.path.instances)?
                .to_owned();
            let kind = prepared.root.definitions[&occurrence.source]
                .document
                .kind()
                .label();
            Some((path.to_string(), format!("{name} · {kind}")))
        })
        .collect();
    let label = |owner: &str| {
        labels
            .get(owner)
            .map_or_else(|| owner.to_owned(), Clone::clone)
    };
    let step_ms = prepared.environment.step_ns.div_ceil(1_000_000);
    let mut panel = std::mem::take(&mut editor.run.live_controls);
    if panel.identity.as_ref() != Some(&identity) {
        panel = LiveControls {
            identity: Some(identity.clone()),
            selected: panel.selected,
            open: panel.open,
            ..Default::default()
        };
    }
    let mut open = panel.open.unwrap_or(true);
    let ready = editor.run.state.mode == Mode::Running
        && !editor.run.state.resetting
        && !editor.run.preparing;
    if !ready {
        panel.command = None;
        panel.reading = None;
        panel.read_error = None;
    }
    let viewport = editor.canvas.shrink(8.);
    if viewport.height() < 150. || viewport.width() < 220. {
        editor.run.live_controls = panel;
        return;
    }
    if let Some(response) = egui::Window::new("Controller")
        .id(egui::Id::new("simulation-controller"))
        .open(&mut open)
        .default_pos(viewport.left_top())
        .constrain_to(viewport)
        .collapsible(false)
        .default_width(270.)
        .default_height((viewport.height() * 0.85).min(510.))
        .min_width(210.)
        .max_width(360.)
        .max_height((viewport.height() - 48.).max(100.))
        .vscroll(true)
        .show(ctx, |ui| {
            let mut owners = catalog
                .iter()
                .filter_map(|port| port.target.split_once('.').map(|(owner, _)| owner))
                .collect::<Vec<_>>();
            owners.sort_unstable_by_key(|owner| (owner.matches('/').count(), *owner));
            owners.dedup();
            let current = owners
                .iter()
                .position(|owner| *owner == panel.selected)
                .unwrap_or_default();
            let mut index = current;
            if owners.len() > 1 {
                widgets::form::choice(
                    ui,
                    "controller-target",
                    "API target",
                    &label(owners[current]),
                    |ui| {
                        for (i, owner) in owners.iter().enumerate() {
                            widgets::form::menu_choice(ui, &mut index, i, &label(owner));
                        }
                    },
                );
            } else {
                ui.weak(label(owners[current]));
            }
            if owners[index] != panel.selected {
                panel.selected = owners[index].to_owned();
                panel.form = Default::default();
                panel.reset_outputs();
                panel.command = None;
                panel.status = None;
            }
            if let Some(result) = receive(&mut panel.command) {
                panel.status = Some(result.map(|_| "Command staged".into()));
            }
            let (commands, outputs): (Vec<_>, Vec<_>) = catalog
                .iter()
                .filter(|port| {
                    port.target
                        .split_once('.')
                        .is_some_and(|(owner, _)| owner == panel.selected)
                })
                .map(|port| port.contract.clone())
                .partition(|port| port.kind == ControllerPortKind::Command);
            let request = |port: &PublicControllerPort, action| {
                let (reply, receive) = oneshot::channel();
                editor.run.queue_public_port(
                    identity.clone(),
                    live::Call {
                        target: format!("{}.{name}", owners[index], name = port.name),
                        action,
                    },
                    Instant::now() + Duration::from_millis(300),
                    reply,
                );
                receive
            };
            if !commands.is_empty() {
                ui.separator();
                ui.strong("Commands");
                if let Some(command) = panel.form.show(
                    ui,
                    &commands,
                    (!ready).then_some("Resume playback to send commands."),
                    panel.command.is_some(),
                    250.max(step_ms + 1),
                ) {
                    panel.command = Some(request(
                        command.port,
                        live::Operation::Send {
                            payload: command.value,
                            valid_for_ms: command.ttl_ms,
                            continuous: command.port.delivery
                                == Some(ControllerDelivery::Continuous),
                        },
                    ));
                    panel.status = None;
                }
                if let Some(status) = &panel.status {
                    match status {
                        Ok(message) => {
                            ui.weak(message);
                        }
                        Err(error) => {
                            ui.colored_label(theme::ERROR.color(), error);
                        }
                    }
                }
            }
            if !outputs.is_empty() {
                ui.separator();
                ui.strong("State and events");
                let previous = panel.output;
                controller::output_choice(ui, &outputs, &mut panel.output);
                if previous != panel.output {
                    panel.samples.clear();
                    panel.reading = None;
                    panel.next_poll = None;
                    panel.read_error = None;
                }
                let port = &outputs[panel.output];
                let event = port.kind == ControllerPortKind::Event;
                if let Some(result) = receive(&mut panel.reading) {
                    panel.read_error = result.as_ref().err().cloned();
                    if let Ok(live::Receipt {
                        result:
                            live::ResultValue::Observed {
                                sample: Some(sample),
                            },
                        ..
                    }) = result
                        && (event
                            || panel
                                .samples
                                .back()
                                .is_none_or(|entry| entry.stamp != sample.stamp))
                    {
                        if panel.samples.len() >= 60 {
                            panel.samples.pop_front();
                        }
                        panel.samples.push_back(sample);
                    }
                }
                let now = Instant::now();
                if ready
                    && panel.reading.is_none()
                    && panel.command.is_none()
                    && panel.next_poll.is_none_or(|next| now >= next)
                {
                    panel.reading = Some(request(port, live::Operation::Read { event }));
                    panel.next_poll = Some(now + Duration::from_millis(125));
                }
                if let Some(error) = &panel.read_error {
                    ui.weak(error);
                }
                if panel.samples.is_empty() {
                    ui.weak("Awaiting a publication");
                }
                if event {
                    for (index, sample) in panel.samples.iter().rev().take(8).enumerate() {
                        ui.push_id(index, |ui| {
                            controller::output(
                                ui,
                                port,
                                sample.stamp.published_at_ns,
                                &sample.payload,
                            )
                        });
                    }
                } else if let Some(latest) = panel.samples.back() {
                    let expired = latest
                        .stamp
                        .valid_until_ns
                        .is_some_and(|until| time_ns >= until);
                    ui.weak(if expired {
                        "Stale"
                    } else if ready {
                        "Live"
                    } else {
                        "Last received"
                    });
                    controller::output(ui, port, latest.stamp.published_at_ns, &latest.payload);
                    controller::chart(
                        ui,
                        &port.payload,
                        panel
                            .samples
                            .iter()
                            .map(|sample| (sample.stamp.published_at_ns, &sample.payload)),
                    );
                }
            }
            if panel.command.is_some() || panel.reading.is_some() || ready && !outputs.is_empty() {
                ui.ctx().request_repaint_after(Duration::from_millis(32));
            }
        })
    {
        crate::ui::annotations::protect(ctx, response.response.rect);
    }
    panel.open = Some(open);
    if !open || !ready {
        panel.form.release();
        panel.command = None;
        panel.reading = None;
    }
    editor.run.live_controls = panel;
}

impl LiveControls {
    fn reset_outputs(&mut self) {
        self.output = 0;
        self.samples.clear();
        self.reading = None;
        self.next_poll = None;
        self.read_error = None;
    }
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
