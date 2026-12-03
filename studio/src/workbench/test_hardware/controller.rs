//! Discover a prepared Controller and send commands through this window's supervision.

mod outputs;
mod payload;

use bevy_egui::egui;
use phoxal_host::management::{
    self,
    hardware::{
        self, CommandInput, CommandReceipt, ControllerCatalog, ControllerCommand,
        ControllerDelivery, ControllerPortKind, HardwareRun, HardwareState, PublicControllerPort,
    },
};
use tokio::sync::mpsc;

use crate::{
    preparation::Job,
    state::HardwareHost,
    ui::{theme, widgets},
};

use payload::Payload;

#[derive(Default)]
pub(super) struct Controller {
    test: Option<String>,
    fetch: Option<Job<ControllerCatalog>>,
    ports: Option<Vec<PublicControllerPort>>,
    outputs: outputs::Outputs,
    tab: Tab,
    error: Option<String>,
    draft: Draft,
    session: Option<Session>,
    receipt: Option<(String, CommandReceipt)>,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Tab {
    #[default]
    Outputs,
    Commands,
}

struct Session {
    test: String,
    send: mpsc::Sender<CommandInput>,
    receipts: mpsc::Receiver<CommandReceipt>,
    next_id: u64,
    pending: Option<(u64, String)>,
}

struct Draft {
    port: usize,
    lifetime: String,
    value: Payload,
}

impl Default for Draft {
    fn default() -> Self {
        Self {
            port: 0,
            lifetime: "700".into(),
            value: Payload::Unit,
        }
    }
}

impl Controller {
    pub fn supervises(&self, test: &str) -> bool {
        self.session
            .as_ref()
            .is_some_and(|session| session.test == test)
    }

    pub fn start(
        &mut self,
        test: &str,
    ) -> (mpsc::Receiver<CommandInput>, mpsc::Sender<CommandReceipt>) {
        let (send, commands) = mpsc::channel(1);
        let (receipt, receipts) = mpsc::channel(1);
        self.session = Some(Session {
            test: test.into(),
            send,
            receipts,
            next_id: 1,
            pending: None,
        });
        self.receipt = None;
        (commands, receipt)
    }

    fn receive(&mut self) {
        if let Some(session) = &mut self.session
            && let Ok(receipt) = session.receipts.try_recv()
            && session
                .pending
                .as_ref()
                .is_some_and(|(id, _)| *id == receipt.id())
            && let Some((_, port)) = session.pending.take()
        {
            self.receipt = Some((port, receipt));
        }
    }

    pub fn finish(&mut self) {
        self.receive();
        if let Some((id, port)) = self.session.take().and_then(|session| session.pending) {
            self.receipt = Some((
                port,
                CommandReceipt::Unconfirmed {
                    id,
                    reason: "Supervision ended before Studio received a receipt.".into(),
                },
            ));
        }
    }

    pub fn poll(
        &mut self,
        run: Option<&HardwareRun>,
        host: Option<&HardwareHost>,
        ctx: &egui::Context,
    ) {
        let test = run.map(|run| run.id.as_str());
        if self.test.as_deref() != test {
            *self = Self {
                test: test.map(str::to_owned),
                ..Self::default()
            };
        }
        self.receive();
        if let Some(fetch) = &mut self.fetch
            && let Some(result) = fetch.poll()
        {
            self.fetch = None;
            match result {
                Ok(catalog) => {
                    let (commands, outputs): (Vec<_>, Vec<_>) = catalog
                        .ports
                        .into_iter()
                        .partition(|port| port.kind == ControllerPortKind::Command);
                    if let Some(port) = commands.first() {
                        self.draft.value = Payload::from_schema(&port.payload);
                    }
                    self.ports = Some(commands);
                    self.outputs.set_ports(outputs);
                }
                Err(error) => self.error = Some(error),
            }
        }
        if self.ports.is_none()
            && self.fetch.is_none()
            && self.error.is_none()
            && let (Some(run), Some(host)) = (run, host)
            && matches!(
                run.state,
                HardwareState::Ready { .. }
                    | HardwareState::Activating { .. }
                    | HardwareState::Active { .. }
                    | HardwareState::Stopped {
                        execution: Some(_),
                        ..
                    }
            )
        {
            let id = run.id.clone();
            let host = host.clone();
            self.fetch = Some(Job::spawn(move |_| {
                management::runtime()?.block_on(hardware::ports(
                    &host.enrollment,
                    host.address,
                    &id,
                ))
            }));
        }
        if self.fetch.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(55));
        }
        if let Some(run) = run {
            self.outputs.poll(run, host, self.tab == Tab::Outputs, ctx);
        }
    }
}

pub(super) fn show(
    ui: &mut egui::Ui,
    state: &mut Controller,
    unavailable: Option<&str>,
    ended: bool,
    connected: bool,
) {
    if state.ports.is_none() && state.fetch.is_none() && state.error.is_none() {
        return;
    }
    let has_commands = state.ports.as_ref().is_some_and(|ports| !ports.is_empty());
    let has_outputs = state.outputs.has_ports();
    if ended
        && !has_outputs
        && state.receipt.is_none()
        && state.fetch.is_none()
        && state.error.is_none()
    {
        return;
    }
    super::separate(ui);
    super::heading(ui, "Controller");
    if state.fetch.is_some() {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.weak("Loading public ports…");
        });
        return;
    }
    if let Some(error) = &state.error {
        ui.colored_label(theme::ERROR.color(), "Couldn’t load Controller ports");
        if super::ordinary(ui, "Retry", connected).clicked() {
            state.error = None;
        } else {
            widgets::diagnostics::disclosure(ui, "Details", error);
        }
        return;
    }
    if has_outputs && has_commands {
        ui.horizontal(|ui| {
            for (tab, text) in [(Tab::Outputs, "Outputs"), (Tab::Commands, "Commands")] {
                if widgets::form::toggle_choice(ui, text, state.tab == tab).clicked() {
                    state.tab = tab;
                    ui.ctx().request_repaint();
                }
            }
        });
        ui.add_space(6.);
    }
    if has_outputs && (!has_commands || state.tab == Tab::Outputs) {
        state.outputs.show(ui, connected);
        return;
    }
    if ended {
        if let Some((port, result)) = &state.receipt {
            show_receipt(ui, &format!("Last command · {port}"), result);
        } else {
            ui.weak("Studio sent no commands for this test.");
        }
        return;
    }
    let Some(ports) = &state.ports else {
        return;
    };
    if ports.is_empty() {
        ui.weak("This System exposes no public Controller ports.");
        return;
    }
    let draft = &mut state.draft;
    let old_port = draft.port;
    widgets::form::control_row(ui, "Command", |ui, label| {
        if ports.len() == 1 {
            ui.allocate_ui_with_layout(
                egui::vec2(ui.available_width(), theme::CONTROL_HEIGHT),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| ui.monospace(&ports[0].name).labelled_by(label),
            );
        } else {
            let selected = ports[old_port].name.as_str();
            widgets::form::combo(ui, label, selected, |ui| {
                for (index, port) in ports.iter().enumerate() {
                    widgets::form::menu_choice(ui, &mut draft.port, index, &port.name);
                }
            })
            .labelled_by(label);
        }
    });
    let port = &ports[draft.port];
    if old_port != draft.port {
        draft.value = Payload::from_schema(&port.payload);
    }
    let (delivery, help) = match port.delivery {
        Some(ControllerDelivery::Discrete) => (
            "One-shot",
            "The Controller can read this command once before expiry.",
        ),
        Some(ControllerDelivery::Continuous) => (
            "Continuous",
            "The Controller can read this command until it expires or is replaced.",
        ),
        None => (
            "Unavailable",
            "The Controller catalog does not declare delivery for this command.",
        ),
    };
    widgets::form::control_row(ui, "Delivery", |ui, label| {
        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), theme::CONTROL_HEIGHT),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| ui.label(delivery).labelled_by(label).on_hover_text(help),
        );
    });
    draft.value.show(ui, "Value");
    widgets::form::control_row(ui, "Lifetime (ms)", |ui, label| {
        ui.add(
            widgets::text_field::singleline(&mut draft.lifetime)
                .configure(|field| field.desired_width(76.)),
        )
        .labelled_by(label);
    });
    let lifetime = draft
        .lifetime
        .trim()
        .parse::<u64>()
        .ok()
        .filter(|n| (1..=1000).contains(n));
    let payload = draft.value.value();
    let session = state
        .session
        .as_mut()
        .filter(|session| Some(session.test.as_str()) == state.test.as_deref());
    let pending = session
        .as_ref()
        .is_some_and(|session| session.pending.is_some());
    let reason = unavailable.or_else(|| {
        if port.delivery.is_none() {
            Some(help)
        } else if payload.is_none() {
            Some("Complete the command value fields.")
        } else if lifetime.is_none() {
            Some("Enter a lifetime from 1 to 1000 ms.")
        } else {
            None
        }
    });
    ui.horizontal_wrapped(|ui| {
        if super::primary(
            ui,
            "Send Command",
            reason.is_none() && session.is_some() && !pending,
        )
        .on_disabled_hover_text(reason.unwrap_or("Waiting for the previous command receipt."))
        .clicked()
            && let (Some(ttl_ms), Some(value), Some(session)) = (lifetime, payload, session)
        {
            let id = session.next_id;
            let request = ControllerCommand {
                id,
                port: port.name.clone(),
                ttl_ms,
                value,
            };
            match CommandInput::new(request).and_then(|request| {
                session
                    .send
                    .try_send(request)
                    .map_err(|_| "Studio couldn’t queue this command.".to_owned())
            }) {
                Ok(()) => {
                    session.next_id += 1;
                    session.pending = Some((id, port.name.clone()));
                    state.receipt = None;
                }
                Err(error) => {
                    state.receipt = Some((port.name.clone(), CommandReceipt::rejected(id, error)))
                }
            }
        }
        if pending {
            ui.spinner();
            ui.weak("Sending…");
        }
    });
    if let Some(reason) = reason {
        ui.weak(reason);
    }
    if let Some((port, receipt)) = &state.receipt {
        show_receipt(ui, &format!("Last command · {port}"), receipt);
    }
}

fn show_receipt(ui: &mut egui::Ui, port: &str, receipt: &CommandReceipt) {
    match receipt {
        CommandReceipt::Staged { .. } => {
            ui.weak(format!("{port} · Staged for delivery"));
        }
        CommandReceipt::Rejected { reason, .. } => {
            ui.colored_label(theme::ERROR.color(), format!("{port} · {reason}"));
        }
        CommandReceipt::Unconfirmed { reason, .. } => {
            ui.colored_label(
                theme::WARNING.color(),
                format!("{port} · Receipt unconfirmed"),
            );
            ui.weak(reason);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_catalog_supplies_delivery_and_the_form_queues_without_a_mode_choice() {
        use egui::accesskit::{Action, ActionRequest, TreeId};

        for (delivery, label) in [
            (ControllerDelivery::Discrete, "One-shot"),
            (ControllerDelivery::Continuous, "Continuous"),
        ] {
            let mut state = Controller {
                test: Some("fixture".into()),
                ports: Some(vec![PublicControllerPort {
                    name: "request".into(),
                    kind: ControllerPortKind::Command,
                    delivery: Some(delivery),
                    payload: serde_json::json!({"type": "unit"}),
                }]),
                ..Controller::default()
            };
            let (mut commands, _) = state.start("fixture");
            let ctx = crate::ui_qualification::context();
            let mut frame = |event: Option<egui::Event>| {
                ctx.run_ui(
                    egui::RawInput {
                        focused: true,
                        events: event.into_iter().collect(),
                        ..Default::default()
                    },
                    |ui| show(ui, &mut state, None, false, true),
                )
            };
            let mut output = frame(None);
            let accessibility = output.platform_output.accesskit_update.take().unwrap();
            output.drop_without_applying_deltas();
            let nodes = &accessibility.nodes;
            assert!(nodes.iter().any(|(_, node)| {
                node.label().or_else(|| node.value()) == Some(label)
                    && !node.supports_action(Action::Click)
            }));
            let (target, send) = nodes
                .iter()
                .find(|(_, node)| node.label() == Some("Send Command"))
                .unwrap();
            assert!(!send.is_disabled());
            let target = *target;
            frame(Some(egui::Event::AccessKitActionRequest(ActionRequest {
                action: Action::Click,
                target_tree: TreeId::ROOT,
                target_node: target,
                data: None,
            })))
            .drop_without_applying_deltas();
            assert!(commands.try_recv().is_ok());
        }
    }
}
