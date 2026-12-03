//! Checked Rust connection endpoints for the saved System.

use super::super::{report_check_progress, terminal_cancellation};
use super::{revision_hex, write_json};
use crate::{
    powered::build::composition::{self, CheckedPort, Inventory},
    source::Controller,
};
use phoxal::port::Direction;
use serde_json::{Value, json};
use std::path::Path;

pub(super) fn inspect(path: &Path) -> Result<(), String> {
    let root = crate::resolution::resolve(path)?;
    if root.root().kind() != crate::source::Kind::System {
        return Err(format!(
            "{} must contain the Project System",
            path.display()
        ));
    }
    let cancel = terminal_cancellation()?;
    let mut inventory =
        match composition::check_with_inventory(&root, &cancel, Some(&report_check_progress))? {
            Some(check) if !check.output.success => return Err(check.output.diagnostics()),
            Some(check) => check.inventory.transpose()?.unwrap_or_default(),
            None => Inventory::default(),
        };
    inventory
        .ports
        .sort_by(|left, right| left.reference.cmp(&right.reference));
    let ports = inventory
        .ports
        .iter()
        .map(|port| report(port, &inventory))
        .collect::<Vec<_>>();
    let controller = root
        .root()
        .definition()
        .integration()
        .and_then(|integration| integration.controller.as_ref());
    write_json(json!({
        "source": "saved",
        "system": root.entry,
        "document_revision": revision_hex(root.root().digest().as_bytes()),
        "ports": ports,
        "controller_ports": controller_ports(controller, &inventory),
    }))
}

fn report(port: &CheckedPort, inventory: &Inventory) -> Value {
    let rust = port.payload.rust_type.as_ref().map(|ty| {
        let manifest = inventory
            .payload_manifests
            .get(&(ty.package.clone(), ty.version.clone()));
        json!({
            "package": ty.package,
            "version": ty.version,
            "type_path": ty.path,
            "local_manifest": manifest,
        })
    });
    json!({
        "path": port.reference.to_string(),
        "direction": match port.direction {
            Direction::Input => "input",
            Direction::Output => "output",
        },
        "kind": port.kind.to_ascii_lowercase(),
        "command_delivery": match port.command_delivery {
            Some(phoxal::port::Delivery::Command) => Some("discrete"),
            Some(phoxal::port::Delivery::Continuous) => Some("continuous"),
            _ => None,
        },
        "payload": port.payload.label(),
        "payload_schema": port.payload.shape,
        "payload_rust": rust,
        "public": port.public,
        "simulation": port.simulation,
    })
}

fn controller_ports(controller: Option<&Controller>, inventory: &Inventory) -> Vec<Value> {
    match controller {
        Some(Controller::Exports(exports)) => exports
            .iter()
            .map(|export| {
                let contract = inventory
                    .ports
                    .binary_search_by(|port| port.reference.cmp(&export.target))
                    .ok()
                    .map(|index| report(&inventory.ports[index], inventory));
                json!({
                    "path": export.port.as_str(),
                    "target": export.target.to_string(),
                    "contract": contract,
                })
            })
            .collect(),
        Some(Controller::Program(program)) => inventory
            .ports
            .iter()
            .filter_map(|port| {
                if !port.public || port.reference.owner.direct()?.as_str() != program.id.as_str() {
                    return None;
                }
                let path = port.reference.port.as_str().strip_prefix("public.")?;
                Some(json!({
                    "path": path,
                    "target": port.reference.to_string(),
                    "contract": report(port, inventory),
                }))
            })
            .collect(),
        None => Vec::new(),
    }
}
