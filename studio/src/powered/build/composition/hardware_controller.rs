// Compiled into the physical System to expose the Rust Controller contract.
#[allow(dead_code)]
mod hardware_controller {
    use phoxal::{
        payload::Schema,
        port::{self, Contract, Delivery, Direction, Endpoint, Kind, NamedPort, Ports},
    };
    use serde_json::{Value, json};

    use super::{
        hardware_resource_wire::{ControllerDelivery, ControllerPort, ControllerPortKind, MAX_CONTROLLER_PORTS},
        system_ports::Network,
    };

    pub(super) fn program<P: Ports>(
        slot: u32,
        ports: &mut Vec<ControllerPort>,
    ) -> Result<(), String> {
        let fields = P::PORTS
            .iter()
            .find_map(|field| match field.contract {
                Contract::Group(fields) if field.name == "public" && field.public => Some(fields),
                _ => None,
            })
            .ok_or("The executable Controller requires a public Rust port group.")?;
        append_group(slot, "", fields, ports)
    }

    fn append_group(
        slot: u32,
        parent: &str,
        fields: &[NamedPort],
        ports: &mut Vec<ControllerPort>,
    ) -> Result<(), String> {
        for field in fields.iter().filter(|field| field.public) {
            let name = port::field_path(parent, field.name);
            if !port::valid_path(&name) {
                return Err(format!(
                    "Controller port {name} exceeds the physical port path limit."
                ));
            }
            match field.contract {
                Contract::Group(children) => append_group(slot, &name, children, ports)?,
                Contract::Endpoint(endpoint) => {
                    append(slot, &name, &format!("public.{name}"), endpoint, ports)?;
                }
            }
        }
        Ok(())
    }

    pub(super) fn export<P: Ports>(
        slot: u32,
        name: &str,
        path: &str,
        ports: &mut Vec<ControllerPort>,
    ) -> Result<(), String> {
        let endpoint = P::endpoint(path).ok_or_else(|| {
            format!("Controller export {name} has no selected Rust endpoint at {path}.")
        })?;
        append(slot, name, path, endpoint, ports)
    }

    fn append(
        slot: u32,
        name: &str,
        path: &str,
        endpoint: Endpoint,
        ports: &mut Vec<ControllerPort>,
    ) -> Result<(), String> {
        let kind = match (endpoint.direction, endpoint.kind) {
            (Direction::Input, Kind::Command) => ControllerPortKind::Command,
            (Direction::Output, Kind::State) => ControllerPortKind::State,
            (Direction::Output, Kind::Event) => ControllerPortKind::Event,
            _ => return Ok(()),
        };
        let delivery = if kind == ControllerPortKind::Command {
            Some(match endpoint.command_delivery {
                Some(Delivery::Command) => ControllerDelivery::Discrete,
                Some(Delivery::Continuous) => ControllerDelivery::Continuous,
                _ => return Err(format!("Controller Command {name} has no declared delivery contract.")),
            })
        } else {
            None
        };
        // Camera frames have their own transport and cannot travel over the inline port channel.
        if matches!(endpoint.payload, Schema::Camera { .. }) {
            return Ok(());
        }
        if ports.len() >= MAX_CONTROLLER_PORTS || !port::valid_path(name) || !port::valid_path(path)
        {
            return Err(format!(
                "Controller port {name} exceeds the physical port catalog bounds."
            ));
        }
        let payload = shape(endpoint.payload, &mut 256).ok_or_else(|| {
            format!(
                "Controller port {name} has a payload schema outside the physical catalog bounds."
            )
        })?;
        ports.push(ControllerPort {
            name: name.into(),
            slot,
            path: path.into(),
            kind,
            delivery,
            payload,
        });
        Ok(())
    }

    pub(super) fn install(network: &Network, ports: &mut [ControllerPort]) -> Result<(), String> {
        ports.sort_by(|left, right| left.name.cmp(&right.name));
        if ports.windows(2).any(|pair| pair[0].name == pair[1].name) {
            return Err("Physical Controller port names must be unique.".into());
        }
        // Use the advertised catalog's index without adding an application consumer.
        network.observe_public_outputs(
            ports
                .iter()
                .enumerate()
                .filter(|(_, port)| port.kind != ControllerPortKind::Command)
                .map(|(index, port)| (index as u8, port.slot as usize, port.path.clone()))
                .collect(),
        );
        for port in ports
            .iter()
            .filter(|port| port.kind == ControllerPortKind::Command)
        {
            network
                .expose_command(port.slot as usize, &port.path)
                .map_err(|error| match error {
                    phoxal::api::Error::Authority => format!(
                        "Controller command {} already has a producer in the System.",
                        port.name
                    ),
                    error => format!(
                        "Cannot expose physical Controller port {}: {error:?}",
                        port.name
                    ),
                })?;
        }
        Ok(())
    }

    fn shape(schema: Schema, remaining: &mut usize) -> Option<Value> {
        *remaining = remaining.checked_sub(1)?;
        Some(match schema {
            Schema::Unit => json!({"type": "unit"}),
            Schema::Bool => json!({"type": "boolean"}),
            Schema::Integer { bits, signed } => {
                json!({"type": "integer", "bits": bits, "signed": signed})
            }
            Schema::Float { bits } => json!({"type": "float", "bits": bits}),
            Schema::Quantity { unit } => json!({"type": "quantity", "unit": unit}),
            Schema::String => json!({"type": "string"}),
            Schema::Optional(item) => json!({"type": "optional", "item": shape(*item, remaining)?}),
            Schema::Sequence { item, length } => {
                json!({"type": "sequence", "item": shape(*item, remaining)?, "length": length})
            }
            Schema::Tuple(items) => {
                let items = items
                    .iter()
                    .map(|item| shape(**item, remaining))
                    .collect::<Option<Vec<_>>>()?;
                json!({"type": "tuple", "items": items})
            }
            Schema::Record(members) => {
                let fields = members
                    .iter()
                    .map(|member| Some((member.name.to_owned(), shape(*member.schema, remaining)?)))
                    .collect::<Option<serde_json::Map<_, _>>>()?;
                json!({"type": "record", "fields": fields})
            }
            Schema::Enum(variants) => {
                let variants = variants
                    .iter()
                    .map(|variant| {
                        let payload = match variant.payload {
                            Some(payload) => shape(*payload, remaining)?,
                            None => Value::Null,
                        };
                        Some((variant.name.to_owned(), payload))
                    })
                    .collect::<Option<serde_json::Map<_, _>>>()?;
                json!({"type": "enum", "variants": variants})
            }
            Schema::Camera { rgb } => json!({"type": "camera", "rgb": rgb}),
            _ => return None,
        })
    }
}
