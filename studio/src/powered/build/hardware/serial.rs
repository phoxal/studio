//! Project authored RS485 buses into a Development Host binding request.

use std::collections::BTreeMap;

use phoxal_host::serial_review::{
    Bus, Interface, InterfaceKind as PortKind, MAX_INTERFACES, MAX_REQUIREMENTS, Needed, Request,
};

use crate::{
    resolution::ResolvedRoot,
    resources::physical,
    source::{InterfaceKind, Kind},
};

pub(crate) fn serial_requirements(root: &ResolvedRoot) -> Result<Request, String> {
    project_serial(root)?
        .ok_or_else(|| "This System has no authored RS485 Driver requirements to review.".into())
}

pub(super) fn project_serial(root: &ResolvedRoot) -> Result<Option<Request>, String> {
    root.require_valid()?;
    if root.root().kind() != Kind::System {
        return Err(
            "Choose a saved System or a Project with its own System for serial review.".into(),
        );
    }
    let assignments = physical::resolve(root)?;
    let host = root
        .system_host(&[])
        .ok_or("Choose a physical Computing Host for this System.")?;
    let Some(first) = assignments.values().next() else {
        return Ok(None);
    };
    let target = super::development_target(&first.target)?;
    let mut buses = BTreeMap::<String, Bus>::new();
    let mut count = 0;
    for (occurrence, assignment) in assignments {
        if &assignment.host != host || super::development_target(&assignment.target)? != target {
            return Err("Serial review requires one selected physical Computing Host.".into());
        }
        for binding in assignment.bindings {
            if binding.kind != InterfaceKind::Rs485 {
                continue;
            }
            count += 1;
            if count > MAX_REQUIREMENTS {
                return Err("The System exceeds the RS485 requirement limit.".into());
            }
            let mut interfaces = binding
                .candidates
                .iter()
                .filter_map(|interface| {
                    let kind = match interface.kind {
                        InterfaceKind::Usb => PortKind::Usb,
                        InterfaceKind::Rs485 => PortKind::Rs485,
                        _ => return None,
                    };
                    Some(Interface {
                        origin: interface.origin.to_string(),
                        kind,
                    })
                })
                .take(MAX_INTERFACES + 1)
                .collect::<Vec<_>>();
            interfaces.sort_unstable_by(|a, b| a.origin.cmp(&b.origin));
            let Some(first) = interfaces.first() else {
                return Err(format!(
                    "{} needs a reachable USB or native RS485 interface on {host}.",
                    binding.local_interface
                ));
            };
            if interfaces.len() > MAX_INTERFACES {
                return Err(format!(
                    "RS485 bus {} exceeds its reachable interface limit.",
                    first.origin
                ));
            }
            let id = first.origin.clone();
            let bus = buses.entry(id.clone()).or_insert_with(|| Bus {
                id,
                interfaces,
                requirements: Vec::new(),
            });
            bus.requirements.push(Needed {
                occurrence: occurrence.iter().map(ToString::to_string).collect(),
                requirement: binding.requirement.to_string(),
                component_interface: binding.local_interface.to_string(),
            });
        }
    }
    Ok((!buses.is_empty()).then(|| Request {
        schema: 1,
        target,
        host: host.to_string(),
        buses: buses.into_values().collect(),
    }))
}
