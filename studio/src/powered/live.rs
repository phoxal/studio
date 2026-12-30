//! Local Controller requests admitted against an active program simulation.
use super::{BTreeMap, Origin, Scope, State};
use crate::run_observation::ports::Endpoint;
use phoxal::{
    driver::{Action, Outcome},
    port::{Delivery, Epoch, MAX_PACKET_BYTES, PortRead, ReadKind, Stamp, WireCommand},
};
use phoxal_host::management::hardware::{ControllerDelivery, ControllerPortKind};
use serde::{Deserialize, Serialize};
use std::time::Instant;
use tokio::sync::oneshot::Sender;

const MAX_PENDING: usize = 16;
pub(crate) const MAX_TTL_MS: u64 = 1000;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Call {
    pub target: String,
    pub action: Operation,
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Operation {
    Send {
        payload: serde_json::Value,
        valid_for_ms: u64,
        continuous: bool,
    },
    Read {
        event: bool,
    },
}

#[derive(Deserialize, Serialize)]
pub(crate) struct Receipt {
    pub target: String,
    pub run: String,
    pub generation: u64,
    pub time_ns: u64,
    #[serde(flatten)]
    pub result: ResultValue,
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub(crate) enum ResultValue {
    Staged { valid_until_ns: u64 },
    Observed { sample: Option<Sample> },
}

#[derive(Deserialize, Serialize)]
pub(crate) struct Sample {
    pub stamp: Stamp,
    pub payload: serde_json::Value,
}

/// Only the window can refresh its held input. Each attached send is a
/// bounded, independent transaction on the captured Controller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Source {
    Desktop,
    Attached,
}

#[derive(Default)]
pub(super) struct Authority(Option<(Source, u64)>);

impl Authority {
    fn check(&self, source: Source, now: u64) -> Result<(), String> {
        if let Some((owner, until)) = self.0
            && until > now
            && (source != owner || source == Source::Attached)
        {
            return Err(
                "Another input still controls this run. Wait for its command to expire.".into(),
            );
        }
        Ok(())
    }
    fn admit(&mut self, source: Source, until: u64) {
        self.0 = Some((
            source,
            self.0.map_or(until, |(_, previous)| previous.max(until)),
        ));
    }
}

pub(super) struct Pending {
    source: Source,
    target: String,
    scope: Scope,
    port: String,
    action: Operation,
    expires: Instant,
    reply: Sender<Result<Receipt, String>>,
}

impl State {
    pub(crate) fn stage_live(
        &mut self,
        source: Source,
        call: Call,
        expires: Instant,
        reply: Sender<Result<Receipt, String>>,
    ) {
        let scope = || {
            if self.live_calls.len() >= MAX_PENDING {
                return Err("The Run Controller queue is full. Retry after observing it.".into());
            }
            if let Operation::Send {
                payload,
                valid_for_ms,
                ..
            } = &call.action
            {
                if !(1..=MAX_TTL_MS).contains(valid_for_ms) {
                    return Err(format!(
                        "Choose a command lifetime from 1 to {MAX_TTL_MS} logical milliseconds."
                    ));
                }
                if valid_for_ms * 1_000_000 <= self.prepared.step_ns {
                    return Err(
                        "Choose a command lifetime longer than the captured Scene step.".into(),
                    );
                }
                if serde_json::to_vec(payload)
                    .map_err(|error| error.to_string())?
                    .len()
                    > MAX_PACKET_BYTES
                {
                    return Err("The typed command payload exceeds the inline port limit.".into());
                }
            }
            let port = self
                .prepared
                .live_catalog
                .iter()
                .find(|port| port.target == call.target)
                .ok_or("This port is unavailable to the captured Controller.")?;
            let allowed = match &call.action {
                Operation::Send { continuous, .. } => {
                    port.contract.kind == ControllerPortKind::Command
                        && Some(if *continuous {
                            ControllerDelivery::Continuous
                        } else {
                            ControllerDelivery::Discrete
                        }) == port.contract.delivery
                }
                Operation::Read { event } => {
                    port.contract.kind
                        == if *event {
                            ControllerPortKind::Event
                        } else {
                            ControllerPortKind::State
                        }
                }
            };
            if !allowed {
                return Err(
                    "The operation does not match the captured Controller contract.".into(),
                );
            }
            Ok((port.scope.clone(), port.path.clone()))
        };
        match scope() {
            Ok((scope, port)) => self.live_calls.push_back(Pending {
                source,
                target: call.target,
                scope,
                port,
                action: call.action,
                expires,
                reply,
            }),
            Err(error) => {
                let _ = reply.send(Err(error));
            }
        }
    }

    pub(crate) fn retire_live(&mut self) {
        for pending in self.live_calls.drain(..) {
            let _ = pending.reply.send(Err(
                "The Run ended before the Controller request reached a boundary.".into(),
            ));
        }
    }

    pub(super) fn live_boundary(
        &mut self,
        now: u64,
        generation: u64,
        budget: &mut BTreeMap<Origin, (u64, usize)>,
    ) {
        // The first periodic callbacks initialize the powered applications at time zero.
        if now == 0 {
            return;
        }
        // A live request shares the callback budget of the current logical boundary.
        while let Some(pending) = self.live_calls.pop_front() {
            if pending.reply.is_closed() || Instant::now() >= pending.expires {
                let _ = pending
                    .reply
                    .send(Err("The Controller request expired before delivery.".into()));
                continue;
            }
            let result = self.invoke_live(&pending, now, generation, budget);
            let _ = pending.reply.send(result);
            break;
        }
    }

    fn invoke_live(
        &mut self,
        pending: &Pending,
        now: u64,
        generation: u64,
        budget: &mut BTreeMap<Origin, (u64, usize)>,
    ) -> Result<Receipt, String> {
        if matches!(pending.action, Operation::Send { .. }) {
            self.live_authority.check(pending.source, now)?;
        }
        let action = match &pending.action {
            Operation::Send {
                payload,
                valid_for_ms,
                continuous,
            } => {
                let valid_until_ns = now
                    .checked_add(valid_for_ms * 1_000_000)
                    .ok_or("Controller command deadline overflow.")?;
                Action::PortCommand(WireCommand {
                    path: pending.port.clone(),
                    stamp: Stamp {
                        epoch: Epoch {
                            run: generation,
                            host: None,
                        },
                        published_at_ns: now,
                        valid_until_ns: Some(valid_until_ns),
                    },
                    continuous: *continuous,
                    payload: serde_json::to_vec(payload).map_err(|error| error.to_string())?,
                })
            }
            Operation::Read { event } => Action::PortRead(PortRead {
                reader: "studio".into(),
                path: pending.port.clone(),
                kind: if *event {
                    ReadKind::Event
                } else {
                    ReadKind::State
                },
            }),
        };
        let (origin, outcome) = self
            .invoke_external_port(&pending.scope, action.clone(), (now, generation), budget)
            .map_err(|error| {
                format!(
                    "Controller {} rejected the request: {error:?}",
                    pending.target
                )
            })?;
        let public = || Endpoint::Controller {
            address: pending.target.clone(),
        };
        let program = || Endpoint::Program {
            scope: pending.scope.clone(),
            port: pending.port.clone(),
            host: origin.to_string(),
        };
        let result = match (action, outcome) {
            (Action::PortCommand(command), Outcome::PortCommand(Ok(()))) => {
                if let Some(capture) = &mut self.port_capture {
                    capture.push(
                        now,
                        command.delivery(),
                        command.stamp,
                        &command.payload,
                        || (public(), program()),
                    );
                }
                let valid_until_ns = command
                    .stamp
                    .valid_until_ns
                    .expect("local command lifetime");
                self.live_authority.admit(pending.source, valid_until_ns);
                ResultValue::Staged { valid_until_ns }
            }
            (Action::PortRead(read), Outcome::PortRead(Ok(sample))) => {
                let sample = sample
                    .map(|sample| {
                        let payload = serde_json::from_slice(&sample.payload)
                            .map_err(|error| error.to_string())?;
                        if let Some(capture) = &mut self.port_capture {
                            let delivery = match read.kind {
                                ReadKind::State => Delivery::State,
                                ReadKind::Event => Delivery::Event,
                            };
                            capture.push(now, delivery, sample.stamp, &sample.payload, || {
                                (program(), public())
                            });
                        }
                        Ok::<Sample, String>(Sample {
                            stamp: sample.stamp,
                            payload,
                        })
                    })
                    .transpose()?;
                ResultValue::Observed { sample }
            }
            (_, Outcome::PortCommand(Err(error)) | Outcome::PortRead(Err(error))) => {
                return Err(format!(
                    "Controller {} rejected the request: {error:?}",
                    pending.target
                ));
            }
            _ => {
                return Err(format!(
                    "Controller {} returned an unexpected result.",
                    pending.target
                ));
            }
        };
        Ok(Receipt {
            target: pending.target.clone(),
            run: self.execution.run.to_string(),
            generation,
            time_ns: now,
            result,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Authority,
        Source::{Attached, Desktop},
    };

    #[test]
    fn concurrent_public_writers_cannot_take_over_or_shorten_an_existing_lease() {
        let mut authority = Authority::default();
        assert!(authority.check(Desktop, 0).is_ok());
        authority.admit(Desktop, 100);
        assert!(authority.check(Desktop, 12).is_ok());
        authority.admit(Desktop, 62);
        assert!(authority.check(Attached, 99).is_err());
        assert!(authority.check(Attached, 100).is_ok());
        authority.admit(Attached, 155);
        assert!(authority.check(Desktop, 154).is_err());
        assert!(authority.check(Attached, 154).is_err());
        assert!(authority.check(Desktop, 155).is_ok());
    }
}
