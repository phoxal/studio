//! Physical test inputs are admitted by the existing Simulation before its next Step.
use super::{Simulation, occurrence};
use crate::assembly::Address;
use crate::mechanics;
use crate::resources::Origin;
use crate::source::{Placement, Pose};
use phoxal::{
    model::identity::{InstanceId, ObjectId},
    scenario::{MAX_RUNTIME_OCCURRENCES, MAX_STIMULI, ObjectTarget, Stimulus},
};
use rapier3d::prelude::Pose as RigidPose;
use rapier3d::prelude::{ColliderHandle, RigidBodyActivation, RigidBodyHandle, Vector};
use std::collections::BTreeSet;

enum Admitted {
    Force(Option<TimedForce>),
    Placement(Vec<(RigidBodyHandle, RigidPose)>),
    Runtime(occurrence::Mutation),
    Host(Origin),
    Environment {
        gravity: Option<Vector>,
        ground: Option<(ColliderHandle, f64)>,
    },
}

pub(super) struct TimedForce {
    solid: Address,
    point_m: [f64; 3],
    force_n: [f64; 3],
    until_ns: u64,
}

impl Simulation {
    pub(super) fn apply_scenario_force(&mut self, now: u64) {
        let Some(force) = &self.scenario_force else {
            return;
        };
        if force.until_ns <= now {
            self.scenario_force = None;
            return;
        }
        let solid = &self.bodies[&force.solid];
        let pose = solid.pose(&self.world);
        let point = pose * Vector::from_array(force.point_m);
        let vector = pose.rotation * Vector::from_array(force.force_n);
        self.world.bodies[solid.body].add_force_at_point(vector, point, true);
    }

    fn stimulus_address(&self, target: &ObjectTarget) -> Result<Address, String> {
        target
            .validate()
            .map_err(|e| format!("Invalid physical test target: {e:?}"))?;
        let scope = target
            .scope
            .iter()
            .map(|v| InstanceId::new(v.clone()).map_err(|e| e.to_string()))
            .collect::<Result<Vec<_>, _>>()?;
        let occurrence = self
            .prepared
            .root
            .occurrences
            .iter()
            .find(|o| o.path.instances == scope)
            .ok_or("Physical test target occurrence is absent from the capture")?;
        if self.prepared.root.definitions[&occurrence.source]
            .document
            .header()
            .uid
            .as_ref()
            .map(|uid| uid.as_str())
            != Some(target.definition.as_str())
        {
            return Err("Physical test target definition identity is stale".into());
        }
        Ok(Address {
            scope,
            object: ObjectId::new(target.object.clone()).map_err(|e| e.to_string())?,
        })
    }
    /// Validate the complete bounded batch before mutating any physical or execution state.
    pub(crate) fn admit_scenario_stimuli(
        &mut self,
        sequence: u64,
        stimuli: &[Stimulus],
        now: u64,
    ) -> Result<Vec<String>, String> {
        if now != self.tick * self.prepared.environment.step_ns || stimuli.len() > MAX_STIMULI {
            return Err("Physical test admission requires the current captured boundary and a bounded batch".into());
        }
        now.checked_add(self.prepared.environment.step_ns)
            .ok_or("Physical test boundary overflow")?;
        let mut admitted = Vec::new();
        let mut placements = BTreeSet::new();
        let mut force_effect = false;
        let mut hosts = BTreeSet::new();
        let mut environment = false;
        let mut touched = BTreeSet::new();
        let mut live = self.runtime.len();
        let mut bodies = self
            .runtime
            .values()
            .map(|instance| instance.bodies.len())
            .sum::<usize>();
        for (slot, stimulus) in stimuli.iter().enumerate() {
            stimulus
                .validate()
                .map_err(|e| format!("Invalid physical test input: {e:?}"))?;
            admitted.push(match stimulus {
                Stimulus::Runtime(mutation) => {
                    if !touched.insert(mutation.occurrence()) {
                        return Err("A runtime occurrence accepts one mutation per callback".into());
                    }
                    let plan = self.prepare_occurrence(mutation, sequence, slot)?;
                    if let Some(added) = plan.added_bodies() {
                        live += 1;
                        bodies += added;
                    } else if let occurrence::Mutation::Remove(id) = &plan {
                        live -= 1;
                        bodies -= self.runtime[id].bodies.len();
                    }
                    if live > MAX_RUNTIME_OCCURRENCES || bodies > occurrence::MAX_RUNTIME_BODIES {
                        return Err("Scenario exceeds the live runtime occurrence or body budget".into());
                    }
                    Admitted::Runtime(plan)
                }
                Stimulus::Force { target, .. } | Stimulus::ReleaseForce { target } => {
                    if std::mem::replace(&mut force_effect, true) {
                        return Err("One force input is supported per logical boundary".into());
                    }
                    let address = self.stimulus_address(target)?;
                    let solid = self.bodies.get(&address)
                        .filter(|solid| self.world.bodies[solid.body].is_dynamic())
                        .ok_or("Choose a captured movable Solid for the force stimulus")?;
                    if self.scenario_force.as_ref().is_some_and(|force| force.until_ns > now && force.solid != address) {
                        return Err("Release the active force before selecting another Solid".into());
                    }
                    let force = if let Stimulus::Force { point_m, force_n, duration_ns, .. } = stimulus {
                        if !duration_ns.is_multiple_of(self.prepared.environment.step_ns) {
                            return Err("Force duration must contain whole logical Steps".into());
                        }
                        let point = solid.body_from_solid * Vector::from_array(*point_m);
                        let com = self.world.bodies[solid.body].local_center_of_mass();
                        if !(0. ..=1.).contains(&(point - com).length_squared()) {
                            return Err("Force application point exceeds 1 m from the solver body's center of mass".into());
                        }
                        Some(TimedForce {
                            solid: address,
                            point_m: *point_m,
                            force_n: *force_n,
                            until_ns: now.checked_add(*duration_ns).ok_or("Force deadline overflow")?,
                        })
                    } else {
                        None
                    };
                    Admitted::Force(force)
                }
                Stimulus::InitialPlacement {target,position_m,rotation_xyzw} => {
                    if now!=0 || !placements.insert(target.occurrence.clone()) {
                        return Err("Initial placement is available once per world occurrence before the first physical Step".into());
                    }
                    let id = InstanceId::new(target.occurrence.clone()).map_err(|e|e.to_string())?;
                    let scope = vec![id];
                    let resolved = self.prepared.root.occurrences.iter().find(|o|o.path.instances==scope).ok_or("Initial placement requires an independent captured System occurrence")?;
                    if resolved.placement != Placement::Free {
                        return Err("Initial placement supports Free occurrences. Fixed anchors require an authored placement".into());
                    }
                    if self.prepared.root.definitions[&resolved.source].document.header().uid.as_ref().map(|uid|uid.as_str()) != Some(target.definition.as_str()) {
                        return Err("Initial placement definition identity is stale".into());
                    }
                    let from = self.prepared.graph.placements.get(&scope).copied().ok_or("Occurrence has no captured physical placement")?;
                    let delta = mechanics::rigid(Pose {position: *position_m,rotation: *rotation_xyzw}) * mechanics::rigid(from).inverse();
                    let mut seen = std::collections::HashSet::new();
                    let bodies = self.bodies.iter()
                        .filter(|(address, _)| address.scope.starts_with(&scope))
                        .map(|(_, solid)| solid.body)
                        .filter(|handle| seen.insert(*handle))
                        .map(|handle| {
                        let pose = delta * *self.world.bodies[handle].position();
                        if !pose.translation.is_finite() || !pose.rotation.is_finite() {return Err("Initial placement exceeds the qualified numeric range");}
                        Ok((handle,pose))
                    }).collect::<Result<Vec<_>,_>>()?;
                    if bodies.is_empty() {return Err("Choose an occurrence containing captured physical bodies".into());}
                    Admitted::Placement(bodies)
                }
                Stimulus::RetireHost {target} => {
                    let address = self.stimulus_address(target)?;
                    let origin = Origin {scope: address.scope, capability: address.object};
                    if !self.powered.has_scenario_host(&origin) || !hosts.insert(origin.clone()) {
                        return Err("Choose one captured virtual Computing Host with an admitted Driver application".into());
                    }
                    Admitted::Host(origin)
                }
                Stimulus::Environment { gravity_scale, ground_friction } => {
                    if std::mem::replace(&mut environment, true) {
                        return Err("One Environment change is supported per logical boundary".into());
                    }
                    let gravity = gravity_scale.map(|scale| Vector::from_array(self.prepared.environment.gravity) * scale);
                    if gravity.is_some_and(|value| !value.is_finite()) {
                        return Err("Environment gravity exceeds the numeric range".into());
                    }
                    let ground = ground_friction.map(|friction| {
                        self.ground_collider.map(|collider| (collider, friction))
                            .ok_or("Changing ground friction requires a built-in ground")
                    }).transpose()?;
                    Admitted::Environment { gravity, ground }
                }
            });
        }
        let mut details = Vec::new();
        for action in admitted {
            let detail = match action {
                Admitted::Runtime(plan) => self.apply_occurrence(plan),
                Admitted::Force(force) => {
                    let detail = if force.is_some() {
                        "Solid force admitted"
                    } else {
                        "Solid force released"
                    };
                    self.scenario_force = force;
                    detail.into()
                }
                Admitted::Placement(bodies) => {
                    let count = bodies.len();
                    for (handle, pose) in bodies {
                        self.world.bodies[handle].set_position(pose, true);
                    }
                    format!(
                        "Initial rigid placement of {count} bodies; internal Joint frames and zero positions retained"
                    )
                }
                Admitted::Host(origin) => {
                    if self.powered.retire_scenario_host(&origin, now)? {
                        "Virtual Host retired".into()
                    } else {
                        "Virtual Host was already retired".into()
                    }
                }
                Admitted::Environment { gravity, ground } => {
                    if let Some(gravity) = gravity {
                        self.world.gravity = gravity;
                        self.gravity_changed_at_tick = Some(self.tick);
                        let activation = RigidBodyActivation::default();
                        if gravity != Vector::ZERO
                            && gravity.length() * activation.time_until_sleep
                                <= 2.
                                    * activation.normalized_linear_threshold
                                    * self.world.integration_parameters.length_unit
                        {
                            for (_, body) in self.world.bodies.iter_mut() {
                                body.activation_mut().normalized_linear_threshold = -1.;
                            }
                        }
                    }
                    if let Some((collider, friction)) = ground {
                        self.world.colliders[collider].set_friction(friction.sqrt());
                        self.ground_friction_changed_at_tick = Some(self.tick);
                    }
                    self.world.wake_up_all(true);
                    "Environment updated at the next physics boundary".into()
                }
            };
            details.push(detail);
        }
        Ok(details)
    }
}

#[cfg(test)]
mod qualification {
    use super::*;
    use crate::run::Prepared;
    use phoxal::model::identity::RunGeneration;
    use phoxal::{physical::Validity, scenario::WorldObjectTarget};
    use std::sync::atomic::AtomicBool;
    #[test]
    fn environment_change_is_bounded_and_replays_from_captured_values() {
        let folder = crate::scenario::qualification::fixture();
        let prepared =
            Prepared::capture(&folder.path().join("scenario.xml"), &AtomicBool::new(false))
                .unwrap();
        let body = prepared.graph.bodies.keys().next().unwrap().clone();
        let start = prepared.graph.bodies[&body].pose.position[2];
        let mut run = Simulation::new(prepared.clone(), RunGeneration::INITIAL).unwrap();
        let changed = Stimulus::Environment {
            gravity_scale: Some(0.),
            ground_friction: Some(0.35),
        };
        assert!(
            run.admit_scenario_stimuli(2, &[changed.clone(), changed.clone()], 0)
                .is_err()
        );
        assert_eq!(
            run.world.gravity,
            Vector::from_array(prepared.environment.gravity)
        );
        run.admit_scenario_stimuli(2, &[changed], 0).unwrap();
        for _ in 0..100 {
            run.step().unwrap();
        }
        let midway = run.observation();
        assert_eq!(midway.poses[&body].position[2], start);
        assert_eq!(midway.environment.gravity, [0.; 3]);
        assert_eq!(midway.environment.gravity_changed_at_tick, Some(0));
        assert_eq!(midway.environment.ground_friction_changed_at_tick, Some(0));
        assert!((midway.environment.ground_friction.unwrap() - 0.35).abs() < 1e-12);
        run.admit_scenario_stimuli(
            2,
            &[Stimulus::Environment {
                gravity_scale: Some(1.),
                ground_friction: None,
            }],
            midway.time_ns,
        )
        .unwrap();
        for _ in 0..300 {
            run.step().unwrap();
        }
        assert!((run.observation().poses[&body].position[2] - 0.05).abs() < 0.002);
        let reset = Simulation::new(prepared.clone(), RunGeneration::new(2).unwrap()).unwrap();
        let snapshot = reset.observation().environment;
        assert_eq!(snapshot.gravity, prepared.environment.gravity);
        assert_eq!(snapshot.gravity_changed_at_tick, None);
        assert_eq!(snapshot.ground_friction_changed_at_tick, None);
        assert!(
            (snapshot.ground_friction.unwrap() - prepared.ground_material.properties.friction)
                .abs()
                < 1e-12
        );
    }

    fn target(prepared: &Prepared, address: &Address) -> ObjectTarget {
        let occurrence = prepared
            .root
            .occurrences
            .iter()
            .find(|o| o.path.instances == address.scope)
            .unwrap();
        ObjectTarget {
            scope: address.scope.iter().map(|id| id.to_string()).collect(),
            definition: prepared.root.definitions[&occurrence.source]
                .document
                .header()
                .uid
                .as_ref()
                .unwrap()
                .to_string(),
            object: address.object.to_string(),
        }
    }
    #[test]
    fn scenario_force_moves_the_switch_independently_of_contact_power() {
        let example = "examples/robotics/controlled-rover/interventions";
        for powered in [true, false] {
            let folder = tempfile::tempdir().unwrap();
            crate::run::testing::copy_repository_paths(folder.path(), &[example]);
            let example = folder.path().join(example);
            if !powered {
                let component = example.join("button/component.xml");
                let xml = std::fs::read_to_string(&component).unwrap();
                std::fs::write(
                    &component,
                    xml.replace("initial_j=\"10\"", "initial_j=\"0\""),
                )
                .unwrap();
            }
            let prepared = Prepared::capture(
                &example.join("environment.scene.xml"),
                &AtomicBool::new(false),
            )
            .unwrap();
            let address = |name| Address {
                scope: vec![InstanceId::new("button").unwrap()],
                object: ObjectId::new(name).unwrap(),
            };
            let plunger = target(&prepared, &address("plunger"));
            let stimulus = |duration_ns| Stimulus::Force {
                target: plunger.clone(),
                point_m: [0., 0., 0.01],
                force_n: [0., 0., -5.],
                duration_ns,
            };
            let mut simulation = Simulation::new(prepared, RunGeneration::INITIAL).unwrap();
            let before = simulation.observation();
            assert!(
                simulation
                    .admit_scenario_stimuli(1, &[stimulus(1)], 0)
                    .is_err()
            );
            assert!(simulation.scenario_force.is_none());
            simulation
                .admit_scenario_stimuli(2, &[stimulus(200_000_000)], 0)
                .unwrap();
            assert_eq!(simulation.observation().poses, before.poses);
            for _ in 0..50 {
                simulation.step().unwrap();
            }
            let pressed = simulation.observation();
            let contact = address("switch");
            let joint = address("slide");
            assert!(pressed.coordinates[&joint] < -0.005);
            assert_eq!(
                pressed.powered.contacts[&contact].validity,
                if powered {
                    Validity::Fresh
                } else {
                    Validity::Unpowered
                }
            );
            assert_eq!(
                pressed.powered.contacts[&contact].value,
                powered.then_some(1.)
            );
            simulation
                .admit_scenario_stimuli(
                    3,
                    &[Stimulus::ReleaseForce { target: plunger }],
                    pressed.time_ns,
                )
                .unwrap();
            for _ in 0..100 {
                simulation.step().unwrap();
            }
            let released = simulation.observation();
            assert!(simulation.scenario_force.is_none());
            assert!(released.coordinates[&joint] > -0.003);
            assert_eq!(
                released.powered.contacts[&contact].value,
                powered.then_some(0.)
            );
        }
    }

    #[test]
    #[ignore = "requires a provisioned managed build and runtime environment"]
    fn scenario_initial_placement_preserves_joint_frames_and_host_fault_is_session_local() {
        let (_folder, prepared) = crate::run::testing::fixture();
        let scope = vec![InstanceId::new("rover").unwrap()];
        let occurrence = prepared
            .root
            .occurrences
            .iter()
            .find(|o| o.path.instances == scope)
            .unwrap();
        let uid = prepared.root.definitions[&occurrence.source]
            .document
            .header()
            .uid
            .as_ref()
            .unwrap()
            .to_string();
        let from = prepared.graph.placements[&scope];
        let requested = Pose {
            position: [1., 2., 0.08],
            rotation: [
                0.,
                0.,
                std::f64::consts::FRAC_1_SQRT_2,
                std::f64::consts::FRAC_1_SQRT_2,
            ],
        };
        let placement = Stimulus::InitialPlacement {
            target: WorldObjectTarget {
                occurrence: "rover".into(),
                definition: uid,
            },
            position_m: requested.position,
            rotation_xyzw: requested.rotation,
        };
        let origin = prepared.powered.hosts.keys().next().unwrap().clone();
        let host = target(
            &prepared,
            &Address {
                scope: origin.scope.clone(),
                object: origin.capability.clone(),
            },
        );
        let mut stale = host.clone();
        stale.definition = "uid://smsm5z7jnvgjhlm7nw2x32ny6u".into();
        let mut simulation = Simulation::new(prepared.clone(), RunGeneration::INITIAL).unwrap();
        let before = simulation.observation();
        assert!(
            simulation
                .admit_scenario_stimuli(
                    2,
                    &[placement.clone(), Stimulus::RetireHost { target: stale }],
                    0
                )
                .is_err()
        );
        assert_eq!(
            simulation.observation().poses,
            before.poses,
            "invalid mixed input cannot partially move an assembly"
        );
        assert!(
            simulation
                .admit_scenario_stimuli(2, &[placement.clone(), placement.clone()], 0)
                .is_err()
        );
        assert_eq!(simulation.observation().poses, before.poses);
        simulation
            .admit_scenario_stimuli(2, std::slice::from_ref(&placement), 0)
            .unwrap();
        let moved = simulation.observation();
        let delta = mechanics::rigid(requested) * mechanics::rigid(from).inverse();
        assert_eq!(moved.time_ns, 0);
        for (address, pose) in &before.poses {
            let expected = mechanics::source(delta * mechanics::rigid(*pose));
            assert!(
                expected
                    .position
                    .iter()
                    .zip(moved.poses[address].position)
                    .all(|(a, b)| (a - b).abs() < 1e-10)
            );
        }
        for (address, coordinate) in &before.coordinates {
            assert!(
                (moved.coordinates[address] - coordinate).abs() < 1e-10,
                "rigid placement changed Joint zero"
            );
        }
        simulation.step().unwrap();
        let snapshot = simulation.observation();
        assert!(snapshot.powered.host_faults.is_empty());
        assert!(
            simulation
                .admit_scenario_stimuli(2, &[placement], snapshot.time_ns)
                .is_err()
        );
        assert_eq!(simulation.observation().poses, snapshot.poses);
        simulation
            .admit_scenario_stimuli(
                2,
                &[Stimulus::RetireHost { target: host }],
                snapshot.time_ns,
            )
            .unwrap();
        assert!(
            simulation
                .observation()
                .powered
                .host_faults
                .contains_key(&origin)
        );
        for _ in 0..10 {
            simulation.step().unwrap();
        }
        assert!(
            simulation
                .observation()
                .powered
                .host_faults
                .contains_key(&origin)
        );
        assert!(simulation.observation().time_ns > snapshot.time_ns);
        let mut fresh = Simulation::new(prepared, RunGeneration::INITIAL).unwrap();
        fresh.step().unwrap();
        assert!(fresh.observation().powered.host_faults.is_empty());
        assert_ne!(fresh.identity, simulation.identity);
    }
}
