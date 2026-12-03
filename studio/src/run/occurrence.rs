//! Passive Component occurrence admission inside the Run's existing physics world.
use std::collections::{BTreeMap, BTreeSet, HashSet};

use phoxal::model::identity::{DefinitionUid, InstanceId};
use phoxal::scenario::{RuntimeMutation, RuntimeObservation, RuntimeOccurrence, RuntimePose};
use rapier3d::prelude::{Pose as RigidPose, RigidBodyHandle, Vector};

use crate::{
    assembly::{Address, Body, Constraint, Graph, MountFrames},
    assets, mechanics,
    resolution::ResolvedRoot,
    source::{Collider, Definition, Pose},
};

use super::{RuntimeBody, Simulation, physics};

const MAX_BODIES_PER_OCCURRENCE: usize = 64;
pub(super) const MAX_RUNTIME_BODIES: usize = 256;

#[derive(Clone)]
pub(super) struct Template {
    definition: DefinitionUid,
    pub(super) graph: Graph,
    pub(super) asset_bindings: BTreeMap<Address, assets::Key>,
    solids: BTreeMap<Address, physics::RigidSolid>,
    self_collision_groups: Vec<Vec<InstanceId>>,
}

pub(super) fn capture_templates(
    root: &ResolvedRoot,
    assets: &assets::Prepared,
    mount_frames: &MountFrames,
) -> Result<BTreeMap<InstanceId, Template>, String> {
    root.spawn_templates
        .iter()
        .map(|(id, occurrences)| {
            let mut self_collision_groups = Vec::new();
            for occurrence in occurrences {
                let Definition::Assembly(system) =
                    root.definitions[&occurrence.source].document.definition()
                else {
                    unreachable!("spawn template resolution requires a passive Component");
                };
                if system.self_collision == crate::source::SelfCollision::Off {
                    self_collision_groups.push(occurrence.path.instances.clone());
                }
            }
            let mut graph =
                Graph::build_occurrences_with_mount_frames(root, occurrences, mount_frames);
            graph
                .require_valid()
                .map_err(|error| format!("Spawn template {id}: {error}"))?;
            graph.primary(std::slice::from_ref(id))?;
            if graph.bodies.len() > MAX_BODIES_PER_OCCURRENCE {
                return Err(format!(
                    "Spawn template {id} supports at most {MAX_BODIES_PER_OCCURRENCE} bodies."
                ));
            }
            if graph
                .bodies
                .values()
                .any(|body| body.solid.collider == Collider::StaticMesh)
            {
                return Err(format!(
                    "Spawn template {id} needs colliders that support moving bodies."
                ));
            }
            let asset_bindings: BTreeMap<_, _> = graph
                .bodies
                .values()
                .filter_map(|body| {
                    Some((
                        body.address.clone(),
                        assets::key(&body.source, &body.solid.geometry)?,
                    ))
                })
                .collect();
            let solids = graph
                .bodies
                .values()
                .map(|body| {
                    let asset = asset_bindings
                        .get(&body.address)
                        .and_then(|key| assets.get(key));
                    let solid = physics::RigidSolid::prepare(
                        body,
                        asset.map(AsRef::as_ref),
                        0,
                        true,
                        false,
                    )
                    .map_err(|error| format!("Spawn template {id}: {error}"))?;
                    Ok((body.address.clone(), solid))
                })
                .collect::<Result<_, String>>()?;
            graph.constraints.sort_by(|a, b| a.address.cmp(&b.address));
            Ok((
                id.clone(),
                Template {
                    definition: occurrences[0].definition.clone(),
                    graph,
                    asset_bindings,
                    solids,
                    self_collision_groups,
                },
            ))
        })
        .collect()
}

pub(super) struct Instance {
    template: InstanceId,
    primary: Address,
    primary_from_origin: RigidPose,
    pub(super) number: u64,
    pub(super) bodies: Vec<Address>,
    pub(super) constraints: Vec<Constraint>,
}

pub(super) enum Mutation {
    Insert {
        occurrence: RuntimeOccurrence,
        instance: Instance,
        solids: Vec<(Address, Body, physics::RigidSolid)>,
    },
    Move {
        bodies: Vec<(RigidBodyHandle, RigidPose)>,
        solid_count: usize,
        rotation: rapier3d::prelude::Rotation,
        number: u64,
    },
    Remove(RuntimeOccurrence),
}

impl Mutation {
    pub(super) fn added_bodies(&self) -> Option<usize> {
        match self {
            Self::Insert { solids, .. } => Some(solids.len()),
            _ => None,
        }
    }
}

fn rigid(pose: RuntimePose) -> RigidPose {
    mechanics::rigid(Pose {
        position: pose.position_m,
        rotation: pose.rotation_xyzw,
    })
}

fn remap(address: &Address, root: &InstanceId) -> Address {
    let mut address = address.clone();
    address.scope[0] = root.clone();
    address
}

impl Simulation {
    pub(super) fn has_completed_physics_for(&self, body: &Address) -> bool {
        let inserted_at = self
            .runtime_bodies
            .get(body)
            .map_or(0, |runtime| runtime.inserted_at_tick);
        self.tick > inserted_at
    }

    pub(super) fn body_model(&self, address: &Address) -> Option<&Body> {
        if let Some(runtime) = self.runtime_bodies.get(address) {
            self.prepared.spawned_body(runtime)
        } else {
            self.prepared.graph.bodies.get(address)
        }
    }

    pub(super) fn live_asset_bindings(&self) -> impl Iterator<Item = (&Address, &assets::Key)> {
        self.prepared
            .asset_bindings
            .iter()
            .chain(self.runtime_bodies.iter().filter_map(|(address, runtime)| {
                let captured = &runtime.captured;
                let template = &self.prepared.spawn_templates[captured.scope.first()?];
                Some((address, template.asset_bindings.get(captured)?))
            }))
    }

    fn require_runtime(&self, occurrence: &RuntimeOccurrence) -> Result<&Instance, String> {
        if occurrence.session != self.identity.run.as_str() {
            return Err("Runtime occurrence belongs to a different Run".into());
        }
        self.runtime
            .get(occurrence)
            .ok_or_else(|| "Runtime occurrence is unavailable in this Run".into())
    }

    fn runtime_origin(&self, instance: &Instance) -> RigidPose {
        self.bodies[&instance.primary].pose(&self.world) * instance.primary_from_origin.inverse()
    }

    pub(crate) fn runtime_observations(&self) -> Vec<RuntimeObservation> {
        self.runtime
            .iter()
            .map(|(occurrence, instance)| {
                let pose = mechanics::source(self.runtime_origin(instance));
                RuntimeObservation {
                    occurrence: occurrence.clone(),
                    pose: RuntimePose {
                        position_m: pose.position,
                        rotation_xyzw: pose.rotation,
                    },
                }
            })
            .collect()
    }

    pub(super) fn prepare_occurrence(
        &self,
        mutation: &RuntimeMutation,
        sequence: u64,
        slot: usize,
    ) -> Result<Mutation, String> {
        let occurrence = mutation.occurrence();
        match mutation {
            RuntimeMutation::Spawn { template, pose, .. } => {
                let id = InstanceId::new(template.id.as_str()).map_err(|e| e.to_string())?;
                self.prepared
                    .spawn_templates
                    .get(&id)
                    .filter(|captured| captured.definition.as_str() == template.definition)
                    .ok_or(
                        "Spawn requires an admitted Scenario template with the expected identity",
                    )?;
                self.build_occurrence(occurrence, sequence, slot, &id, None, *pose)
            }
            RuntimeMutation::Clone { source, pose, .. } => {
                let source = self.require_runtime(source)?;
                self.build_occurrence(
                    occurrence,
                    sequence,
                    slot,
                    &source.template,
                    Some(source),
                    *pose,
                )
            }
            RuntimeMutation::SetPose { pose, .. } => {
                let instance = self.require_runtime(occurrence)?;
                let delta = rigid(*pose) * self.runtime_origin(instance).inverse();
                let mut seen = HashSet::new();
                let bodies = instance
                    .bodies
                    .iter()
                    .map(|address| self.bodies[address].body)
                    .filter(|handle| seen.insert(*handle))
                    .map(|handle| {
                        let pose = delta * *self.world.bodies[handle].position();
                        if !pose.translation.is_finite() || !pose.rotation.is_finite() {
                            return Err("Placement exceeds the solver's numeric range".into());
                        }
                        Ok((handle, pose))
                    })
                    .collect::<Result<Vec<_>, String>>()?;
                Ok(Mutation::Move {
                    bodies,
                    solid_count: instance.bodies.len(),
                    rotation: delta.rotation,
                    number: instance.number,
                })
            }
            RuntimeMutation::Remove { .. } => {
                self.require_runtime(occurrence)?;
                Ok(Mutation::Remove(occurrence.clone()))
            }
        }
    }

    fn build_occurrence(
        &self,
        occurrence: &RuntimeOccurrence,
        sequence: u64,
        slot: usize,
        template_id: &InstanceId,
        clone: Option<&Instance>,
        pose: RuntimePose,
    ) -> Result<Mutation, String> {
        if occurrence.session != self.identity.run.as_str()
            || occurrence.sequence != sequence
            || usize::from(occurrence.slot) != slot
            || self.runtime.contains_key(occurrence)
        {
            return Err("Runtime occurrence identity does not match the current callback".into());
        }
        let scope = std::slice::from_ref(template_id);
        let name = InstanceId::new(format!("runtime_{sequence:x}_{slot:x}"))
            .expect("bounded runtime instance ID");
        if self
            .prepared
            .graph
            .placements
            .contains_key(std::slice::from_ref(&name))
        {
            return Err("Runtime occurrence collides with a captured instance identity".into());
        }
        let template = &self.prepared.spawn_templates[template_id];
        let graph = &template.graph;
        let origin = mechanics::rigid(graph.placements[scope]);
        let primary = graph.primary(scope)?.body;
        let primary_from_origin = origin.inverse() * mechanics::rigid(graph.bodies[&primary].pose);
        let original_origin = clone.map_or(origin, |instance| self.runtime_origin(instance));
        let delta = rigid(pose) * original_origin.inverse();
        let can_sleep = physics::gravity_permits_sleep(&self.world);
        let mut solids = Vec::new();
        let mut runtime_bodies = Vec::new();
        for original_body in graph.bodies.values() {
            let mut body = original_body.clone();
            body.address = remap(&body.address, &name);
            let body_pose = clone.map_or_else(
                || mechanics::rigid(original_body.pose),
                |instance| {
                    let source_address = remap(&original_body.address, &instance.primary.scope[0]);
                    self.bodies[&source_address].pose(&self.world)
                },
            );
            let pose = delta * body_pose;
            if !pose.translation.is_finite() || !pose.rotation.is_finite() {
                return Err("Placement exceeds the solver's numeric range".into());
            }
            let group = template
                .self_collision_groups
                .iter()
                .position(|group| original_body.address.scope.starts_with(group))
                .map_or(0, |index| {
                    (1_u128 << 127)
                        | (u128::from(sequence) << 32)
                        | ((slot as u128) << 16)
                        | (index as u128 + 1)
                });
            let solid = template.solids[&original_body.address].at(pose, group, can_sleep);
            runtime_bodies.push(body.address.clone());
            solids.push((original_body.address.clone(), body, solid));
        }
        let constraints = graph
            .constraints
            .iter()
            .map(|constraint| Constraint {
                address: remap(&constraint.address, &name),
                a: remap(&constraint.a, &name),
                b: remap(&constraint.b, &name),
                ..constraint.clone()
            })
            .collect();
        Ok(Mutation::Insert {
            occurrence: occurrence.clone(),
            instance: Instance {
                template: template_id.clone(),
                primary: remap(&primary, &name),
                primary_from_origin,
                number: 0,
                bodies: runtime_bodies,
                constraints,
            },
            solids,
        })
    }

    pub(super) fn apply_occurrence(&mut self, mutation: Mutation) -> String {
        match mutation {
            Mutation::Insert {
                occurrence,
                mut instance,
                solids,
            } => {
                let count = solids.len();
                self.runtime_occurrence_count += 1;
                instance.number = self.runtime_occurrence_count;
                let (definitions, builders): (Vec<_>, Vec<_>) = solids
                    .into_iter()
                    .map(|(captured, body, solid)| ((captured, body), solid))
                    .unzip();
                let bindings = physics::insert_solids(
                    &mut self.world,
                    &mut self.contact_surfaces,
                    definitions.iter().map(|(_, body)| body).zip(builders),
                    &instance.constraints,
                    &BTreeSet::new(),
                );
                for (captured, body) in definitions {
                    self.runtime_bodies.insert(
                        body.address,
                        RuntimeBody {
                            captured,
                            occurrence_number: instance.number,
                            inserted_at_tick: self.tick,
                        },
                    );
                }
                self.bodies.extend(bindings);
                for constraint in &instance.constraints {
                    physics::insert_joint(
                        &mut self.world,
                        &mut self.contact_surfaces,
                        constraint,
                        &self.bodies,
                    );
                }
                let detail = effect(instance.number, "Inserted", count);
                self.runtime.insert(occurrence, instance);
                detail
            }
            Mutation::Move {
                bodies,
                solid_count,
                rotation,
                number,
            } => {
                for (handle, pose) in bodies {
                    let body = &mut self.world.bodies[handle];
                    let linear: Vector = rotation * body.linvel();
                    let angular: Vector = rotation * body.angvel();
                    body.set_position(pose, true);
                    body.set_linvel(linear, true);
                    body.set_angvel(angular, true);
                }
                effect(number, "Repositioned", solid_count)
            }
            Mutation::Remove(occurrence) => {
                let instance = self
                    .runtime
                    .remove(&occurrence)
                    .expect("admitted runtime occurrence");
                let count = instance.bodies.len();
                let scope = &instance.primary.scope[..1];
                self.actuation
                    .retain(|address, _| !address.scope.starts_with(scope));
                self.brakes
                    .retain(|address, _| !address.scope.starts_with(scope));
                self.imu_velocities
                    .retain(|address, _| !address.scope.starts_with(scope));
                self.charging
                    .retain(|address, _| !address.scope.starts_with(scope));
                if self
                    .grab
                    .as_ref()
                    .is_some_and(|grab| grab.body.scope.starts_with(scope))
                {
                    self.grab = None;
                }
                let mut removed = HashSet::new();
                for address in &instance.bodies {
                    self.runtime_bodies.remove(address);
                    self.contact_surfaces.remove_solid(address);
                    let binding = self.bodies.remove(address).expect("admitted runtime solid");
                    for collider in binding.colliders {
                        self.contact_surfaces.remove(collider);
                    }
                    if removed.insert(binding.body) {
                        self.world.remove_body(binding.body);
                    }
                    if self.contact_focus.as_ref() == Some(address) {
                        self.contact_focus = None;
                    }
                }
                effect(instance.number, "Removed", count)
            }
        }
    }
}

fn effect(number: u64, action: &str, count: usize) -> String {
    let solids = if count == 1 { "body" } else { "bodies" };
    format!("Copy {number} · {action} {count} {solids}")
}

#[cfg(test)]
mod qualification {
    use super::*;
    use crate::run::Prepared;
    use phoxal::{
        model::identity::RunGeneration,
        scenario::{SpawnTemplateTarget, Stimulus},
    };
    use std::{fs, sync::atomic::AtomicBool};

    #[test]
    fn spawn_templates_reject_systems_and_powered_components() {
        let folder = tempfile::tempdir().unwrap();
        let scene = folder.path().join("scene.xml");
        fs::write(
            &scene,
            r#"<scene schema="1" uid="uid://2bvtoaklbfeoxh2jjscvw5vh5u" name="Spawn admission">
            </scene>"#,
        )
        .unwrap();
        fs::write(
            folder.path().join("system.xml"),
            r#"<system schema="1" uid="uid://5xznrh2synb5jnc4vguhojdpha" name="Reference"/>"#,
        )
        .unwrap();
        let scenario = folder.path().join("spawn.scenario.xml");
        fs::write(
            &scenario,
            r#"<scenario schema="1" uid="uid://fhe6sy7wbngxnvqthpp4qyo44y" name="Spawn admission">
              <template path="scene.xml" uid="uid://2bvtoaklbfeoxh2jjscvw5vh5u"/>
              <include id="reference" ownership="owned" path="system.xml" uid="uid://5xznrh2synb5jnc4vguhojdpha"/>
              <spawn_template id="copy" path="target.xml" uid="uid://ptmczbw5ozdy7himg47zyy6ya4"/>
            </scenario>"#,
        )
        .unwrap();
        let target = folder.path().join("target.xml");
        fs::write(
            &target,
            r#"<system schema="1" uid="uid://ptmczbw5ozdy7himg47zyy6ya4" name="System"/>"#,
        )
        .unwrap();
        let resolve = || crate::resolution::resolve(&scenario).unwrap();
        let system_error = resolve().require_valid().unwrap_err();
        assert!(system_error.contains("place Systems in the Scene before execution"));

        fs::write(
            &target,
            r#"<component schema="1" uid="uid://ptmczbw5ozdy7himg47zyy6ya4" name="Pack">
              <solid id="case" geometry="box" size="0.1 0.1 0.1"/>
              <primary body="case"/>
              <battery id="supply" body="case" voltage="5" max_w="10" capacity_j="100" initial_j="100"/>
            </component>"#,
        )
        .unwrap();
        let component_error = resolve().require_valid().unwrap_err();
        assert!(component_error.contains("all Components must be passive"));
    }

    #[test]
    fn passive_assembly_mutations_preserve_joints_and_reset_their_authority() {
        let directory = tempfile::tempdir().unwrap();
        let scene = directory.path().join("scene.xml");
        let scenario = directory.path().join("scenario.xml");
        fs::write(
            &scene,
            r#"<scene schema="1" uid="uid://2bvtoaklbfeoxh2jjscvw5vh5u" name="Carriages">
              <environment gravity="0 0 0" ground="false" step_ns="2000000"/>
            </scene>"#,
        )
        .unwrap();
        fs::write(
            directory.path().join("reference.xml"),
            r#"<system schema="1" uid="uid://5xznrh2synb5jnc4vguhojdpha" name="Reference unit">
              <include id="base" ownership="owned" path="reference-base.xml"/>
              <primary child="base"/>
            </system>"#,
        )
        .unwrap();
        fs::write(
            directory.path().join("reference-base.xml"),
            r#"<component schema="1" uid="uid://rgqgdf42xbcpnmt7rowexdrlbm" name="Reference base">
              <solid id="base" geometry="box" size="0.12 0.12 0.02"/>
              <primary body="base"/>
            </component>"#,
        )
        .unwrap();
        fs::write(
            &scenario,
            r#"<scenario schema="1" uid="uid://fhe6sy7wbngxnvqthpp4qyo44y" name="Carriage copies">
              <template path="scene.xml" uid="uid://2bvtoaklbfeoxh2jjscvw5vh5u"/>
              <include id="reference" ownership="owned" path="reference.xml" uid="uid://5xznrh2synb5jnc4vguhojdpha" placement="free"/>
              <spawn_template id="carriage" path="carriage.xml" uid="uid://ptmczbw5ozdy7himg47zyy6ya4"/>
            </scenario>"#,
        )
        .unwrap();
        fs::write(
            directory.path().join("carriage.xml"),
            r#"<component schema="1" uid="uid://ptmczbw5ozdy7himg47zyy6ya4" name="Carriage">
              <solid id="base" geometry="box" size="0.12 0.12 0.02"/>
              <solid id="slider" geometry="box" size="0.05 0.05 0.02"/>
              <solid id="cover" geometry="box" size="0.05 0.05 0.02" position="0 0 0.03"/>
              <primary body="base"/>
              <joint id="slide" kind="linear" a="base" b="slider" axis="1 0 0" initial="0.15" min="0" max="0.2" collide="false">
                <mechanics rest="0.04" stiffness="14" damping="0.42" max_effort="3" stop_margin="0.01" stop_stiffness="100"/>
              </joint>
              <joint id="cover_mount" kind="fixed" a="base" b="cover" frame_a="0 0 0.03" collide="false"/>
            </component>"#,
        )
        .unwrap();
        let prepared = Prepared::capture(&scenario, &AtomicBool::new(false)).unwrap();
        let mut run = Simulation::new(prepared.clone(), RunGeneration::INITIAL).unwrap();
        assert_eq!(prepared.graph.bodies.len(), 1);
        assert_eq!(run.world.bodies.len(), 1);
        let occurrence = RuntimeOccurrence {
            session: run.identity.run.to_string(),
            sequence: 2,
            slot: 0,
        };
        let spawn = Stimulus::Runtime(RuntimeMutation::Spawn {
            template: SpawnTemplateTarget {
                id: "carriage".into(),
                definition: "uid://ptmczbw5ozdy7himg47zyy6ya4".into(),
            },
            occurrence: occurrence.clone(),
            pose: RuntimePose {
                position_m: [1., 0., 0.],
                rotation_xyzw: [0., 0., 0., 1.],
            },
        });
        let forged = Stimulus::Runtime(RuntimeMutation::Remove {
            occurrence: RuntimeOccurrence {
                slot: 1,
                ..occurrence.clone()
            },
        });
        assert!(
            run.admit_scenario_stimuli(2, &[spawn.clone(), forged], 0)
                .is_err()
        );
        assert!(run.runtime.is_empty());
        assert_eq!(run.world.bodies.len(), 1);
        assert!(run.world.impulse_joints.is_empty());
        let mut foreign_template = spawn.clone();
        let Stimulus::Runtime(RuntimeMutation::Spawn { template, .. }) = &mut foreign_template
        else {
            unreachable!();
        };
        template.definition = "uid://2bvtoaklbfeoxh2jjscvw5vh5u".into();
        assert!(
            run.admit_scenario_stimuli(2, &[foreign_template], 0)
                .unwrap_err()
                .contains("expected identity")
        );
        run.admit_scenario_stimuli(2, &[spawn], 0).unwrap();
        assert_eq!(run.world.bodies.len(), 3);
        assert_eq!(run.world.colliders.len(), 4);
        assert_eq!(run.world.impulse_joints.len(), 1);

        let slide = |instance: &Instance| {
            instance
                .constraints
                .iter()
                .find(|c| c.address.object.as_str() == "slide")
                .unwrap()
                .address
                .clone()
        };
        let joint = slide(&run.runtime[&occurrence]);
        let initial = run.coordinates()[&joint];
        for _ in 0..100 {
            run.step().unwrap();
        }
        let articulated = run.coordinates()[&joint];
        assert!((articulated - 0.04).abs() < (initial - 0.04).abs());
        let copy = RuntimeOccurrence {
            sequence: 102,
            ..occurrence.clone()
        };
        let clone = Stimulus::Runtime(RuntimeMutation::Clone {
            source: occurrence.clone(),
            occurrence: copy.clone(),
            pose: RuntimePose {
                position_m: [2., 0., 0.],
                rotation_xyzw: [0., 0., 1., 0.],
            },
        });
        let now = run.observation().time_ns;
        run.admit_scenario_stimuli(102, &[clone], now).unwrap();
        let joint_copy = slide(&run.runtime[&copy]);
        assert!((run.coordinates()[&joint_copy] - articulated).abs() < 1e-12);
        assert_eq!(run.world.bodies.len(), 5);
        assert_eq!(run.world.colliders.len(), 7);
        assert_eq!(run.world.impulse_joints.len(), 2);
        let copy_bodies = &run.runtime[&copy].bodies;
        let handle = |name| {
            let address = copy_bodies
                .iter()
                .find(|body| body.object.as_str() == name)
                .unwrap();
            run.bodies[address].body
        };
        assert_eq!(handle("base"), handle("cover"));
        assert_ne!(handle("base"), handle("slider"));
        for body in &run.runtime[&copy].bodies {
            assert_eq!(
                run.world.bodies[run.bodies[body].body].linvel(),
                Vector::ZERO
            );
        }

        let remove = Stimulus::Runtime(RuntimeMutation::Remove { occurrence });
        run.admit_scenario_stimuli(103, std::slice::from_ref(&remove), now)
            .unwrap();
        assert!(run.admit_scenario_stimuli(103, &[remove], now).is_err());
        assert_eq!(run.world.bodies.len(), 3);
        assert_eq!(run.world.colliders.len(), 4);
        assert_eq!(run.world.impulse_joints.len(), 1);
        assert_eq!(run.runtime_observations()[0].occurrence, copy);
        assert!(
            run.observation()
                .runtime_bodies
                .values()
                .all(|body| body.occurrence_number == 2)
        );

        let reset = Simulation::reset(prepared.clone(), &run.identity, Default::default()).unwrap();
        assert_eq!(reset.identity.run, run.identity.run);
        assert_eq!(reset.identity.generation.get(), 2);
        assert!(reset.runtime_observations().is_empty());
        assert_eq!(reset.world.bodies.len(), 1);
        assert_eq!(reset.world.colliders.len(), 1);
        assert!(reset.world.impulse_joints.is_empty());

        let mut next_run = Simulation::new(prepared, RunGeneration::INITIAL).unwrap();
        let remove_copy = Stimulus::Runtime(RuntimeMutation::Remove { occurrence: copy });
        assert!(
            next_run
                .admit_scenario_stimuli(2, &[remove_copy], 0)
                .unwrap_err()
                .contains("different Run")
        );

        let template = directory.path().join("carriage.xml");
        let authored = fs::read_to_string(&template).unwrap().replace(
            "</component>",
            r#"<battery id="pack" body="base" voltage="5" max_w="10" capacity_j="100" initial_j="100"/></component>"#,
        );
        fs::write(template, authored).unwrap();
        let rejected = Prepared::capture(&scenario, &AtomicBool::new(false))
            .err()
            .unwrap();
        assert!(
            rejected.contains("all Components must be passive"),
            "{rejected}"
        );
    }
}
