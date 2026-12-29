//! Discover a prepared Controller and send commands through this window's supervision.

mod outputs;

use bevy_egui::egui;
use phoxal_host::management::{
    self,
    hardware::{
        self, CommandInput, CommandReceipt, ControllerCatalog, ControllerCommand, HardwareRun,
        HardwareState, PublicControllerPort,
    },
};
use tokio::sync::mpsc;

use crate::{
    preparation::Job,
    state::HardwareHost,
    ui::{controller::Deck, theme, widgets},
};

#[derive(Default)]
pub(super) struct Controller {
    test: Option<String>,
    fetch: Option<Job<ControllerCatalog>>,
    ports: Option<Vec<PublicControllerPort>>,
    outputs: outputs::Outputs,
    error: Option<String>,
    deck: Deck,
    started: Option<std::time::Instant>,
    pub(super) setup: bool,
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
        self.started = Some(std::time::Instant::now());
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
            let elapsed = self.started.map_or(0, |t| t.elapsed().as_nanos() as u64);
            self.deck.resolve(match &receipt {
                CommandReceipt::Staged { .. } => Ok(elapsed),
                CommandReceipt::Rejected { reason, .. } => Err(reason.clone()),
                CommandReceipt::Unconfirmed { reason, .. } => {
                    Err(format!("Receipt unconfirmed · {reason}"))
                }
            });
            self.receipt = Some((port, receipt));
        }
    }

    pub fn finish(&mut self) {
        self.receive();
        self.deck.release();
        if let Some((id, port)) = self.session.take().and_then(|session| session.pending) {
            self.deck.resolve(Err("Receipt unconfirmed".into()));
            self.receipt = Some((
                port,
                CommandReceipt::Unconfirmed {
                    id,
                    reason: "Supervision ended before Studio received a receipt.".into(),
                },
            ));
        }
    }

    pub(super) fn release(&mut self) {
        self.deck.release();
    }

    pub(super) fn has_data(&self) -> bool {
        self.needs_controls() || self.outputs.has_ports()
    }

    pub(super) fn needs_controls(&self) -> bool {
        self.ports.as_ref().is_some_and(|ports| !ports.is_empty())
    }

    pub(super) fn set_ports(&mut self, ports: Vec<PublicControllerPort>) {
        let (commands, outputs) = crate::ui::controller::ports(ports);
        self.ports = Some(commands);
        self.outputs.set_ports(outputs);
        self.deck.output = self.outputs.selected;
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
                Ok(catalog) => self.set_ports(catalog.ports),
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

impl Controller {
    pub(super) fn available(&self) -> bool {
        self.ports.is_some()
    }
    pub(super) fn browser(&mut self, ui: &mut egui::Ui, query: &str) {
        if self
            .deck
            .browser(
                ui,
                self.ports.as_deref().unwrap_or_default(),
                &self.outputs.ports,
                query,
            )
            .0
            && self.deck.input.is_none()
        {
            self.outputs.select(self.deck.output);
        }
    }
    pub(super) fn subscribe(&mut self, ids: &[String]) {
        self.outputs.subscription.update(ids);
    }

    pub(super) fn fields(&self) -> crate::ui::controller::OutputTracks {
        self.outputs.fields()
    }

    pub(super) fn data(&mut self, ui: &mut egui::Ui, connected: bool) {
        let ports = self.ports.as_deref().unwrap_or_default();
        if ports.is_empty() && !self.outputs.has_ports() {
            return;
        }
        ui.horizontal_wrapped(|ui| {
            self.deck.picker(ui, ports, &self.outputs.ports);
        });
        if self.deck.history(
            ui,
            ports,
            "Local receipt time since supervision started",
            None,
        ) {
            return;
        }
        self.outputs.select(self.deck.output);
        self.outputs.display(ui, connected);
    }
}
pub(super) fn show(
    ui: &mut egui::Ui,
    state: &mut Controller,
    unavailable: Option<&str>,
    ended: bool,
    connected: bool,
    preferences: &mut crate::state::Preferences,
    owner: &str,
) {
    if state.fetch.is_some() {
        ui.spinner();
        ui.weak("Loading public ports…");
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
        return;
    }
    let Some(ports) = &state.ports else {
        return;
    };
    if ports.is_empty() && !state.outputs.has_ports() {
        ui.weak("This System exposes no public Controller ports.");
        return;
    }
    let session = state
        .session
        .as_mut()
        .filter(|session| Some(session.test.as_str()) == state.test.as_deref());
    let unavailable = unavailable.or_else(|| {
        session
            .is_none()
            .then_some("The Controller session is unavailable.")
    });
    if let Some(command) = state
        .deck
        .show(ui, ports, preferences, owner, unavailable, 250)
        && let Some(session) = session
    {
        let id = session.next_id;
        let port = command.port.name.clone();
        state.deck.submitted(&port, &command.value);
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
            Err(error) => {
                state.deck.resolve(Err(error.clone()));
                state.receipt = Some((port, CommandReceipt::rejected(id, error)));
            }
        }
    }
    state.deck.reveal = false;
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

        use phoxal_host::management::hardware::{ControllerDelivery, ControllerPortKind};
        for (port, shape, action) in [("request", "unit", "Run"), ("drive", "boolean", "On")] {
            let delivery = ControllerDelivery::Discrete;
            let mut state = Controller {
                test: Some("fixture".into()),
                ports: Some(vec![PublicControllerPort {
                    name: port.into(),
                    kind: ControllerPortKind::Command,
                    delivery: Some(delivery),
                    payload: serde_json::json!({"type": shape}),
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
                    |ui| {
                        show(
                            ui,
                            &mut state,
                            None,
                            false,
                            true,
                            &mut Default::default(),
                            "test",
                        )
                    },
                )
            };
            let mut output = frame(None);
            let accessibility = output.platform_output.accesskit_update.take().unwrap();
            output.drop_without_applying_deltas();
            let nodes = &accessibility.nodes;
            let (target, send) = nodes
                .iter()
                .find(|(_, node)| node.label() == Some(action))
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
            assert!(commands.try_recv().is_err());
            assert_eq!(
                state.session.as_ref().unwrap().pending,
                Some((1, port.to_owned()))
            );
        }
    }
}
