use super::physics::SolidBinding;
use super::{
    Address, ColliderHandle, PhysicsWorld, Simulation, Vector, apply_joint_impulse, joint_motion,
};
use crate::{
    assembly::Graph,
    mechanics::{SolidMaterials, TriangleRegions},
    source::{JointKind, ResolvedMaterial},
};
use phoxal::model::identity::ObjectId;
use std::collections::{BTreeMap, BTreeSet, HashMap, btree_map::Entry};

const MAX_MARKS: usize = 128;
// A one-micrometre tolerance absorbs floating-point noise at the solved boundary.
const TOUCH_TOLERANCE_M: f64 = 1e-6;

pub(super) fn touching(pair: &rapier3d::prelude::ContactPair) -> bool {
    pair.has_any_active_contact()
        && pair.solver_manifolds().iter().any(|manifold| {
            manifold.data.num_active_contacts() > 0
                && manifold
                    .find_deepest_contact()
                    .is_some_and(|point| point.dist <= TOUCH_TOLERANCE_M)
        })
}

#[derive(Clone)]
pub struct Surface {
    pub body: Option<Address>,
    pub part: usize,
    pub region: Option<String>,
    pub material: ResolvedMaterial,
}

impl Surface {
    fn identity(&self) -> (&Option<Address>, usize, &Option<String>) {
        (&self.body, self.part, &self.region)
    }

    pub(super) fn ground(material: &ResolvedMaterial) -> Self {
        Self {
            body: None,
            part: 0,
            region: None,
            material: material.clone(),
        }
    }

    pub(super) fn solid(
        body: Address,
        part: usize,
        region: Option<String>,
        material: ResolvedMaterial,
    ) -> Self {
        Self {
            body: Some(body),
            part,
            region,
            material,
        }
    }
}

#[derive(Clone)]
pub struct ContactPairReading {
    pub sides: [Surface; 2],
    pub representative_point: [f64; 3],
    pub representative_normal: [f64; 3],
    pub normal_impulse_ns: f64,
    pub touching: bool,
    pub separation_m: f64,
    pub friction: f64,
    pub restitution: f64,
}

#[derive(Clone)]
pub struct ContactSnapshot {
    pub pairs: Vec<ContactPairReading>,
    pub truncated: bool,
    pub ended_at_ns: u64,
    pub interval_ns: u64,
}

struct MeshSurfaces {
    triangles: TriangleRegions,
    regions: BTreeMap<String, Surface>,
}

#[derive(Default)]
pub(super) struct Surfaces {
    colliders: HashMap<ColliderHandle, Surface>,
    meshes: HashMap<ColliderHandle, MeshSurfaces>,
    excluded: BTreeMap<Address, BTreeSet<Address>>,
    paired: BTreeMap<Address, BTreeSet<Address>>,
}

impl Surfaces {
    pub(super) fn body(&self, handle: ColliderHandle) -> Option<&Address> {
        self.colliders.get(&handle)?.body.as_ref()
    }
    pub(super) fn insert(&mut self, handle: ColliderHandle, surface: Surface) {
        self.colliders.insert(handle, surface);
    }

    pub(super) fn remove(&mut self, handle: ColliderHandle) {
        self.colliders.remove(&handle);
        self.meshes.remove(&handle);
    }

    pub(super) fn exclude_pair(&mut self, first: &Address, second: &Address) {
        Self::register_pair(&mut self.excluded, first, second);
    }

    pub(super) fn excludes_pair(&self, first: ColliderHandle, second: ColliderHandle) -> bool {
        self.has_pair(&self.excluded, first, second)
    }

    pub(super) fn register_sensor_pairs(
        &mut self,
        graph: &Graph,
        bodies: &BTreeMap<Address, SolidBinding>,
    ) -> Result<(), String> {
        for scope in graph.placements.keys() {
            let Some(component) = graph.assembly(scope) else {
                continue;
            };
            for sensor in &component.contact_sensors {
                let Some(against) = &sensor.against else {
                    continue;
                };
                let address = |object: &ObjectId| Address {
                    scope: scope.clone(),
                    object: object.clone(),
                };
                let first = address(&sensor.body);
                let second = address(against);
                let (Some(first_binding), Some(second_binding)) =
                    (bodies.get(&first), bodies.get(&second))
                else {
                    return Err(format!(
                        "{}: Contact sensor needs two collision bodies",
                        address(&sensor.id)
                    ));
                };
                if first_binding.body == second_binding.body {
                    return Err(format!(
                        "{}: Contact sensor Solids {first} and {second} are part of the same rigid body",
                        address(&sensor.id)
                    ));
                }
                Self::register_pair(&mut self.paired, &first, &second);
            }
        }
        Ok(())
    }

    pub(super) fn paired(&self, first: ColliderHandle, second: ColliderHandle) -> bool {
        self.has_pair(&self.paired, first, second)
    }

    fn register_pair(
        pairs: &mut BTreeMap<Address, BTreeSet<Address>>,
        first: &Address,
        second: &Address,
    ) {
        pairs
            .entry(first.clone())
            .or_default()
            .insert(second.clone());
        pairs
            .entry(second.clone())
            .or_default()
            .insert(first.clone());
    }

    fn has_pair(
        &self,
        pairs: &BTreeMap<Address, BTreeSet<Address>>,
        first: ColliderHandle,
        second: ColliderHandle,
    ) -> bool {
        if pairs.is_empty() {
            return false;
        }
        self.body(first)
            .and_then(|solid| pairs.get(solid))
            .is_some_and(|neighbors| {
                self.body(second)
                    .is_some_and(|solid| neighbors.contains(solid))
            })
    }

    pub(super) fn remove_solid(&mut self, solid: &Address) {
        for neighbor in self.excluded.remove(solid).into_iter().flatten() {
            if let Entry::Occupied(mut excluded) = self.excluded.entry(neighbor) {
                excluded.get_mut().remove(solid);
                if excluded.get().is_empty() {
                    excluded.remove();
                }
            }
        }
    }

    pub(super) fn insert_mesh(
        &mut self,
        handle: ColliderHandle,
        triangles: TriangleRegions,
        materials: &SolidMaterials,
    ) {
        let base = &self.colliders[&handle];
        let regions = materials
            .regions
            .iter()
            .map(|(name, material)| {
                let mut surface = base.clone();
                surface.region = Some(name.clone());
                surface.material = material.clone();
                (name.clone(), surface)
            })
            .collect();
        self.meshes
            .insert(handle, MeshSurfaces { triangles, regions });
    }

    pub(super) fn for_subshape(&self, handle: ColliderHandle, subshape: u32) -> Option<&Surface> {
        self.meshes
            .get(&handle)
            .and_then(|mesh| mesh.regions.get(mesh.triangles.name(subshape)?))
            .or_else(|| self.colliders.get(&handle))
    }

    pub(super) fn snapshot(
        &self,
        world: &PhysicsWorld,
        ended_at_ns: u64,
        interval_ns: u64,
        focus: Option<&Address>,
    ) -> ContactSnapshot {
        let mut readings: BTreeMap<_, (f64, ContactPairReading)> = BTreeMap::new();
        let mut truncated = false;
        for pair in world
            .contact_pairs()
            .filter(|pair| pair.has_any_active_contact())
        {
            for manifold in pair
                .solver_manifolds()
                .iter()
                .filter(|m| m.data.num_active_contacts() > 0)
            {
                let (Some(a), Some(b), Some(point)) = (
                    self.for_subshape(pair.collider1, manifold.subshape1),
                    self.for_subshape(pair.collider2, manifold.subshape2),
                    manifold.find_deepest_contact(),
                ) else {
                    continue;
                };
                let swap = a.identity() > b.identity();
                let sides = if swap { [b, a] } else { [a, b] };
                let focused = focus.is_some_and(|address| {
                    sides.iter().any(|side| side.body.as_ref() == Some(address))
                });
                let key = (!focused, sides.map(Surface::identity));
                let impulse = manifold
                    .points
                    .iter()
                    .map(|point| point.data.impulse)
                    .sum::<f64>();
                let mut summed = impulse;
                if let Some((depth, reading)) = readings.get_mut(&key) {
                    reading.normal_impulse_ns += impulse;
                    if point.dist >= *depth {
                        continue;
                    }
                    summed = reading.normal_impulse_ns;
                } else if readings.len() == MAX_MARKS {
                    truncated = true;
                    if readings
                        .last_key_value()
                        .is_some_and(|(last, _)| key >= *last)
                    {
                        continue;
                    }
                    readings.pop_last();
                }
                let first = &world.colliders[pair.collider1];
                let second = &world.colliders[pair.collider2];
                let position = ((*first.position() * point.local_p1)
                    + (*second.position() * point.local_p2))
                    * 0.5;
                let normal = if swap {
                    -manifold.data.normal
                } else {
                    manifold.data.normal
                };
                readings.insert(
                    key,
                    (
                        point.dist,
                        ContactPairReading {
                            sides: sides.map(Clone::clone),
                            representative_point: position.to_array(),
                            representative_normal: normal.to_array(),
                            normal_impulse_ns: summed,
                            touching: point.dist <= TOUCH_TOLERANCE_M,
                            separation_m: point.dist.max(0.),
                            friction: manifold.data.friction,
                            restitution: manifold.data.restitution,
                        },
                    ),
                );
            }
        }
        ContactSnapshot {
            pairs: readings.into_values().map(|(_, reading)| reading).collect(),
            truncated,
            ended_at_ns,
            interval_ns,
        }
    }
}

impl Simulation {
    /// A contact-dependent resisting moment, using the preceding completed solver load.
    pub(super) fn apply_rolling_resistance(&mut self) -> Result<(), String> {
        let arm = |handle| {
            self.contact_surfaces
                .body(handle)
                .and_then(|address| self.body_model(address))
                .map_or(0., |body| body.solid.rolling_resistance_m)
        };
        let contacts: Vec<_> = self
            .world
            .contact_pairs()
            .filter_map(|pair| {
                if !pair.has_any_active_contact() {
                    return None;
                }
                let arm = arm(pair.collider1) + arm(pair.collider2);
                if arm == 0. {
                    return None;
                }
                let a = self.world.colliders[pair.collider1].parent()?;
                let b = self.world.colliders[pair.collider2].parent()?;
                let (manifold, _) = pair.find_deepest_contact()?;
                Some((
                    [a, b],
                    manifold.data.normal,
                    arm * pair.total_impulse_magnitude(),
                ))
            })
            .collect();
        for ([a, b], normal, cap) in contacts {
            let relative = self.world.bodies[b].angvel() - self.world.bodies[a].angvel();
            let rolling = relative - normal * relative.dot(normal);
            let Some(axis) = rolling.try_normalize() else {
                continue;
            };
            let (speed, inverse_response) = joint_motion(
                &self.world.bodies[a],
                &self.world.bodies[b],
                JointKind::Rotational,
                [Vector::ZERO; 2],
                axis,
            );
            if inverse_response > 0. && speed > 1e-6 && cap > 0. {
                let impulse = -(speed / inverse_response).min(cap);
                apply_joint_impulse(
                    &mut self.world,
                    [a, b],
                    JointKind::Rotational,
                    [Vector::ZERO; 2],
                    axis,
                    impulse,
                )?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod snapshot_qualification {
    use super::*;
    use phoxal::model::identity::ObjectId;
    use rapier3d::prelude::{ColliderBuilder, RigidBodyBuilder};

    #[test]
    fn bounded_snapshot_stably_prioritizes_the_selected_body() {
        let mut world = PhysicsWorld::new();
        world.gravity = Vector::new(0., 0., -9.81);
        let mut surfaces = Surfaces::default();
        let material = ResolvedMaterial::default();
        let (_, ground) = world.insert(
            RigidBodyBuilder::fixed().translation(Vector::new(0., 0., -0.5)),
            ColliderBuilder::cuboid(512., 1., 0.5),
        );
        surfaces.insert(ground, Surface::ground(&material));
        let addresses: Vec<_> = (0..MAX_MARKS + 4)
            .map(|index| Address {
                scope: Vec::new(),
                object: ObjectId::new(format!("body_{index:03}")).unwrap(),
            })
            .collect();
        for (index, address) in addresses.iter().enumerate().rev() {
            let (_, handle) = world.insert(
                RigidBodyBuilder::dynamic().translation(Vector::new(index as f64 * 2., 0., 0.09)),
                ColliderBuilder::cuboid(0.1, 0.1, 0.1),
            );
            surfaces.insert(
                handle,
                Surface::solid(address.clone(), 0, None, material.clone()),
            );
        }
        world.step();
        let sampled = |focus| surfaces.snapshot(&world, 1_000_000, 1_000_000, focus);
        let default = sampled(None);
        let last = addresses.last().unwrap();
        let focused = sampled(Some(last));
        assert!(default.truncated && focused.truncated);
        assert_eq!(default.pairs.len(), MAX_MARKS);
        assert_eq!(focused.pairs.len(), MAX_MARKS);
        assert!(
            default
                .pairs
                .iter()
                .all(|pair| pair.sides[1].body.as_ref() != Some(last))
        );
        assert_eq!(focused.pairs[0].sides[1].body.as_ref(), Some(last));
        assert_eq!(focused.pairs[1].sides[1].body.as_ref(), Some(&addresses[0]));
        assert_eq!(default.pairs[0].sides[1].body.as_ref(), Some(&addresses[0]));
    }
}
