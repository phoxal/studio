//! Authored USB requirements and their explicit Host-local selections.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::{
    Target,
    resource_names::{valid_origin, valid_requirement},
    usb_inventory::Selection,
};

const MAX_USB_REQUIREMENTS: usize = 16;
pub const INPUT_LIMIT: usize = 256 * 1024;

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub schema: u32,
    pub target: Target,
    pub host: String,
    pub requirements: Vec<Needed>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Needed {
    pub occurrence: Vec<String>,
    pub requirement: String,
    pub component_interface: String,
    pub host_interface: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bindings {
    schema: u32,
    pub target: Target,
    host: String,
    bindings: Vec<Binding>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Binding {
    host_interface: String,
    selection: Selection,
}

impl Request {
    pub(crate) fn validate(&self) -> Result<(), String> {
        if self.schema != 1
            || !valid_origin(&self.host)
            || !(1..=MAX_USB_REQUIREMENTS).contains(&self.requirements.len())
        {
            return Err("Invalid USB requirements schema, Host or count.".into());
        }
        let mut endpoints = BTreeSet::new();
        let mut interfaces = BTreeSet::new();
        for item in &self.requirements {
            if !valid_requirement(&item.occurrence, &item.requirement)
                || !valid_origin(&item.component_interface)
                || !valid_origin(&item.host_interface)
            {
                return Err("A USB requirement has an invalid occurrence or interface.".into());
            }
            if !endpoints.insert((&item.occurrence, &item.requirement))
                || !interfaces.insert(&item.host_interface)
            {
                return Err(
                    "Each USB grant requires its own requirement and Host interface.".into(),
                );
            }
        }
        Ok(())
    }

    pub fn to_json(&self) -> Result<Vec<u8>, String> {
        self.validate()?;
        serde_json::to_vec_pretty(self).map_err(|error| error.to_string())
    }
}

impl Bindings {
    pub fn from_json(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() > INPUT_LIMIT {
            return Err("USB bindings exceed the input byte limit.".into());
        }
        let bindings: Self = serde_json::from_slice(bytes)
            .map_err(|error| format!("Invalid USB bindings: {error}"))?;
        if bindings.schema != 1
            || !valid_origin(&bindings.host)
            || !(1..=MAX_USB_REQUIREMENTS).contains(&bindings.bindings.len())
        {
            return Err("Invalid USB bindings schema, Host or count.".into());
        }
        let mut interfaces = BTreeSet::new();
        for binding in &bindings.bindings {
            if !valid_origin(&binding.host_interface) || !interfaces.insert(&binding.host_interface)
            {
                return Err("USB bindings must name distinct Host interfaces.".into());
            }
            binding.selection.validate()?;
        }
        Ok(bindings)
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn resolve(self, request: &Request) -> Result<Vec<Resolved>, String> {
        if self.host != request.host || self.target != request.target {
            return Err("USB bindings do not match the candidate target and Host.".into());
        }
        if self.bindings.len() != request.requirements.len() {
            return Err("Bind each USB Host interface captured by the candidate.".into());
        }
        let devices = crate::usb_inventory::inspect()?;
        self.bindings
            .into_iter()
            .map(|binding| {
                let needed = request
                    .requirements
                    .iter()
                    .find(|item| item.host_interface == binding.host_interface)
                    .ok_or_else(|| {
                        format!(
                            "USB interface {} is absent from the candidate.",
                            binding.host_interface
                        )
                    })?;
                binding
                    .selection
                    .review(&devices)
                    .map_err(|error| format!("{}: {error}", binding.host_interface))?;
                Ok(Resolved {
                    occurrence: needed.occurrence.clone(),
                    requirement: needed.requirement.clone(),
                    host_interface: binding.host_interface,
                    selection: binding.selection,
                })
            })
            .collect()
    }
}

#[cfg(target_os = "linux")]
pub(crate) struct Resolved {
    pub(crate) occurrence: Vec<String>,
    pub(crate) requirement: String,
    pub(crate) host_interface: String,
    pub(crate) selection: Selection,
}
