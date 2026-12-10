//! Discover a prepared Controller and send commands through this window's supervision.

mod outputs;

use bevy_egui::egui;
use phoxal_host::management::{
    self,
    hardware::{
        self, CommandInput, CommandReceipt, ControllerCatalog, ControllerCommand,
        ControllerPortKind, HardwareRun, HardwareState, PublicControllerPort,
    },
};
use tokio::sync::mpsc;

use crate::{
    preparation::Job,
    state::HardwareHost,
    ui::{controller::CommandForm, theme, widgets},
};

#[derive(Default)]
pub(super) struct Controller {
    test: Option<String>,
    fetch: Option<Job<ControllerCatalog>>,
    ports: Option<Vec<PublicControllerPort>>,
    outputs: outputs::Outputs,
    error: Option<String>,
    draft: CommandForm,
    session: Option<Session>,
    receipt: Option<(String, CommandReceipt)>,
}

struct Session {
    test: String,
    send: mpsc::Sender<CommandInput>,
    receipts: mpsc::Receiver<CommandReceipt>,
    next_id: u64,
    pending: Option<(u64, String)>,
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
            self.outputs.poll(run, host, ctx);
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
    if ended {
        if let Some((port, result)) = &state.receipt {
            show_receipt(ui, &format!("Last command · {port}"), result);
        }
    } else if has_commands {
        ui.strong("Commands");
        show_commands(ui, state, unavailable);
    }
    if has_outputs {
        ui.separator();
        ui.strong("State and events");
        state.outputs.show(ui, connected);
    } else if !has_commands {
        ui.weak("This System exposes no public Controller ports.");
    }
}

fn show_commands(ui: &mut egui::Ui, state: &mut Controller, unavailable: Option<&str>) {
    let Some(ports) = &state.ports else {
        return;
    };
    if ports.is_empty() {
        ui.weak("This System exposes no public Controller ports.");
        return;
    }
    let session = state
        .session
        .as_mut()
        .filter(|session| Some(session.test.as_str()) == state.test.as_deref());
    let pending = session
        .as_ref()
        .is_some_and(|session| session.pending.is_some());
    let unavailable = unavailable.or_else(|| {
        session
            .is_none()
            .then_some("The Controller session is unavailable.")
    });
    if let Some(command) = state.draft.show(ui, ports, unavailable, pending, 250)
        && let Some(session) = session
    {
        let id = session.next_id;
        let port = command.port.name.clone();
        let request = ControllerCommand {
            id,
            port: port.clone(),
            ttl_ms: command.ttl_ms,
            value: command.value,
        };
        match CommandInput::new(request).and_then(|request| {
            session
                .send
                .try_send(request)
                .map_err(|_| "Studio couldn’t queue this command.".to_owned())
        }) {
            Ok(()) => {
                session.next_id += 1;
                session.pending = Some((id, port));
                state.receipt = None;
            }
            Err(error) => state.receipt = Some((port, CommandReceipt::rejected(id, error))),
        }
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

        {
            use phoxal_host::management::hardware::ControllerDelivery;
            let delivery = ControllerDelivery::Discrete;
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
