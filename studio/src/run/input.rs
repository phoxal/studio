//! Manual input is exclusive per run. Both the desktop and an attached
//! client renew the same short lease, checked again by the physics worker.
use super::{
    Controller, Mode,
    live_inspector::{Direct, Lease},
};
use crate::{assembly::Address, run_ui::Press};
use phoxal::model::identity::ExecutionIdentity;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};
use tokio::sync::oneshot::Sender;

pub(crate) const RENEW: Duration = Duration::from_millis(32);
const EXPIRE: Duration = Duration::from_millis(150);

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Device {
    pub target: String,
    pub command: Direct,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct Receipt {
    generation: u64,
    started_at_ns: u64,
    released_at_ns: u64,
    requested: Vec<Device>,
}

enum Owner {
    Desktop(Press),
    Attached {
        until: Instant,
        start: u64,
        reply: Sender<Result<Receipt, String>>,
    },
}

pub(crate) struct Input {
    owner: Owner,
    commands: BTreeMap<Address, Direct>,
    execution: Option<ExecutionIdentity>,
    last: Option<Instant>,
}

impl Input {
    pub(crate) fn desktop(press: Press, commands: BTreeMap<Address, Direct>) -> Self {
        Self {
            owner: Owner::Desktop(press),
            commands,
            execution: None,
            last: None,
        }
    }

    pub(crate) fn control(&mut self) -> Option<&mut Press> {
        match &mut self.owner {
            Owner::Desktop(press) => Some(press),
            Owner::Attached { .. } => None,
        }
    }
}

impl Controller {
    pub(crate) fn attached(&self) -> bool {
        matches!(
            self.input.as_ref().map(|input| &input.owner),
            Some(Owner::Attached { .. })
        )
    }

    pub(crate) fn release_input(&mut self) -> Result<(), String> {
        self.live_controls.release();
        self.finish_input(false)
    }

    fn finish_input(&mut self, completed: bool) -> Result<(), String> {
        let Some(input) = self.input.take() else {
            return Ok(());
        };
        self.invalidate_controls();
        let Some(id) = input.execution else {
            return Ok(());
        };
        let current = self
            .state
            .observation
            .as_ref()
            .filter(|obs| obs.identity == id);
        let release = if current.is_some() {
            self.command_devices(id.clone(), None)
        } else {
            Ok(())
        };
        if let Owner::Attached { start, reply, .. } = input.owner {
            let outcome = match current {
                Some(obs) if completed && release.is_ok() => Ok(Receipt {
                    generation: id.generation.get(),
                    started_at_ns: start,
                    released_at_ns: obs.time_ns,
                    requested: input
                        .commands
                        .into_iter()
                        .map(|(address, command)| Device {
                            target: address.to_string(),
                            command,
                        })
                        .collect(),
                }),
                _ => Err(
                    "Manual input ended early. Inspect the active run before trying again.".into(),
                ),
            };
            let _ = reply.send(outcome);
        }
        release
    }

    /// Keep a press tied to its first capture and its exact set of outputs.
    /// A stalled interface cannot silently restart an expired action.
    pub(crate) fn renew_input(
        &mut self,
        current: Option<&BTreeMap<Address, Direct>>,
    ) -> Result<bool, String> {
        let Some(input) = self.input.as_ref() else {
            return Ok(false);
        };
        let now = Instant::now();
        let Some(obs) = self.state.observation.as_ref() else {
            self.release_input()?;
            return Ok(false);
        };
        if input
            .execution
            .as_ref()
            .is_some_and(|id| id != &obs.identity)
            || current.is_some_and(|commands| commands != &input.commands)
            || input
                .last
                .is_some_and(|last| now.saturating_duration_since(last) >= EXPIRE)
            || self.state.mode != Mode::Running
            || self.state.resetting
            || self.preparing
            || self.replay.active()
            || self.editing_start
        {
            self.release_input()?;
            return Ok(false);
        }
        let mut deadline = now + EXPIRE;
        let label = match &input.owner {
            Owner::Desktop(press) => press.label.clone(),
            Owner::Attached { until, reply, .. } => {
                if reply.is_closed() || *until <= now {
                    self.finish_input(!reply.is_closed())?;
                    return Ok(false);
                }
                deadline = deadline.min(*until);
                "Attached control".into()
            }
        };
        if input
            .last
            .is_none_or(|last| now.saturating_duration_since(last) >= RENEW)
        {
            let lease = Lease {
                commands: input.commands.clone(),
                until: deadline,
            };
            self.command_devices(obs.identity.clone(), Some(lease))?;
            let input = self.input.as_mut().expect("held input");
            if input.last.is_none() {
                self.replay.mark(obs.time_ns, label);
                input.execution = Some(obs.identity.clone());
            }
            input.last = Some(now);
        }
        Ok(true)
    }

    #[cfg(unix)]
    pub(crate) fn attach_input(
        &mut self,
        devices: Vec<Device>,
        duration_ms: u64,
        expires: Instant,
        reply: Sender<Result<Receipt, String>>,
    ) {
        let now = Instant::now();
        let validate = || {
            if self.input.is_some() {
                return Err(
                    "Manual control is in use. Release it before sending another command.".into(),
                );
            }
            if !(50..=10_000).contains(&duration_ms)
                || now + Duration::from_millis(duration_ms) >= expires
            {
                return Err(
                    "Choose a fresh manual request between 50 and 10000 milliseconds.".into(),
                );
            }
            let mut commands = BTreeMap::new();
            for device in devices {
                let address: Address = device.target.parse()?;
                if commands.insert(address, device.command).is_some() {
                    return Err("Each device can appear only once in a manual command.".into());
                }
            }
            let obs = self
                .state
                .observation
                .as_ref()
                .ok_or("Start a manual run first.")?;
            let until = now + Duration::from_millis(duration_ms);
            if reply.is_closed() {
                return Err("The attached client disconnected.".into());
            }
            self.command_devices(
                obs.identity.clone(),
                Some(Lease {
                    commands: commands.clone(),
                    until: until.min(now + EXPIRE),
                }),
            )?;
            Ok((commands, until, obs.identity.clone(), obs.time_ns))
        };
        match validate() {
            Ok((commands, until, id, start)) => {
                self.replay.mark(start, "Attached control".into());
                self.input = Some(Input {
                    owner: Owner::Attached {
                        until,
                        start,
                        reply,
                    },
                    commands,
                    execution: Some(id),
                    last: Some(now),
                });
            }
            Err(error) => {
                let _ = reply.send(Err(error));
            }
        }
    }
}
