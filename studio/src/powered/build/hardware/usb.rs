//! Project authored native USB connections into a Development Host request.

use phoxal_host::usb_bindings::{Needed, Request};

use crate::{
    resolution::ResolvedRoot,
    resources::physical,
    source::{InterfaceKind, Kind},
};

pub(super) fn project_usb(root: &ResolvedRoot) -> Result<Option<Request>, String> {
    root.require_valid()?;
    if root.root().kind() != Kind::System {
        return Err("Choose a saved System or a Project with its own System.".into());
    }
    let assignments = physical::resolve(root)?;
    let host = root
        .system_host(&[])
        .ok_or("Choose a physical Computing Host for this System.")?;
    let Some(first) = assignments.values().next() else {
        return Ok(None);
    };
    let target = super::development_target(&first.target)?;
    let mut requirements = Vec::new();
    for (occurrence, assignment) in assignments {
        if &assignment.host != host || super::development_target(&assignment.target)? != target {
            return Err("USB review requires one selected physical Computing Host.".into());
        }
        for binding in assignment.bindings {
            if binding.kind != InterfaceKind::Usb {
                continue;
            }
            let mut candidates = binding
                .candidates
                .iter()
                .filter(|port| port.kind == InterfaceKind::Usb);
            let interface = candidates.next().ok_or_else(|| {
                format!(
                    "{} requires a reachable USB interface on {host}.",
                    binding.local_interface
                )
            })?;
            if candidates.next().is_some() {
                return Err(format!(
                    "{} reaches more than one USB interface on {host}.",
                    binding.local_interface
                ));
            }
            requirements.push(Needed {
                occurrence: occurrence.iter().map(ToString::to_string).collect(),
                requirement: binding.requirement.to_string(),
                component_interface: binding.local_interface.to_string(),
                host_interface: interface.origin.to_string(),
            });
        }
    }
    Ok((!requirements.is_empty()).then(|| Request {
        schema: 1,
        target,
        host: host.to_string(),
        requirements,
    }))
}

pub(crate) fn usb_requirements(root: &ResolvedRoot) -> Result<Request, String> {
    project_usb(root)?.ok_or_else(|| "This System has no authored native USB requirements.".into())
}
