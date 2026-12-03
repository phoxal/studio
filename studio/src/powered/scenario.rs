//! Scenarios reach captured Systems through authored Controller connections.
use super::*;
use crate::run_observation::ports::Endpoint;
use phoxal::{
    api::Error,
    scenario::{ControllerAction, ControllerRequest, ControllerResponse, ControllerValue},
};

pub(super) struct Pending {
    request: ControllerRequest,
    requested_at_ns: u64,
    available_at_ns: u64,
}
impl State {
    pub(crate) fn has_scenario_host(&self, origin: &Origin) -> bool {
        self.hosts.contains_key(origin)
    }
    pub(crate) fn retire_scenario_host(
        &mut self,
        origin: &Origin,
        now: u64,
    ) -> Result<bool, String> {
        let next = now
            .checked_add(self.prepared.step_ns)
            .ok_or("Scenario fault boundary overflow")?;
        self.now_ns = now;
        self.next_boundary_ns = next;
        let active = self
            .hosts
            .get(origin)
            .is_some_and(|host| host.application.is_some());
        self.fault(origin, "Scenario physical fault: captured virtual Host retired; a new test session is required for recovery".into());
        Ok(active)
    }
    pub(crate) fn stage_scenario(
        &mut self,
        calls: Vec<ControllerRequest>,
        now: u64,
    ) -> Result<(), String> {
        if calls.len() > phoxal::scenario::MAX_PUBLIC_CALLS
            || self.scenario_calls.len().saturating_add(calls.len()) > 64
        {
            return Err("Scenario public requests exceed bounded deferred delivery".into());
        }
        for call in &calls {
            call.validate()
                .map_err(|error| format!("Invalid Scenario public request: {error:?}"))?;
            if let ControllerAction::PortCommand { command, .. } = &call.action
                && (command.stamp.epoch.host.is_some() || command.stamp.published_at_ns != now)
            {
                return Err("Scenario port command origin does not match its callback".into());
            }
        }
        let available_at_ns = now
            .checked_add(self.prepared.step_ns)
            .ok_or("Scenario delivery time overflow")?;
        self.scenario_calls
            .extend(calls.into_iter().map(|request| Pending {
                request,
                requested_at_ns: now,
                available_at_ns,
            }));
        Ok(())
    }
    pub(crate) fn take_scenario_responses(&mut self) -> Vec<ControllerResponse> {
        std::mem::take(&mut self.scenario_responses)
    }
    fn controller_call(
        &mut self,
        root: &ResolvedRoot,
        request: &ControllerRequest,
        boundary: (u64, u64),
        budget: &mut BTreeMap<Origin, (u64, usize)>,
    ) -> Result<ControllerValue, Error> {
        let (source, path, reader) = match &request.action {
            ControllerAction::PortCommand { source, command } => (source, &command.path, None),
            ControllerAction::PortRead { source, read } => {
                (source, &read.path, Some(read.reader.as_str()))
            }
        };
        let Definition::Scenario(scenario) = root.root().definition() else {
            return Err(Error::Authority);
        };
        let link = scenario
            .connections
            .iter()
            .find(|link| {
                link.scenario_port.as_str() == source
                    && link.controller.owner.as_str() == request.occurrence
                    && link.controller.port.as_str() == path
                    && if link.observes {
                        reader == Some(link.id.as_str())
                    } else {
                        reader.is_none()
                    }
            })
            .ok_or(Error::Authority)?;
        let endpoint = self
            .prepared
            .scenario_ports
            .get(&link.id)
            .ok_or(Error::Authority)?;
        if endpoint.definition.as_str() != request.definition {
            return Err(Error::StaleGeneration);
        }
        let scope = endpoint.scope.clone();
        let port = endpoint.path.clone();
        let action = match &request.action {
            ControllerAction::PortCommand { command, .. } => {
                Action::PortCommand(phoxal::port::WireCommand {
                    path: port.to_string(),
                    ..command.clone()
                })
            }
            ControllerAction::PortRead { read, .. } => Action::PortRead(phoxal::port::PortRead {
                path: port.to_string(),
                ..read.clone()
            }),
        };
        let (origin, outcome) = self.invoke_external_port(&scope, action, boundary, budget)?;
        if let Some(capture) = &mut self.port_capture {
            let scenario = || Endpoint::Scenario {
                port: source.to_owned(),
            };
            let controller = || Endpoint::Program {
                scope: scope.clone(),
                port: port.to_string(),
                host: origin.to_string(),
            };
            match (&request.action, &outcome) {
                (ControllerAction::PortCommand { command, .. }, Outcome::PortCommand(Ok(()))) => {
                    capture.push(
                        boundary.0,
                        command.delivery(),
                        command.stamp,
                        &command.payload,
                        || (scenario(), controller()),
                    );
                }
                (ControllerAction::PortRead { read, .. }, Outcome::PortRead(Ok(Some(sample)))) => {
                    use phoxal::port::{Delivery, ReadKind};
                    let delivery = match read.kind {
                        ReadKind::State => Delivery::State,
                        ReadKind::Event => Delivery::Event,
                    };
                    capture.push(boundary.0, delivery, sample.stamp, &sample.payload, || {
                        (controller(), scenario())
                    });
                }
                _ => {}
            }
        }
        match outcome {
            Outcome::PortCommand(admitted) => admitted.map(|()| ControllerValue::PortStaged),
            Outcome::PortRead(sample) => sample.map(ControllerValue::PortSample),
            _ => {
                self.fault(&origin, "Invalid Controller port outcome".into());
                Err(Error::Faulted)
            }
        }
    }
    pub(super) fn scenario_boundary(
        &mut self,
        root: &ResolvedRoot,
        now: u64,
        generation: u64,
        budget: &mut BTreeMap<Origin, (u64, usize)>,
    ) {
        self.scenario_calls.make_contiguous().sort_by(|a, b| {
            let a = &a.request;
            let b = &b.request;
            match (a.action.is_port_read(), b.action.is_port_read()) {
                (true, true) => a.ticket.cmp(&b.ticket),
                (true, false) => std::cmp::Ordering::Less,
                (false, true) => std::cmp::Ordering::Greater,
                (false, false) => a
                    .occurrence
                    .cmp(&b.occurrence)
                    .then(a.ticket.cmp(&b.ticket)),
            }
        });
        let mut sampled = false;
        for _ in 0..self.scenario_calls.len() {
            let Some(pending) = self.scenario_calls.pop_front() else {
                break;
            };
            let read = pending.request.action.is_port_read();
            // One full-sized sample leaves room for other receipts in the Scenario frame.
            if pending.available_at_ns > now
                || (read && sampled)
                || self.scenario_responses.len() >= phoxal::scenario::MAX_PUBLIC_CALLS
            {
                self.scenario_calls.push_back(pending);
                continue;
            }
            sampled |= read;
            let result = self.controller_call(root, &pending.request, (now, generation), budget);
            self.scenario_responses.push(ControllerResponse {
                request: pending.request,
                requested_at_ns: pending.requested_at_ns,
                resolved_at_ns: now,
                result,
            });
        }
    }
}
