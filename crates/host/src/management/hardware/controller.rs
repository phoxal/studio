//! Transport typed commands with the supervising client's single-use renewal.

use std::{
    net::SocketAddr,
    path::Path,
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};

use super::{HardwareStatus, supervise};

const MAX_TTL_MS: u64 = 1000;
pub const COMMAND_INPUT_LIMIT: usize = phoxal::port::MAX_PACKET_BYTES + 512;

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ControllerCommand {
    pub id: u64,
    pub port: String,
    pub ttl_ms: u64,
    pub value: serde_json::Value,
}

pub struct CommandInput {
    pub(super) command: ControllerCommand,
    expires: Instant,
}

impl CommandInput {
    pub fn new(command: ControllerCommand) -> Result<Self, String> {
        command.validate()?;
        let expires = Instant::now() + Duration::from_millis(command.ttl_ms);
        Ok(Self { command, expires })
    }

    pub(super) fn frame(self, granted_at: Instant, now: Instant) -> Result<CommandFrame, String> {
        if now >= self.expires {
            return Err("The Controller command expired before transmission.".into());
        }
        let deadline_offset_ms = self
            .expires
            .saturating_duration_since(granted_at)
            .as_millis() as u64;
        if deadline_offset_ms == 0 {
            return Err("The Controller command has too little time left to transmit.".into());
        }
        Ok(CommandFrame {
            command: self.command,
            deadline_offset_ms,
        })
    }
}

impl ControllerCommand {
    pub(super) fn validate(&self) -> Result<Vec<u8>, String> {
        if !phoxal::port::valid_path(&self.port) {
            return Err("Choose a public Controller port from this test's catalog.".into());
        }
        if !(1..=MAX_TTL_MS).contains(&self.ttl_ms) {
            return Err("Choose a command lifetime from 1 to 1000 milliseconds.".into());
        }
        let payload = serde_json::to_vec(&self.value).map_err(|error| error.to_string())?;
        if payload.len() > phoxal::port::MAX_PACKET_BYTES {
            return Err("The Controller command payload exceeds 4096 bytes.".into());
        }
        Ok(payload)
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct CommandFrame {
    pub command: ControllerCommand,
    pub deadline_offset_ms: u64,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
pub enum CommandReceipt {
    Staged { id: u64 },
    Rejected { id: u64, reason: String },
    Unconfirmed { id: u64, reason: String },
}

impl CommandReceipt {
    pub fn rejected(id: u64, reason: impl Into<String>) -> Self {
        Self::Rejected {
            id,
            reason: reason.into(),
        }
    }

    pub fn id(&self) -> u64 {
        match *self {
            Self::Staged { id } | Self::Rejected { id, .. } | Self::Unconfirmed { id, .. } => id,
        }
    }
}

pub async fn supervise_with_commands(
    state: &Path,
    address: SocketAddr,
    run: &str,
    duration_ms: u64,
    commands: tokio::sync::mpsc::Receiver<CommandInput>,
    cancelled: impl Fn() -> bool,
    receipt: impl FnMut(CommandReceipt) -> Result<(), String>,
) -> Result<HardwareStatus, String> {
    supervise(
        state,
        address,
        run,
        duration_ms,
        cancelled,
        Some(commands),
        receipt,
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queued_command_keeps_its_original_deadline_after_a_new_grant() {
        let created = Instant::now();
        let at = |ms| created + Duration::from_millis(ms);
        let input = || CommandInput {
            command: ControllerCommand {
                id: 1,
                port: "set".into(),
                ttl_ms: 200,
                value: serde_json::Value::Bool(true),
            },
            expires: at(200),
        };
        assert_eq!(
            input().frame(at(50), at(160)).unwrap().deadline_offset_ms,
            150
        );
        assert!(input().frame(at(120), at(200)).is_err());
    }
}
