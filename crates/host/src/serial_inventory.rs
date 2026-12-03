//! Discover stable serial device identities on the Development Host.

use serde::{Deserialize, Serialize};

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub(crate) use linux::{Inventory, Reservation};

const MAX_ALIAS_NAME: usize = 255;
pub(super) const MAX_ALIASES: usize = 512;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Transport {
    Usb,
    Native,
}

#[derive(Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Device {
    /// Current kernel node. The operator selects one of its stable aliases instead.
    pub node: String,
    pub transport: Transport,
    /// Stable identities below /dev/serial, ordered with by-id first.
    pub aliases: Vec<String>,
}

pub fn inspect() -> Result<Vec<Device>, String> {
    #[cfg(target_os = "linux")]
    {
        Ok(Inventory::read()?.devices)
    }
    #[cfg(not(target_os = "linux"))]
    {
        Err("Local serial inventory is available on Linux Development Hosts.".into())
    }
}

pub(super) fn valid_alias(value: &str) -> bool {
    let Some((directory, name)) = value.split_once('/') else {
        return false;
    };
    matches!(directory, "by-id" | "by-path")
        && !matches!(name, "" | "." | "..")
        && name.len() <= MAX_ALIAS_NAME
        && name
            .bytes()
            .all(|byte| byte.is_ascii_graphic() && byte != b'/')
}

pub(super) fn node_transport(node: &str) -> Option<Transport> {
    let (transport, number) = [
        ("ttyUSB", Transport::Usb),
        ("ttyACM", Transport::Usb),
        ("ttyS", Transport::Native),
        ("ttyAMA", Transport::Native),
        ("ttyTHS", Transport::Native),
    ]
    .into_iter()
    .find_map(|(prefix, transport)| Some((transport, node.strip_prefix(prefix)?)))?;
    (!number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit())).then_some(transport)
}
