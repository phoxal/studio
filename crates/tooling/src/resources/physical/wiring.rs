//! System-local cable choices derived from the authored Component occurrences.
use crate::{
    model::identity::{InstanceId, ObjectId},
    resolution::ResolvedRoot,
    source::{
        Definition, InterfaceKind, InterfaceRef, Kind, RelativeOccurrencePath, UsbRole, Wire,
    },
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy)]
pub(super) struct Connector {
    pub(super) kind: InterfaceKind,
    pub(super) usb_role: Option<UsbRole>,
}

impl Connector {
    pub(super) fn cable_error(
        self,
        other: Self,
        same: bool,
        repeated: bool,
        occupied: bool,
    ) -> Option<String> {
        if same {
            Some("both ends resolve to the same interface".into())
        } else if self.kind != other.kind {
            Some(format!(
                "cannot wire {} to {}",
                self.kind.label(),
                other.kind.label()
            ))
        } else if self.kind == InterfaceKind::Usb && self.usb_role == other.usb_role {
            Some("USB requires one host port and one device port".into())
        } else if repeated {
            Some("this pair of interfaces is already wired".into())
        } else if self.kind != InterfaceKind::Rs485 && occupied {
            Some(format!(
                "{} interfaces accept one cable each, use another port or an adapter",
                self.kind.label()
            ))
        } else {
            None
        }
    }
}

pub struct CablePort {
    connector: Connector,
    pub cables: Vec<ObjectId>,
}

impl CablePort {
    pub fn kind(&self) -> InterfaceKind {
        self.connector.kind
    }
    pub fn usb_role(&self) -> Option<&'static str> {
        self.connector.usb_role.map(|role| match role {
            UsbRole::Host => "host",
            UsbRole::Device => "device",
        })
    }
    pub fn available(&self) -> bool {
        self.cables.is_empty() || self.kind() == InterfaceKind::Rs485
    }
}

#[derive(Default)]
pub struct Wiring {
    pub ports: BTreeMap<InterfaceRef, CablePort>,
    pairs: BTreeSet<(InterfaceRef, InterfaceRef)>,
}

impl Wiring {
    /// Omit the cable being edited from occupation and duplicate checks.
    pub fn for_system(
        root: &ResolvedRoot,
        scope: &[InstanceId],
        wires: &[Wire],
        editing: Option<&ObjectId>,
    ) -> Self {
        let mut result = Self::default();
        for occurrence in &root.occurrences {
            let Some(path) = occurrence
                .path
                .instances
                .strip_prefix(scope)
                .and_then(RelativeOccurrencePath::from_instances)
            else {
                continue;
            };
            let document = &root.definitions[&occurrence.source].document;
            if document.kind() != Kind::Component {
                continue;
            }
            let Definition::Assembly(component) = document.definition() else {
                continue;
            };
            for interface in &component.connectivity.interfaces {
                result.ports.insert(
                    InterfaceRef {
                        occurrence: path.clone(),
                        interface: interface.id.clone(),
                    },
                    CablePort {
                        connector: Connector {
                            kind: interface.kind,
                            usb_role: interface.usb_role,
                        },
                        cables: Vec::new(),
                    },
                );
            }
        }
        for wire in wires.iter().filter(|wire| Some(&wire.id) != editing) {
            let pair = if wire.from <= wire.to {
                (&wire.from, &wire.to)
            } else {
                (&wire.to, &wire.from)
            };
            result.pairs.insert((pair.0.clone(), pair.1.clone()));
            for key in [&wire.from, &wire.to] {
                if let Some(port) = result.ports.get_mut(key) {
                    port.cables.push(wire.id.clone());
                }
            }
        }
        result
    }

    pub fn check_pair(&self, a: &InterfaceRef, b: &InterfaceRef) -> Result<(), String> {
        let port = |key: &InterfaceRef| {
            self.ports
                .get(key)
                .ok_or_else(|| format!("Component interface {key} is unavailable."))
        };
        let (first, second) = (port(a)?, port(b)?);
        let pair = if a <= b { (a, b) } else { (b, a) };
        match first.connector.cable_error(
            second.connector,
            a == b,
            self.pairs.contains(&(pair.0.clone(), pair.1.clone())),
            !first.cables.is_empty() || !second.cables.is_empty(),
        ) {
            Some(reason) => Err(reason),
            None => Ok(()),
        }
    }
}
