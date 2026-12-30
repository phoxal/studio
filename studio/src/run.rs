//! A captured Scene owns one execution world. Render pacing and source refresh cannot mutate it.
use crate::assembly::Address;
use crate::mechanics;
#[cfg(test)]
use crate::resolution;
use crate::source::{Definition, JointKind, Pose};
use phoxal::driver::MotorMode;
use phoxal::model::identity::{ConfigurationDigest, ExecutionIdentity, RunGeneration, RunId};
use rapier3d::prelude::*;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
#[cfg(test)]
use std::path::Path;
#[cfg(test)]
use std::path::PathBuf;
use std::sync::Arc;
#[cfg(test)]
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(test)]
use std::time::Duration;

use std::time::Instant;
mod camera_sensor;
pub(crate) use camera_sensor::camera_plane;
mod capture;
pub(crate) mod device_check;
pub use capture::Prepared;
pub(crate) use capture::{
    EXECUTOR_REVISION, Equipment, PreparationStage, Purpose, equipment, manual_subjects,
};
mod charging;
mod contacts;
pub use contacts::ContactSnapshot;
#[cfg(test)]
mod energy_qualification;
#[cfg(test)]
#[path = "../../tests/support/glb.rs"]
pub(crate) mod glb_fixture;
pub(crate) mod input;
mod intervention;
pub(crate) mod live_inspector;
mod occurrence;
mod physics;
#[cfg(test)]
mod room_tests;
#[cfg(test)]
pub(crate) mod testing;
mod vacuum;

mod playback_clock;
mod replay;

mod management;
mod worker;

pub use playback_clock::Pacing;

pub(crate) use playback_clock::{PLAYBACK_PUBLICATION, PlaybackClock};

pub use worker::{Command, Worker};
#[cfg(test)]
use worker::{observe_stop, step_active};

#[cfg(test)]
mod performance_qualification;
#[cfg(test)]
pub(crate) mod qualification_support;
#[cfg(test)]
mod review_examples_qualification;
#[cfg(test)]
pub(crate) mod typed_controller_qualification;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Stopped,
    Running,
    Paused,
    Faulted,
}
#[derive(Clone)]
pub struct Observation {
    pub identity: ExecutionIdentity,
    pub tick: u64,
    pub time_ns: u64,
    pub(crate) trace: Option<Arc<crate::run_observation::Trace>>,

    pub(crate) sampled_at: Instant,
    pub last_input_sequence: u64,
    pub environment: EnvironmentState,
    pub poses: BTreeMap<Address, Pose>,
    /// Runtime body addresses reuse captured geometry with independent physics state.
    pub(crate) runtime_bodies: BTreeMap<Address, RuntimeBody>,
    pub coordinates: BTreeMap<Address, f64>,
    /// Signed instantaneous Joint-axis velocity from the captured physics state, not a sensor.
    pub joint_velocities: BTreeMap<Address, f64>,
    pub bodies: BTreeMap<Address, BodyState>,
    pub contact_snapshot: Option<ContactSnapshot>,
    pub grab_pending: bool,
    pub powered: crate::powered::Observation,
    pub actuation: BTreeMap<Address, ActuationStep>,
    pub brakes: BTreeMap<Address, BrakeStep>,
    pub charging: BTreeMap<Address, charging::Step>,
    pub(crate) tuning: live_inspector::Tuning,
}
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct RuntimeBody {
    pub(crate) captured: Address,
    pub(crate) occurrence_number: u64,
    inserted_at_tick: u64,
}
#[derive(Clone, Copy)]
pub struct EnvironmentState {
    pub gravity: [f64; 3],
    pub ground_friction: Option<f64>,
    pub gravity_changed_at_tick: Option<u64>,
    pub ground_friction_changed_at_tick: Option<u64>,
}

impl Observation {
    pub fn constraint_frames(
        &self,
        constraint: &crate::assembly::Constraint,
    ) -> Option<(Pose, Pose)> {
        Some((
            crate::mechanics::compose(*self.poses.get(&constraint.a)?, constraint.frame_a),
            crate::mechanics::compose(*self.poses.get(&constraint.b)?, constraint.frame_b),
        ))
    }
}
/// Read-only effects from the last attempted physical step, never command authority.
#[derive(Clone, Copy, Debug)]
pub struct ActuationStep {
    pub started_at_ns: u64,
    pub duration_ns: u64,
    pub requested_effort: f64,
    pub modeled_effort: f64,
    pub applied_effort: f64,
    pub work_j: f64,
    pub electrical_j: f64,
    pub impulse_speeds: Option<[f64; 2]>,
    pub target: Option<(MotorMode, f64)>,
    pub limit: Option<ActuationLimit>,
    integral_effort: f64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActuationLimit {
    Effort,
    MotorResponse,
    Speed,
    Power,
}
fn servo_effort(
    model: crate::source::MotorServo,
    velocity_error: f64,
    integral_effort: f64,
    inverse_response: f64,
    step_s: f64,
) -> (f64, f64) {
    // Solve the servo against the error after its own impulse. A high gain on a
    // light axis would otherwise inject alternating acceleration and braking work.
    let mobility = inverse_response * step_s;
    let proportional = 1. + model.velocity_gain * mobility;
    let integral_gain = model.integral_gain * step_s;
    let increment = integral_gain * (velocity_error - mobility * integral_effort)
        / (proportional + integral_gain * mobility);
    let integral = (integral_effort + increment)
        .clamp(-model.integral_effort_limit, model.integral_effort_limit);
    (
        (model.velocity_gain * velocity_error + integral) / proportional,
        integral,
    )
}
fn motor_effort(
    model: &crate::source::MotorResponse,
    requested: f64,
    previous: f64,
    speed: f64,
    step_s: f64,
) -> f64 {
    if requested == 0. {
        return 0.;
    }
    let direction = requested.signum();
    let input_speed = (direction * speed * model.gear_ratio).clamp(0., model.no_load_speed);
    let fraction = match model.rated_point {
        Some([rated_speed, effort]) => {
            let rated_effort = effort / model.stall_effort;
            if input_speed < rated_speed {
                1. - (1. - rated_effort) * (input_speed / rated_speed)
            } else {
                rated_effort
                    * ((model.no_load_speed - input_speed) / (model.no_load_speed - rated_speed))
            }
        }
        None => (model.no_load_speed - input_speed) / model.no_load_speed,
    };
    let available = model.joint_stall_effort() * fraction;
    let slew = model.joint_effort_rate().map_or(f64::INFINITY, |rate| {
        (previous * direction).max(0.) + rate * step_s
    });
    direction * requested.abs().min(available).min(slew)
}
#[derive(Clone, Copy, Debug)]
pub struct BrakeStep {
    pub started_at_ns: u64,
    pub duration_ns: u64,
    pub applied_effort: f64,
    pub dissipated_j: f64,
}
#[derive(Clone)]
pub struct BodyState {
    pub linear_velocity: [f64; 3],
    pub angular_velocity: [f64; 3],
    pub mass_kg: f64,
    pub center_of_mass: [f64; 3],
    pub principal_inertia: [f64; 3],
    pub sleeping: bool,
    pub contacts: usize,
    pub predictive_contacts: usize,
}
#[derive(Clone)]

pub struct Readout {
    pub mode: Mode,
    pub resetting: bool,
    pub pacing: Pacing,
    pub observation: Option<Arc<Observation>>,
    pub prepared: Option<Arc<Prepared>>,
    pub error: Option<String>,
}

impl Default for Readout {
    fn default() -> Self {
        Self {
            mode: Mode::Stopped,
            resetting: false,
            pacing: Pacing::Realtime,
            observation: None,
            prepared: None,
            error: None,
        }
    }
}
#[derive(Clone)]
pub struct GrabSpec {
    pub body: Address,
    pub local: [f64; 3],
    pub target: [f64; 3],
    pub maximum_force: f64,
    pub valid_until_ns: u64,
}
pub struct Simulation {
    pub prepared: Arc<Prepared>,
    pub identity: ExecutionIdentity,
    world: PhysicsWorld,
    bodies: BTreeMap<Address, physics::SolidBinding>,
    contact_surfaces: contacts::Surfaces,
    runtime: BTreeMap<phoxal::scenario::RuntimeOccurrence, occurrence::Instance>,
    runtime_bodies: BTreeMap<Address, RuntimeBody>,
    runtime_occurrence_count: u64,
    contact_focus: Option<Address>,
    ground_collider: Option<ColliderHandle>,
    gravity_changed_at_tick: Option<u64>,
    ground_friction_changed_at_tick: Option<u64>,
    last_solved_gravity: Vector,
    rolling_resistance: bool,
    tick: u64,
    last_input_sequence: u64,
    grab: Option<GrabSpec>,
    scenario_force: Option<intervention::TimedForce>,
    vacuum_latches: BTreeMap<Address, vacuum::Latch>,
    imu_velocities: BTreeMap<Address, (u64, Vector)>,
    powered: crate::powered::State,
    actuation: BTreeMap<Address, ActuationStep>,
    brakes: BTreeMap<Address, BrakeStep>,
    charging: BTreeMap<Address, charging::Step>,
    recorder: Option<crate::run_observation::Recorder>,
    #[cfg(test)]
    fail_after_physics: bool,
}
struct SystemContactFilter<'a>(&'a contacts::Surfaces);

impl PhysicsHooks for SystemContactFilter<'_> {
    fn filter_contact_pair(&self, context: &PairFilterContext<'_>) -> Option<SolverFlags> {
        if let (Some(first), Some(second)) = (context.rigid_body1, context.rigid_body2) {
            let first = &context.bodies[first];
            let second = &context.bodies[second];
            if !first.is_dynamic() && !second.is_dynamic() {
                return None;
            }
        }
        let first = context.colliders[context.collider1].user_data;
        let second = context.colliders[context.collider2].user_data;
        ((first == 0 || first != second || self.0.paired(context.collider1, context.collider2))
            && !self.0.excludes_pair(context.collider1, context.collider2))
        .then_some(SolverFlags::COMPUTE_RIGID_IMPULSES)
    }

    fn modify_solver_contacts(&self, context: &mut ContactModificationContext<'_>) {
        let [first, second] = [context.collider1, context.collider2];
        let [first_friction, second_friction] =
            [first, second].map(|handle| context.colliders[handle].friction());
        let Some(rigid) = context.rigid_mut() else {
            return;
        };
        let (Some(a), Some(b)) = (
            self.0.for_subshape(first, rigid.manifold.subshape1),
            self.0.for_subshape(second, rigid.manifold.subshape2),
        ) else {
            return;
        };
        let friction = |surface: &contacts::Surface, collider_friction: f64| {
            if surface.body.is_none() {
                collider_friction
            } else {
                surface.material.properties.friction.sqrt()
            }
        };
        *rigid.friction = friction(a, first_friction) * friction(b, second_friction);
        *rigid.restitution = a
            .material
            .properties
            .restitution
            .max(b.material.properties.restitution);
    }
}

#[derive(Clone, Copy)]
struct MotorPower {
    available_j: f64,
    efficiency: f64,
    stall_loss_j: f64,
    stall_impulse: f64,
}

struct FundedImpulse {
    impulse: f64,
    work_j: f64,
    electrical_j: f64,
    limit: Option<ActuationLimit>,
}

/// Fixed-step non-regenerative actuator work and torque-dependent winding losses.
/// The response is inverse angular inertia or inverse point mass for the Joint axis.
fn effort_impulse(
    requested: f64,
    speed: f64,
    inverse_response: f64,
    maximum_speed: f64,
    power: MotorPower,
) -> Result<FundedImpulse, String> {
    if ![
        requested,
        speed,
        inverse_response,
        maximum_speed,
        power.available_j,
        power.stall_loss_j,
        power.stall_impulse,
    ]
    .iter()
    .all(|v| v.is_finite())
        || inverse_response < 0.
    {
        return Err("Actuator work cannot be represented by the qualified solver".into());
    }
    if requested == 0. || power.available_j <= 0. {
        return Ok(FundedImpulse {
            impulse: 0.,
            work_j: 0.,
            electrical_j: 0.,
            limit: (requested != 0.).then_some(ActuationLimit::Power),
        });
    }
    let direction = requested.signum();
    let start = speed * direction;
    let mut impulse = requested.abs();
    if inverse_response > 0. {
        impulse = impulse.min(((maximum_speed - start) / inverse_response).max(0.));
    } else if start >= maximum_speed {
        impulse = 0.;
    }
    let mut limit = (impulse < requested.abs()).then_some(ActuationLimit::Speed);
    let work = |p: f64| {
        let end = start + inverse_response * p;
        if start < 0. && end > 0. {
            (start * start + end * end) / (2. * inverse_response)
        } else {
            (start + end).abs() * p * 0.5
        }
    };
    let electrical = |p: f64| {
        let extra_loss = if power.stall_loss_j > 0. && p > 0. {
            power.stall_loss_j * (p / power.stall_impulse).powi(2)
        } else {
            0.
        };
        work(p) / power.efficiency + extra_loss
    };
    let requested_j = electrical(impulse);
    if !requested_j.is_finite() {
        return Err("Actuator work exceeds the qualified numeric range".into());
    }
    if requested_j > power.available_j {
        limit = Some(ActuationLimit::Power);
        let (mut lower, mut upper) = (0., impulse);
        // Absolute work is monotonic, including when braking through zero speed.
        // Keep the funded lower bound so rounding cannot overdraw the source.
        for _ in 0..64 {
            let middle = lower + (upper - lower) * 0.5;
            if electrical(middle) <= power.available_j {
                lower = middle;
            } else {
                upper = middle;
            }
        }
        impulse = lower;
    }
    Ok(FundedImpulse {
        impulse: direction * impulse,
        work_j: work(impulse),
        electrical_j: electrical(impulse),
        limit,
    })
}

fn joint_measurement(
    world: &PhysicsWorld,
    bodies: &BTreeMap<Address, physics::SolidBinding>,
    constraint: &crate::assembly::Constraint,
) -> Option<(f64, f64, JointKind)> {
    let joint = constraint
        .joint
        .as_ref()
        .filter(|joint| joint.kind != JointKind::Fixed)?;
    let first = &bodies[&constraint.a];
    let second = &bodies[&constraint.b];
    let a = &world.bodies[first.body];
    let b = &world.bodies[second.body];
    let frame_a = first.pose(world) * mechanics::rigid(constraint.frame_a);
    let frame_b = second.pose(world) * mechanics::rigid(constraint.frame_b);
    let relative = frame_a.inverse() * frame_b;
    let axis = Vector::from_array(joint.axis);
    let coordinate = if joint.kind == JointKind::Linear {
        relative.translation.dot(axis)
    } else {
        let rotation = relative.rotation;
        let angle = 2. * rotation.xyz().dot(axis).atan2(rotation.w);
        (angle + std::f64::consts::PI).rem_euclid(std::f64::consts::TAU) - std::f64::consts::PI
    };
    let (velocity, _) = joint_motion(
        a,
        b,
        joint.kind,
        [frame_a.translation, frame_b.translation],
        frame_a.rotation * axis,
    );
    Some((coordinate, velocity, joint.kind))
}

fn joint_motion(
    a: &RigidBody,
    b: &RigidBody,
    kind: JointKind,
    points: [Vector; 2],
    axis: Vector,
) -> (f64, f64) {
    let speed = joint_speed(a, b, kind, points, axis);
    let response = inverse_axis_response(a, kind, points[0], axis)
        + inverse_axis_response(b, kind, points[1], axis);
    (speed, response)
}

fn joint_speed(
    a: &RigidBody,
    b: &RigidBody,
    kind: JointKind,
    points: [Vector; 2],
    axis: Vector,
) -> f64 {
    match kind {
        JointKind::Rotational => (b.angvel() - a.angvel()).dot(axis),
        JointKind::Linear => {
            (b.velocity_at_point(points[1]) - a.velocity_at_point(points[0])).dot(axis)
        }
        JointKind::Fixed => 0.,
    }
}

fn inverse_axis_response(body: &RigidBody, kind: JointKind, point: Vector, axis: Vector) -> f64 {
    let mass = body.mass_properties();
    match kind {
        JointKind::Rotational => axis.dot(mass.effective_world_inv_inertia * axis),
        JointKind::Linear => {
            let lever = (point - body.center_of_mass()).cross(axis);
            axis.dot(mass.effective_inv_mass * axis)
                + lever.dot(mass.effective_world_inv_inertia * lever)
        }
        JointKind::Fixed => 0.,
    }
}

fn apply_joint_impulse(
    world: &mut PhysicsWorld,
    bodies: [RigidBodyHandle; 2],
    kind: JointKind,
    points: [Vector; 2],
    axis: Vector,
    impulse: f64,
) -> Result<(), String> {
    match kind {
        JointKind::Rotational => {
            world.bodies[bodies[0]].apply_torque_impulse(-axis * impulse, true);
            world.bodies[bodies[1]].apply_torque_impulse(axis * impulse, true);
        }
        JointKind::Linear => {
            world.bodies[bodies[0]].apply_impulse_at_point(-axis * impulse, points[0], true);
            world.bodies[bodies[1]].apply_impulse_at_point(axis * impulse, points[1], true);
        }
        JointKind::Fixed => return Err("Fixed Joints cannot apply physical effort".into()),
    }
    Ok(())
}

/// Implicit viscous damping is passive for every qualified step, including stiff damping.
/// Bound the average effort and stop impulse so it cannot reverse the relative motion.
fn passive_brake_impulse(
    speed: f64,
    inverse_response: f64,
    damping: f64,
    maximum_effort: f64,
    step_s: f64,
) -> Result<(f64, f64), String> {
    if ![speed, inverse_response, damping, maximum_effort, step_s]
        .iter()
        .all(|v| v.is_finite())
        || inverse_response < 0.
        || damping < 0.
        || maximum_effort <= 0.
        || step_s <= 0.
    {
        return Err("Brake response cannot be represented by the qualified solver".into());
    }
    if damping == 0. {
        return Ok((0., 0.));
    }
    let gain = step_s / (damping.recip() + inverse_response * step_s);
    let mut impulse = (-speed * gain).clamp(-maximum_effort * step_s, maximum_effort * step_s);
    if inverse_response > 0. {
        impulse = impulse.signum() * impulse.abs().min(speed.abs() / inverse_response);
    }
    let dissipated = impulse.abs() * (speed.abs() - 0.5 * inverse_response * impulse.abs()).max(0.);
    if !impulse.is_finite() || !dissipated.is_finite() {
        return Err("Brake work exceeds the qualified numeric range".into());
    }
    Ok((impulse, dissipated))
}
fn passive_joint_impulse(
    joint: &crate::source::Joint,
    model: &crate::source::JointMechanics,
    coordinate: f64,
    speed: f64,
    inverse_response: f64,
    step_s: f64,
) -> Result<f64, String> {
    let mut offset = coordinate - model.rest;
    if joint.kind == JointKind::Rotational && joint.limits.is_none() {
        offset = (offset + std::f64::consts::PI).rem_euclid(std::f64::consts::TAU)
            - std::f64::consts::PI;
    }
    let solve = |restoring: f64, stiffness: f64| {
        let resistance = model.damping + stiffness * step_s;
        let denominator = 1. + inverse_response * step_s * resistance;
        let spring = -(restoring + resistance * speed) * step_s / denominator;
        let free_speed = speed + inverse_response * spring;
        let friction = if inverse_response > 0. {
            (model.friction * step_s / denominator).min(free_speed.abs() / inverse_response)
        } else {
            model.friction * step_s
        };
        (spring - free_speed.signum() * friction).clamp(
            -model.maximum_effort * step_s,
            model.maximum_effort * step_s,
        )
    };
    let restoring = model.stiffness * offset;
    let free = solve(restoring, model.stiffness);
    let impulse = if let (Some(stop), Some([low, high])) = (model.stop, joint.limits) {
        let predicted = coordinate + (speed + inverse_response * free) * step_s;
        let target = predicted.clamp(low + stop.margin, high - stop.margin);
        if target == predicted {
            free
        } else {
            solve(
                restoring + stop.stiffness * (coordinate - target),
                model.stiffness + stop.stiffness,
            )
        }
    } else {
        free
    };
    if !impulse.is_finite() {
        return Err("Passive Joint response exceeds the qualified numeric range".into());
    }
    Ok(impulse)
}
impl Simulation {
    pub fn new(prepared: Arc<Prepared>, generation: RunGeneration) -> Result<Self, String> {
        let seed = prepared.environment.seed;
        Self::with_seed(prepared, generation, seed)
    }
    pub(crate) fn with_seed(
        prepared: Arc<Prepared>,
        generation: RunGeneration,
        seed: u64,
    ) -> Result<Self, String> {
        Self::build(prepared, generation, seed, Default::default())
    }

    fn reset(
        prepared: Arc<Prepared>,
        previous: &ExecutionIdentity,
        interrupt: crate::runtime::native::RunInterrupt,
    ) -> Result<Self, String> {
        let generation = previous
            .generation
            .successor()
            .map_err(|error| error.to_string())?;
        let seed = prepared.environment.seed;
        let mut replacement = Self::build(prepared, generation, seed, interrupt)?;
        replacement.identity.run = previous.run.clone();
        replacement
            .powered
            .seal_execution_identity(&replacement.identity);
        replacement.powered.wait_for_reset_hosts(generation.get())?;
        Ok(replacement)
    }

    pub(crate) fn build(
        prepared: Arc<Prepared>,
        generation: RunGeneration,
        seed: u64,
        interrupt: crate::runtime::native::RunInterrupt,
    ) -> Result<Self, String> {
        let configuration = if seed == prepared.environment.seed {
            prepared.configuration
        } else {
            let mut hash = Sha256::new();
            hash.update(b"phoxal.scenario.case.seed.v1\0");
            hash.update(prepared.configuration.as_bytes());
            hash.update(seed.to_le_bytes());
            ConfigurationDigest::capture(&hash.finalize())
        };
        let id = ExecutionIdentity {
            run: RunId::new(format!("run_{}", uuid::Uuid::new_v4().simple()))
                .map_err(|e| e.to_string())?,
            configuration,
            generation,
        };
        let mut world = PhysicsWorld {
            gravity: Vector::from_array(prepared.environment.gravity),
            ..Default::default()
        };
        world.integration_parameters.dt = prepared.environment.step_ns as f64 / 1e9;
        if prepared.environment.solver == crate::source::SolverQuality::High {
            world.integration_parameters.num_solver_iterations = 8;
            world.integration_parameters.max_ccd_substeps = 4;
        }
        // Rapier's default permits 50 mm of drift while retaining the old
        // contact distance and solver arms. Bound that drift for this world.
        world
            .integration_parameters
            .normalized_contact_recycle_distance = 0.0001;
        let can_sleep = physics::gravity_permits_sleep(&world);
        let mut contact_surfaces = contacts::Surfaces::default();
        let contact_groups: BTreeMap<_, _> = prepared
            .root
            .occurrences
            .iter()
            .enumerate()
            .filter(|(_, occurrence)| {
                prepared
                    .graph
                    .assembly(&occurrence.path.instances)
                    .is_some_and(|system| {
                        system.self_collision == crate::source::SelfCollision::Off
                    })
            })
            .map(|(index, occurrence)| (occurrence.path.instances.as_slice(), index as u128 + 1))
            .collect();
        let ground = prepared.ground_material.properties;
        if !ground.is_valid() {
            return Err("Ground has an invalid physical material".into());
        }
        let ground_collider = if prepared.environment.ground {
            let (_, collider) = world.insert(
                RigidBodyBuilder::fixed(),
                // A plane preserves the exact radial support of a cylinder.
                // A box face's polygonal manifold can apply normal torque about the axle.
                ColliderBuilder::new(SharedShape::halfspace(Vector::Z))
                    .friction(ground.friction.sqrt())
                    .friction_combine_rule(CoefficientCombineRule::Multiply)
                    .restitution(ground.restitution)
                    .restitution_combine_rule(CoefficientCombineRule::Max),
            );
            contact_surfaces.insert(
                collider,
                contacts::Surface::ground(&prepared.ground_material),
            );
            Some(collider)
        } else {
            None
        };
        let mut solids = Vec::with_capacity(prepared.graph.bodies.len());
        for body in prepared.graph.bodies.values() {
            let scope = &body.address.scope;
            let contact_group = (0..=scope.len())
                .find_map(|depth| contact_groups.get(&scope[..depth]).copied())
                .unwrap_or(0);
            let asset = prepared
                .asset_bindings
                .get(&body.address)
                .and_then(|k| prepared.assets.get(k));
            let measures_force = prepared.graph.assembly(scope).is_some_and(|system| {
                system
                    .contact_sensors
                    .iter()
                    .any(|sensor| sensor.body == body.address.object && sensor.force.is_some())
            });
            // A single anchored Solid has no internal motion. Build it as a fixed CCD target.
            // Keep the existing constraint and moving links for articulated assemblies.
            let fixed = prepared
                .anchors
                .iter()
                .any(|anchor| anchor.lone_solid && anchor.support == body.address);
            let solid = physics::RigidSolid::prepare(
                body,
                asset.map(AsRef::as_ref),
                contact_group,
                can_sleep && !measures_force,
                fixed,
            )?;
            solids.push((body, solid));
        }
        let fixed_supports = prepared
            .anchors
            .iter()
            .map(|anchor| &anchor.support)
            .collect();
        let bodies = physics::insert_solids(
            &mut world,
            &mut contact_surfaces,
            solids,
            &prepared.graph.constraints,
            &fixed_supports,
        );
        contact_surfaces.register_sensor_pairs(&prepared.graph, &bodies)?;
        for constraint in &prepared.graph.constraints {
            physics::insert_joint(&mut world, &mut contact_surfaces, constraint, &bodies);
        }
        for anchor in &prepared.anchors {
            let support = &bodies[&anchor.support];
            if !world.bodies[support.body].is_fixed() {
                let fixed = world
                    .insert_body(RigidBodyBuilder::fixed().pose(mechanics::rigid(anchor.world)));
                world.insert_impulse_joint(
                    fixed,
                    support.body,
                    GenericJointBuilder::new(JointAxesMask::LOCKED_FIXED_AXES)
                        .local_frame2(support.body_from_solid * mechanics::rigid(anchor.local))
                        .contacts_enabled(false),
                );
            }
        }
        let powered =
            crate::powered::State::new(&prepared.powered, &prepared.root, &id, seed, interrupt)?;
        let last_solved_gravity = world.gravity;
        let rolling_resistance = prepared
            .graph
            .bodies
            .values()
            .any(|body| body.solid.rolling_resistance_m > 0.);
        Ok(Self {
            prepared,
            identity: id,
            world,
            bodies,
            contact_surfaces,
            runtime: BTreeMap::new(),
            runtime_bodies: BTreeMap::new(),
            runtime_occurrence_count: 0,
            contact_focus: None,
            ground_collider,
            gravity_changed_at_tick: None,
            ground_friction_changed_at_tick: None,
            last_solved_gravity,
            rolling_resistance,
            tick: 0,
            last_input_sequence: 0,
            grab: None,
            scenario_force: None,
            vacuum_latches: BTreeMap::new(),
            imu_velocities: BTreeMap::new(),
            powered,
            actuation: BTreeMap::new(),
            brakes: BTreeMap::new(),
            charging: BTreeMap::new(),
            recorder: None,
            #[cfg(test)]
            fail_after_physics: false,
        })
    }
    /// Geometric touching or signed normal solver force from the preceding completed boundary.
    fn contact_truth(&self) -> BTreeMap<Address, f64> {
        let mut truth = BTreeMap::new();
        // No completed collision solve exists at startup. Do not invent a clear reading.
        if self.tick == 0 {
            return truth;
        }
        let root = &self.prepared.root;
        for occurrence in &root.occurrences {
            let Definition::Assembly(component) =
                root.definitions[&occurrence.source].document.definition()
            else {
                continue;
            };
            for sensor in &component.contact_sensors {
                let body = Address {
                    scope: occurrence.path.instances.clone(),
                    object: sensor.body.clone(),
                };
                if !self.has_completed_physics_for(&body) {
                    continue;
                }
                let solid = &self.bodies[&body];
                let against = sensor.against.as_ref().map(|object| Address {
                    scope: body.scope.clone(),
                    object: object.clone(),
                });
                let pairs = solid.colliders.iter().flat_map(|collider| {
                    let against = against.as_ref();
                    self.world
                        .contact_pairs_with(*collider)
                        .filter(|pair| pair.has_any_active_contact())
                        .filter(move |pair| {
                            against.is_none_or(|target| {
                                let other = if pair.collider1 == *collider {
                                    pair.collider2
                                } else {
                                    pair.collider1
                                };
                                self.contact_surfaces.body(other) == Some(target)
                            })
                        })
                        .map(move |pair| (*collider, pair))
                });
                let value = if let Some(force) = sensor.force {
                    let axis = solid.pose(&self.world).rotation * Vector::from_array(force.axis);
                    let impulse: f64 = pairs
                        .map(|(own, pair)| {
                            // Solver push on collider one points against the manifold normal.
                            let direction = if own == pair.collider1 { -1. } else { 1. };
                            direction * pair.total_impulse().dot(axis)
                        })
                        .sum();
                    let step_s = self.prepared.environment.step_ns as f64 / 1e9;
                    (impulse / step_s).clamp(-force.range_n, force.range_n)
                } else {
                    f64::from(pairs.into_iter().any(|(_, pair)| contacts::touching(pair)))
                };
                truth.insert(
                    Address {
                        scope: body.scope,
                        object: sensor.id.clone(),
                    },
                    value,
                );
            }
        }
        truth
    }
    pub(crate) fn contact_normal_force(&self, address: &Address) -> Option<f64> {
        let solid = self.bodies.get(address)?;
        if !self.has_completed_physics_for(address) || self.world.bodies[solid.body].is_sleeping() {
            return None;
        }
        let impulse = solid
            .colliders
            .iter()
            .flat_map(|collider| self.world.contact_pairs_with(*collider))
            .filter(|pair| pair.has_any_active_contact())
            .map(|pair| pair.total_impulse_magnitude())
            .sum::<f64>();
        let force = impulse / (self.prepared.environment.step_ns as f64 / 1e9);
        force.is_finite().then_some(force)
    }
    /// Capture actual sensor-point velocities at every logical boundary, also while unpowered.
    /// This keeps recovery independent of sampling period or a power-loss gap.
    fn imu_truth(
        &mut self,
        now: u64,
    ) -> Result<BTreeMap<Address, phoxal::physical::ImuSample>, String> {
        use phoxal::{
            api::{Acceleration, AngularVelocity},
            physical::ImuSample,
        };
        let mut truth = BTreeMap::new();
        let root = &self.prepared.root;
        for occurrence in &root.occurrences {
            let Definition::Assembly(component) =
                root.definitions[&occurrence.source].document.definition()
            else {
                continue;
            };
            for sensor in &component.imus {
                let body_address = Address {
                    scope: occurrence.path.instances.clone(),
                    object: sensor.body.clone(),
                };
                let address = Address {
                    scope: body_address.scope.clone(),
                    object: sensor.id.clone(),
                };
                let solid = &self.bodies[&body_address];
                let body = &self.world.bodies[solid.body];
                let frame = solid.pose(&self.world) * mechanics::rigid(sensor.pose);
                let velocity = body.velocity_at_point(frame.translation);
                if let Some((previous_ns, previous)) =
                    self.imu_velocities.insert(address.clone(), (now, velocity))
                {
                    let duration = now
                        .checked_sub(previous_ns)
                        .filter(|v| *v > 0)
                        .ok_or("IMU boundary time did not advance")?
                        as f64
                        / 1e9;
                    let acceleration = (velocity - previous) / duration - self.last_solved_gravity;
                    let inverse = frame.rotation.inverse();
                    let sample = ImuSample {
                        angular_velocity: (inverse * body.angvel()).to_array().map(AngularVelocity),
                        specific_force: (inverse * acceleration).to_array().map(Acceleration),
                    };
                    if !sample.is_finite() {
                        return Err("IMU sample exceeds the qualified numeric range".into());
                    }
                    truth.insert(address, sample);
                }
            }
        }
        Ok(truth)
    }
    pub fn step(&mut self) -> Result<(), String> {
        let dock_before = self.dock_frames()?;
        let now = self
            .tick
            .checked_mul(self.prepared.environment.step_ns)
            .ok_or("logical time overflow")?;
        let step_s = self.prepared.environment.step_ns as f64 / 1e9;
        // Reserve every powered idle/sampling load before allocating motor work.
        let mut demand = BTreeMap::new();
        for constraint in self.constraints() {
            if let Some(joint) = &constraint.joint
                && self.powered.physical_power(&constraint.address.scope)
            {
                *demand.entry(constraint.address.scope.clone()).or_default() +=
                    joint.encoder.as_ref().map_or(0., |e| e.power_w)
                        + joint.actuation.as_ref().map_or(0., |a| a.idle_w);
            }
        }
        let contacts = self.contact_truth();
        let imus = self.imu_truth(now)?;
        let root = &self.prepared.root;
        for occurrence in &root.occurrences {
            if self.powered.physical_power(&occurrence.path.instances)
                && let Definition::Assembly(component) =
                    root.definitions[&occurrence.source].document.definition()
            {
                *demand.entry(occurrence.path.instances.clone()).or_default() += component
                    .contact_sensors
                    .iter()
                    .map(|s| s.power_w)
                    .sum::<f64>()
                    + component.imus.iter().map(|s| s.power_w).sum::<f64>()
                    + component
                        .perception_sensors
                        .iter()
                        .map(|s| s.power_w)
                        .sum::<f64>();
            }
        }
        let samples = crate::powered::PhysicalSamples {
            joints: self
                .constraints()
                .filter_map(|constraint| {
                    let (position, velocity, _) =
                        joint_measurement(&self.world, &self.bodies, constraint)?;
                    Some((
                        constraint.address.clone(),
                        crate::powered::EncoderSample { position, velocity },
                    ))
                })
                .collect(),
            contacts,
            imus,
            perception: self.perception_truth(now),
        };
        self.powered
            .boundary(root, &samples, &demand, now, self.identity.generation.get())?;
        let direct = self
            .powered
            .direct
            .as_ref()
            .filter(|lease| Instant::now() < lease.until);
        let motor_target = |address: &Address| {
            direct
                .and_then(|lease| lease.commands.get(address).copied())
                .and_then(|action| match action {
                    live_inspector::Direct::Velocity(value) => Some((MotorMode::Velocity, value)),
                    live_inspector::Direct::Effort(value) => Some((MotorMode::Effort, value)),
                    live_inspector::Direct::Illuminate | live_inspector::Direct::Grip => None,
                })
        };
        let mut available = self.powered.activity_budgets(&demand, step_s);
        let mut motor_headroom_w = BTreeMap::<crate::resources::Origin, f64>::new();
        let power = &self.powered.plan().system_power;
        for constraint in self.constraints() {
            if let Some(actuation) = constraint
                .joint
                .as_ref()
                .and_then(|joint| joint.actuation.as_ref())
                && (motor_target(&constraint.address).is_some()
                    || self.powered.motor_target(&constraint.address).is_some())
                && let Some(supply) = power.get(&constraint.address.scope)
            {
                *motor_headroom_w.entry(supply.clone()).or_default() +=
                    actuation.maximum_w - actuation.idle_w;
            }
        }
        // Reserve a share for each active motor before applying any impulses.
        // A Joint cannot consume another Joint's share by running first.
        let motor_budget = available.clone();

        self.brakes.clear();
        for constraint in self.prepared.graph.constraints.iter().chain(
            self.runtime
                .values()
                .flat_map(|instance| &instance.constraints),
        ) {
            let Some(joint) = &constraint.joint else {
                continue;
            };
            let previous = self.actuation.get(&constraint.address).copied();
            let tuned = self.powered.live_tuning.joint(&constraint.address, joint);
            let joint = tuned.as_ref().unwrap_or(joint);
            let target = motor_target(&constraint.address)
                .or_else(|| self.powered.motor_target(&constraint.address));
            if joint.actuation.is_some() {
                self.actuation.insert(
                    constraint.address.clone(),
                    ActuationStep {
                        started_at_ns: now,
                        duration_ns: self.prepared.environment.step_ns,
                        requested_effort: 0.,
                        applied_effort: 0.,
                        modeled_effort: 0.,
                        work_j: 0.,
                        electrical_j: 0.,
                        impulse_speeds: None,
                        target,
                        limit: None,
                        integral_effort: 0.,
                    },
                );
            }
            let has_power = self.powered.physical_power(&constraint.address.scope);
            if !has_power && joint.brake.is_none() && joint.mechanics.is_none() {
                continue;
            }
            let first = &self.bodies[&constraint.a];
            let second = &self.bodies[&constraint.b];
            let [a, b] = [first.body, second.body];
            let frame = first.pose(&self.world) * mechanics::rigid(constraint.frame_a);
            let other_frame = second.pose(&self.world) * mechanics::rigid(constraint.frame_b);
            let points = [frame.translation, other_frame.translation];
            let axis = frame.rotation * Vector::from_array(joint.axis);
            let (speed, inverse_response) = joint_motion(
                &self.world.bodies[a],
                &self.world.bodies[b],
                joint.kind,
                points,
                axis,
            );
            if let Some(actuation) = &joint.actuation
                && has_power
            {
                let observed = self.actuation.get_mut(&constraint.address).unwrap();
                let mut integrated = None;
                let effort = match target {
                    None => 0.,
                    Some((MotorMode::Effort, value)) => value,
                    Some((mode, value)) => {
                        let model = actuation.servo.expect("captured servo");
                        let coordinate = samples.joints[&constraint.address].position;
                        let velocity = if mode == MotorMode::Position {
                            ((value - coordinate) * model.position_gain)
                                .clamp(-actuation.maximum_speed, actuation.maximum_speed)
                        } else {
                            value.clamp(-actuation.maximum_speed, actuation.maximum_speed)
                        };
                        let error = velocity - speed;
                        let previous_integral = previous
                            .filter(|step| {
                                step.target.is_some_and(|(previous, _)| previous == mode)
                            })
                            .map_or(0., |step| step.integral_effort);
                        let (effort, integral) =
                            servo_effort(model, error, previous_integral, inverse_response, step_s);
                        integrated = Some((error, previous_integral, integral));
                        effort
                    }
                };
                if !effort.is_finite() {
                    return Err(
                        "Motor controller effort exceeds the qualified numeric range".into(),
                    );
                }
                observed.requested_effort = effort;
                let capped = effort.clamp(-actuation.maximum_effort, actuation.maximum_effort);
                let previous_effort = previous.map_or(0., |step| step.applied_effort);
                let requested = actuation.response.as_ref().map_or(capped, |model| {
                    motor_effort(model, capped, previous_effort, speed, step_s)
                });
                observed.modeled_effort = requested;
                let headroom_w = actuation.maximum_w - actuation.idle_w;
                let headroom_j = headroom_w * step_s;
                let (battery_budget, available_j) = if let Some(supply) = self
                    .powered
                    .plan()
                    .system_power
                    .get(&constraint.address.scope)
                {
                    let budget = available.get_mut(supply).expect("captured Battery");
                    let total_w = motor_headroom_w.get(supply).copied().unwrap_or(0.);
                    let share_j = if total_w > 0. {
                        motor_budget[supply] * (headroom_w / total_w)
                    } else {
                        0.
                    };
                    let available_j = budget.min(share_j).min(headroom_j);
                    (Some(budget), available_j)
                } else {
                    // External simulation power is already admitted by physical_power.
                    (None, headroom_j)
                };
                let mut power = MotorPower {
                    available_j,
                    efficiency: 1.,
                    stall_loss_j: actuation.stall_loss_w * step_s,
                    stall_impulse: actuation.maximum_effort * step_s,
                };
                if let Some(response) = &actuation.response {
                    power.efficiency = response.efficiency;
                    power.stall_impulse = response.joint_stall_effort() * step_s;
                }
                let FundedImpulse {
                    impulse,
                    work_j,
                    electrical_j,
                    limit,
                } = effort_impulse(
                    requested * step_s,
                    speed,
                    inverse_response,
                    actuation.maximum_speed,
                    power,
                )?;
                // Charge work at the impulse boundary using the actual body velocities.
                // Subsequent motors therefore include the work of earlier shared-body impulses.
                apply_joint_impulse(&mut self.world, [a, b], joint.kind, points, axis, impulse)?;
                let end_speed = joint_speed(
                    &self.world.bodies[a],
                    &self.world.bodies[b],
                    joint.kind,
                    points,
                    axis,
                );
                observed.impulse_speeds = Some([speed, end_speed]);
                if let Some(budget) = battery_budget {
                    *budget = (*budget - electrical_j).max(0.);
                }
                self.powered
                    .observation
                    .efforts
                    .insert(constraint.address.clone(), impulse / step_s);
                observed.applied_effort = impulse / step_s;
                observed.work_j = work_j;
                observed.electrical_j = electrical_j;
                observed.limit = limit.or(if requested != capped {
                    Some(ActuationLimit::MotorResponse)
                } else if capped != effort {
                    Some(ActuationLimit::Effort)
                } else {
                    None
                });
                if let Some((error, previous_integral, integral)) = integrated {
                    observed.integral_effort = if observed.limit.is_some() && effort * error > 0. {
                        previous_integral
                    } else {
                        integral
                    };
                }
                *demand.entry(constraint.address.scope.clone()).or_default() +=
                    electrical_j / step_s;
            }
            if let Some(brake) = &joint.brake {
                let (speed, _) = joint_motion(
                    &self.world.bodies[a],
                    &self.world.bodies[b],
                    joint.kind,
                    points,
                    axis,
                );
                let (impulse, dissipated_j) = passive_brake_impulse(
                    speed,
                    inverse_response,
                    brake.damping,
                    brake.maximum_effort,
                    step_s,
                )?;
                apply_joint_impulse(&mut self.world, [a, b], joint.kind, points, axis, impulse)?;
                self.brakes.insert(
                    constraint.address.clone(),
                    BrakeStep {
                        started_at_ns: now,
                        duration_ns: self.prepared.environment.step_ns,
                        applied_effort: impulse / step_s,
                        dissipated_j,
                    },
                );
            }
            if let Some(model) = &joint.mechanics {
                let (speed, _) = joint_motion(
                    &self.world.bodies[a],
                    &self.world.bodies[b],
                    joint.kind,
                    points,
                    axis,
                );
                let impulse = passive_joint_impulse(
                    joint,
                    model,
                    samples.joints[&constraint.address].position,
                    speed,
                    inverse_response,
                    step_s,
                )?;
                apply_joint_impulse(&mut self.world, [a, b], joint.kind, points, axis, impulse)?;
            }
        }
        // Indicators use the same residual canonical activity budget after Joint activity.
        for occurrence in &root.occurrences {
            let Definition::Assembly(component) =
                root.definitions[&occurrence.source].document.definition()
            else {
                continue;
            };
            for light in &component.lights {
                let address = Address {
                    scope: occurrence.path.instances.clone(),
                    object: light.id.clone(),
                };
                let request = self.powered.light_request(&address);
                let power_w = self.powered.live_tuning.get(
                    &address,
                    live_inspector::Setting::LightPower,
                    light.power_w,
                );
                let powered = self.powered.physical_power(&address.scope);
                let full_energy = power_w * step_s;
                if !full_energy.is_finite() || full_energy <= 0. {
                    return Err(
                        "Indicator activity energy cannot be represented at the captured step"
                            .into(),
                    );
                }
                let mut energy_j = 0.;
                if powered && let Some((true, deadline_ns)) = request {
                    let active_ns = deadline_ns
                        .saturating_sub(now)
                        .min(self.prepared.environment.step_ns);
                    let consumer = crate::resources::Consumer::Physical(address.scope.clone());
                    energy_j = power_w * (active_ns as f64 / 1e9);
                    if let Some(supply) = self.powered.plan().power.get(&consumer) {
                        let budget = available
                            .get_mut(supply)
                            .expect("captured indicator Battery");
                        energy_j = budget.min(energy_j);
                        *budget = (*budget - energy_j).max(0.);
                    }
                    *demand.entry(address.scope.clone()).or_default() += energy_j / step_s;
                }
                let mean_output = (energy_j / full_energy).clamp(0., 1.);
                self.powered.observation.lights.insert(
                    address,
                    crate::powered::LightOutput {
                        requested_on: request.map(|r| r.0),
                        request_active: request.is_some(),
                        current_on: mean_output > 0.,
                        powered,
                        valid_until_ns: request.map_or(now, |r| r.1),
                        started_at_ns: now,
                        duration_ns: self.prepared.environment.step_ns,
                        mean_output,
                        energy_j,
                    },
                );
            }
        }
        self.apply_vacuums(now, step_s, &mut available, &mut demand)?;
        self.apply_scenario_force(now);
        self.tick = self.tick.checked_add(1).ok_or("tick overflow")?;
        self.tick
            .checked_mul(self.prepared.environment.step_ns)
            .ok_or("logical time overflow")?;
        if let Some(spec) = &self.grab {
            let now = self.tick * self.prepared.environment.step_ns;
            if spec.valid_until_ns > now {
                if let Some(solid) = self.bodies.get(&spec.body) {
                    let point = solid.pose(&self.world) * Vector::from_array(spec.local);
                    let body = &mut self.world.bodies[solid.body];
                    let force = ((Vector::from_array(spec.target) - point) * 100.
                        - body.velocity_at_point(point) * 0.5)
                        .clamp_length_max(spec.maximum_force);
                    body.add_force_at_point(force, point, true);
                }
            } else {
                self.grab = None;
            }
        }
        if self.rolling_resistance
            || self.runtime_bodies.values().any(|runtime| {
                self.prepared
                    .spawned_body(runtime)
                    .is_some_and(|body| body.solid.rolling_resistance_m > 0.)
            })
        {
            self.apply_rolling_resistance()?;
        }
        self.world
            .step_with_events(&SystemContactFilter(&self.contact_surfaces), &());
        self.last_solved_gravity = self.world.gravity;
        self.powered
            .debit(&demand, self.prepared.environment.step_ns);
        // Depletion retires authority before physical charging can restore storage.
        self.charge(dock_before, &demand, now)?;
        self.powered.finish_power_step();
        for (_, body) in self.world.bodies.iter_mut() {
            body.reset_forces(false);
            body.reset_torques(false);
        }
        #[cfg(test)]
        if std::mem::take(&mut self.fail_after_physics) {
            return Err("Injected failure after physics integration".into());
        }
        if self
            .bodies
            .values()
            .any(|solid| !solid.pose(&self.world).translation.is_finite())
        {
            return Err("physics produced nonfinite state".into());
        }
        self.powered
            .record_system_power(&demand, now, self.prepared.environment.step_ns);
        self.record_boundary(true);
        Ok(())
    }

    pub(crate) fn observe(&mut self) {
        self.observe_port_activity();
        self.recorder = Some(crate::run_observation::Recorder::default());
        self.record_boundary(true);
    }

    pub(crate) fn observe_port_activity(&mut self) {
        self.powered.port_capture = Some(Default::default());
    }

    pub(crate) fn take_port_activity(&mut self) -> Vec<crate::run_observation::Entry> {
        self.powered
            .port_capture
            .as_mut()
            .map(crate::run_observation::ports::Capture::drain)
            .unwrap_or_default()
    }

    pub(crate) fn record_entry(&mut self, entry: crate::run_observation::Entry) {
        let time_ns = self.time_ns();
        if let Some(recorder) = &mut self.recorder {
            recorder.push(crate::run_observation::Frame {
                time_ns,
                entries: vec![entry],
                ..Default::default()
            });
        }
    }

    pub(super) fn record_boundary(&mut self, completed: bool) {
        use crate::run_observation::{
            Diagnostic, Entry, FaultDriver, Frame, Reading, Signal, SignalGroup,
        };
        let now = self.time_ns();
        let graph = &self.prepared.graph;
        let Some(recorder) = &mut self.recorder else {
            return;
        };
        let sample = completed && recorder.last_sample != Some(now);
        let powered = &self.powered.observation;
        let mut entries = self
            .powered
            .port_capture
            .as_mut()
            .map(crate::run_observation::ports::Capture::drain)
            .unwrap_or_default();
        for log in powered.logs.iter().filter(|log| log.record > recorder.logs) {
            entries.push(Entry {
                time_ns: log.time_ns,
                scope: log.scope.clone(),
                level: match log.level {
                    phoxal::driver::Level::Warning => "WARN".into(),
                    other => format!("{other:?}").to_uppercase(),
                },
                message: log.message.clone(),
                log: true,
                target_scope: Vec::new(),
                diagnostic: Some(Diagnostic::DriverLog {
                    host: log.host.to_string(),
                }),
            });
        }
        if let Some(log) = powered.logs.back() {
            recorder.logs = log.record;
        }
        for (host, fault) in &powered.host_faults {
            if !recorder.faults.insert(host.clone()) {
                continue;
            }
            let drivers = self
                .powered
                .plan()
                .execution
                .iter()
                .filter(|(_, provider)| *provider == host)
                .map(|(scope, _)| FaultDriver {
                    scope: scope.clone(),
                    name: graph.scope_name(scope).to_owned(),
                })
                .collect();
            entries.push(Entry {
                time_ns: fault.time_ns,
                scope: host.scope.clone(),
                level: "ERROR".into(),
                message: format!("Host fault · {}", fault.message),
                log: false,
                target_scope: Vec::new(),
                diagnostic: Some(Diagnostic::HostFault {
                    host: host.to_string(),
                    drivers,
                }),
            });
        }
        if !sample && entries.is_empty() {
            return;
        }
        entries.sort_by_key(|entry| entry.time_ns);
        let mut frame = Frame {
            time_ns: now,
            entries,
            ..Frame::default()
        };
        if sample {
            recorder.last_sample = Some(now);
            frame.step = Some(self.tick);
            let mut signal = |group, entity: String, label: &str, value: f64| {
                if value.is_finite() {
                    frame.signals.push(Signal {
                        group,
                        entity,
                        label: label.into(),
                        value,
                        reading: None,
                    });
                }
            };
            for (address, solid) in &self.bodies {
                let body = &self.world.bodies[solid.body];
                signal(
                    SignalGroup::Motion,
                    address.to_string(),
                    "Speed (m/s)",
                    solid.velocity(&self.world).length(),
                );
                signal(
                    SignalGroup::Motion,
                    address.to_string(),
                    "Angular speed (rad/s)",
                    body.angvel().length(),
                );
                if now > 0 {
                    let contacts = solid
                        .colliders
                        .iter()
                        .flat_map(|collider| self.world.contact_pairs_with(*collider))
                        .filter(|pair| pair.has_any_active_contact() && contacts::touching(pair))
                        .count();
                    signal(
                        SignalGroup::Motion,
                        address.to_string(),
                        "Touching pairs",
                        contacts as f64,
                    );
                }
            }
            for constraint in &self.prepared.graph.constraints {
                if let Some((coordinate, speed, kind)) =
                    joint_measurement(&self.world, &self.bodies, constraint)
                {
                    let entity = constraint.address.to_string();
                    let (position, velocity, scale) = if kind == JointKind::Rotational {
                        (
                            "Joint angle (rad)",
                            "Joint speed (RPM)",
                            60. / std::f64::consts::TAU,
                        )
                    } else {
                        ("Joint position (m)", "Joint speed (m/s)", 1.)
                    };
                    signal(SignalGroup::Motion, entity.clone(), position, coordinate);
                    signal(SignalGroup::Motion, entity.clone(), velocity, speed * scale);
                    if let Some((MotorMode::Velocity, target)) = self
                        .actuation
                        .get(&constraint.address)
                        .and_then(|step| step.target)
                    {
                        let label = if kind == JointKind::Rotational {
                            "Requested speed (RPM)"
                        } else {
                            "Requested speed (m/s)"
                        };
                        signal(SignalGroup::Motion, entity, label, target * scale);
                    }
                }
            }
            for (address, step) in &self.actuation {
                let rotational = self.prepared.graph.constraints.iter().any(|constraint| {
                    constraint.address == *address
                        && constraint
                            .joint
                            .as_ref()
                            .is_some_and(|joint| joint.kind == JointKind::Rotational)
                });
                let (requested, applied) = if rotational {
                    ("Requested torque (N·m)", "Applied torque (N·m)")
                } else {
                    ("Requested force (N)", "Applied force (N)")
                };
                signal(
                    SignalGroup::Actuation,
                    address.to_string(),
                    requested,
                    step.requested_effort,
                );
                signal(
                    SignalGroup::Actuation,
                    address.to_string(),
                    applied,
                    step.applied_effort,
                );
                signal(
                    SignalGroup::Actuation,
                    address.to_string(),
                    "Mechanical work (J)",
                    step.work_j,
                );
                signal(
                    SignalGroup::Actuation,
                    address.to_string(),
                    "Electrical energy (J)",
                    step.electrical_j,
                );
                if let Some([before, after]) = step.impulse_speeds {
                    let (before_label, after_label) = if rotational {
                        (
                            "Speed before motor impulse (rad/s)",
                            "Speed after motor impulse (rad/s)",
                        )
                    } else {
                        (
                            "Speed before motor impulse (m/s)",
                            "Speed after motor impulse (m/s)",
                        )
                    };
                    let entity = address.to_string();
                    signal(SignalGroup::Actuation, entity.clone(), before_label, before);
                    signal(SignalGroup::Actuation, entity, after_label, after);
                }
            }
            for (address, output) in &powered.lights {
                let entity = address.to_string();
                if let Some(requested) = output.requested_on {
                    signal(
                        SignalGroup::InputsAndOutputs,
                        entity.clone(),
                        "Light requested (0 or 1)",
                        f64::from(requested),
                    );
                }
                if let Some(model) =
                    self.prepared
                        .graph
                        .assembly(&address.scope)
                        .and_then(|component| {
                            component
                                .lights
                                .iter()
                                .find(|light| light.id == address.object)
                        })
                {
                    if let Some(beam) = model.beam {
                        let cd = self.powered.live_tuning.get(
                            address,
                            live_inspector::Setting::LightIntensity,
                            beam.peak_cd,
                        );
                        signal(
                            SignalGroup::InputsAndOutputs,
                            entity.clone(),
                            "Emitted intensity (cd)",
                            cd * output.mean_output,
                        );
                    }
                    signal(
                        SignalGroup::Power,
                        entity.clone(),
                        "Light power (W)",
                        output.energy_j / (output.duration_ns as f64 / 1e9),
                    );
                }
                signal(
                    SignalGroup::InputsAndOutputs,
                    entity,
                    "Light emitted (0 or 1)",
                    f64::from(output.current_on),
                );
            }
            for (origin, reading) in &powered.batteries {
                signal(
                    SignalGroup::Power,
                    origin.to_string(),
                    "Stored energy (J)",
                    *reading,
                );
            }
            for (origin, step) in &powered.battery_steps {
                signal(
                    SignalGroup::Power,
                    origin.to_string(),
                    "Net power (W)",
                    step.average_net_w,
                );
            }
            for (origin, step) in &powered.computing {
                signal(
                    SignalGroup::Computing,
                    origin.to_string(),
                    "Program callbacks",
                    step.callbacks as f64,
                );
            }
            for (address, step) in &self.brakes {
                let unit = if self.prepared.graph.constraints.iter().any(|constraint| {
                    constraint.address == *address
                        && constraint
                            .joint
                            .as_ref()
                            .is_some_and(|joint| joint.kind == JointKind::Rotational)
                }) {
                    "Brake torque (N·m)"
                } else {
                    "Brake force (N)"
                };
                signal(
                    SignalGroup::Actuation,
                    address.to_string(),
                    unit,
                    step.applied_effort,
                );
            }
            for (address, step) in &self.charging {
                signal(
                    SignalGroup::Power,
                    address.to_string(),
                    "Energy received this step (J)",
                    step.received_j,
                );
            }
            let mut measured =
                |address: &Address, label: &str, value: Option<f64>, time_ns, validity| {
                    let value = value.filter(|value| value.is_finite());
                    let validity =
                        if value.is_none() && validity == phoxal::physical::Validity::Fresh {
                            phoxal::physical::Validity::Unavailable
                        } else {
                            validity
                        };
                    frame.signals.push(Signal {
                        group: SignalGroup::InputsAndOutputs,
                        entity: address.to_string(),
                        label: label.into(),
                        value: value.unwrap_or_default(),
                        reading: Some(Reading { time_ns, validity }),
                    });
                };
            for (address, sample) in &powered.encoders {
                let rotational = self
                    .prepared
                    .graph
                    .assembly(&address.scope)
                    .and_then(|assembly| {
                        assembly
                            .joints
                            .iter()
                            .find(|joint| joint.id == address.object)
                    })
                    .is_some_and(|joint| joint.kind == JointKind::Rotational);
                let (position_label, velocity_label) = if rotational {
                    ("Encoder reading (rad)", "Encoder velocity (rad/s)")
                } else {
                    ("Encoder reading (m)", "Encoder velocity (m/s)")
                };
                measured(
                    address,
                    position_label,
                    sample.value.map(|v| v.position),
                    sample.sampled_at_ns,
                    sample.validity,
                );
                measured(
                    address,
                    velocity_label,
                    sample.value.map(|v| v.velocity),
                    sample.sampled_at_ns,
                    sample.validity,
                );
            }
            for (address, sample) in &powered.contacts {
                let label = self
                    .prepared
                    .graph
                    .assembly(&address.scope)
                    .and_then(|component| {
                        component
                            .contact_sensors
                            .iter()
                            .find(|sensor| sensor.id == address.object)
                    })
                    .map_or("Contact reading", |sensor| {
                        if sensor.force.is_some() {
                            "Contact force (N)"
                        } else {
                            "Contact reading (0 or 1)"
                        }
                    });
                measured(
                    address,
                    label,
                    sample.value,
                    sample.sampled_at_ns,
                    sample.validity,
                );
            }
            for (address, sample) in &powered.imus {
                for (axis, (rate, force)) in [
                    ("Angular velocity X (rad/s)", "Specific force X (m/s²)"),
                    ("Angular velocity Y (rad/s)", "Specific force Y (m/s²)"),
                    ("Angular velocity Z (rad/s)", "Specific force Z (m/s²)"),
                ]
                .into_iter()
                .enumerate()
                {
                    measured(
                        address,
                        rate,
                        sample.value.map(|v| v.angular_velocity[axis].0),
                        sample.sampled_at_ns,
                        sample.validity,
                    );
                    measured(
                        address,
                        force,
                        sample.value.map(|v| v.specific_force[axis].0),
                        sample.sampled_at_ns,
                        sample.validity,
                    );
                }
            }
        }
        recorder.push(frame);
    }
    fn perception_truth(&self, now: u64) -> BTreeMap<Address, phoxal::driver::SampleValue> {
        use phoxal::api::{Angle, Displacement};
        use phoxal::driver::SampleValue;

        let mut truth = BTreeMap::new();
        // The broad phase has no committed world at the startup boundary.
        if self.tick == 0 {
            return truth;
        }
        let root = &self.prepared.root;
        let graph = &self.prepared.graph;
        for occurrence in &root.occurrences {
            let scope = &occurrence.path.instances;
            let Some(system) = graph.assembly(scope) else {
                continue;
            };
            if !self.powered.physical_power(scope) {
                continue;
            }
            for sensor in &system.perception_sensors {
                if !now.is_multiple_of(sensor.period_ns) {
                    continue;
                }
                let mounting = Address {
                    scope: scope.clone(),
                    object: sensor.body.clone(),
                };
                if !self.has_completed_physics_for(&mounting) {
                    continue;
                }
                let solid = &self.bodies[&mounting];
                let frame = solid.pose(&self.world) * mechanics::rigid(sensor.pose);
                let address = Address {
                    scope: scope.clone(),
                    object: sensor.id.clone(),
                };
                if let Some(camera) = sensor.camera {
                    truth.insert(
                        address,
                        SampleValue::Camera(self.camera_frame(solid, frame, sensor, camera)),
                    );
                    continue;
                }
                let other = |handle, _: &Collider| !solid.colliders.contains(&handle);
                let filter = QueryFilter::default().exclude_sensors().predicate(&other);
                let query = self.world.query_pipeline_with_filter(filter);
                let (first_angle, angle_step) = sensor.scan_angles();
                let returns = (0..sensor.rays)
                    .map(|index| {
                        let angle = first_angle + f64::from(index) * angle_step;
                        let (sin, cos) = angle.sin_cos();
                        let direction = frame.rotation * Vector::new(sin, 0., cos);
                        let ray = Ray::new(frame.translation, direction);
                        let (_, distance) = query.cast_ray(&ray, sensor.max_m, true)?;
                        (distance >= sensor.min_m).then_some(Displacement(distance))
                    })
                    .collect();
                truth.insert(
                    address,
                    SampleValue::Range(phoxal::physical::RangeScan {
                        first_angle: Angle(first_angle),
                        angle_step: Angle(angle_step),
                        returns,
                    }),
                );
            }
        }
        truth
    }
    pub(crate) fn stage_scenario(
        &mut self,
        calls: Vec<phoxal::scenario::ControllerRequest>,
        now: u64,
    ) -> Result<(), String> {
        if now != self.tick * self.prepared.environment.step_ns {
            return Err("Scenario public admission uses the current captured boundary only".into());
        }
        self.powered.stage_scenario(calls, now)
    }
    pub(crate) fn take_scenario_responses(&mut self) -> Vec<phoxal::scenario::ControllerResponse> {
        self.powered.take_scenario_responses()
    }
    pub(crate) fn solver_body_count(&self) -> usize {
        self.bodies
            .values()
            .map(|binding| binding.body)
            .collect::<std::collections::HashSet<_>>()
            .len()
    }

    pub(crate) fn time_ns(&self) -> u64 {
        self.tick.saturating_mul(self.prepared.environment.step_ns)
    }
    pub(crate) fn powered_observation(&self) -> &crate::powered::Observation {
        &self.powered.observation
    }
    fn constraints(&self) -> impl Iterator<Item = &crate::assembly::Constraint> {
        self.prepared.graph.constraints.iter().chain(
            self.runtime
                .values()
                .flat_map(|instance| &instance.constraints),
        )
    }

    pub(crate) fn coordinates(&self) -> BTreeMap<Address, f64> {
        self.constraints()
            .filter_map(|constraint| {
                let (coordinate, _, _) = joint_measurement(&self.world, &self.bodies, constraint)?;
                Some((constraint.address.clone(), coordinate))
            })
            .collect()
    }
    pub(crate) fn direct_light_at(
        &self,
        light: &Address,
        receiver: &Address,
        probe: &phoxal::scenario::LightProbe,
    ) -> Result<phoxal::scenario::LightTruth, String> {
        let model = self
            .prepared
            .graph
            .assembly(&light.scope)
            .and_then(|system| system.lights.iter().find(|l| l.id == light.object))
            .ok_or("The captured Light is unavailable")?;
        let mut beam = model.beam.ok_or("The captured Light has no beam")?;
        beam.peak_cd = self.powered.live_tuning.get(
            light,
            live_inspector::Setting::LightIntensity,
            beam.peak_cd,
        );
        let mut truth = phoxal::scenario::LightTruth {
            on: self
                .powered_observation()
                .lights
                .get(light)
                .is_some_and(|output| output.current_on),
            occluded: false,
            direct_lux: 0.,
        };
        if !truth.on {
            return Ok(truth);
        }
        let emitter = Address {
            scope: light.scope.clone(),
            object: model.body.clone(),
        };
        let emitter_body = self.bodies.get(&emitter).ok_or("Missing emitter pose")?;
        let receiver_body = self.bodies.get(receiver).ok_or("Missing receiver pose")?;
        let emitter_pose = mechanics::source(emitter_body.pose(&self.world));
        let receiver_pose = mechanics::source(receiver_body.pose(&self.world));
        let frame = crate::mechanics::compose(emitter_pose, model.pose);
        let origin = Vector::from_array(frame.position);
        let point = Vector::from_array(crate::mechanics::point(receiver_pose, probe.point_m));
        let displacement = point - origin;
        let distance = displacement.length();
        if distance <= 1e-6 || distance >= beam.range_m {
            return Ok(truth);
        }
        let direction = displacement / distance;
        let axis = Rotation::from_array(frame.rotation) * Vector::Z;
        let normal =
            Rotation::from_array(receiver_pose.rotation) * Vector::from_array(probe.normal);
        let direct = beam.direct_lux(distance, direction.dot(axis), (-direction).dot(normal));
        if direct > 0. {
            let blocker = |handle: ColliderHandle, _: &Collider| {
                !emitter_body.colliders.contains(&handle)
                    && !receiver_body.colliders.contains(&handle)
            };
            truth.occluded = self
                .world
                .cast_ray(
                    &Ray::new(origin, direction),
                    distance,
                    true,
                    QueryFilter::default().exclude_sensors().predicate(&blocker),
                )
                .is_some();
            if !truth.occluded {
                truth.direct_lux = direct;
            }
        }
        Ok(truth)
    }

    pub(crate) fn bodies_touch(&self, a: &Address, b: &Address) -> bool {
        let (Some(a), Some(b)) = (self.bodies.get(a), self.bodies.get(b)) else {
            return false;
        };
        a.colliders.iter().any(|a| {
            b.colliders.iter().any(|b| {
                self.world
                    .contact_pair(*a, *b)
                    .is_some_and(contacts::touching)
            })
        })
    }

    pub(crate) fn body_pose_and_state(&self, address: &Address) -> Option<(Pose, BodyState)> {
        let solid = self.bodies.get(address)?;
        Some((
            mechanics::source(solid.pose(&self.world)),
            self.body_state(solid),
        ))
    }

    fn body_state(&self, solid: &physics::SolidBinding) -> BodyState {
        let body = &self.world.bodies[solid.body];
        let (contacts, predictive_contacts) = solid
            .colliders
            .iter()
            .flat_map(|collider| self.world.contact_pairs_with(*collider))
            .filter(|pair| pair.has_any_active_contact())
            .fold((0, 0), |(contacts, predictive), pair| {
                if contacts::touching(pair) {
                    (contacts + 1, predictive)
                } else {
                    (contacts, predictive + 1)
                }
            });
        BodyState {
            linear_velocity: solid.velocity(&self.world).to_array(),
            angular_velocity: body.angvel().to_array(),
            mass_kg: solid.mass.mass(),
            center_of_mass: solid.mass.local_com.to_array(),
            principal_inertia: solid.mass.principal_inertia().to_array(),
            sleeping: body.is_sleeping(),
            contacts,
            predictive_contacts,
        }
    }

    pub fn observation(&self) -> Observation {
        let sampled_at = Instant::now();
        let poses = self
            .bodies
            .iter()
            .map(|(id, solid)| (id.clone(), mechanics::source(solid.pose(&self.world))))
            .collect();
        Observation {
            identity: self.identity.clone(),
            tick: self.tick,
            time_ns: self.time_ns(),
            trace: self
                .recorder
                .as_ref()
                .map(|recorder| recorder.trace.clone()),

            sampled_at,
            last_input_sequence: self.last_input_sequence,
            environment: EnvironmentState {
                gravity: self.world.gravity.to_array(),
                ground_friction: self
                    .ground_collider
                    .map(|handle| self.world.colliders[handle].friction().powi(2)),
                gravity_changed_at_tick: self.gravity_changed_at_tick,
                ground_friction_changed_at_tick: self.ground_friction_changed_at_tick,
            },
            poses,
            runtime_bodies: self.runtime_bodies.clone(),
            contact_snapshot: None,
            coordinates: self.coordinates(),
            joint_velocities: self
                .constraints()
                .filter_map(|constraint| {
                    let (_, velocity, _) =
                        joint_measurement(&self.world, &self.bodies, constraint)?;
                    Some((constraint.address.clone(), velocity))
                })
                .collect(),
            bodies: self
                .bodies
                .iter()
                .map(|(id, solid)| (id.clone(), self.body_state(solid)))
                .collect(),
            grab_pending: self.grab.is_some(),
            powered: self.powered.observation.clone(),
            actuation: self.actuation.clone(),
            brakes: self.brakes.clone(),
            charging: self.charging.clone(),
            tuning: self.powered.live_tuning.clone(),
        }
    }
    pub fn visual_observation(&self) -> Observation {
        let mut observation = self.observation();
        if self.tick > 0 {
            observation.contact_snapshot = Some(self.contact_surfaces.snapshot(
                &self.world,
                observation.time_ns,
                self.prepared.environment.step_ns,
                self.contact_focus.as_ref(),
            ));
        }
        observation
    }
}

mod controller;

pub use controller::{Controller, PlaybackAction};
pub(crate) use controller::{PlaybackSpeed, ViewportGrab};

#[cfg(test)]
mod qualification {
    use super::*;
    use phoxal::model::identity::DefinitionUid;

    #[test]
    fn servo_solves_against_speed_after_its_own_impulse() {
        let mut model = crate::source::MotorServo {
            velocity_gain: 1.2,
            position_gain: 4.,
            integral_gain: 0.,
            integral_effort_limit: 0.,
        };
        let goal_error = -5.;
        let inverse_response = 4_000.;
        for step in [0.001, 0.002, 0.01] {
            let (effort, integral) = servo_effort(model, goal_error, 0., inverse_response, step);
            let end_error = goal_error - inverse_response * effort * step;
            assert!((goal_error..0.).contains(&end_error));
            assert!((effort - model.velocity_gain * end_error).abs() < 1e-12);
            assert_eq!(integral, 0.);
        }
        model.integral_gain = 15.;
        model.integral_effort_limit = 0.02;
        let old_integral = -0.005;
        let step = 0.002;
        let (effort, integral) =
            servo_effort(model, goal_error, old_integral, inverse_response, step);
        let end_error = goal_error - inverse_response * effort * step;
        let expected = (old_integral + model.integral_gain * step * end_error).clamp(-0.02, 0.02);
        assert!((effort - model.velocity_gain * end_error - integral).abs() < 1e-12);
        assert!((integral - expected).abs() < 1e-12);
    }

    struct Fixture(tempfile::TempDir);
    impl Fixture {
        fn new() -> Self {
            Self(tempfile::tempdir().unwrap())
        }
        fn put(&self, name: &str, kind: &str, n: u8, body: &str) -> PathBuf {
            let path = self.0.path().join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(
                &path,
                format!(
                    "<{kind} schema=\"1\" uid=\"{}\" name=\"Test\">{body}</{kind}>",
                    DefinitionUid::from_bytes([n; 16]).unwrap()
                ),
            )
            .unwrap();
            path
        }
        fn cube(&self) -> PathBuf {
            self.put("body/component.xml","component",147,"<solid id=\"body\" geometry=\"box\" size=\"0.1 0.1 0.1\"/><primary body=\"body\"/>");
            self.put("body/system.xml","system",1,"<include id=\"part\" ownership=\"owned\" path=\"component.xml\"/><primary child=\"part\"/>");
            self.put("scene.xml","scene",2,"<include id=\"cube\" ownership=\"owned\" path=\"body/system.xml\" position=\"0 0 0.5\"/>")
        }
        fn capture(&self, path: &Path) -> Arc<Prepared> {
            Prepared::capture(path, &AtomicBool::new(false)).unwrap()
        }
    }
    #[test]
    fn weak_gravity_keeps_free_fall_active_without_disabling_ordinary_resting_sleep() {
        for gravity in [[0., 0., -0.01], [0.003, 0.004, 0.], [0., 0., -0.00001]] {
            let fixture = Fixture::new();
            fixture.cube();
            let path = fixture.put("scene.xml", "scene", 2, &format!(
                "<environment gravity=\"{} {} {}\" ground=\"false\" step_ns=\"2000000\"/><include id=\"cube\" ownership=\"owned\" path=\"body/system.xml\" position=\"0 0 0.5\"/>",
                gravity[0], gravity[1], gravity[2]
            ));
            let mut simulation =
                Simulation::new(fixture.capture(&path), RunGeneration::INITIAL).unwrap();
            let before = simulation.observation();
            let address = before.poses.keys().next().unwrap().clone();
            for _ in 0..2000 {
                simulation.step().unwrap();
            }
            let after = simulation.observation();
            let detail = &after.bodies[&address];
            assert!(
                !detail.sleeping,
                "unopposed gravity must not leave a body asleep in mid-air"
            );
            for (axis, acceleration) in gravity.into_iter().enumerate() {
                let expected = before.poses[&address].position[axis] + 0.5 * acceleration * 4. * 4.;
                assert!(
                    (after.poses[&address].position[axis] - expected).abs()
                        <= acceleration.abs() * 4. * 0.002 + 1e-10
                );
                assert!((detail.linear_velocity[axis] - acceleration * 4.).abs() < 1e-9);
            }
        }
        let fixture = Fixture::new();
        let mut resting =
            Simulation::new(fixture.capture(&fixture.cube()), RunGeneration::INITIAL).unwrap();
        for _ in 0..2000 {
            resting.step().unwrap();
        }
        let observation = resting.observation();
        let detail = observation.bodies.values().next().unwrap();
        assert!(
            detail.sleeping,
            "ordinary resting contact should retain backend sleeping"
        );
        assert!(detail.contacts > 0);
    }
    #[test]
    fn scene_preparation_rejects_an_unmodeled_power_connection_between_objects() {
        let fixture = Fixture::new();
        fixture.put(
            "battery-case.xml",
            "component",
            194,
            r#"<solid id="body" geometry="box" size="0.1 0.1 0.1"/><primary body="body"/>
<battery id="cell" body="body" capacity_j="100" initial_j="100" max_w="10" voltage="12"/>"#,
        );
        fixture.put("motor-mechanism.xml", "component", 195, r#"<solid id="housing" geometry="box" size="0.1 0.1 0.1"/>
<solid id="shaft" geometry="box" size="0.1 0.1 0.1" position="0.2 0 0"/>
<joint id="axle" kind="rotational" a="housing" b="shaft" frame_a="0.2 0 0" axis="0 0 1"><actuation max_torque="1" max_speed="1" max_w="1"/></joint>
<primary body="housing"/>"#);
        fixture.put(
            "battery.xml",
            "system",
            191,
            r#"<include id="pack" ownership="owned" path="battery-case.xml"/><primary child="pack"/>"#,
        );
        fixture.put(
            "motor.xml",
            "system",
            192,
            r#"<include id="motor" ownership="owned" path="motor-mechanism.xml"/><primary child="motor"/>"#,
        );
        let scene = fixture.put(
            "scene.xml",
            "scene",
            193,
            r#"<include id="motor" ownership="owned" path="motor.xml"/>
<include id="battery" ownership="owned" path="battery.xml" position="2 0 0"/>
<power child="battery"/>"#,
        );
        let root = resolution::resolve(&scene).unwrap();
        assert!(!root.is_valid());
        let error = Prepared::capture(&scene, &AtomicBool::new(false))
            .err()
            .unwrap();
        assert!(
            error.contains("element is illegal in this owner"),
            "{error}"
        );
        assert!(
            !error.contains("Driver build"),
            "resource admission must fail before Cargo preparation"
        );
    }
    #[test]

    fn frame_uses_the_inspected_runtime_body_instead_of_the_authored_selection() {
        let fixture = Fixture::new();
        fixture.cube();
        let path = fixture.put("scene.xml", "scene", 2,
            "<include id=\"left\" ownership=\"owned\" path=\"body/system.xml\" position=\"-2 0 0.5\"/><include id=\"right\" ownership=\"owned\" path=\"body/system.xml\" position=\"2 0 0.5\"/>");
        let prepared = fixture.capture(&path);
        let mut simulation = Simulation::new(prepared.clone(), RunGeneration::INITIAL).unwrap();
        for _ in 0..100 {
            simulation.step().unwrap();
        }
        let observation = simulation.observation();
        let right = observation
            .poses
            .keys()
            .find(|a| a.scope[0].as_str() == "right")
            .unwrap()
            .clone();
        let expected = observation.poses[&right].position;
        assert!(expected[2] < 0.4, "must frame a physically moved body");
        let mut editor =
            crate::app::Editor::testing(crate::documents::DocumentSession::open(&path).unwrap());
        editor.select(phoxal::model::identity::ObjectId::new("left").unwrap());
        editor.run.state = Readout {
            mode: Mode::Paused,
            resetting: false,
            observation: Some(Arc::new(observation)),
            prepared: Some(prepared),
            error: None,
            pacing: crate::run::Pacing::Realtime,
        };
        editor.run.inspector.open = true;
        editor.run.inspector.selection = Some(crate::run_ui::Selection::Solid(right));
        crate::viewport::fit(&mut editor);
        for (actual, expected) in editor.view.pivot.iter().zip(expected) {
            assert!(
                (actual - expected).abs() < 1e-6,
                "must frame the inspected body's captured pose"
            );
        }
        assert!(editor.view.distance < 1.);
        editor.run.state.mode = Mode::Stopped;
        editor.run.inspector.open = false;
        crate::viewport::fit(&mut editor);
        assert!((editor.view.pivot[0] + 2.).abs() < 1e-6);
        assert!((editor.view.pivot[2] - 0.5).abs() < 1e-6);
    }
    #[test]
    fn captured_and_reset_observations_have_mass_before_the_first_tick() {
        let fixture = Fixture::new();
        let path = fixture.cube();
        let prepared = fixture.capture(&path);
        let body = prepared.graph.bodies.values().next().unwrap();
        let expected = mechanics::mass(&body.solid, &body.materials, None)
            .unwrap()
            .0
            .mass();
        let simulation = Simulation::new(prepared, RunGeneration::INITIAL).unwrap();
        let first = simulation.observation();
        assert_eq!(first.tick, 0);
        let body = first.bodies.keys().next().unwrap();
        assert!((first.bodies[body].mass_kg - expected).abs() < 1e-10);
        let worker = Worker::new();
        worker
            .send(Command::Adopt(Ok(Box::new(simulation))))
            .unwrap();
        worker.send(Command::Pause(first.identity.clone())).unwrap();
        assert_eq!(worker.inspect().mode, Mode::Paused);
        worker.send(Command::Step(first.identity.clone())).unwrap();
        assert!(worker.inspect().observation.unwrap().tick > 0);
        worker.send(Command::Reset(first.identity.clone())).unwrap();
        let reset = worker.inspect().observation.unwrap();
        assert_eq!(reset.tick, 0);
        assert_eq!(reset.identity.generation.get(), 2);
        assert!((reset.bodies[body].mass_kg - expected).abs() < 1e-10);
    }
    #[test]
    fn free_cube_falls_and_rests_on_ground_without_scenario_or_cargo() {
        let fixture = Fixture::new();
        let path = fixture.cube();
        let prepared = fixture.capture(&path);
        let mut run = Simulation::new(prepared, RunGeneration::INITIAL).unwrap();
        let first = run.observation();
        let body = first.poses.keys().next().unwrap().clone();
        for _ in 0..1500 {
            run.step().unwrap();
        }
        let observation = run.observation();
        let z = observation.poses[&body].position[2];
        assert!((z - 0.05).abs() < 0.003, "resting cube z={z}");
        assert_eq!(observation.time_ns, 3_000_000_000);
    }

    #[test]
    fn level_ground_does_not_drive_unpowered_cylindrical_wheels() {
        let fixture = Fixture::new();
        fixture.put(
            "cart.xml",
            "component",
            153,
            r#"
<physical_material id="tread" name="Tread" density="1100" friction="1.1"/>
<solid id="chassis" geometry="box" size="0.8 0.4 0.06" position="0 0 0.28"
       mass="35" center="0 0 0" inertia="0.48 1.88 2.35 0 0 0"/>
<solid id="front" geometry="cylinder" radius="0.11" length="0.024"
       position="0.33 0 0.11" rotation="-0.7071067811865476 0 0 0.7071067811865476"
       mass="0.3" center="0 0 0" inertia="0.00106 0.00106 0.00182 0 0 0" physical_material="tread"/>
<solid id="left" geometry="cylinder" radius="0.05" length="0.029"
       position="-0.39 0.34 0.05" rotation="-0.7071067811865476 0 0 0.7071067811865476"
       mass="0.52" center="0 0 0" inertia="0.00052 0.00052 0.00087 0 0 0" physical_material="tread"/>
<solid id="right" geometry="cylinder" radius="0.05" length="0.029"
       position="-0.39 -0.34 0.05" rotation="-0.7071067811865476 0 0 0.7071067811865476"
       mass="0.52" center="0 0 0" inertia="0.00052 0.00052 0.00087 0 0 0" physical_material="tread"/>
<primary body="chassis"/>
<joint id="front_axle" kind="rotational" a="chassis" b="front"
       frame_a="0.33 0 -0.17" rotation_b="0.7071067811865476 0 0 0.7071067811865476" axis="0 1 0"/>
<joint id="left_axle" kind="rotational" a="chassis" b="left"
       frame_a="-0.39 0.34 -0.23" rotation_b="0.7071067811865476 0 0 0.7071067811865476" axis="0 1 0"/>
<joint id="right_axle" kind="rotational" a="chassis" b="right"
       frame_a="-0.39 -0.34 -0.23" rotation_b="0.7071067811865476 0 0 0.7071067811865476" axis="0 1 0"/>
"#,
        );
        for friction in [0., 0.7] {
            let scene = fixture.put(
                "cart.scene.xml",
                "scene",
                154,
                &format!(
                    r#"<environment ground="true" step_ns="2000000" physical_material="floor"/>
<physical_material id="floor" name="Floor" friction="{friction}"/>
<include id="cart" ownership="owned" path="cart.xml" position="0 0 0.002"/>"#
                ),
            );
            let mut run = Simulation::new(fixture.capture(&scene), RunGeneration::INITIAL).unwrap();
            let chassis = run
                .bodies
                .keys()
                .find(|address| address.object.as_str() == "chassis")
                .unwrap()
                .clone();
            for step in 0..1000 {
                run.step().unwrap();
                if step < 100 {
                    continue;
                }
                let observation = run.observation();
                let [x, y, _] = observation.poses[&chassis].position;
                assert!(
                    x.hypot(y) < 0.001,
                    "chassis drift on floor friction {friction}: ({x}, {y}) m"
                );
                for (joint, velocity) in &observation.joint_velocities {
                    assert!(
                        velocity.abs() < 0.1,
                        "{joint} on floor friction {friction}: {velocity} rad/s"
                    );
                }
            }
            let observation = run.observation();
            assert_eq!(
                observation
                    .bodies
                    .values()
                    .filter(|body| body.contacts > 0)
                    .count(),
                3,
                "all three tires support the cart on floor friction {friction}"
            );
            assert_eq!(observation.bodies[&chassis].contacts, 0);
        }
    }
    #[test]
    fn joint_velocity_observations_use_the_world_axis_and_actual_anchor_velocities() {
        let turned_frame = "0 0 0.7071067811865475 0.7071067811865476";
        for (kind, rotation, expected) in [
            ("rotational", "0 0 0 1", Some(-6.)),
            ("rotational", turned_frame, Some(3.)),
            ("linear", "0 0 0 1", Some(1.8)),
            ("linear", turned_frame, Some(-0.6)),
            ("fixed", turned_frame, None),
        ] {
            let fixture = Fixture::new();
            fixture.put(
                "component.xml",
                "component",
                151,
                &format!(
                    r#"
<solid id="a" geometry="box" size="0.1 0.1 0.1"/>
<solid id="b" geometry="box" size="0.1 0.1 0.1" position="0.2 0.2 0"/>
<joint id="joint" kind="{kind}" a="a" b="b" frame_a="0.2 0.3 0" frame_b="0 0.1 0" rotation_a="{rotation}" rotation_b="{rotation}" axis="1 0 0"/>
<primary body="a"/>"#
                ),
            );
            let path=fixture.put("scene.xml","scene",152,r#"<environment gravity="0 0 0" ground="false"/><include id="part" ownership="owned" path="component.xml" rotation="0 0 0.7071067811865475 0.7071067811865476"/>"#);
            let mut run = Simulation::new(fixture.capture(&path), RunGeneration::INITIAL).unwrap();
            let constraint = run.prepared.graph.constraints[0].clone();
            assert_eq!(
                run.observation().joint_velocities.len(),
                usize::from(expected.is_some())
            );
            run.world.bodies[run.bodies[&constraint.a].body]
                .set_linvel(Vector::new(0., 0.5, 0.), true);
            run.world.bodies[run.bodies[&constraint.b].body]
                .set_linvel(Vector::new(0., 1.5, 0.), true);
            run.world.bodies[run.bodies[&constraint.a].body]
                .set_angvel(Vector::new(1., 2., 3.), true);
            run.world.bodies[run.bodies[&constraint.b].body]
                .set_angvel(Vector::new(-2., -4., 1.), true);
            let observation = run.observation();
            if let Some(expected) = expected {
                // Scene + frame orientation controls the world axis. Offset anchor
                // velocities include angular motion rather than just COM translation.
                assert!(
                    (observation.joint_velocities[&constraint.address] - expected).abs() < 1e-10,
                    "{kind} ({rotation}): {:?}",
                    observation.joint_velocities
                );
                assert_eq!(observation.tick, 0);
                assert_eq!(run.observation().poses, observation.poses);
                assert_eq!(run.observation().coordinates, observation.coordinates);
                run.step().unwrap();
                assert_eq!(run.observation().tick, 1);
                assert!(run.observation().joint_velocities[&constraint.address].is_finite());
            } else {
                assert!(
                    observation.joint_velocities.is_empty(),
                    "a Fixed Joint has no motion coordinate"
                );
            }
        }
    }

    #[test]
    fn one_anchored_body_preserves_linear_joint_freedom_and_initial_pose() {
        let fixture = Fixture::new();
        fixture.put("button/component.xml","component",3,"<solid id=\"housing\" geometry=\"box\" size=\"0.1 0.1 0.1\"/><solid id=\"plunger\" geometry=\"box\" size=\"0.02 0.02 0.02\" position=\"0 0 0.1\"/><joint id=\"slide\" kind=\"linear\" a=\"housing\" b=\"plunger\" frame_a=\"0 0 0.1\" axis=\"0 0 1\" initial=\"0.02\" min=\"-0.04\" max=\"0.04\"/><primary body=\"housing\"/>");
        let path=fixture.put("scene.xml","scene",4,"<environment gravity=\"0 0 0\" ground=\"false\"/><include id=\"button\" ownership=\"owned\" path=\"button/component.xml\" placement=\"fixed\"><anchor endpoint=\"primary\"/></include>");
        let mut run = Simulation::new(fixture.capture(&path), RunGeneration::INITIAL).unwrap();
        let before = run.observation();
        for _ in 0..10 {
            run.step().unwrap();
        }
        let after = run.observation();
        for (id, p) in &before.poses {
            assert!(
                crate::assembly::coincident(*p, after.poses[id]),
                "constraint-frame jump: {id}"
            );
        }
        let housing = run
            .bodies
            .keys()
            .find(|a| a.object.as_str() == "housing")
            .unwrap()
            .clone();
        let plunger = run
            .bodies
            .keys()
            .find(|a| a.object.as_str() == "plunger")
            .unwrap()
            .clone();
        run.world.bodies[run.bodies[&plunger].body].set_linvel(Vector::new(0., 0., 0.05), true);
        for _ in 0..100 {
            run.step().unwrap();
        }
        let after = run.observation();
        assert!(
            (after.poses[&housing].position[2] - before.poses[&housing].position[2]).abs() < 1e-5
        );
        assert!(after.poses[&plunger].position[2] > before.poses[&plunger].position[2] + 0.005);
    }
    #[test]
    fn reset_uses_captured_source_after_disk_deletion_and_stepping_is_repeatable() {
        let fixture = Fixture::new();
        let path = fixture.cube();
        let captured = fixture.capture(&path);
        let mut a = Simulation::new(captured.clone(), RunGeneration::INITIAL).unwrap();
        for _ in 0..100 {
            a.step().unwrap();
        }
        std::fs::remove_file(fixture.0.path().join("body/system.xml")).unwrap();
        let mut b = Simulation::new(captured, RunGeneration::new(2).unwrap()).unwrap();
        for _ in 0..100 {
            b.step().unwrap();
        }
        assert_eq!(a.observation().poses, b.observation().poses);
        assert!(Prepared::capture(&path, &AtomicBool::new(false)).is_err());
    }
    #[test]
    fn fast_pacing_keeps_fixed_step_physics_and_can_switch_while_stopped_or_paused() {
        let fixture = Fixture::new();
        let captured = fixture.capture(&fixture.cube());
        let worker = Worker::new();
        worker.send(Command::Pacing(Pacing::Fast)).unwrap();
        assert_eq!(worker.inspect().pacing, Pacing::Fast);
        worker
            .send(Command::Adopt(
                Simulation::new(captured.clone(), RunGeneration::INITIAL).map(Box::new),
            ))
            .unwrap();
        let first = worker.inspect().observation.unwrap();
        worker.send(Command::Pacing(Pacing::Realtime)).unwrap();
        let realtime = worker.inspect();
        assert_eq!(realtime.mode, Mode::Running);
        assert_eq!(realtime.pacing, Pacing::Realtime);
        worker.send(Command::Pacing(Pacing::Fast)).unwrap();
        assert_eq!(worker.inspect().pacing, Pacing::Fast);
        for _ in 0..10 {
            worker.inspect();
        }
        worker.send(Command::Pause(first.identity.clone())).unwrap();
        let paused = worker.inspect();
        let observation = paused.observation.unwrap();
        assert!(observation.tick > 0);
        assert_eq!(
            observation.time_ns,
            observation.tick * captured.environment.step_ns
        );
        let mut reference = Simulation::new(captured, RunGeneration::INITIAL).unwrap();
        for _ in 0..observation.tick {
            reference.step().unwrap();
        }
        assert_eq!(reference.observation().poses, observation.poses);
        worker.send(Command::Pacing(Pacing::Realtime)).unwrap();
        let changed = worker.inspect();
        assert_eq!(changed.mode, Mode::Paused);
        assert_eq!(changed.pacing, Pacing::Realtime);
        assert_eq!(changed.observation.unwrap().tick, observation.tick);
        worker.send(Command::Step(first.identity.clone())).unwrap();
        assert_eq!(
            worker.inspect().observation.unwrap().tick,
            observation.tick + 1
        );
        worker.send(Command::Pacing(Pacing::Fast)).unwrap();
        worker
            .send(Command::Resume(first.identity.clone()))
            .unwrap();
        let resumed = worker.inspect();
        assert_eq!(resumed.mode, Mode::Running);
        assert_eq!(resumed.pacing, Pacing::Fast);
        worker.send(Command::Stop).unwrap();
        assert_eq!(worker.inspect().mode, Mode::Stopped);
    }
    #[test]
    fn worker_reset_retires_generation_and_failed_adoption_preserves_paused_run() {
        let fixture = Fixture::new();
        let path = fixture.cube();
        let captured = fixture.capture(&path);
        let worker = Worker::new();
        worker
            .send(Command::Adopt(
                Simulation::new(captured.clone(), RunGeneration::INITIAL).map(Box::new),
            ))
            .unwrap();
        let first = worker.inspect();
        let id = first.observation.unwrap().identity.clone();
        worker.send(Command::Pause(id.clone())).unwrap();
        worker.inspect();
        worker.send(Command::Reset(id.clone())).unwrap();
        let reset = worker.inspect();
        let new = reset.observation.unwrap();
        assert_eq!(reset.mode, Mode::Paused);
        assert_eq!(new.tick, 0);
        assert_ne!(new.identity, id);
        worker.send(Command::Step(id)).unwrap();
        let stale = worker.inspect();
        assert!(stale.error.unwrap().contains("stale"));
        assert_eq!(stale.observation.unwrap().tick, 0);
        worker.send(Command::Step(new.identity.clone())).unwrap();
        assert_eq!(worker.inspect().observation.unwrap().tick, 1);
        let mut invalid = (*captured).clone();
        invalid.ground_material.properties.friction = 5.;
        worker
            .send(Command::Adopt(
                Simulation::new(Arc::new(invalid), RunGeneration::INITIAL).map(Box::new),
            ))
            .unwrap();
        let preserved = worker.inspect();
        assert_eq!(preserved.mode, Mode::Paused);
        assert_eq!(
            preserved.observation.as_ref().unwrap().identity,
            new.identity
        );
        assert_eq!(preserved.observation.unwrap().tick, 1);
        worker.send(Command::Stop).unwrap();
        let stopped = worker.inspect();
        assert_eq!(stopped.mode, Mode::Stopped);
        assert!(stopped.observation.is_some());
    }
    #[test]
    fn failed_manual_and_running_steps_retire_partial_state_and_require_explicit_recovery() {
        let fixture = Fixture::new();
        let captured = fixture.capture(&fixture.cube());
        for mode in [Mode::Paused, Mode::Running] {
            let worker = Worker::new();
            worker
                .send(Command::Adopt(
                    Simulation::new(captured.clone(), RunGeneration::INITIAL).map(Box::new),
                ))
                .unwrap();
            let id = worker.inspect().observation.unwrap().identity.clone();
            worker.send(Command::Pause(id)).unwrap();
            assert_eq!(worker.inspect().mode, Mode::Paused);
            let mut candidate = Simulation::new(captured.clone(), RunGeneration::INITIAL).unwrap();
            let before = candidate.observation();
            candidate.fail_after_physics = true;
            let body = candidate.bodies.keys().next().unwrap().clone();
            candidate.grab = Some(GrabSpec {
                body,
                local: [0.; 3],
                target: [0., 0., 1.],
                maximum_force: 1.,
                valid_until_ns: 100_000_000,
            });
            worker
                .send(Command::Adopt(Ok(Box::new(candidate))))
                .unwrap();
            let id = worker.inspect().observation.unwrap().identity.clone();
            worker
                .send(if mode == Mode::Paused {
                    Command::Step(id.clone())
                } else {
                    Command::Resume(id.clone())
                })
                .unwrap();
            let deadline = Instant::now() + Duration::from_secs(5);
            let fault = loop {
                let state = worker.read();
                if state.mode == Mode::Faulted {
                    break state;
                }
                assert!(
                    Instant::now() < deadline,
                    "failed tick never faulted its Run"
                );
                std::thread::sleep(Duration::from_millis(1));
            };
            let observation = fault.observation.unwrap();
            assert_eq!(
                observation.tick, 1,
                "failure is injected only after actual physics integration"
            );
            assert_ne!(
                observation.poses, before.poses,
                "the failed step must already have mutated physical state"
            );
            assert!(
                !observation.grab_pending,
                "fault must revoke a pending physical intervention"
            );
            let reason = fault.error.unwrap();
            assert!(reason.contains("after physics integration"));
            worker.send(Command::Step(id.clone())).unwrap();
            worker.send(Command::Resume(id.clone())).unwrap();
            let refused = worker.inspect();
            assert_eq!(refused.mode, Mode::Faulted);
            assert_eq!(refused.observation.unwrap().tick, 1);
            assert_eq!(
                refused.error.as_deref(),
                Some(reason.as_str()),
                "retain the causal diagnostic when later input is refused"
            );
            worker.send(Command::Reset(id.clone())).unwrap();
            let reset = worker.inspect();
            assert_eq!(reset.mode, Mode::Paused);
            assert!(reset.error.is_none());
            let recovered = reset.observation.unwrap();
            assert_eq!(recovered.tick, 0);
            assert_ne!(recovered.identity, id);
            worker.send(Command::Step(id)).unwrap();
            assert_eq!(
                worker.inspect().observation.unwrap().tick,
                0,
                "old commands cannot act after recovery"
            );
            worker
                .send(Command::Step(recovered.identity.clone()))
                .unwrap();
            assert_eq!(worker.inspect().observation.unwrap().tick, 1);
        }
    }

    #[test]
    fn friction_policy_has_observable_slip_and_restitution_response() {
        let fixture = Fixture::new();
        let path = fixture.cube();
        let prepared = fixture.capture(&path);
        let mut no_friction = (*prepared).clone();
        no_friction.ground_material.properties.friction = 0.;
        let mut friction = (*prepared).clone();
        friction.ground_material.properties.friction = 1.;
        let mut a = Simulation::new(Arc::new(no_friction), RunGeneration::INITIAL).unwrap();
        let mut b = Simulation::new(Arc::new(friction), RunGeneration::INITIAL).unwrap();
        for run in [&mut a, &mut b] {
            for _ in 0..1000 {
                run.step().unwrap();
            }
            let h = run.bodies.values().next().unwrap().body;
            run.world.bodies[h].set_linvel(Vector::new(1., 0., 0.), true);
            for _ in 0..500 {
                run.step().unwrap();
            }
        }
        let x = |run: &Simulation| run.observation().poses.values().next().unwrap().position[0];
        assert!(x(&a) > 0.9);
        assert!(x(&b) < 0.5, "friction displacement={}", x(&b));
        let mut bounce = (*prepared).clone();
        bounce.ground_material.properties.restitution = 0.8;
        let mut bounce = Simulation::new(Arc::new(bounce), RunGeneration::INITIAL).unwrap();
        let h = bounce.bodies.values().next().unwrap().body;
        let mut upward = 0f64;
        for _ in 0..350 {
            bounce.step().unwrap();
            upward = upward.max(bounce.world.bodies[h].linvel().z);
        }
        assert!(upward > 1., "restitution did not rebound");
    }

    #[test]
    fn rigid_sphere_contact_converts_slip_to_rolling_without_changing_the_logical_step() {
        let fixture = Fixture::new();
        fixture.put("ball/component.xml","component",50,"<physical_material id=\"grip\" name=\"Grip\" friction=\"1\"/><solid id=\"ball\" geometry=\"sphere\" radius=\"0.1\" physical_material=\"grip\"/><primary body=\"ball\"/>");
        let path=fixture.put("scene.xml","scene",51,"<physical_material id=\"grip\" name=\"Grip\" friction=\"1\"/><environment physical_material=\"grip\"/><include id=\"ball\" ownership=\"owned\" path=\"ball/component.xml\" position=\"0 0 0.1\"/>");
        let prepared = fixture.capture(&path);
        let mut sliding = (*prepared).clone();
        sliding.ground_material.properties.friction = 0.;
        let mut a = Simulation::new(Arc::new(sliding), RunGeneration::INITIAL).unwrap();
        let mut b = Simulation::new(prepared, RunGeneration::INITIAL).unwrap();
        for run in [&mut a, &mut b] {
            for _ in 0..200 {
                run.step().unwrap();
            }
            let h = run.bodies.values().next().unwrap().body;
            run.world.bodies[h].set_linvel(Vector::X, true);
            for _ in 0..500 {
                run.step().unwrap();
            }
        }
        let sa = a.observation();
        let sb = b.observation();
        let a = sa.bodies.values().next().unwrap();
        let b = sb.bodies.values().next().unwrap();
        assert!((a.linear_velocity[0] - 1.).abs() < 1e-6);
        assert!(a.angular_velocity[1].abs() < 1e-6);
        assert!(
            (0.6..0.8).contains(&b.linear_velocity[0]),
            "rolling speed {:?}",
            b.linear_velocity
        );
        assert!(
            (b.linear_velocity[0] - 0.1 * b.angular_velocity[1]).abs() < 0.02,
            "rolling contact still slips: {:?} {:?}",
            b.linear_velocity,
            b.angular_velocity
        );
        assert!(b.contacts > 0);
        assert_eq!(sa.time_ns, sb.time_ns);
    }

    #[test]
    fn named_ground_material_is_captured_through_a_live_scene_link() {
        let fixture = Fixture::new();
        fixture.cube();
        let scene_body = |friction| {
            format!(
                r#"
            <environment physical_material="lane" solver="high"/>
            <physical_material id="lane" name="Test lane" friction="{friction}"/>
        "#
            )
        };
        fixture.put("scene.xml", "scene", 2, &scene_body(0.9));
        let scenario = fixture.put(
            "scenario.xml",
            "scenario",
            3,
            &format!(
                r#"
            <template path="scene.xml" uid="{}"/>
            <include id="cube" ownership="owned" path="body/system.xml" uid="{}" position="0 0 0.1"/>
        "#,
                DefinitionUid::from_bytes([2; 16]).unwrap(),
                DefinitionUid::from_bytes([1; 16]).unwrap()
            ),
        );
        let old = fixture.capture(&scenario);
        fixture.put("scene.xml", "scene", 2, &scene_body(0.03));
        let fresh = fixture.capture(&scenario);
        assert_ne!(old.configuration, fresh.configuration);
        assert_eq!(old.ground_material.name(), "Test lane");
        assert_eq!(old.ground_material.properties.friction, 0.9);
        assert_eq!(fresh.ground_material.properties.friction, 0.03);
        let drive = |capture| {
            let mut run = Simulation::new(capture, RunGeneration::INITIAL).unwrap();
            assert_eq!(run.world.integration_parameters.num_solver_iterations, 8);
            assert_eq!(run.world.integration_parameters.max_ccd_substeps, 4);
            for _ in 0..200 {
                run.step().unwrap();
            }
            let body = run.bodies.values().next().unwrap().body;
            run.world.bodies[body].set_linvel(Vector::X, true);
            for _ in 0..300 {
                run.step().unwrap();
            }
            run.observation().poses.values().next().unwrap().position[0]
        };
        let first = drive(old.clone());
        assert_eq!(first, drive(old));
        assert!(drive(fresh) > first + 0.15);
    }

    #[test]
    fn rolling_resistance_uses_contact_load_and_dissipates_without_reversal() {
        use phoxal::scenario::{
            RuntimeMutation, RuntimeOccurrence, RuntimePose, SpawnTemplateTarget, Stimulus,
        };
        let run = |length: f64, ground: bool, spawned: bool| {
            let fixture = Fixture::new();
            fixture.put("ball.xml", "component", 151, &format!(r#"
                <physical_material id="grip" name="Grip" friction="1"/>
                <solid id="body" geometry="sphere" radius="0.1" physical_material="grip" rolling_resistance_m="{length}"/>
                <primary body="body"/>
            "#));
            let placement = if spawned {
                fixture.put(
                    "marker.xml",
                    "system",
                    153,
                    r#"<include id="base" ownership="owned" path="marker-base.xml"/><primary child="base"/>"#,
                );
                fixture.put(
                    "marker-base.xml",
                    "component",
                    155,
                    r#"<solid id="mark" geometry="box" size="0.1 0.1 0.1"/><primary body="mark"/>"#,
                );
                ""
            } else {
                r#"<include id="ball" ownership="owned" path="ball.xml" position="0 0 0.1"/>"#
            };
            let scene = fixture.put(
                "scene.xml",
                "scene",
                152,
                &format!(
                    r#"
                <physical_material id="grip" name="Grip" friction="1"/>
                <environment ground="{ground}" physical_material="grip"/>
                {placement}
            "#
                ),
            );
            let uid = |n| DefinitionUid::from_bytes([n; 16]).unwrap();
            let path = if spawned {
                fixture.put(
                    "scenario.xml",
                    "scenario",
                    154,
                    &format!(
                        r#"
                    <template path="scene.xml" uid="{}"/>
                    <include id="reference" ownership="owned" path="marker.xml" uid="{}" position="10 0 0.1"/>
                    <spawn_template id="ball" path="ball.xml" uid="{}"/>
                "#,
                        uid(152),
                        uid(153),
                        uid(151)
                    ),
                )
            } else {
                scene
            };
            let mut sim = Simulation::new(fixture.capture(&path), RunGeneration::INITIAL).unwrap();
            if spawned {
                let spawn = Stimulus::Runtime(RuntimeMutation::Spawn {
                    occurrence: RuntimeOccurrence {
                        session: sim.identity.run.to_string(),
                        sequence: 2,
                        slot: 0,
                    },
                    template: SpawnTemplateTarget {
                        id: "ball".into(),
                        definition: uid(151).to_string(),
                    },
                    pose: RuntimePose {
                        position_m: [0., 0., 0.1],
                        rotation_xyzw: [0., 0., 0., 1.],
                    },
                });
                sim.admit_scenario_stimuli(2, &[spawn], 0).unwrap();
            }
            sim.step().unwrap();
            let body = sim
                .bodies
                .iter()
                .find(|(id, _)| id.object.as_str() == "body")
                .unwrap()
                .1
                .body;
            sim.world.bodies[body].set_linvel(Vector::X, true);
            sim.world.bodies[body].set_angvel(Vector::Y * 10., true);
            for _ in 0..500 {
                sim.step().unwrap();
                assert!(sim.world.bodies[body].angvel().y >= -1e-4);
            }
            sim.world.bodies[body].angvel().y
        };
        for spawned in [false, true] {
            assert!((run(0., true, spawned) - 10.).abs() < 0.01);
            assert!(run(0.02, true, spawned) < 1.);
            assert!((run(0.02, false, spawned) - 10.).abs() < 0.01);
        }
    }

    #[test]
    fn standard_and_high_solver_keep_fast_bodies_above_a_thin_anchored_plate() {
        let fixture = Fixture::new();
        fixture.put(
            "ball.xml",
            "component",
            148,
            r#"<solid id="body" geometry="sphere" radius="0.025"/>"#,
        );
        fixture.put(
            "plate.xml",
            "component",
            149,
            r#"<solid id="body" geometry="box" size="1 1 0.01"/><primary body="body"/>"#,
        );
        for solver in ["standard", "high"] {
            let scene = fixture.put("scene.xml", "scene", 150, &format!(r#"
                <environment gravity="0 0 -9.80665" ground="false" solver="{solver}"/>
                <include id="ball" ownership="owned" path="ball.xml" position="0 0 0.06"/>
                <include id="plate" ownership="owned" path="plate.xml" placement="fixed"><anchor endpoint="primary"/></include>
            "#));
            let mut sim = Simulation::new(fixture.capture(&scene), RunGeneration::INITIAL).unwrap();
            let ball = sim
                .bodies
                .keys()
                .find(|address| address.scope[0].as_str() == "ball")
                .unwrap()
                .clone();
            sim.world.bodies[sim.bodies[&ball].body].set_linvel(Vector::new(0., 0., -30.), true);
            for _ in 0..100 {
                sim.step().unwrap();
                let height = sim.observation().poses[&ball].position[2];
                assert!(
                    height > 0.01,
                    "{solver}: sphere crossed the plate, height {height}"
                );
            }
            let observation = sim.observation();
            assert!((observation.poses[&ball].position[2] - 0.03).abs() < 0.006);
            assert!(observation.bodies[&ball].contacts > 0);
        }
    }

    #[test]
    fn authored_damping_reduces_free_linear_and_angular_motion() {
        let fixture = Fixture::new();
        let scene = fixture.put(
            "scene.xml",
            "scene",
            143,
            r#"
            <environment gravity="0 0 0" ground="false"/>
            <include id="body" ownership="owned" path="body/component.xml"/>
        "#,
        );
        let run = |attributes| {
            fixture.put(
                "body/component.xml",
                "component",
                144,
                &format!(r#"<solid id="ball" geometry="sphere" radius="0.1" {attributes}/>"#,),
            );
            let mut run = Simulation::new(fixture.capture(&scene), RunGeneration::INITIAL).unwrap();
            let body = &mut run.world.bodies[run.bodies.values().next().unwrap().body];
            body.set_linvel(Vector::X, true);
            body.set_angvel(Vector::Z, true);
            for _ in 0..250 {
                run.step().unwrap();
            }
            let observation = run.observation();
            let body = observation.bodies.values().next().unwrap();
            [body.linear_velocity[0], body.angular_velocity[2]]
        };
        let ideal = run("");
        let damped = run(r#"linear_damping="2" angular_damping="4""#);
        assert!(
            ideal.into_iter().all(|speed| (speed - 1.).abs() < 1e-10),
            "{ideal:?}"
        );
        assert!((0.35..0.39).contains(&damped[0]), "{damped:?}");
        assert!((0.12..0.15).contains(&damped[1]), "{damped:?}");
    }

    #[test]
    fn passive_joint_spring_returns_on_an_unpowered_anchored_component() {
        let fixture = Fixture::new();
        fixture.put("component.xml", "component", 145, r#"
            <solid id="base" geometry="box" size="0.12 0.12 0.02"/>
            <solid id="slider" geometry="box" size="0.05 0.05 0.02"/>
            <primary body="base"/>
            <joint id="slide" kind="linear" a="base" b="slider" axis="1 0 0" initial="0.15" min="0" max="0.2" collide="false">
                <mechanics rest="0.04" stiffness="14" damping="0.42" max_effort="3" stop_margin="0.01" stop_stiffness="100"/>
            </joint>
        "#);
        let scene = fixture.put("scene.xml", "scene", 146, r#"
            <environment gravity="0 0 0" ground="false"/>
            <include id="unit" ownership="owned" path="component.xml" placement="fixed"><anchor endpoint="primary"/></include>
        "#);
        let mut run = Simulation::new(fixture.capture(&scene), RunGeneration::INITIAL).unwrap();
        let initial = *run.coordinates().values().next().unwrap();
        assert!((initial - 0.15).abs() < 1e-9);
        for _ in 0..1200 {
            run.step().unwrap();
            let coordinate = *run.coordinates().values().next().unwrap();
            assert!((-0.005..0.205).contains(&coordinate));
        }
        let rest = *run.coordinates().values().next().unwrap();
        assert!((rest - 0.04).abs() < 0.001, "{rest}");
        assert!(run.powered.observation.efforts.is_empty());
    }

    #[test]
    fn internal_collision_policy_preserves_contacts_between_independent_occurrences() {
        let fixture = Fixture::new();
        let source = fixture.put(
            "component.xml",
            "component",
            173,
            r#"
            <solid id="left" geometry="sphere" radius="0.1"/>
            <solid id="right" geometry="sphere" radius="0.1" position="0.16 0 0"/>
            <joint id="bridge" kind="fixed" a="left" b="right" frame_a="0.16 0 0"/>
            <primary body="left"/>
        "#,
        );
        let world = fixture.put(
            "scene.xml",
            "scene",
            174,
            r#"
            <environment gravity="0 0 0" ground="false"/>
            <include id="first" ownership="owned" path="component.xml"/>
            <include id="second" ownership="owned" path="component.xml" position="0 0.18 0"/>
        "#,
        );
        let address = |instance, solid| Address {
            scope: vec![phoxal::model::identity::InstanceId::new(instance).unwrap()],
            object: phoxal::model::identity::ObjectId::new(solid).unwrap(),
        };
        let first_left = address("first", "left");
        let first_right = address("first", "right");
        let second_left = address("second", "left");
        let run = |expected_internal| {
            let mut run = Simulation::new(fixture.capture(&world), RunGeneration::INITIAL).unwrap();
            run.step().unwrap();
            assert_eq!(
                run.bodies_touch(&first_left, &first_right),
                expected_internal
            );
            assert!(run.bodies_touch(&first_left, &second_left));
        };
        run(true);
        let doc = crate::resolution::read_source(&source).unwrap();
        let edited = doc
            .apply(&crate::source::Edit::SetSelfCollision(
                crate::source::SelfCollision::Off,
            ))
            .unwrap();
        std::fs::write(source, edited.source()).unwrap();
        run(false);
    }

    #[test]
    fn motor_response_limits_effort_with_speed_and_retires_zero_commands_immediately() {
        let mut response = crate::source::MotorResponse {
            stall_effort: 2.,
            no_load_speed: 100.,
            rated_point: None,
            effort_rate: None,
            gear_ratio: 1.,
            efficiency: 1.,
        };
        assert_eq!(motor_effort(&response, 2., 0., 50., 0.002), 1.);
        assert_eq!(motor_effort(&response, 2., 0., 100., 0.002), 0.);
        assert_eq!(motor_effort(&response, -2., 0., 50., 0.002), -2.);
        response.effort_rate = Some(10.);
        assert_eq!(motor_effort(&response, 2., 0., 0., 0.002), 0.02);
        assert!((motor_effort(&response, 2., 0.5, 0., 0.002) - 0.52).abs() < 1e-12);
        assert_eq!(motor_effort(&response, 0., 0.5, 0., 0.002), 0.);
        assert_eq!(motor_effort(&response, -2., 0.5, 0., 0.002), -0.02);
    }

    #[test]
    fn housing_attachment_filters_only_its_pair_and_does_not_lock_the_shaft() {
        let fixture = Fixture::new();
        fixture.put(
            "chassis/component.xml",
            "component",
            52,
            "<solid id=\"plate\" geometry=\"box\" size=\"0.7 0.7 0.05\"/><primary body=\"plate\"/>",
        );
        fixture.put("motor/component.xml","component",53,"<solid id=\"housing\" geometry=\"sphere\" radius=\"0.05\"/><solid id=\"shaft\" geometry=\"sphere\" radius=\"0.05\" position=\"0.25 0 0\"/><primary body=\"housing\"/><joint id=\"rotation\" kind=\"rotational\" a=\"housing\" b=\"shaft\" frame_a=\"0.25 0 0\" axis=\"0 0 1\"/>");
        fixture.put("system.xml","system",54,"<include id=\"chassis\" ownership=\"owned\" path=\"chassis/component.xml\"/><include id=\"motor\" ownership=\"owned\" path=\"motor/component.xml\"/><attachment id=\"housing_attach\" a=\"chassis.solid:plate\" b=\"motor.solid:housing\" collide=\"false\"/>");
        let path=fixture.put("scene.xml","scene",55,"<environment gravity=\"0 0 0\" ground=\"false\"/><include id=\"robot\" ownership=\"owned\" path=\"system.xml\" placement=\"fixed\"><anchor endpoint=\"chassis.solid:plate\"/></include>");
        let mut run = Simulation::new(fixture.capture(&path), RunGeneration::INITIAL).unwrap();
        let handle = |name: &str| {
            run.bodies
                .iter()
                .find(|(id, _)| id.object.as_str() == name)
                .unwrap()
                .1
                .body
        };
        let plate = handle("plate");
        let housing = handle("housing");
        let shaft = handle("shaft");
        run.world.bodies[shaft].set_angvel(Vector::Z * 10., true);
        run.step().unwrap();
        let active_pairs = run
            .world
            .contact_pairs()
            .filter(|p| p.has_any_active_contact())
            .map(|p| {
                (
                    run.world.colliders[p.collider1].parent().unwrap(),
                    run.world.colliders[p.collider2].parent().unwrap(),
                )
            })
            .collect::<Vec<_>>();
        let contains = |a, b| active_pairs.contains(&(a, b)) || active_pairs.contains(&(b, a));
        assert!(!contains(plate, housing));
        assert!(
            contains(plate, shaft),
            "shaft contact was incorrectly filtered: {active_pairs:?}"
        );
        for _ in 0..10 {
            run.step().unwrap();
        }
        assert!(
            run.observation().coordinates.values().next().unwrap().abs() > 0.01,
            "housing attachment locked the internal Joint"
        );
    }

    #[test]
    fn frequent_observation_never_advances_or_reorders_physics() {
        let fixture = Fixture::new();
        let path = fixture.cube();
        let prepared = fixture.capture(&path);
        let mut quiet = Simulation::new(prepared.clone(), RunGeneration::INITIAL).unwrap();
        let mut inspected = Simulation::new(prepared, RunGeneration::INITIAL).unwrap();
        for _ in 0..750 {
            quiet.step().unwrap();
            for _ in 0..5 {
                let _ = inspected.observation();
            }
            inspected.step().unwrap();
        }
        assert_eq!(quiet.observation().tick, inspected.observation().tick);
        assert_eq!(quiet.observation().poses, inspected.observation().poses);
        assert_eq!(
            quiet.observation().coordinates,
            inspected.observation().coordinates
        );
    }

    #[test]

    fn imported_asset_bytes_survive_source_deletion_for_reset() {
        let fixture = Fixture::new();
        let asset = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../tests/fixtures/workbench/imported/assets/cube.glb");
        let available = std::fs::read(&asset).unwrap();
        // An off-origin mesh must frame its geometry, not its authored body origin.
        let json_length = u32::from_le_bytes(available[12..16].try_into().unwrap()) as usize;
        let mut json: serde_json::Value =
            serde_json::from_slice(&available[20..20 + json_length]).unwrap();
        json["nodes"][0]["translation"] = serde_json::json!([2., 0., 0.]);
        let mut json = serde_json::to_vec(&json).unwrap();
        while !json.len().is_multiple_of(4) {
            json.push(b' ');
        }
        let tail = &available[20 + json_length..];
        let mut available = b"glTF".to_vec();
        available.extend(2u32.to_le_bytes());
        available.extend(((20 + json.len() + tail.len()) as u32).to_le_bytes());
        available.extend((json.len() as u32).to_le_bytes());
        available.extend(b"JSON");
        available.extend(json);
        available.extend(tail);
        std::fs::create_dir_all(fixture.0.path().join("body")).unwrap();
        std::fs::write(fixture.0.path().join("body/cube.glb"), available).unwrap();
        fixture.put("body/component.xml","component",31,"<solid id=\"body\" geometry=\"glb\" asset=\"cube.glb\" scale=\"1\" up=\"+Z\" forward=\"+X\" position=\"1 3 0.5\" rotation=\"0 0 0.7071067811865475 0.7071067811865476\" collider=\"convex\" mass=\"1\" center=\"2 0 0\" inertia=\"0.01 0.01 0.01 0 0 0\"/><primary body=\"body\"/>");
        let path=fixture.put("scene.xml","scene",32,"<environment gravity=\"0 0 0\" ground=\"false\"/><include id=\"cube\" ownership=\"owned\" path=\"body/component.xml\"/>");
        let prepared = fixture.capture(&path);
        assert_eq!(prepared.assets.len(), 1);
        let mut editor =
            crate::app::Editor::testing(crate::documents::DocumentSession::open(&path).unwrap());
        std::fs::remove_file(fixture.0.path().join("body/cube.glb")).unwrap();
        let mut reset = Simulation::new(prepared.clone(), RunGeneration::new(2).unwrap()).unwrap();
        reset.step().unwrap();
        assert_eq!(reset.observation().poses.len(), 1);
        editor.assets.ready.clear();
        editor.view.distance = 999.;
        editor.run.state.mode = Mode::Paused;
        editor.run.state.prepared = Some(prepared);
        editor.run.state.observation = Some(Arc::new(reset.observation()));
        editor.canvas = bevy_egui::egui::Rect::from_min_size(
            bevy_egui::egui::pos2(220., 96.),
            bevy_egui::egui::vec2(1060., 600.),
        );
        crate::viewport::fit(&mut editor);
        for (actual, expected) in editor.view.pivot.into_iter().zip([1., 5., 0.5]) {
            assert!(
                (actual - expected).abs() < 1e-5,
                "frame must include the captured mesh offset and body rotation: {:?}",
                editor.view.pivot
            );
        }
        let body = crate::viewport::bodies(&editor).pop().unwrap();
        let bounds = crate::viewport::projected_bounds(&editor, &body).unwrap();
        assert!(editor.canvas.shrink(12.).contains_rect(bounds));
        let occupancy =
            (bounds.width() / editor.canvas.width()).max(bounds.height() / editor.canvas.height());
        assert!(
            (0.60..=0.85).contains(&occupancy),
            "captured geometry must stay readable after the preview/source asset disappears: occupancy={occupancy}"
        );
        editor.canvas = bevy_egui::egui::Rect::from_min_size(
            bevy_egui::egui::Pos2::ZERO,
            bevy_egui::egui::vec2(120., 600.),
        );
        editor.view.orthographic = false;
        crate::viewport::fit(&mut editor);
        let camera = editor.view.transform();
        let pose = *editor
            .run
            .state
            .observation
            .as_ref()
            .unwrap()
            .poses
            .values()
            .next()
            .unwrap();
        for vertex in editor
            .run
            .state
            .prepared
            .as_ref()
            .unwrap()
            .assets
            .values()
            .flat_map(|asset| &asset.primitives)
            .flat_map(|primitive| &primitive.vertices)
        {
            let point = crate::camera::point(mechanics::point(pose, vertex.position));
            let local = camera.rotation.inverse() * (point - camera.translation);
            let half_height = -local.z * std::f32::consts::FRAC_PI_8.tan();
            assert!(
                local.z < 0. && local.y.abs() <= half_height && local.x.abs() <= half_height * 0.2,
                "a narrow viewport must contain the actual transformed mesh: {local:?}"
            );
        }
        assert!(Prepared::capture(&path, &AtomicBool::new(false)).is_err());
    }
    #[test]
    fn fast_native_style_grab_picks_the_pressed_surface_before_the_pointer_leaves_it() {
        use bevy_egui::egui;
        fn frame(
            ctx: &egui::Context,
            editor: &mut crate::app::Editor,
            time: f64,
            events: Vec<egui::Event>,
        ) {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(editor.canvas),
                    time: Some(time),
                    events,
                    focused: true,
                    ..Default::default()
                },
                |ui| {
                    let response = ui.allocate_rect(editor.canvas, egui::Sense::click_and_drag());
                    crate::run_ui::canvas(editor, &response, ctx);
                },
            );
            output.textures_delta.clear();
        }
        for (orthographic, missed_press, cancel_before_step) in [
            (false, false, false),
            (true, false, true),
            (true, true, false),
        ] {
            let fixture = Fixture::new();
            fixture.put(
                "motor/component.xml",
                "component",
                147,
                r#"
                <solid id="stator" geometry="box" size="0.04 0.04 0.04" position="0 0.075 0"/>
                <solid id="wheel" geometry="cylinder" radius="0.05" length="0.03"
                    rotation="0.7071067811865475 0 0 0.7071067811865476"/>
                <joint id="axle" kind="rotational" a="stator" b="wheel" axis="0 1 0"
                    frame_a="0 -0.075 0" rotation_b="-0.7071067811865475 0 0 0.7071067811865476"/>
                <primary body="stator"/>
            "#,
            );
            let path = fixture.put("scene.xml", "scene", 2, r#"
                <environment gravity="0 0 0" ground="false"/>
                <include id="motor" ownership="owned" path="motor/component.xml" position="0 0 0.5" placement="fixed">
                    <anchor endpoint="primary"/>
                </include>
            "#);
            let prepared = fixture.capture(&path);
            let mut editor = crate::app::Editor::testing(
                crate::documents::DocumentSession::open(&path).unwrap(),
            );
            let sim = Simulation::new(prepared, RunGeneration::INITIAL).unwrap();
            let id = sim.identity.clone();
            editor
                .run
                .worker
                .send(Command::Adopt(Ok(Box::new(sim))))
                .unwrap();
            editor.run.worker.send(Command::Pause(id.clone())).unwrap();
            editor.run.state = editor.run.worker.inspect();
            let before = editor.run.state.observation.clone().unwrap();
            let body = before
                .poses
                .keys()
                .find(|address| address.object.as_str() == "wheel")
                .unwrap();
            let axle = before.coordinates.keys().next().unwrap();
            editor.canvas = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800., 600.));
            editor.view.pivot = before.poses[body].position;
            editor.view.distance = 1.;
            if orthographic {
                editor.view.axis(0, 1.);
            }
            editor.run.grab_tool = !missed_press;
            let ctx = egui::Context::default();
            let start = editor.canvas.center();
            let end = egui::pos2(750., 60.);
            assert!(crate::viewport::surface(&editor, start).is_some());
            assert!(crate::viewport::surface(&editor, end).is_none());
            frame(&ctx, &mut editor, 0., Vec::new());
            frame(
                &ctx,
                &mut editor,
                0.01,
                vec![
                    egui::Event::PointerMoved(start),
                    egui::Event::PointerButton {
                        pos: start,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
            if !missed_press {
                assert_eq!(
                    editor.run.grabbed.as_ref().map(|grab| &grab.spec.body),
                    Some(body),
                    "retain the captured body from the press before the world can move"
                );
                frame(&ctx, &mut editor, 1., Vec::new());
                assert!(
                    !editor
                        .run
                        .worker
                        .inspect()
                        .observation
                        .unwrap()
                        .grab_pending,
                    "a stationary hold must leave the simulation untouched"
                );
            }
            editor.run.grab_tool = true;
            frame(
                &ctx,
                &mut editor,
                1.01,
                vec![egui::Event::PointerMoved(end)],
            );
            assert!(
                editor.run.grabbed.is_some(),
                "drag must pick at press origin even when the first moved position misses the body"
            );
            let pending = editor.run.worker.inspect().observation.unwrap();
            assert!(pending.grab_pending);
            assert_eq!(pending.tick, before.tick);
            assert_eq!(
                pending.poses, before.poses,
                "the paused UI cannot mutate physics"
            );
            let release = vec![egui::Event::PointerButton {
                pos: end,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }];
            if cancel_before_step {
                let outside = editor.canvas.right_bottom() + egui::vec2(12., 12.);
                let input = egui::RawInput {
                    focused: true,
                    events: vec![egui::Event::PointerButton {
                        pos: outside,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers: egui::Modifiers::NONE,
                    }],
                    ..Default::default()
                };
                // A release outside the viewport never reaches the canvas response.
                ctx.run_ui(input, |_| crate::run_ui::input_lifecycle(&ctx, &mut editor))
                    .drop_without_applying_deltas();
            }
            editor.run.worker.send(Command::Step(id)).unwrap();
            let after = editor.run.worker.inspect().observation.unwrap();
            assert_eq!(after.tick, before.tick + 1);
            if cancel_before_step {
                assert_eq!(
                    after.poses, before.poses,
                    "a released paused drag must not replay"
                );
            } else {
                assert_ne!(
                    after.poses[body], before.poses[body],
                    "the worker must apply a held Grab on Step"
                );
                assert!(
                    (after.coordinates[axle] - before.coordinates[axle]).abs() > 1e-6,
                    "the same transverse pull must rotate the shaft in perspective and Front view"
                );
                frame(&ctx, &mut editor, 1.02, release);
            }
            assert!(
                !editor
                    .run
                    .worker
                    .inspect()
                    .observation
                    .unwrap()
                    .grab_pending
            );
            assert!(!editor.dirty(), "physical Grab must not edit source");
        }
    }
    #[test]
    fn paused_grab_is_bounded_and_cancelled_without_replaying_input_on_step() {
        let fixture = Fixture::new();
        let path = fixture.cube();
        let captured = fixture.capture(&path);
        let worker = Worker::new();
        worker
            .send(Command::Adopt(
                Simulation::new(captured, RunGeneration::INITIAL).map(Box::new),
            ))
            .unwrap();
        let first = worker.inspect();
        let id = first.observation.unwrap().identity.clone();
        worker.send(Command::Pause(id.clone())).unwrap();
        let paused = worker.inspect();
        let obs = paused.observation.unwrap();
        let body = obs.poses.keys().next().unwrap().clone();
        let mut spec = GrabSpec {
            body,
            local: [0.; 3],
            target: [1., 0., 0.5],
            maximum_force: 50.,
            valid_until_ns: obs.time_ns + 100_000_000,
        };
        worker
            .send(Command::Grab(id.clone(), Some(spec.clone())))
            .unwrap();
        let queued = worker.inspect().observation.unwrap();
        assert!(queued.grab_pending);
        assert_eq!(queued.tick, obs.tick);
        worker.send(Command::Grab(id.clone(), None)).unwrap();
        worker.send(Command::Step(id.clone())).unwrap();
        assert!(!worker.inspect().observation.unwrap().grab_pending);
        spec.maximum_force = 101.;
        worker.send(Command::Grab(id, Some(spec))).unwrap();
        assert!(worker.inspect().error.unwrap().contains("bounds"));
    }

    #[test]
    #[ignore = "requires a provisioned managed build and runtime environment"]
    fn captured_cargo_drivers_move_real_joints_sample_encoders_and_reset_from_owned_bytes() {
        fn copy_xml(from: &Path, to: &Path) {
            std::fs::create_dir_all(to).unwrap();
            for entry in std::fs::read_dir(from).unwrap() {
                let entry = entry.unwrap();
                let name = entry.file_name();
                if name == "target" || name == "driver" {
                    continue;
                }
                if entry.file_type().unwrap().is_dir() {
                    copy_xml(&entry.path(), &to.join(name));
                } else if entry.path().extension().is_some_and(|e| e == "xml") {
                    std::fs::copy(entry.path(), to.join(name)).unwrap();
                }
            }
        }
        let fixture = Fixture::new();
        let sdk = crate::bindings::sdk_directory().unwrap();
        let system = fixture.0.path().join("rover");
        copy_xml(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../tests/fixtures/workbench/rover"),
            &system,
        );
        let component = system.join("components/drive/component.xml");
        let source = std::fs::read_to_string(&component).unwrap().replace(
            "fuel_per_callback=\"100000\"",
            "fuel_per_callback=\"2000000\"",
        );
        std::fs::write(&component, source).unwrap();
        let driver = system.join("components/drive/driver");
        std::fs::create_dir_all(driver.join("src")).unwrap();
        std::fs::write(driver.join("Cargo.toml"),format!("[package]\nname=\"phoxal-native-runtime-proof\"\nversion=\"0.0.0\"\nedition=\"2024\"\n[dependencies]\nphoxal={{path={:?},default-features=false}}",sdk)).unwrap();

        std::fs::write(driver.join("src/lib.rs"),r#"#![no_std]
extern crate alloc;
use phoxal::{api::{Error,Torque}, physical::Validity, driver::{Driver,Context,Level}};
#[derive(Default)] pub struct Motor{ticks:u32}
#[phoxal::api] impl Motor{}
#[phoxal::driver]
impl Driver for Motor{
fn tick(&mut self,ctx:&mut Context<'_>)->Result<(),Error>{
let bindings=physical::Bindings::default();let reading=bindings.joint_axle_encoder.read(ctx);
if reading.validity!=Validity::Fresh{return Err(Error::Unavailable);}
self.ticks+=1;ctx.log(Level::Info,alloc::format!("tick {} sample {:.6}",self.ticks,reading.value.unwrap().0))?;
bindings.joint_axle_actuation.request(ctx,Torque(0.02))
}}
"#).unwrap();
        let path=fixture.put("scene.xml","scene",61,"<environment gravity=\"0 0 0\" ground=\"false\"/><include id=\"rover\" ownership=\"owned\" path=\"rover/system.xml\"/>");
        let prepared = fixture.capture(&path);
        assert_eq!(prepared.powered.hosts.len(), 1);
        assert_eq!(
            prepared.powered.hosts.values().next().unwrap().slots.len(),
            2
        );
        let mut run = Simulation::new(prepared.clone(), RunGeneration::INITIAL).unwrap();
        assert!(!prepared.allows_direct());
        let target = run
            .observation()
            .coordinates
            .keys()
            .find(|a| a.object.as_str() == "axle")
            .unwrap()
            .clone();
        let lease = live_inspector::Lease::single(
            target,
            live_inspector::Direct::Effort(0.01),
            Instant::now() + std::time::Duration::from_millis(150),
        );
        assert!(
            run.lease(Some(lease))
                .unwrap_err()
                .contains("Programs control")
        );
        assert!(run.powered.direct.is_none());
        let mut saw_effort = false;
        for _ in 0..100 {
            run.step().unwrap();
            saw_effort |= run.powered.observation.efforts.values().any(|v| *v == 0.02);
        }
        assert!(saw_effort, "Rust effort was never physically applied");
        let observed = run.observation();
        assert!(
            observed.powered.host_faults.is_empty(),
            "{:?}",
            observed.powered.host_faults
        );
        let joints = observed
            .coordinates
            .keys()
            .filter(|a| a.object.as_str() == "axle")
            .cloned()
            .collect::<Vec<_>>();
        assert_eq!(joints.len(), 2);
        for joint in &joints {
            assert!(
                observed.coordinates[joint].abs() > 0.05,
                "real Joint did not move: {}",
                observed.coordinates[joint]
            );
            let sample = &observed.powered.encoders[joint];
            assert_eq!(sample.validity, phoxal::physical::Validity::Fresh);
            assert_eq!(sample.sampled_at_ns, 190_000_000);
            assert!(sample.value.unwrap().position.abs() > 0.05);
            assert!((0.0..=0.02).contains(&observed.powered.efforts[joint]));
            let logs = observed
                .powered
                .logs
                .iter()
                .filter(|l| l.scope == joint.scope)
                .collect::<Vec<_>>();
            assert!(logs.first().unwrap().message.starts_with("tick 1 sample"));
            assert!(logs.last().unwrap().message.starts_with("tick 19 sample"));
        }
        let battery = observed.powered.batteries.values().next().unwrap();
        assert!(*battery < 72000. && *battery > 71999.);
        let mut partial =
            Simulation::new(prepared.clone(), RunGeneration::new(3).unwrap()).unwrap();
        for _ in 0..6 {
            partial.step().unwrap();
        }
        assert!(
            partial
                .observation()
                .powered
                .efforts
                .values()
                .any(|v| *v != 0.)
        );
        partial.fail_after_physics = true;
        let mut active = Some(partial);
        let mut faulted = Readout {
            mode: Mode::Paused,
            prepared: Some(prepared.clone()),
            ..Readout::default()
        };
        assert!(step_active(&mut active, &mut faulted).is_err());
        assert!(
            active.is_none(),
            "a partially mutated powered Run cannot remain executable"
        );
        let retired = faulted.observation.unwrap();
        assert_eq!(retired.powered.host_faults.len(), 1);
        assert!(retired.powered.efforts.values().all(|v| *v == 0.));
        assert!(
            retired
                .actuation
                .values()
                .any(|s| { s.requested_effort > 0. && s.applied_effort > 0. && s.work_j > 0. }),
            "a failed Step retains its applied-work diagnostics after revoking authority"
        );
        assert!(
            retired
                .powered
                .encoders
                .values()
                .all(|s| s.value.is_none() && s.validity == phoxal::physical::Validity::Expired)
        );
        // Exercise Stop while a real native callback is blocked.
        let motor_source = std::fs::read_to_string(driver.join("src/lib.rs")).unwrap();
        std::fs::write(driver.join("src/lib.rs"),r#"#![no_std]
use phoxal::{api::Error, driver::{Driver,Context}};
#[derive(Default)]pub struct Motor;
#[phoxal::api]impl Motor{}
#[phoxal::driver]
impl Driver for Motor{fn tick(&mut self,_:&mut Context<'_>)->Result<(),Error>{loop{core::hint::spin_loop();}}}
"#).unwrap();
        let component = system.join("components/drive/component.xml");
        let source = std::fs::read_to_string(&component).unwrap();
        std::fs::write(
            &component,
            source.replace(
                "fuel_per_callback=\"100000\"",
                "fuel_per_callback=\"10000000\"",
            ),
        )
        .unwrap();
        let spinning = fixture.capture(&path);
        let worker = Worker::new();
        worker
            .send(Command::Adopt(
                Simulation::new(prepared.clone(), RunGeneration::INITIAL).map(Box::new),
            ))
            .unwrap();
        let id = worker.inspect().observation.unwrap().identity.clone();
        worker.send(Command::Pause(id)).unwrap();
        assert_eq!(worker.inspect().mode, Mode::Paused);
        let mut candidate = Simulation::new(spinning, RunGeneration::INITIAL).unwrap();
        for _ in 0..5 {
            candidate.step().unwrap();
        }
        let probe = Arc::new(AtomicBool::new(false));
        candidate.powered.call_in_progress = Some(probe.clone());
        let replacement = Simulation::new(prepared.clone(), RunGeneration::INITIAL).map(Box::new);
        worker
            .send(Command::Adopt(Ok(Box::new(candidate))))
            .unwrap();
        let id = worker.inspect().observation.unwrap().identity.clone();
        worker.send(Command::Step(id.clone())).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while !probe.load(Ordering::Acquire) {
            assert!(Instant::now() < deadline, "guest callback never entered");
            std::thread::yield_now();
        }
        for _ in 0..63 {
            worker.send(Command::Resume(id.clone())).unwrap();
        }
        worker.send(Command::Adopt(replacement)).unwrap();
        assert!(
            worker
                .send(Command::Pause(id.clone()))
                .unwrap_err()
                .contains("queue is full")
        );
        worker
            .send(Command::Stop)
            .expect("Stop cannot require ordinary queue capacity");
        assert!(
            probe.load(Ordering::Acquire),
            "Stop must be requested while the bounded guest call is still in progress"
        );
        let deadline = Instant::now() + Duration::from_secs(5);
        while worker.read().mode != Mode::Stopped {
            assert!(
                Instant::now() < deadline,
                "Stop did not retire the Run after bounded guest execution"
            );
            std::thread::sleep(Duration::from_millis(1));
        }
        let stopped = worker.inspect();
        assert_eq!(
            stopped.mode,
            Mode::Stopped,
            "queued Resume or Adopt cannot resurrect the retired Run"
        );
        let observation = stopped.observation.unwrap();
        assert_eq!(observation.identity, id);
        // Stop may interrupt the current Step or retire it after its fuel expires.
        // In either case, no queued command may advance or replace the capture.
        assert!((5..=6).contains(&observation.tick));
        worker
            .send(Command::Adopt(
                Simulation::new(prepared.clone(), RunGeneration::INITIAL).map(Box::new),
            ))
            .unwrap();
        assert_eq!(
            worker.inspect().mode,
            Mode::Running,
            "a deliberate post-Stop adoption still works"
        );
        worker.send(Command::Stop).unwrap();
        assert_eq!(worker.inspect().mode, Mode::Stopped);
        std::fs::write(driver.join("src/lib.rs"), motor_source).unwrap();
        std::fs::write(&component, source).unwrap();
        std::fs::remove_dir_all(system).unwrap();
        let mut reset = Simulation::new(prepared, RunGeneration::new(2).unwrap()).unwrap();
        for _ in 0..100 {
            reset.step().unwrap();
        }
        let replay = reset.observation();
        assert!(replay.powered.host_faults.is_empty());
        for joint in joints {
            assert!((observed.coordinates[&joint] - replay.coordinates[&joint]).abs() < 1e-10);
        }
    }
    #[test]
    fn compound_material_regions_use_one_body_and_actual_solver_contact_materials() {
        let fixture = Fixture::new();
        std::fs::write(
            fixture.0.path().join("shape.glb"),
            super::glb_fixture::two_part_glb(|_| {}),
        )
        .unwrap();
        fixture.put("component.xml","component",226,r#"
            <physical_material id="slick" name="Slick" friction="0.1"/>
            <physical_material id="grip" name="Grip" density="2000" friction="4" restitution="0.3"/>
            <solid id="body" geometry="glb" asset="shape.glb" scale="1" up="+Z" forward="+X" collider="compound">
                <material_region material="low_friction" physical_material="slick"/>
                <material_region material="high_friction" physical_material="grip"/>
            </solid>
            <primary body="body"/>
        "#);
        let scene=fixture.put("scene.xml","scene",227,r#"<physical_material id="grip" name="Grip" friction="1"/><environment physical_material="grip"/><include id="subject" ownership="owned" path="component.xml" position="0 0 0.06"/>"#);
        let capture = fixture.capture(&scene);
        let mut run = Simulation::new(capture.clone(), RunGeneration::INITIAL).unwrap();
        assert_eq!(run.bodies.len(), 1);
        let handle = run.bodies.values().next().unwrap().body;
        assert_eq!(run.world.bodies[handle].colliders().len(), 2);
        assert!((run.world.bodies[handle].mass() - 3.).abs() < 2e-6);
        let mut friction = Vec::new();
        let mut two_region_snapshot = false;
        let mut restitution = Vec::new();
        for _ in 0..500 {
            run.step().unwrap();
            let address = run.bodies.keys().next().unwrap();
            let snapshot = run.contact_surfaces.snapshot(
                &run.world,
                run.tick * capture.environment.step_ns,
                capture.environment.step_ns,
                Some(address),
            );
            let regions = snapshot
                .pairs
                .iter()
                .filter_map(|pair| {
                    let surface = pair
                        .sides
                        .iter()
                        .find(|side| side.body.as_ref() == Some(address))?;
                    assert!(pair.normal_impulse_ns.is_finite() && pair.normal_impulse_ns >= 0.);
                    Some((surface.region.as_deref()?, surface.material.name()))
                })
                .collect::<std::collections::BTreeSet<_>>();
            two_region_snapshot |= regions.contains(&("low_friction", "Slick"))
                && regions.contains(&("high_friction", "Grip"));
            for pair in run
                .world
                .contact_pairs()
                .filter(|p| p.has_any_active_contact())
            {
                for manifold in pair.manifolds() {
                    friction.push(manifold.data.friction);
                    restitution.push(manifold.data.restitution);
                }
            }
        }
        assert!(
            friction
                .iter()
                .any(|mu| (*mu - 0.1f64.sqrt()).abs() < 1e-12),
            "low-friction region did not produce its actual solver contact"
        );
        assert!(
            friction.iter().any(|mu| (*mu - 2.).abs() < 1e-12),
            "high-friction region did not produce its actual solver contact"
        );
        assert!(
            two_region_snapshot,
            "both collider pairs must appear with their own region material"
        );
        assert!(restitution.iter().any(|e| (*e - 0.3).abs() < 1e-12));
        std::fs::remove_file(fixture.0.path().join("shape.glb")).unwrap();
        let reset = Simulation::new(capture, RunGeneration::INITIAL).unwrap();
        assert_eq!(
            reset.world.bodies[reset.bodies.values().next().unwrap().body]
                .colliders()
                .len(),
            2
        );
        assert!((reset.observation().bodies.values().next().unwrap().mass_kg - 3.).abs() < 2e-6);
        assert!(Prepared::capture(&scene, &AtomicBool::new(false)).is_err());
    }
    #[test]
    fn compound_scene_admission_bounds_total_colliders_before_allocating_a_world() {
        let fixture = Fixture::new();
        let bytes = super::glb_fixture::two_part_glb(|json| {
            json["nodes"] = serde_json::json!(
                (0..64)
                    .map(|i| serde_json::json!({"mesh":0,"translation":[i as f64*0.2,0.,0.]}))
                    .collect::<Vec<_>>()
            );
            json["scenes"][0]["nodes"] = serde_json::json!((0..64).collect::<Vec<_>>());
        });
        std::fs::write(fixture.0.path().join("shape.glb"), bytes).unwrap();
        fixture.put("component.xml","component",230,r#"<solid id="body" geometry="glb" asset="shape.glb" scale="1" up="+Z" forward="+X" collider="compound"/><primary body="body"/>"#);
        let includes = (0..257)
            .map(|i| format!(r#"<include id="part_{i}" ownership="owned" path="component.xml"/>"#))
            .collect::<String>();
        let scene = fixture.put("scene.xml", "scene", 231, &includes);
        let error = Prepared::capture(&scene, &AtomicBool::new(false))
            .err()
            .unwrap();
        assert!(error.contains("16384 collider parts"), "{error}");
    }
}
