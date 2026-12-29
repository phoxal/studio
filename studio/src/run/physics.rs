//! Physical lowering shared by capture and continued Run construction.
use crate::assembly::{Address, Body, Constraint};
use crate::mechanics::{self, CollisionPart};
use crate::source::JointKind;
use rapier3d::prelude::*;
use std::collections::{BTreeMap, BTreeSet};

use super::contacts;

const COMPOUND_SOLVER_ITERATIONS: usize = 8;

pub(super) struct SolidBinding {
    pub(super) body: RigidBodyHandle,
    pub(super) body_from_solid: Pose,
    pub(super) colliders: Vec<ColliderHandle>,
    pub(super) mass: MassProperties,
}

impl SolidBinding {
    pub(super) fn pose(&self, world: &PhysicsWorld) -> Pose {
        *world.bodies[self.body].position() * self.body_from_solid
    }

    pub(super) fn velocity(&self, world: &PhysicsWorld) -> Vector {
        world.bodies[self.body].velocity_at_point(self.pose(world) * self.mass.local_com)
    }
}

#[derive(Clone)]
pub(super) struct RigidSolid {
    builder: RigidBodyBuilder,
    mass: MassProperties,
    parts: Vec<CollisionPart>,
    contact_group: u128,
}

impl RigidSolid {
    pub(super) fn at(&self, pose: Pose, contact_group: u128, can_sleep: bool) -> Self {
        Self {
            builder: self.builder.clone().pose(pose).can_sleep(can_sleep),
            mass: self.mass,
            parts: self.parts.clone(),
            contact_group,
        }
    }

    pub(super) fn prepare(
        body: &Body,
        asset: Option<&crate::imported::Asset>,
        contact_group: u128,
        can_sleep: bool,
        fixed: bool,
    ) -> Result<Self, String> {
        let (parts, _) = mechanics::collision_parts(&body.solid, asset)?;
        let (mass, _) = mechanics::mass(&body.solid, &body.materials, asset)?;
        if !mass.mass().is_finite()
            || mass.mass() <= 0.
            || !mass.local_com.is_finite()
            || !mass.principal_inertia().is_finite()
            || mass.principal_inertia().min_element() <= 0.
        {
            return Err(format!(
                "{}: mass or inertia cannot be represented by the qualified solver",
                body.address
            ));
        }
        let builder = if fixed {
            RigidBodyBuilder::fixed()
        } else {
            RigidBodyBuilder::dynamic()
        };
        let builder = builder
            .pose(mechanics::rigid(body.pose))
            .additional_mass_properties(mass)
            .linear_damping(body.solid.linear_damping)
            .angular_damping(body.solid.angular_damping)
            .can_sleep(can_sleep)
            .ccd_enabled(!fixed);
        Ok(Self {
            builder,
            mass,
            parts,
            contact_group,
        })
    }

    pub(super) fn insert(
        self,
        body: &Body,
        world: &mut PhysicsWorld,
        contact_surfaces: &mut contacts::Surfaces,
    ) -> SolidBinding {
        let handle = world.insert_body(self.builder.build());
        let binding = self.attach(body, world, contact_surfaces, handle, Pose::IDENTITY);
        // Rapier defers the additional mass update until stepping unless requested.
        // Tick-zero and Reset observations must expose the captured physical properties.
        world.bodies[handle].recompute_mass_properties_from_colliders(&world.colliders);
        binding
    }

    pub(super) fn attach(
        self,
        body: &Body,
        world: &mut PhysicsWorld,
        contact_surfaces: &mut contacts::Surfaces,
        handle: RigidBodyHandle,
        body_from_solid: Pose,
    ) -> SolidBinding {
        let mut colliders = Vec::with_capacity(self.parts.len());
        for (index, part) in self.parts.into_iter().enumerate() {
            let surface_material = body.materials.for_region(part.region.as_deref());
            let material = surface_material.properties;
            let collider = ColliderBuilder::new(part.shape)
                .position(body_from_solid * part.pose)
                .user_data(self.contact_group)
                .density(0.)
                .friction(material.friction.sqrt())
                .friction_combine_rule(CoefficientCombineRule::Multiply)
                .restitution(material.restitution)
                .restitution_combine_rule(CoefficientCombineRule::Max);
            let mut hooks = ActiveHooks::empty();
            hooks.set(ActiveHooks::FILTER_CONTACT_PAIRS, self.contact_group != 0);
            hooks.set(
                ActiveHooks::MODIFY_SOLVER_CONTACTS,
                part.triangle_regions.is_some(),
            );
            let collider = collider.active_hooks(hooks);
            let collider = world.insert_collider(collider, Some(handle));
            colliders.push(collider);
            contact_surfaces.insert(
                collider,
                contacts::Surface::solid(
                    body.address.clone(),
                    index,
                    part.region,
                    surface_material.clone(),
                ),
            );
            if let Some(triangles) = part.triangle_regions {
                // Rapier's clustered manifolds drop triangle IDs. Keep the underlying
                // manifolds when a captured terrain material depends on those IDs.
                world.integration_parameters.contact_clustering = false;
                contact_surfaces.insert_mesh(collider, triangles, &body.materials);
            }
        }
        SolidBinding {
            body: handle,
            body_from_solid,
            colliders,
            mass: self.mass,
        }
    }
}

/// Insert mechanical groups in their captured configuration, before any constraints or forces.
pub(super) fn insert_solids<'a>(
    world: &mut PhysicsWorld,
    surfaces: &mut contacts::Surfaces,
    solids: impl IntoIterator<Item = (&'a Body, RigidSolid)>,
    constraints: &[Constraint],
    fixed_supports: &BTreeSet<&Address>,
) -> BTreeMap<Address, SolidBinding> {
    let mut solids: BTreeMap<_, _> = solids
        .into_iter()
        .map(|(body, solid)| (&body.address, (body, solid)))
        .collect();
    let mut bindings = BTreeMap::new();
    for members in rigid_groups(&solids, constraints) {
        let root = &solids[members[0]].1.builder;
        let root_pose = root.position;
        let inverse = root_pose.inverse();
        let offsets: Vec<_> = members
            .iter()
            .map(|address| inverse * solids[*address].1.builder.position)
            .collect();
        let mass: MassProperties = members
            .iter()
            .zip(&offsets)
            .map(|(address, offset)| solids[*address].1.mass.transform_by(offset))
            .sum();
        if !mass.mass().is_finite()
            || mass.mass() <= 0.
            || !mass.local_com.is_finite()
            || !mass.principal_inertia().is_finite()
            || mass.principal_inertia().min_element() <= 0.
        {
            continue;
        }
        let fixed = members
            .iter()
            .any(|address| fixed_supports.contains(address));
        let builder = if fixed {
            RigidBodyBuilder::fixed()
        } else {
            // Converge the coupled supports and moving Joints within this island.
            // Other islands continue to use the Scene's base solver budget.
            let additional = COMPOUND_SOLVER_ITERATIONS
                .saturating_sub(world.integration_parameters.num_solver_iterations);
            RigidBodyBuilder::dynamic()
                .ccd_enabled(true)
                .additional_solver_iterations(additional)
        };
        let builder = builder
            .pose(root_pose)
            .additional_mass_properties(mass)
            .linear_damping(root.linear_damping)
            .angular_damping(root.angular_damping)
            .can_sleep(
                members
                    .iter()
                    .all(|address| solids[*address].1.builder.can_sleep),
            );
        let handle = world.insert_body(builder);
        for (address, offset) in members.into_iter().zip(offsets) {
            let (body, solid) = solids.remove(address).expect("one rigid group per Solid");
            bindings.insert(
                address.clone(),
                solid.attach(body, world, surfaces, handle, offset),
            );
        }
        world.bodies[handle].recompute_mass_properties_from_colliders(&world.colliders);
    }
    for (address, (body, solid)) in solids {
        bindings.insert(address.clone(), solid.insert(body, world, surfaces));
    }
    bindings
}

fn rigid_groups<'a>(
    solids: &BTreeMap<&'a Address, (&Body, RigidSolid)>,
    constraints: &'a [Constraint],
) -> Vec<Vec<&'a Address>> {
    let can_merge = |constraint: &Constraint| {
        if !is_rigid(constraint) || constraint.collide {
            return false;
        }
        let a = &solids[&constraint.a].1.builder;
        let b = &solids[&constraint.b].1.builder;
        let first = a.position * mechanics::rigid(constraint.frame_a);
        let second = b.position * mechanics::rigid(constraint.frame_b);
        a.linear_damping == b.linear_damping
            && a.angular_damping == b.angular_damping
            && first.translation.distance_squared(second.translation) <= 1e-16
            && first.rotation.dot(second.rotation).abs() >= 1. - 1e-12
    };
    let mut neighbors = BTreeMap::<&Address, Vec<&Address>>::new();
    let mut separate_constraints = Vec::new();
    for constraint in constraints {
        if !can_merge(constraint) {
            separate_constraints.push(constraint);
            continue;
        }
        neighbors
            .entry(&constraint.a)
            .or_default()
            .push(&constraint.b);
        neighbors
            .entry(&constraint.b)
            .or_default()
            .push(&constraint.a);
    }
    let mut membership = BTreeMap::<&Address, usize>::new();
    let mut groups = Vec::new();
    for &address in neighbors.keys() {
        if membership.contains_key(address) {
            continue;
        }
        let group = groups.len();
        let mut members = Vec::new();
        let mut pending = vec![address];
        while let Some(member) = pending.pop() {
            if membership.insert(member, group).is_none() {
                members.push(member);
                pending.extend(neighbors[member].iter().copied());
            }
        }
        members.sort_unstable();
        groups.push(members);
    }
    let mut blocked = BTreeSet::new();
    // A second path through a loop must not merge an edge that requires separate bodies.
    for constraint in separate_constraints {
        if let Some(group) = membership.get(&constraint.a)
            && membership.get(&constraint.b) == Some(group)
        {
            blocked.insert(*group);
        }
    }
    groups
        .into_iter()
        .enumerate()
        .filter_map(|(group, members)| (!blocked.contains(&group)).then_some(members))
        .collect()
}

pub(super) fn is_rigid(constraint: &Constraint) -> bool {
    constraint
        .joint
        .as_ref()
        .is_none_or(|joint| joint.kind == JointKind::Fixed)
}

pub(super) fn insert_joint(
    world: &mut PhysicsWorld,
    surfaces: &mut contacts::Surfaces,
    c: &Constraint,
    bodies: &BTreeMap<Address, SolidBinding>,
) {
    let (mask, axis) = match c.joint.as_ref().map(|j| j.kind).unwrap_or(JointKind::Fixed) {
        JointKind::Fixed => (JointAxesMask::LOCKED_FIXED_AXES, None),
        JointKind::Rotational => (JointAxesMask::LOCKED_REVOLUTE_AXES, Some(JointAxis::AngX)),
        JointKind::Linear => (JointAxesMask::LOCKED_PRISMATIC_AXES, Some(JointAxis::LinX)),
    };
    let alignment = c
        .joint
        .as_ref()
        .filter(|j| j.kind != JointKind::Fixed)
        .map(|j| {
            rapier3d::prelude::Pose::from_parts(
                Vector::ZERO,
                Rotation::from_rotation_arc(Vector::X, Vector::from_array(j.axis)),
            )
        })
        .unwrap_or(rapier3d::prelude::Pose::IDENTITY);
    let first = &bodies[&c.a];
    let second = &bodies[&c.b];
    if first.body == second.body {
        debug_assert!(is_rigid(c) && !c.collide);
        return;
    }
    let filter_solid_pair = !c.collide
        && [first, second]
            .iter()
            .any(|solid| solid.colliders.len() < world.bodies[solid.body].colliders().len());
    if filter_solid_pair {
        // Rapier's Joint flag affects every collider on both solver bodies.
        // The authored exclusion belongs only to the connected Solids.
        surfaces.exclude_pair(&c.a, &c.b);
        for &handle in first.colliders.iter().chain(&second.colliders) {
            let collider = &mut world.colliders[handle];
            collider.set_active_hooks(collider.active_hooks() | ActiveHooks::FILTER_CONTACT_PAIRS);
        }
    }
    let mut joint = GenericJointBuilder::new(mask)
        .local_frame1(first.body_from_solid * mechanics::rigid(c.frame_a) * alignment)
        .local_frame2(second.body_from_solid * mechanics::rigid(c.frame_b) * alignment)
        .contacts_enabled(c.collide || filter_solid_pair);
    if let Some(axis) = axis
        && let Some(limits) = c.joint.as_ref().and_then(|j| j.limits)
    {
        joint = joint.limits(axis, limits);
    }
    world.insert_impulse_joint(first.body, second.body, joint);
}

pub(super) fn gravity_permits_sleep(world: &PhysicsWorld) -> bool {
    let activation = RigidBodyActivation::default();
    // Rapier's displacement gate permits twice its linear threshold. In weak gravity,
    // free fall can stay below that gate for the entire sleep grace period.
    // Keep those bodies awake instead of allowing unsupported sleep in mid-air.
    world.gravity == Vector::ZERO
        || world.gravity.length() * activation.time_until_sleep
            > 2. * activation.normalized_linear_threshold * world.integration_parameters.length_unit
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::run::{Prepared, Simulation};
    use phoxal::model::identity::RunGeneration;
    use std::sync::atomic::AtomicBool;
    #[test]
    fn a_ball_falls_through_the_opening_and_rests_on_the_moving_trays_floor() {
        use crate::source::{Geometry, Pose};
        use phoxal_geometry::prototype::{Mesh, Operation};
        let cancel = AtomicBool::new(false);
        let blank = Mesh::primitive(&Geometry::Box([0.12, 0.10, 0.08])).unwrap();
        let cutter = Mesh::primitive(&Geometry::Box([0.10, 0.08, 0.08]))
            .unwrap()
            .transformed(Pose {
                position: [0., 0., 0.01],
                ..Default::default()
            })
            .unwrap();
        let tray = blank
            .combine(&cutter, Operation::Cut, &cancel)
            .unwrap()
            .asset(&cancel)
            .unwrap();
        let directory = tempfile::tempdir().unwrap();
        let scene = directory.path().join("scene.xml");
        std::fs::write(directory.path().join("tray.glb"), &tray.source).unwrap();
        std::fs::write(directory.path().join("component.xml"),r#"<component schema="1" uid="uid://2bvtoaklbfeoxh2jjscvw5vh5u" version="0.1.0" name="Drop">
  <solid id="tray" geometry="glb" asset="tray.glb" collider="surface"/>
  <primary body="tray"/>
</component>"#).unwrap();
        std::fs::create_dir(directory.path().join("ball")).unwrap();
        std::fs::write(directory.path().join("ball/component.xml"),r#"<component schema="1" uid="uid://dz36rb2klrbkvnhjssztsxxdpm" version="0.1.0" name="Ball">
  <solid id="ball" geometry="sphere" radius="0.012"/>
  <primary body="ball"/>
</component>"#).unwrap();
        std::fs::write(
            &scene,
            r#"<scene schema="1" uid="uid://rgqgdf42xbcpnmt7rowexdrlbm" version="0.1.0" name="Tray">
  <environment ground="true" step_ns="1000000"/>
  <include id="drop" path="component.xml" ownership="owned" position="0 0 0.05"/>
  <include id="payload" path="ball/component.xml" ownership="owned" position="0 0 0.15"/>
</scene>"#,
        )
        .unwrap();
        let capture = Prepared::capture(&scene, &cancel).unwrap();
        let [tray, ball] = ["tray", "ball"].map(|id| {
            capture
                .graph
                .bodies
                .keys()
                .find(|b| b.object.as_str() == id)
                .unwrap()
                .clone()
        });
        assert!(!capture.fixed_solids.contains(&tray));
        let mut run = Simulation::new(capture, RunGeneration::INITIAL).unwrap();
        for _ in 0..1000 {
            run.step().unwrap();
        }
        let state = run.observation();
        let z = |address| state.poses[address].position[2];
        assert!((z(&tray) - 0.04).abs() < 0.001, "{}", z(&tray));
        assert!((z(&ball) - 0.022).abs() < 0.001, "{}", z(&ball));
        assert!(run.bodies_touch(&ball, &tray));
    }

    #[test]
    fn a_joint_excludes_contacts_only_between_its_authored_solids() {
        let directory = tempfile::tempdir().unwrap();
        let scene = directory.path().join("scene.xml");
        std::fs::write(
            directory.path().join("component.xml"),
            r#"<component schema="1" uid="uid://2bvtoaklbfeoxh2jjscvw5vh5u" version="0.1.0" name="Guarded hinge">
  <solid id="housing" geometry="box" size="0.2 0.2 0.2"/>
  <solid id="guard" geometry="box" size="0.16 0.16 0.16" position="0.22 0 0"/>
  <solid id="rotor" geometry="sphere" radius="0.07" position="0.14 0 0"/>
  <joint id="bolt" kind="fixed" a="housing" b="guard" frame_a="0.22 0 0" collide="false"/>
  <joint id="axle" kind="rotational" a="housing" b="rotor" frame_a="0.14 0 0" axis="0 0 1" collide="false"/>
  <primary body="housing"/>
</component>"#,
        )
        .unwrap();
        std::fs::write(
            &scene,
            r#"<scene schema="1" uid="uid://rgqgdf42xbcpnmt7rowexdrlbm" version="0.1.0" name="Guard contact">
  <environment gravity="0 0 0" ground="false" step_ns="2000000"/>
  <include id="hinge" path="component.xml" ownership="owned" placement="fixed"><anchor endpoint="primary"/></include>
</scene>"#,
        )
        .unwrap();
        let capture = Prepared::capture(&scene, &AtomicBool::new(false)).unwrap();
        let address = |id| {
            capture
                .graph
                .bodies
                .keys()
                .find(|body| body.object.as_str() == id)
                .unwrap()
                .clone()
        };
        let [housing, guard, rotor] = ["housing", "guard", "rotor"].map(address);
        assert!(capture.fixed_solids.contains(&housing));
        assert!(capture.fixed_solids.contains(&guard));
        assert!(!capture.fixed_solids.contains(&rotor));
        let mut compound = Simulation::new(capture, RunGeneration::INITIAL).unwrap();
        assert_eq!(compound.solver_body_count(), 2);
        compound.step().unwrap();
        assert!(compound.bodies_touch(&guard, &rotor));
        assert!(!compound.bodies_touch(&housing, &rotor));
    }

    #[test]
    fn compound_solids_keep_contact_identity_and_parallel_axis_mass() {
        let directory = tempfile::tempdir().unwrap();
        let component = directory.path().join("component.xml");
        let scene = directory.path().join("scene.xml");
        std::fs::write(
            &component,
            r#"<component schema="1" uid="uid://2bvtoaklbfeoxh2jjscvw5vh5u" version="0.1.0" name="Stack">
  <solid id="base" geometry="box" size="0.2 0.2 0.2" mass="2" center="0 0 0" inertia="0.04 0.04 0.04 0 0 0"/>
  <solid id="payload" geometry="box" size="0.1 0.1 0.1" position="0 0 0.28" mass="3" center="0 0 0" inertia="0.01 0.01 0.01 0 0 0"/>
  <joint id="mount" kind="fixed" a="base" b="payload" frame_a="0 0 0.14" frame_b="0 0 -0.14" collide="false"/>
  <primary body="base"/>
</component>"#,
        )
        .unwrap();
        std::fs::write(
            &scene,
            r#"<scene schema="1" uid="uid://rgqgdf42xbcpnmt7rowexdrlbm" version="0.1.0" name="Contact">
  <environment ground="true" step_ns="2000000"/>
  <include id="stack" path="component.xml" ownership="owned" position="0 0 0.095"/>
</scene>"#,
        )
        .unwrap();
        let captured = Prepared::capture(&scene, &AtomicBool::new(false)).unwrap();
        let mut run = Simulation::new(captured, RunGeneration::INITIAL).unwrap();
        assert_eq!(run.solver_body_count(), 1);
        assert_eq!(run.world.impulse_joints.len(), 0);
        let mut names = run.bodies.keys();
        let base = names.next().unwrap().clone();
        let payload = names.next().unwrap().clone();
        let before = run.observation();
        for (address, height, mass) in [(&base, 0.095, 2.), (&payload, 0.375, 3.)] {
            assert_eq!(before.poses[address].rotation, [0., 0., 0., 1.]);
            assert_eq!(before.poses[address].position[..2], [0., 0.]);
            assert!((before.poses[address].position[2] - height).abs() < 1e-12);
            assert_eq!(before.bodies[address].mass_kg, mass);
        }
        let body = &run.world.bodies[run.bodies[&base].body];
        assert!((body.mass() - 5.).abs() < 1e-12);
        assert!((body.local_center_of_mass().z - 0.168).abs() < 1e-12);
        let inertia = body
            .mass_properties()
            .local_mprops
            .reconstruct_inertia_matrix();
        assert!((inertia.x_axis.x - 0.14408).abs() < 1e-12);
        assert!((inertia.z_axis.z - 0.05).abs() < 1e-12);

        for _ in 0..60 {
            run.step().unwrap();
        }
        let observed = run.observation();
        assert!(observed.bodies[&base].contacts > 0);
        assert_eq!(observed.bodies[&payload].contacts, 0);
        let displacement = Vector::from_array(observed.poses[&payload].position)
            - Vector::from_array(observed.poses[&base].position);
        assert!((displacement.length() - 0.28).abs() < 1e-12);
        assert!((observed.poses[&base].position[2] - 0.1).abs() < 0.005);
    }
}
