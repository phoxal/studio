//! One qualified physical dock model in the existing Scene worker, without resource wiring.
use super::Simulation;
use crate::assembly::{Address, Graph};
use crate::mechanics;
use crate::resolution::ResolvedRoot;
use crate::resources::{Origin, Plan};
use crate::source::{ChargePort, ChargeRole, Definition};
use rapier3d::prelude::Vector;
use std::collections::BTreeMap;

#[derive(Clone)]
pub(super) struct Port {
    address: Address,
    body: Address,
    battery: Origin,
    configuration: ChargePort,
}
pub(super) fn capture(
    root: &ResolvedRoot,
    graph: &Graph,
    plan: &Plan,
) -> Result<Vec<Port>, String> {
    let mut ports = Vec::new();
    for occurrence in &root.occurrences {
        let Definition::Assembly(component) =
            root.definitions[&occurrence.source].document.definition()
        else {
            continue;
        };
        for port in &component.charge_ports {
            let body = Address {
                scope: occurrence.path.instances.clone(),
                object: port.body.clone(),
            };
            if !graph.bodies.contains_key(&body) {
                return Err(format!(
                    "Dock port {} has no resolved physical Solid",
                    port.id
                ));
            }
            ports.push(Port {
                address: Address {
                    scope: body.scope.clone(),
                    object: port.id.clone(),
                },
                battery: plan
                    .charging_storage
                    .get(&Origin {
                        scope: body.scope.clone(),
                        capability: port.id.clone(),
                    })
                    .cloned()
                    .ok_or("Dock storage endpoint is unresolved")?,
                body,
                configuration: port.clone(),
            });
        }
    }
    if ports.len() > 256 {
        return Err("Scene exceeds the qualified limit of 256 physical dock ports".into());
    }
    ports.sort_by(|a, b| a.address.cmp(&b.address));
    Ok(ports)
}
#[derive(Clone, Copy)]
pub(super) struct Frame {
    position: Vector,
    normal: Vector,
    velocity: Vector,
}
#[derive(Clone, Debug)]
pub struct Step {
    pub started_at_ns: u64,
    pub duration_ns: u64,
    pub peer: Option<Address>,
    pub status: &'static str,
    pub drawn_j: f64,
    pub received_j: f64,
}
fn eligible(
    a: Frame,
    b: Frame,
    source: &ChargePort,
    receiver: &ChargePort,
) -> Result<(), &'static str> {
    let displacement = b.position - a.position;
    let reach = source.reach.min(receiver.reach);
    if displacement.length_squared() > reach * reach {
        return Err("Move dock frames within their configured reach");
    }
    if (-a.normal.dot(b.normal)).clamp(-1., 1.).acos()
        > source.alignment.min(receiver.alignment) + 1e-12
    {
        return Err("Align dock frame +Z normals to face one another");
    }
    if displacement.dot(a.normal) < -1e-12 || (-displacement).dot(b.normal) < -1e-12 {
        return Err("Approach the front of both dock frames");
    }
    if (b.velocity - a.velocity).length() > source.maximum_speed.min(receiver.maximum_speed) + 1e-12
    {
        return Err("Reduce relative dock approach speed");
    }
    Ok(())
}
impl Simulation {
    pub(super) fn dock_frames(&self) -> Result<Vec<Frame>, String> {
        self.prepared
            .charging
            .iter()
            .map(|port| {
                let solid = &self.bodies[&port.body];
                let body = &self.world.bodies[solid.body];
                let frame = solid.pose(&self.world) * mechanics::rigid(port.configuration.pose);
                let value = Frame {
                    position: frame.translation,
                    normal: frame.rotation * Vector::Z,
                    velocity: body.velocity_at_point(frame.translation),
                };
                if !value.position.is_finite()
                    || !value.normal.is_finite()
                    || !value.velocity.is_finite()
                {
                    return Err("Dock physical state exceeds the qualified numeric range".into());
                }
                Ok(value)
            })
            .collect()
    }
    pub(super) fn charge(
        &mut self,
        before: Vec<Frame>,
        physical_w: &BTreeMap<crate::resources::Scope, f64>,
        now: u64,
    ) -> Result<(), String> {
        let after = self.dock_frames()?;
        let ports = &self.prepared.charging;
        let mut candidates = vec![Vec::new(); ports.len()];
        let mut nearest = vec![f64::INFINITY; ports.len()];
        self.charging = ports
            .iter()
            .map(|p| {
                (
                    p.address.clone(),
                    Step {
                        started_at_ns: now,
                        duration_ns: self.prepared.environment.step_ns,
                        peer: None,
                        status: "Waiting for a compatible physical dock port",
                        drawn_j: 0.,
                        received_j: 0.,
                    },
                )
            })
            .collect();
        for (i, source) in ports
            .iter()
            .enumerate()
            .filter(|(_, p)| p.configuration.role == ChargeRole::Source)
        {
            for (j, receiver) in ports
                .iter()
                .enumerate()
                .filter(|(_, p)| p.configuration.role == ChargeRole::Receiver)
            {
                if source.body == receiver.body || source.battery == receiver.battery {
                    continue;
                }
                let distance = after[i].position.distance_squared(after[j].position);
                let result = eligible(
                    after[i],
                    after[j],
                    &source.configuration,
                    &receiver.configuration,
                )
                .and_then(|()| {
                    if self.powered.plan().batteries[&source.battery].voltage
                        != self.powered.plan().batteries[&receiver.battery].voltage
                    {
                        return Err("Dock Battery nominal voltages must match");
                    }
                    eligible(
                        before[i],
                        before[j],
                        &source.configuration,
                        &receiver.configuration,
                    )
                    .map_err(|_| "Maintain a compatible dock pose at both step boundaries")
                });
                if let Err(reason) = result {
                    for index in [i, j] {
                        if nearest[index].is_infinite() || distance < nearest[index] {
                            nearest[index] = distance;
                            self.charging.get_mut(&ports[index].address).unwrap().status = reason;
                        }
                    }
                } else {
                    candidates[i].push(j);
                    candidates[j].push(i);
                }
            }
        }
        let step_s = self.prepared.environment.step_ns as f64 / 1e9;
        let mut output = self.powered.charging_budgets(physical_w, step_s);
        for (i, source) in ports
            .iter()
            .enumerate()
            .filter(|(_, p)| p.configuration.role == ChargeRole::Source)
        {
            if candidates[i].is_empty() {
                continue;
            }
            if candidates[i].len() != 1 || candidates[candidates[i][0]].len() != 1 {
                self.charging.get_mut(&source.address).unwrap().status =
                    "Dock pairing is ambiguous; separate nearby ports";
                for &j in &candidates[i] {
                    self.charging.get_mut(&ports[j].address).unwrap().status =
                        "Dock pairing is ambiguous; separate nearby ports";
                }
                continue;
            }
            let j = candidates[i][0];
            let receiver = &ports[j];
            let remaining = output
                .get_mut(&source.battery)
                .expect("captured dock Battery");
            let limit = (*remaining).min(
                source
                    .configuration
                    .maximum_w
                    .min(receiver.configuration.maximum_w)
                    * step_s,
            );
            let (drawn, received) =
                self.powered
                    .transfer_charge(&source.battery, &receiver.battery, limit);
            *remaining = (*remaining - drawn).max(0.);
            let status = if received > 0. {
                "Transferring energy through physical dock"
            } else if self.powered.observation.batteries[&receiver.battery]
                >= self.powered.plan().batteries[&receiver.battery].capacity_j
            {
                "Receiver Battery is full"
            } else if self.powered.observation.batteries[&source.battery] <= 0. {
                "Source Battery is empty"
            } else if limit <= 0. {
                "Source output is occupied by its powered loads"
            } else {
                "Transfer is below the supported numeric resolution"
            };
            for (index, peer) in [(i, j), (j, i)] {
                let step = self.charging.get_mut(&ports[index].address).unwrap();
                step.peer = Some(ports[peer].address.clone());
                step.status = status;
                step.drawn_j = drawn;
                step.received_j = received;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod qualification;
