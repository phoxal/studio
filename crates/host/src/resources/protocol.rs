//! Shared request and reply contract for the isolated application's local resource channel.

use serde::{Deserialize, Serialize};

pub const SOCKET: &str = "PHOXAL_HARDWARE_RESOURCE_SOCKET";
pub const MAX_REQUEST_BYTES: usize = 32 * 1024;
pub const MAX_REPLY_BYTES: usize = 4 * phoxal::hardware::SERIAL_READ_LIMIT + 128;
pub const MAX_GRANTS: usize = 512;
pub const MAX_CONTROLLER_PORTS: usize = 128;

#[derive(Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    Input,
    Output,
    SerialInput,
    SerialQuery,
    Ddsm115Drive,
    Usb,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Cadence {
    Driver { period_ns: u64 },
    Program { rates_hz: Vec<u32> },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ControllerPortKind {
    Command,
    State,
    Event,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ControllerDelivery {
    Discrete,
    Continuous,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ControllerPort {
    pub name: String,
    pub slot: u32,
    pub path: String,
    pub kind: ControllerPortKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delivery: Option<ControllerDelivery>,
    pub payload: serde_json::Value,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ApplicationLayout {
    pub cadences: Vec<Cadence>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub controller: Vec<ControllerPort>,
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    Bind {
        occurrence: Vec<String>,
        requirement: String,
        direction: Direction,
    },
    Read {
        grant: u16,
    },
    Receive {
        grant: u16,
        limit: u16,
    },
    Query {
        grant: u16,
    },
    OpenUsb {
        grant: u16,
    },
    Drive {
        grant: u16,
        rpm: i16,
        valid_until_ns: u64,
    },
    Write {
        grant: u16,
        value: bool,
        valid_until_ns: u64,
    },
    Ready(ApplicationLayout),
}

#[derive(Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(tag = "result", rename_all = "snake_case", deny_unknown_fields)]
pub enum Reply {
    Bound {
        grant: u16,
    },
    DriveBound {
        grant: u16,
        minimum_valid_ns: u64,
    },
    UsbOpened {
        grant: u16,
    },
    Value {
        value: bool,
    },
    Data {
        bytes: Vec<u8>,
    },
    Sample {
        bytes: Vec<u8>,
        requested_at_ns: u64,
        kind: phoxal::hardware::SerialFeedback,
    },
    Pending,
    Accepted,
    Denied,
    Expired,
    OutOfRange,
    Failed,
}
