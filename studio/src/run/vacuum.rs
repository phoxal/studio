//! Bounded, contact-dependent suction for an authored Vacuum capability.
use super::{Address, Simulation, Vector, joint_motion};
use crate::{
    assembly::Graph,
    mechanics,
    powered::VacuumStep,
    resolution::ResolvedRoot,
    resources::{Consumer, Origin, Scope},
    source::{Definition, JointKind, Vacuum},
};
use phoxal::capabilities::vacuum::GripState;
use rapier3d::geometry::NEW_CONTACT_BIT;
use std::collections::BTreeMap;

const MIN_NORMAL_ALIGNMENT: f64 = 0.9;
const CONTACT_TOLERANCE_M: f64 = 0.0001;

#[derive(Clone)]
pub(super) struct Model {
    address: Address,
    body: Address,
    cup: Vacuum,
}

pub(super) fn capture(root: &ResolvedRoot, graph: &Graph) -> Result<Vec<Model>, String> {
    let mut models = Vec::new();
    for occurrence in &root.occurrences {
        let Definition::Assembly(component) =
            root.definitions[&occurrence.source].document.definition()
        else {
            continue;
        };
        for cup in &component.vacuums {
            let address = Address {
                scope: occurrence.path.instances.clone(),
                object: cup.id.clone(),
            };
            let body = Address {
                scope: address.scope.clone(),
                object: cup.body.clone(),
            };
            if !graph.bodies.contains_key(&body) {
                return Err(format!("Vacuum {address} has no captured cup Solid"));
            }
            models.push(Model {
                address,
                body,
                cup: cup.clone(),
            });
        }
    }
    Ok(models)
}

#[derive(Default)]
pub(super) enum Latch {
    #[default]
    Released,
    Engaging(Option<(Address, u64)>),
    Holding(Seal),
    Failed,
}

pub(super) struct Seal {
    target: Address,
    cup_point: Vector,
    target_point: Vector,
    target_normal: Vector,
}

impl Latch {
    fn state(&self) -> GripState {
        match self {
            Self::Released => GripState::Released,
            Self::Engaging(_) => GripState::Engaging,
            Self::Holding(_) => GripState::Holding,
            Self::Failed => GripState::Failed,
        }
    }
}

impl Simulation {
    pub(super) fn apply_vacuums(
        &mut self,
        now: u64,
        step_s: f64,
        available: &mut BTreeMap<Origin, f64>,
        demand: &mut BTreeMap<Scope, f64>,
    ) -> Result<(), String> {
        let boundary = now
            .checked_add(self.prepared.environment.step_ns)
            .ok_or("Vacuum time overflow")?;
        for index in 0..self.prepared.vacuums.len() {
            let model = self.prepared.vacuums[index].clone();
            let consumer = Consumer::Physical(model.address.scope.clone());
            let powered = self.powered.physical_power(&model.address.scope);
            let requested = self.powered.vacuum_requested(&model.address, boundary);
            let previous = self
                .vacuum_latches
                .remove(&model.address)
                .filter(|_| {
                    self.powered
                        .observation
                        .vacuums
                        .get(&model.address)
                        .is_some_and(|step| step.state != GripState::Released)
                })
                .unwrap_or_default();
            let mut energy_j = 0.;
            let mut force_n = 0.;
            let next = if !requested || !powered {
                Latch::Released
            } else {
                let need = model.cup.power_w * step_s;
                if !need.is_finite() || need <= 0. {
                    return Err(format!(
                        "Vacuum {} activity energy is out of range",
                        model.address
                    ));
                }
                let funded = if let Some(supply) = self.powered.plan().power.get(&consumer) {
                    let budget = available.get_mut(supply).expect("captured Vacuum Battery");
                    let roundoff = budget.abs().max(need) * (8. * f64::EPSILON);
                    if *budget + roundoff >= need {
                        energy_j = budget.min(need);
                        *budget = (*budget - energy_j).max(0.);
                        true
                    } else {
                        false
                    }
                } else {
                    energy_j = need;
                    true
                };
                if funded {
                    *demand.entry(model.address.scope.clone()).or_default() += energy_j / step_s;
                    let advanced = self.advance_vacuum(&model, previous, now);
                    if let Latch::Holding(seal) = &advanced {
                        match self.apply_suction(&model, seal, step_s) {
                            Some(force) => {
                                force_n = force;
                                advanced
                            }
                            None => Latch::Failed,
                        }
                    } else {
                        advanced
                    }
                } else {
                    Latch::Failed
                }
            };
            self.powered.observation.vacuums.insert(
                model.address.clone(),
                VacuumStep {
                    state: next.state(),
                    powered,
                    requested,
                    force_n,
                    energy_j,
                },
            );
            self.vacuum_latches.insert(model.address, next);
        }
        Ok(())
    }

    fn advance_vacuum(&self, model: &Model, previous: Latch, now: u64) -> Latch {
        let previous_contact = match previous {
            Latch::Holding(_) | Latch::Failed => return previous,
            Latch::Released => None,
            Latch::Engaging(contact) => contact,
        };
        let Some(seal) = self.vacuum_contact(model) else {
            return Latch::Engaging(None);
        };
        let since = previous_contact
            .filter(|(peer, _)| peer == &seal.target)
            .map_or(now, |(_, since)| since);
        if now - since >= model.cup.engage_ns {
            Latch::Holding(seal)
        } else {
            Latch::Engaging(Some((seal.target, since)))
        }
    }

    fn vacuum_contact(&self, model: &Model) -> Option<Seal> {
        if self.tick == 0 {
            return None;
        }
        let solid = self.bodies.get(&model.body)?;
        let solid_pose = solid.pose(&self.world);
        let frame = solid_pose * mechanics::rigid(model.cup.pose);
        let normal = frame.rotation * Vector::Z;
        let owner = self.prepared.root.system_owner(&model.body.scope);
        let max_radius = model.cup.radius + CONTACT_TOLERANCE_M.min(model.cup.radius * 0.01);
        let gap = seal_gap(model);
        let mut nearest: Option<(f64, Seal)> = None;
        for pair in self
            .world
            .contact_pairs()
            .filter(|pair| pair.has_any_active_contact())
        {
            let addresses =
                [pair.collider1, pair.collider2].map(|handle| self.contact_surfaces.body(handle));
            let cup = if addresses[0] == Some(&model.body) {
                0
            } else if addresses[1] == Some(&model.body) {
                1
            } else {
                continue;
            };
            let Some(target) = addresses[1 - cup] else {
                continue;
            };
            let Some(target_body) = self.bodies.get(target) else {
                continue;
            };
            if target_body.body == solid.body
                || !self.world.bodies[target_body.body].is_dynamic()
                || owner.is_some_and(|system| target.scope.starts_with(&system.path.instances))
            {
                continue;
            }
            let target_pose = target_body.pose(&self.world);
            for manifold in pair
                .solver_manifolds()
                .iter()
                .filter(|manifold| manifold.data.num_active_contacts() > 0)
            {
                let contact_normal = if cup == 0 {
                    manifold.data.normal
                } else {
                    -manifold.data.normal
                };
                if normal.dot(contact_normal) < MIN_NORMAL_ALIGNMENT {
                    continue;
                }
                let first = *self.world.colliders[pair.collider1].position()
                    * manifold.subshape_pos1().copied().unwrap_or_default();
                let second = *self.world.colliders[pair.collider2].position()
                    * manifold.subshape_pos2().copied().unwrap_or_default();
                let in_cup = frame.inverse();
                let mut contact_sum = Vector::ZERO;
                let mut contact_count = 0;
                for solved in &manifold.data.solver_contacts {
                    let index = (solved.contact_id[0] & !NEW_CONTACT_BIT) as usize;
                    let Some(contact) = manifold.points.get(index) else {
                        continue;
                    };
                    let a = first * contact.local_p1;
                    let b = second * contact.local_p2;
                    if (b - a).dot(manifold.data.normal) > CONTACT_TOLERANCE_M {
                        continue;
                    }
                    let local = in_cup * ((a + b) * 0.5);
                    if local.is_finite()
                        && local.z.abs() <= gap
                        && local.x.hypot(local.y) <= max_radius
                    {
                        contact_sum += local;
                        contact_count += 1;
                    }
                }
                if contact_count == 0 {
                    continue;
                }
                // The patch center gives broad face contact a stable grip away from its rim.
                let patch = contact_sum / f64::from(contact_count);
                let point = frame * patch;
                let radial = patch.x.hypot(patch.y);
                if nearest.as_ref().is_none_or(|(distance, prior)| {
                    radial
                        .total_cmp(distance)
                        .then_with(|| target.cmp(&prior.target))
                        .is_lt()
                }) {
                    nearest = Some((
                        radial,
                        Seal {
                            target: target.clone(),
                            cup_point: solid_pose.inverse() * point,
                            target_point: target_pose.inverse() * point,
                            target_normal: target_pose.rotation.inverse() * contact_normal,
                        },
                    ));
                }
            }
        }
        nearest.map(|(_, seal)| seal)
    }

    fn apply_suction(&mut self, model: &Model, seal: &Seal, step_s: f64) -> Option<f64> {
        let cup = self.bodies.get(&model.body)?;
        let target = self.bodies.get(&seal.target)?;
        let cup_pose = cup.pose(&self.world);
        let target_pose = target.pose(&self.world);
        let axis = (cup_pose * mechanics::rigid(model.cup.pose)).rotation * Vector::Z;
        let normal = target_pose.rotation * seal.target_normal;
        if axis.dot(normal) < MIN_NORMAL_ALIGNMENT {
            return None;
        }
        let points = [cup_pose * seal.cup_point, target_pose * seal.target_point];
        let error = points[1] - points[0];
        let gap = seal_gap(model);
        if !error.is_finite() || error.length() > gap {
            return None;
        }
        let stiffness = model.cup.max_force_n / gap;
        let handles = [cup.body, target.body];
        let axes = [Vector::X, Vector::Y, Vector::Z];
        // Resolve compliant point retention implicitly with the captured point mass.
        // Cap the combined impulse so no solver step exceeds the authored holding force.
        let impulses = axes.map(|axis| {
            let (speed, inverse_mass) = joint_motion(
                &self.world.bodies[handles[0]],
                &self.world.bodies[handles[1]],
                JointKind::Linear,
                points,
                axis,
            );
            if inverse_mass <= 0. {
                return 0.;
            }
            let damping = 2. * (stiffness / inverse_mass).sqrt();
            let response = step_s * (damping + step_s * stiffness);
            -(stiffness * step_s * error.dot(axis) + response * speed)
                / (1. + inverse_mass * response)
        });
        let impulse = Vector::from_array(impulses);
        if !impulse.is_finite() {
            return None;
        }
        let impulse = impulse.clamp_length_max(model.cup.max_force_n * step_s);
        self.world.bodies[handles[0]].apply_impulse_at_point(-impulse, points[0], true);
        self.world.bodies[handles[1]].apply_impulse_at_point(impulse, points[1], true);
        Some(impulse.length() / step_s)
    }
}

fn seal_gap(model: &Model) -> f64 {
    (0.2 * model.cup.radius).clamp(1e-6, 0.005)
}
