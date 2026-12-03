//! Read and match local USB identities, with an explicit access-verification step.

use serde::{Deserialize, Serialize};

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub(crate) use linux::Claim;

const MAX_VARIANTS: usize = 8;
const MAX_ATTRIBUTE: usize = 256;
const MAX_CONTROLLER: usize = 1024;
const MAX_PORTS: usize = 8;

#[derive(Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(deny_unknown_fields)]
struct Location {
    /// Host controller relative to /sys/devices, with no transient USB bus number.
    controller: String,
    /// Identifies the companion root hub on the same controller.
    root_hub_version: String,
    port_chain: String,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Device {
    location: Location,
    vendor_id: String,
    product_id: String,
    product: Option<String>,
    serial: Option<String>,
    /// The current address is diagnostic. A selection must use the location and descriptors.
    device_node: String,
}

#[derive(Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd)]
#[serde(deny_unknown_fields)]
struct Identity {
    location: Location,
    vendor_id: String,
    product_id: String,
    serial: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Selection {
    schema: u32,
    /// Each approved operating or boot identity is named explicitly.
    identities: Vec<Identity>,
}

impl Selection {
    pub fn from_json(bytes: &[u8]) -> Result<Self, String> {
        let selection: Self = serde_json::from_slice(bytes)
            .map_err(|error| format!("Invalid USB selection: {error}"))?;
        selection.validate()?;
        Ok(selection)
    }

    pub(crate) fn validate(&self) -> Result<(), String> {
        if self.schema != 1 || !(1..=MAX_VARIANTS).contains(&self.identities.len()) {
            return Err("USB selection requires schema 1 and one to eight identities.".into());
        }
        let mut identities = std::collections::BTreeSet::new();
        for item in &self.identities {
            if !item.location.valid()
                || !valid_id(&item.vendor_id)
                || !valid_id(&item.product_id)
                || item
                    .serial
                    .as_deref()
                    .is_some_and(|serial| !valid_text(serial))
            {
                return Err("USB selection has an invalid location or descriptor.".into());
            }
            if !identities.insert(item) {
                return Err("USB selection repeats an identity.".into());
            }
        }
        Ok(())
    }

    pub fn review<'a>(&self, devices: &'a [Device]) -> Result<&'a Device, String> {
        self.matching(devices)?.ok_or_else(|| {
            "The USB selection matches no connected device. Check the connector and USB inventory."
                .into()
        })
    }

    fn matching<'a>(&self, devices: &'a [Device]) -> Result<Option<&'a Device>, String> {
        let mut matches = devices.iter().filter(|device| {
            self.identities.iter().any(|item| {
                device.location == item.location
                    && device.vendor_id == item.vendor_id
                    && device.product_id == item.product_id
                    && device.serial == item.serial
            })
        });
        let device = matches.next();
        if matches.next().is_some() {
            return Err(
                "The USB selection matches multiple connected devices. Specify one device.".into(),
            );
        }
        Ok(device)
    }

    pub fn check_access(&self) -> Result<Device, String> {
        #[cfg(target_os = "linux")]
        {
            Ok(self.claim()?.device)
        }
        #[cfg(not(target_os = "linux"))]
        {
            Err("Local USB access checks are available on Linux Development Hosts.".into())
        }
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn claim(&self) -> Result<Claim, String> {
        linux::claim(self, std::path::Path::new("/sys"))
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn refresh(&self, claimed: &mut Claim) -> Result<bool, String> {
        linux::refresh(self, std::path::Path::new("/sys"), claimed)
    }
}

impl Location {
    fn valid(&self) -> bool {
        !self.controller.is_empty()
            && self.controller.len() <= MAX_CONTROLLER
            && !self.controller.chars().any(char::is_control)
            && self
                .controller
                .split('/')
                .all(|part| !matches!(part, "" | "." | ".."))
            && self.root_hub_version.len() <= 8
            && self
                .root_hub_version
                .split_once('.')
                .is_some_and(|(major, minor)| {
                    [major, minor].into_iter().all(|part| {
                        !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit())
                    })
                })
            && valid_port_chain(&self.port_chain)
    }
}

fn valid_port_chain(value: &str) -> bool {
    value.split('.').count() <= MAX_PORTS
        && value.split('.').all(|part| {
            !part.starts_with('0')
                && part.bytes().all(|byte| byte.is_ascii_digit())
                && part.parse::<u8>().is_ok_and(|value| value > 0)
        })
}

fn valid_id(value: &str) -> bool {
    value.len() == 4
        && value
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
}

fn valid_text(value: &str) -> bool {
    !value.is_empty() && value.len() <= MAX_ATTRIBUTE && !value.chars().any(char::is_control)
}

pub fn inspect() -> Result<Vec<Device>, String> {
    #[cfg(target_os = "linux")]
    {
        linux::inspect_at(std::path::Path::new("/sys"))
            .map_err(|error| format!("Cannot inspect the Linux USB inventory: {error}"))
    }
    #[cfg(not(target_os = "linux"))]
    {
        Err("Local USB inventory is available on Linux Development Hosts.".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn location(ports: &str) -> Location {
        Location {
            controller: "pci0000:00/0000:00:14.0".into(),
            root_hub_version: "2.00".into(),
            port_chain: ports.into(),
        }
    }

    #[test]
    fn review_requires_one_connected_approved_identity() {
        let selection = Selection::from_json(
            &serde_json::to_vec(&json!({"schema": 1, "identities": [
                {"location": location("4.1"), "vendor_id": "03e7", "product_id": "1111"},
                {"location": location("4.1"), "vendor_id": "03e7", "product_id": "2222", "serial": "camera-1"}
            ]})).unwrap(),
        ).unwrap();
        let mut device = Device {
            location: location("4.1"),
            vendor_id: "03e7".into(),
            product_id: "1111".into(),
            product: None,
            serial: None,
            device_node: "/dev/bus/usb/001/004".into(),
        };
        assert_eq!(
            selection
                .review(std::slice::from_ref(&device))
                .unwrap()
                .device_node,
            "/dev/bus/usb/001/004"
        );
        device.product_id = "2222".into();
        device.device_node = "/dev/bus/usb/003/009".into();
        assert!(selection.review(std::slice::from_ref(&device)).is_err());
        device.serial = Some("camera-1".into());
        assert_eq!(
            selection
                .review(std::slice::from_ref(&device))
                .unwrap()
                .device_node,
            "/dev/bus/usb/003/009"
        );
        let other = Device {
            product_id: "1111".into(),
            serial: None,
            ..device
        };
        let mut wrong_port = location("4.2");
        wrong_port.root_hub_version = "3.00".into();
        let mut moved = Device {
            location: wrong_port,
            ..other
        };
        assert!(selection.review(std::slice::from_ref(&moved)).is_err());
        moved.location = location("4.1");
        let duplicate = Device {
            location: location("4.1"),
            vendor_id: "03e7".into(),
            product_id: "1111".into(),
            product: None,
            serial: None,
            device_node: "/dev/bus/usb/005/001".into(),
        };
        assert!(
            selection
                .review(&[moved, duplicate])
                .unwrap_err()
                .contains("multiple")
        );
    }
}
