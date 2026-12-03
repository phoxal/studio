//! Match each authored RS485 bus to one explicit, stable development device.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize, de::DeserializeOwned};

use crate::{
    Target,
    resource_names::{valid_origin, valid_requirement},
    serial_inventory::{Device, MAX_ALIASES, Transport, node_transport, valid_alias},
};

pub const INPUT_LIMIT: usize = 512 * 1024;
pub const MAX_REQUIREMENTS: usize = 512;
pub const MAX_INTERFACES: usize = 64;

const SCHEMA: u32 = 1;

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub schema: u32,
    pub target: Target,
    pub host: String,
    pub buses: Vec<Bus>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Bus {
    /// The first reachable serial-capable Host interface in canonical origin order.
    pub id: String,
    pub interfaces: Vec<Interface>,
    pub requirements: Vec<Needed>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Interface {
    pub origin: String,
    pub kind: InterfaceKind,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum InterfaceKind {
    Usb,
    Rs485,
}

impl InterfaceKind {
    fn transport(self) -> Transport {
        match self {
            Self::Usb => Transport::Usb,
            Self::Rs485 => Transport::Native,
        }
    }
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Needed {
    pub occurrence: Vec<String>,
    pub requirement: String,
    pub component_interface: String,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Bindings {
    pub schema: u32,
    pub target: Target,
    pub host: String,
    pub bindings: Vec<Selection>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Selection {
    pub bus: String,
    pub interface: String,
    /// A named by-id or by-path entry beneath /dev/serial.
    pub device: String,
    /// Connection speed selected by the operator for supervised serial access.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub baud: Option<u32>,
    /// A measured reply budget for a commissioned DDSM115 motion bus.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ddsm115_reply_timeout_us: Option<u32>,
    /// An exact addressed status grant for each requirement on a DDSM115 bus.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ddsm115_stations: Vec<Station>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Station {
    pub occurrence: Vec<String>,
    pub requirement: String,
    pub address: u8,
    /// Omit this limit to grant observation only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_rpm: Option<u16>,
}

impl Station {
    fn key(&self) -> (&[String], &str) {
        (&self.occurrence, &self.requirement)
    }
}

#[derive(Debug, Serialize)]
pub struct Review<'a> {
    schema: u32,
    status: &'static str,
    target: Target,
    host: &'a str,
    bindings: Vec<ReviewedBus<'a>>,
}

#[derive(Debug, Serialize)]
struct ReviewedBus<'a> {
    bus: &'a str,
    interface: &'a str,
    device: &'a str,
    device_node: String,
    requirements: &'a [Needed],
    #[serde(skip_serializing_if = "<[Station]>::is_empty")]
    ddsm115_stations: &'a [Station],
    #[serde(skip_serializing_if = "Option::is_none")]
    ddsm115_reply_timeout_us: Option<u32>,
}

impl Request {
    pub fn from_json(bytes: &[u8]) -> Result<Self, String> {
        let request: Self = decode(bytes, "serial binding request")?;
        request.validate()?;
        Ok(request)
    }

    pub fn to_json(&self) -> Result<Vec<u8>, String> {
        self.validate()?;
        let bytes = serde_json::to_vec(self).map_err(|error| error.to_string())?;
        require_size(&bytes, "serial binding request")?;
        Ok(bytes)
    }

    pub(crate) fn validate(&self) -> Result<(), String> {
        identity(self.schema, &self.host)?;
        if self.buses.is_empty() || self.buses.len() > MAX_REQUIREMENTS {
            return Err("The serial binding request must contain one to 512 RS485 buses.".into());
        }
        let mut interfaces = BTreeSet::new();
        let mut requirements = BTreeSet::new();
        for bus in &self.buses {
            if bus
                .interfaces
                .first()
                .is_none_or(|first| first.origin != bus.id)
                || bus.interfaces.len() > MAX_INTERFACES
                || !bus
                    .interfaces
                    .windows(2)
                    .all(|pair| pair[0].origin < pair[1].origin)
                || bus.requirements.is_empty()
            {
                return Err(format!("Invalid or empty RS485 bus {}.", bus.id));
            }
            for interface in &bus.interfaces {
                if !valid_origin(&interface.origin) || !interfaces.insert(interface.origin.as_str())
                {
                    return Err(format!(
                        "Invalid or repeated serial Host interface {}.",
                        interface.origin
                    ));
                }
            }
            for needed in &bus.requirements {
                let key = (needed.occurrence.as_slice(), needed.requirement.as_str());
                if !valid_requirement(key.0, key.1)
                    || !valid_origin(&needed.component_interface)
                    || !requirements.insert(key)
                    || requirements.len() > MAX_REQUIREMENTS
                {
                    return Err(format!(
                        "Invalid or repeated serial requirement on RS485 bus {}.",
                        bus.id
                    ));
                }
            }
        }
        Ok(())
    }
}

impl Bindings {
    pub fn from_json(bytes: &[u8]) -> Result<Self, String> {
        let bindings: Self = decode(bytes, "serial binding configuration")?;
        bindings.selections()?;
        Ok(bindings)
    }

    fn selections(&self) -> Result<BTreeMap<&str, &Selection>, String> {
        identity(self.schema, &self.host)?;
        if self.bindings.len() > MAX_REQUIREMENTS {
            return Err("The serial binding configuration exceeds its bus limit.".into());
        }
        let mut selections = BTreeMap::new();
        for selection in &self.bindings {
            if !valid_origin(&selection.bus)
                || !valid_origin(&selection.interface)
                || !valid_alias(&selection.device)
            {
                return Err("Choose a bus, a reachable interface, and a stable by-id or by-path serial device.".into());
            }
            if selection
                .baud
                .is_some_and(|baud| !matches!(baud, 9600 | 19200 | 38400 | 57600 | 115200))
            {
                return Err(format!(
                    "Unsupported serial baud rate for bus {}.",
                    selection.bus
                ));
            }
            if !selection.ddsm115_stations.is_empty() {
                if selection.baud != Some(115200)
                    || selection.ddsm115_stations.len() > MAX_REQUIREMENTS
                {
                    return Err(format!(
                        "DDSM115 status queries require 115200 baud and at most {MAX_REQUIREMENTS} stations on bus {}.",
                        selection.bus
                    ));
                }
                let mut addresses = BTreeSet::new();
                let mut requirements = BTreeSet::new();
                for station in &selection.ddsm115_stations {
                    let (occurrence, requirement) = station.key();
                    if !valid_requirement(occurrence, requirement)
                        || !requirements.insert(station.key())
                        || !(1..=199).contains(&station.address)
                        || !addresses.insert(station.address)
                        || station
                            .max_rpm
                            .is_some_and(|speed| !(1..=200).contains(&speed))
                    {
                        return Err(format!(
                            "Choose a unique addressed DDSM115 station (1 to 199) for each requirement and a speed limit from 1 to 200 RPM when motion is enabled on bus {}.",
                            selection.bus
                        ));
                    }
                }
                if selection
                    .ddsm115_stations
                    .iter()
                    .filter(|station| station.max_rpm.is_some())
                    .count()
                    > 2
                {
                    return Err(format!(
                        "Bus {} supports two motion-enabled stations within the Host braking window.",
                        selection.bus
                    ));
                }
            }
            if selection.ddsm115_reply_timeout_us.is_some_and(|timeout| {
                !(2000..=12000).contains(&timeout)
                    || !selection
                        .ddsm115_stations
                        .iter()
                        .any(|station| station.max_rpm.is_some())
            }) {
                return Err(format!(
                    "A DDSM115 motion reply budget must be 2000 to 12000 microseconds on bus {}.",
                    selection.bus
                ));
            }
            if selections
                .insert(selection.bus.as_str(), selection)
                .is_some()
            {
                return Err(format!(
                    "More than one serial device is selected for bus {}.",
                    selection.bus
                ));
            }
        }
        Ok(selections)
    }
}

fn identity(schema: u32, host: &str) -> Result<(), String> {
    if schema != SCHEMA || !valid_origin(host) {
        return Err("Invalid serial binding schema or logical Host identity.".into());
    }
    Ok(())
}

/// Verify an operator selection against current device identities without taking ownership.
pub fn review<'a>(
    request: &'a Request,
    bindings: &'a Bindings,
    devices: &[Device],
) -> Result<Review<'a>, String> {
    request.validate()?;
    let mut selections = bindings.selections()?;
    if request.target != bindings.target || request.host != bindings.host {
        return Err(
            "The serial binding configuration target or Host does not match the request.".into(),
        );
    }
    let mut by_alias = BTreeMap::new();
    let mut nodes = BTreeSet::new();
    for device in devices {
        if node_transport(&device.node) != Some(device.transport)
            || !nodes.insert(device.node.as_str())
        {
            return Err("The serial inventory contains an invalid or repeated device node.".into());
        }
        for alias in &device.aliases {
            if !valid_alias(alias)
                || by_alias.insert(alias.as_str(), device).is_some()
                || by_alias.len() > MAX_ALIASES
            {
                return Err(
                    "The serial inventory contains an invalid or repeated device identity.".into(),
                );
            }
        }
    }
    let mut devices_in_use = BTreeSet::new();
    let mut reviewed = Vec::with_capacity(request.buses.len());
    for bus in &request.buses {
        let selected = selections
            .remove(bus.id.as_str())
            .ok_or_else(|| format!("Choose one serial device for RS485 bus {}.", bus.id))?;
        let interface = bus
            .interfaces
            .iter()
            .find(|port| port.origin == selected.interface)
            .ok_or_else(|| {
                format!(
                    "Interface {} is not reachable for RS485 bus {}.",
                    selected.interface, bus.id
                )
            })?;
        let device = by_alias.get(selected.device.as_str()).ok_or_else(|| {
            format!(
                "Serial device {} is unavailable for RS485 bus {}.",
                selected.device, bus.id
            )
        })?;
        if device.transport != interface.kind.transport() {
            return Err(format!(
                "Serial device {} is incompatible with interface {}.",
                selected.device, selected.interface
            ));
        }
        if !devices_in_use.insert(device.node.as_str()) {
            return Err(format!(
                "Serial device {} is selected for more than one RS485 bus.",
                selected.device
            ));
        }
        if !selected.ddsm115_stations.is_empty() {
            let authored = bus
                .requirements
                .iter()
                .map(|requirement| {
                    (
                        requirement.occurrence.as_slice(),
                        requirement.requirement.as_str(),
                    )
                })
                .collect::<BTreeSet<_>>();
            let configured = selected
                .ddsm115_stations
                .iter()
                .map(Station::key)
                .collect::<BTreeSet<_>>();
            if authored != configured {
                return Err(format!(
                    "DDSM115 station selections must match every authored requirement on bus {}.",
                    bus.id
                ));
            }
        }
        reviewed.push(ReviewedBus {
            bus: &bus.id,
            interface: &selected.interface,
            device: &selected.device,
            device_node: device.node.clone(),
            requirements: &bus.requirements,
            ddsm115_stations: &selected.ddsm115_stations,
            ddsm115_reply_timeout_us: selected.ddsm115_reply_timeout_us,
        });
    }
    if let Some((id, _)) = selections.first_key_value() {
        return Err(format!("The saved System does not declare RS485 bus {id}."));
    }
    Ok(Review {
        schema: SCHEMA,
        status: "review_only",
        host: &request.host,
        target: request.target,
        bindings: reviewed,
    })
}

/// Temporarily claim every reviewed port. The caller must explicitly allow opening the devices.
pub fn check_access<'a>(
    request: &'a Request,
    bindings: &'a Bindings,
) -> Result<Review<'a>, String> {
    #[cfg(target_os = "linux")]
    {
        let inventory = crate::serial_inventory::Inventory::read()?;
        let mut reviewed = review(request, bindings, &inventory.devices)?;
        inventory.check_access(reviewed.bindings.iter().map(|binding| binding.device))?;
        reviewed.status = "access_verified";
        Ok(reviewed)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (request, bindings);
        Err("Serial access verification is available on Linux Development Hosts.".into())
    }
}

#[cfg(target_os = "linux")]
pub(crate) struct ClaimedBus {
    pub(crate) alias: String,
    pub(crate) baud: u32,
    pub(crate) mode: SerialMode,
    pub(crate) port: crate::serial_inventory::Reservation,
}

#[cfg(target_os = "linux")]
pub(crate) enum SerialMode {
    Input(crate::resources::Requirement),
    Ddsm115 {
        stations: Vec<Station>,
        reply_timeout: Option<std::time::Duration>,
    },
}

#[cfg(target_os = "linux")]
pub(crate) fn claim_buses(
    request: &Request,
    bindings: &Bindings,
) -> Result<Vec<ClaimedBus>, String> {
    let inventory = crate::serial_inventory::Inventory::read()?;
    let review = review(request, bindings, &inventory.devices)?;
    let selections = bindings.selections()?;
    let mut modes = Vec::with_capacity(review.bindings.len());
    for bus in &review.bindings {
        let baud = selections[bus.bus].baud.ok_or_else(|| {
            format!(
                "Set the baud rate in the Host-local binding for bus {}.",
                bus.bus
            )
        })?;
        let mode = if bus.ddsm115_stations.is_empty() {
            let [needed] = bus.requirements else {
                return Err(format!(
                    "Configure addressed DDSM115 stations for shared bus {}.",
                    bus.bus
                ));
            };
            SerialMode::Input(crate::resources::Requirement {
                occurrence: needed.occurrence.clone(),
                id: needed.requirement.clone(),
            })
        } else {
            SerialMode::Ddsm115 {
                stations: bus.ddsm115_stations.to_vec(),
                reply_timeout: bus
                    .ddsm115_reply_timeout_us
                    .map(|micros| std::time::Duration::from_micros(u64::from(micros))),
            }
        };
        modes.push((mode, baud));
    }
    let ports = inventory.claim(review.bindings.iter().map(|binding| binding.device))?;
    Ok(modes
        .into_iter()
        .zip(ports)
        .map(|((mode, baud), (alias, port))| ClaimedBus {
            alias: alias.into(),
            baud,
            mode,
            port,
        })
        .collect())
}

fn decode<T: DeserializeOwned>(bytes: &[u8], label: &str) -> Result<T, String> {
    require_size(bytes, label)?;
    serde_json::from_slice(bytes).map_err(|error| format!("Invalid {label}: {error}"))
}

fn require_size(bytes: &[u8], label: &str) -> Result<(), String> {
    if bytes.len() > INPUT_LIMIT {
        return Err(format!("The {label} exceeds 512 KiB."));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn request(independent_bus: bool) -> Request {
        let mut buses = vec![json!({
            "id": "computer/usb",
            "interfaces": [{"origin": "computer/usb", "kind": "usb"}],
            "requirements": [
                {"occurrence": ["left"], "requirement": "serial", "component_interface": "left/bus"},
                {"occurrence": ["right"], "requirement": "serial", "component_interface": "right/bus"}
            ]
        })];
        if independent_bus {
            buses.push(json!({
                "id": "computer/usb2",
                "interfaces": [{"origin": "computer/usb2", "kind": "usb"}],
                "requirements": [
                    {"occurrence": ["arm"], "requirement": "serial", "component_interface": "arm/bus"}
                ]
            }));
        }
        Request::from_json(
            &serde_json::to_vec(&json!({
                "schema": 1, "target": "jetson_orin_nano", "host": "computer/cpu", "buses": buses
            }))
            .unwrap(),
        )
        .unwrap()
    }

    fn bindings() -> Bindings {
        Bindings::from_json(br#"{
            "schema": 1, "target": "jetson_orin_nano", "host": "computer/cpu",
            "bindings": [{"bus": "computer/usb", "interface": "computer/usb", "device": "by-id/adapter-123"}]
        }"#).unwrap()
    }

    fn devices() -> Vec<Device> {
        vec![
            Device {
                node: "ttyUSB7".into(),
                transport: Transport::Usb,
                aliases: ["by-id/adapter-123", "by-path/usb-3"]
                    .map(String::from)
                    .to_vec(),
            },
            Device {
                node: "ttyTHS1".into(),
                transport: Transport::Native,
                aliases: vec!["by-path/platform-serial1".into()],
            },
        ]
    }

    #[test]
    fn one_explicit_adapter_selection_preserves_both_occurrences_and_ignores_node_renumbering() {
        let request = request(false);
        let bindings = bindings();
        let mut devices = devices();
        let first = serde_json::to_value(review(&request, &bindings, &devices).unwrap()).unwrap();
        assert_eq!(first["status"], "review_only");
        assert_eq!(first["bindings"][0]["device_node"], "ttyUSB7");
        assert_eq!(
            first["bindings"][0]["requirements"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
        devices[0].node = "ttyUSB2".into();
        let next = review(&request, &bindings, &devices).unwrap();
        assert_eq!(next.bindings[0].device_node, "ttyUSB2");
        assert_eq!(next.bindings[0].device, "by-id/adapter-123");
    }

    #[test]
    fn rejects_missing_devices_wrong_transports_and_unreachable_interfaces() {
        let request = request(false);
        let mut bindings = bindings();
        let devices = devices();
        let check = |bindings: &Bindings, message: &str| {
            let error = review(&request, bindings, &devices).unwrap_err();
            assert!(error.contains(message), "{error}");
        };
        bindings.bindings[0].device = "by-id/absent".into();
        check(&bindings, "unavailable");
        bindings.bindings[0].device = "by-path/platform-serial1".into();
        check(&bindings, "incompatible");
        bindings.bindings[0].interface = "computer/usb3".into();
        check(&bindings, "not reachable");
        bindings.bindings.clear();
        check(&bindings, "Choose one serial device");
    }

    #[test]
    fn shared_status_selections_are_exact_and_exclude_the_broadcast_address() {
        let request = request(false);
        let mut bindings = bindings();
        let selection = &mut bindings.bindings[0];
        selection.baud = Some(115200);
        selection.ddsm115_stations = vec![
            Station {
                occurrence: vec!["left".into()],
                requirement: "serial".into(),
                address: 1,
                max_rpm: None,
            },
            Station {
                occurrence: vec!["right".into()],
                requirement: "serial".into(),
                address: 2,
                max_rpm: None,
            },
        ];
        let inventory = devices();
        let verified = review(&request, &bindings, &inventory).unwrap();
        assert_eq!(verified.bindings[0].ddsm115_stations.len(), 2);
        bindings.bindings[0].ddsm115_stations[1].address = 1;
        assert!(review(&request, &bindings, &inventory).is_err());
        bindings.bindings[0].ddsm115_stations[1].address = 0xc8;
        assert!(review(&request, &bindings, &inventory).is_err());
        bindings.bindings[0].ddsm115_stations[1].address = 2;
        bindings.bindings[0].ddsm115_stations[1].occurrence = vec!["other".into()];
        assert!(
            review(&request, &bindings, &inventory)
                .unwrap_err()
                .contains("match every authored requirement")
        );
    }

    #[test]
    fn two_aliases_of_one_device_cannot_be_selected_for_independent_buses() {
        let request = request(true);
        let mut bindings = bindings();
        bindings.bindings.push(Selection {
            bus: "computer/usb2".into(),
            interface: "computer/usb2".into(),
            device: "by-path/usb-3".into(),
            baud: None,
            ddsm115_stations: Vec::new(),
            ddsm115_reply_timeout_us: None,
        });
        let error = review(&request, &bindings, &devices()).unwrap_err();
        assert!(error.contains("more than one RS485 bus"), "{error}");
    }

    #[test]
    fn custom_reply_window_requires_a_motion_grant_and_an_admitted_duration() {
        let mut bindings = bindings();
        let selection = &mut bindings.bindings[0];
        selection.baud = Some(115200);
        selection.ddsm115_stations.push(Station {
            occurrence: vec!["left".into()],
            requirement: "serial".into(),
            address: 1,
            max_rpm: None,
        });
        selection.ddsm115_reply_timeout_us = Some(3_000);
        assert!(bindings.selections().is_err());
        bindings.bindings[0].ddsm115_stations[0].max_rpm = Some(40);
        for timeout in [1_999, 12_001] {
            bindings.bindings[0].ddsm115_reply_timeout_us = Some(timeout);
            assert!(bindings.selections().is_err(), "{timeout} µs was admitted");
        }
        for timeout in [2_000, 3_000, 12_000] {
            bindings.bindings[0].ddsm115_reply_timeout_us = Some(timeout);
            assert!(bindings.selections().is_ok(), "{timeout} µs was rejected");
        }
    }
}
