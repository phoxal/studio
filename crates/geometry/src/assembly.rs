//! Mechanical lowering from the single resolved source closure. UI and Runs share these addresses.
use crate::mechanics::{compose, relative};
use phoxal::model::identity::{InstanceId, MAX_INSTANCE_DEPTH, ObjectId, SourceDigest};
use phoxal_tooling::{
    resolution::{Occurrence, ResolvedMount, ResolvedRoot},
    source::{
        AnchorTarget, Definition, Endpoint, Geometry, Joint, JointKind, MountPlacement, Pose,
        Primary, Solid,
    },
};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    str::FromStr,
};
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Address {
    pub scope: Vec<InstanceId>,
    pub object: ObjectId,
}
impl std::fmt::Display for Address {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for child in &self.scope {
            write!(f, "{child}/")?;
        }
        write!(f, "{}", self.object)
    }
}
impl FromStr for Address {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let mut parts = value.split('/');
        let object = ObjectId::new(parts.next_back().unwrap_or_default())
            .map_err(|error| format!("Invalid object ID: {error}"))?;
        if parts.clone().count() > MAX_INSTANCE_DEPTH {
            return Err(format!(
                "An address allows at most {MAX_INSTANCE_DEPTH} occurrences."
            ));
        }
        let scope = parts
            .map(InstanceId::new)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| format!("Invalid occurrence in address: {error}"))?;
        Ok(Self { scope, object })
    }
}
#[derive(Clone)]
pub struct Body {
    pub address: Address,
    pub source: PathBuf,
    pub solid: Solid,
    pub materials: crate::mechanics::SolidMaterials,
    pub pose: Pose,
}
impl Body {
    pub fn surface_color(&self) -> [f64; 4] {
        let material = (!matches!(self.solid.geometry, Geometry::Imported { .. }))
            .then_some(&self.materials.primary);
        self.solid.visual.surface_color(material)
    }
}
#[derive(Clone)]
pub struct Constraint {
    pub address: Address,
    pub a: Address,
    pub b: Address,
    pub frame_a: Pose,
    pub frame_b: Pose,
    pub joint: Option<Joint>,
    pub collide: bool,
    pub geometry: [Option<[u8; 32]>; 2],
}
#[derive(Clone)]
pub struct Interface {
    pub body: Address,
    pub frame: Pose,
}

/// Exact linked Mount frames admitted for their leaf Component source revisions.
#[derive(Clone, Default)]
pub struct MountFrames {
    frames: BTreeMap<(SourceDigest, ObjectId), Result<Pose, String>>,
}

impl MountFrames {
    pub fn record(&mut self, revision: SourceDigest, id: ObjectId, pose: Result<Pose, String>) {
        self.frames.insert((revision, id), pose);
    }

    pub fn pose(&self, mount: &ResolvedMount) -> Result<Pose, String> {
        let rotation = match &mount.placement {
            MountPlacement::Local(pose) => return Ok(*pose),
            MountPlacement::StockFace { rotation, .. } => rotation,
        };
        let pose = self
            .frames
            .get(&(mount.revision, mount.id.clone()))
            .cloned()
            .ok_or("Exact CAD face evidence is unavailable for this Mount revision.")??;
        if !pose.position.into_iter().all(f64::is_finite) || &pose.rotation != rotation {
            return Err("The captured CAD Mount pose does not match its authored frame.".into());
        }
        Ok(pose)
    }
}

#[derive(Clone)]
pub struct Graph {
    pub bodies: BTreeMap<Address, Body>,
    pub constraints: Vec<Constraint>,
    pub issues: Vec<String>,
    pub placements: BTreeMap<Vec<InstanceId>, Pose>,
    pub disconnected: BTreeSet<Address>,
    disconnected_assemblies: BTreeSet<Vec<InstanceId>>,
    pub names: BTreeMap<Address, String>,
    scope_names: BTreeMap<Vec<InstanceId>, String>,
    sources: BTreeMap<Vec<InstanceId>, Definition>,
    mounts: BTreeMap<Address, Result<Interface, String>>,
}
impl Graph {
    pub fn build(root: &ResolvedRoot) -> Self {
        Self::build_occurrences(root, &root.occurrences)
    }

    pub fn build_occurrences(root: &ResolvedRoot, occurrences: &[Occurrence]) -> Self {
        Self::build_occurrences_with_mount_frames(root, occurrences, &MountFrames::default())
    }

    pub fn build_with_mount_frames(root: &ResolvedRoot, frames: &MountFrames) -> Self {
        Self::build_occurrences_with_mount_frames(root, &root.occurrences, frames)
    }

    pub fn build_occurrences_with_mount_frames(
        root: &ResolvedRoot,
        occurrences: &[Occurrence],
        frames: &MountFrames,
    ) -> Self {
        Self::build_placed(root, occurrences, true, frames)
    }

    /// CAD exchange can represent parts before the assembly has physical connections.
    pub fn build_for_exchange(root: &ResolvedRoot) -> Self {
        Self::build_for_exchange_with_mount_frames(root, &MountFrames::default())
    }

    pub fn build_for_exchange_with_mount_frames(root: &ResolvedRoot, frames: &MountFrames) -> Self {
        Self::build_placed(root, &root.occurrences, false, frames)
    }

    fn build_placed(
        root: &ResolvedRoot,
        occurrences: &[Occurrence],
        require_connected: bool,
        frames: &MountFrames,
    ) -> Self {
        let mut graph = Self {
            bodies: BTreeMap::new(),
            constraints: Vec::new(),
            issues: Vec::new(),
            placements: BTreeMap::new(),
            disconnected: BTreeSet::new(),
            disconnected_assemblies: BTreeSet::new(),
            names: BTreeMap::new(),
            scope_names: BTreeMap::new(),
            sources: BTreeMap::new(),
            mounts: BTreeMap::new(),
        };
        let mut mounts = None;
        for occurrence in occurrences {
            let scope = &occurrence.path.instances;
            let doc = &root.definitions[&occurrence.source].document;
            let name = root.occurrence_name(occurrence);
            let qualified = if scope.len() > 1 {
                format!("{} / {name}", graph.scope_names[&scope[..scope.len() - 1]])
            } else if scope.is_empty() {
                String::new()
            } else {
                name.to_owned()
            };
            graph.scope_names.insert(scope.clone(), qualified.clone());
            let parent = scope
                .split_last()
                .and_then(|(_, parent)| graph.placements.get(parent))
                .copied()
                .unwrap_or_default();
            let pose = compose(parent, occurrence.pose);
            graph.placements.insert(scope.clone(), pose);
            let mut def = root.definitions[&occurrence.source]
                .document
                .definition()
                .clone();
            if let Definition::Assembly(c) = &mut def {
                for exposed in &c.parameters {
                    if let Some(value) = occurrence.parameters.get(&exposed.name)
                        && let Some(j) = c.joints.iter_mut().find(|j| j.id == exposed.joint)
                    {
                        j.initial = *value;
                    }
                }
            }
            if let Definition::Assembly(c) = &def {
                // Retain the published interfaces even before an Attachment uses them.
                for id in c
                    .mounts
                    .iter()
                    .map(|mount| &mount.id)
                    .chain(c.mount_exports.iter().map(|export| &export.id))
                {
                    let lookup = mounts.get_or_insert_with(|| root.mounts(occurrences));
                    let address = Address {
                        scope: scope.clone(),
                        object: id.clone(),
                    };
                    let interface = lookup.resolve(scope, id).and_then(|mount| {
                        let frame = frames
                            .pose(&mount)
                            .map_err(|issue| format!("Mount {address}: {issue}"))?;
                        Ok(Interface {
                            body: Address {
                                scope: mount.scope,
                                object: mount.body,
                            },
                            frame,
                        })
                    });
                    graph.mounts.insert(address, interface);
                }
                for s in &c.solids {
                    let address = Address {
                        scope: scope.clone(),
                        object: s.id.clone(),
                    };
                    let local = doc.object_name(&s.id);
                    graph.names.insert(
                        address.clone(),
                        if qualified.is_empty() {
                            local
                        } else {
                            format!("{qualified} / {local}")
                        },
                    );
                    let materials =
                        match crate::mechanics::SolidMaterials::capture(s, doc.materials()) {
                            Ok(materials) => materials,
                            Err(error) => {
                                graph.issues.push(format!("{address}: {error}"));
                                continue;
                            }
                        };
                    graph.bodies.insert(
                        address.clone(),
                        Body {
                            address,
                            source: occurrence.source.clone(),
                            solid: s.clone(),
                            materials,
                            pose: compose(pose, s.pose),
                        },
                    );
                }
            }
            graph.sources.insert(scope.clone(), def);
        }
        let definitions = graph.sources.clone();
        let mut pairs = BTreeSet::new();
        for (scope, def) in &definitions {
            if let Definition::Assembly(c) = def {
                for j in &c.joints {
                    if let (Some(a), Some(b)) = (
                        c.solids.iter().find(|s| s.id == j.a),
                        c.solids.iter().find(|s| s.id == j.b),
                    ) && !coincident(compose(a.pose, j.frame_a), compose(b.pose, j.frame_b))
                    {
                        graph.issues.push(format!(
                            "{}: zero-reference frames disagree with authored Solid poses",
                            j.id
                        ));
                    }
                    graph.constraints.push(Constraint {
                        address: Address {
                            scope: scope.clone(),
                            object: j.id.clone(),
                        },
                        a: Address {
                            scope: scope.clone(),
                            object: j.a.clone(),
                        },
                        b: Address {
                            scope: scope.clone(),
                            object: j.b.clone(),
                        },
                        frame_a: j.frame_a,
                        frame_b: j.frame_b,
                        joint: Some(j.clone()),
                        collide: j.collide,
                        geometry: [None; 2],
                    });
                }
            }
            if let Some(integration) = def.integration() {
                for attachment in &integration.attachments {
                    let result: Result<Constraint, String> = (|| {
                        let a = graph.endpoint(scope, &attachment.a)?;
                        let b = graph.endpoint(scope, &attachment.b)?;
                        if a.body == b.body {
                            return Err("attachment endpoints resolve to the same body".into());
                        }
                        let pair = if a.body < b.body {
                            (a.body.clone(), b.body.clone())
                        } else {
                            (b.body.clone(), a.body.clone())
                        };
                        if !pairs.insert(pair) {
                            return Err("duplicate attachment constrains the same body pair".into());
                        }
                        Ok(Constraint {
                            address: Address {
                                scope: scope.clone(),
                                object: attachment.id.clone(),
                            },
                            a: a.body,
                            b: b.body,
                            frame_a: compose(a.frame, attachment.frame_a),
                            frame_b: compose(b.frame, attachment.frame_b),
                            joint: None,
                            collide: attachment.collide,
                            geometry: [attachment.geometry_a, attachment.geometry_b],
                        })
                    })();
                    match result {
                        Ok(c) => graph.constraints.push(c),
                        Err(e) => graph.issues.push(format!("{}: {e}", attachment.id)),
                    }
                }
            }
        }
        graph.initial_configuration();
        for (scope, def) in &definitions {
            if !matches!(def, Definition::Assembly(_)) {
                continue;
            }
            let groups = graph.assembly_groups(scope);
            if groups.len() > 1 {
                graph.disconnected_assemblies.insert(scope.clone());
                let supporting = graph
                    .primary(scope)
                    .ok()
                    .map(|i| i.body)
                    .or_else(|| groups[0].first().cloned());
                for group in &groups {
                    if !supporting.as_ref().is_some_and(|body| group.contains(body)) {
                        graph.disconnected.extend(group.iter().cloned());
                    }
                }
                if require_connected {
                    graph.issues.push(format!(
                        "{} disconnected physical groups: {}",
                        groups.len(),
                        groups
                            .iter()
                            .map(|g| {
                                let first = &graph.names[g.iter().next().unwrap()];
                                if g.len() == 1 {
                                    first.clone()
                                } else {
                                    format!("{first} (+{} Solids)", g.len() - 1)
                                }
                            })
                            .collect::<Vec<_>>()
                            .join(" | ")
                    ));
                }
            }
        }
        graph
    }
    pub fn require_valid(&self) -> Result<(), String> {
        if self.issues.is_empty() {
            Ok(())
        } else {
            Err(self.issues.join("\n"))
        }
    }

    /// Group motion needs every authored Mount connection's exact endpoints.
    /// An unconnected part or an unused Mount can still be moved.
    pub fn require_attachment_frames(&self) -> Result<(), String> {
        for (scope, definition) in &self.sources {
            let Some(integration) = definition.integration() else {
                continue;
            };
            for attachment in &integration.attachments {
                for (field, endpoint) in [("a", &attachment.a), ("b", &attachment.b)] {
                    if matches!(endpoint, Endpoint::Mount { .. }) {
                        self.endpoint(scope, endpoint).map_err(|error| {
                            let address = Address {
                                scope: scope.clone(),
                                object: attachment.id.clone(),
                            };
                            format!("Attachment {address} endpoint {field}: {error}")
                        })?;
                    }
                }
            }
        }
        Ok(())
    }
    pub fn scope_name(&self, scope: &[InstanceId]) -> &str {
        self.named_scope(scope).unwrap_or("Root definition")
    }
    pub fn named_scope(&self, scope: &[InstanceId]) -> Option<&str> {
        self.scope_names
            .get(scope)
            .map(String::as_str)
            .filter(|s| !s.is_empty())
    }
    /// Physical target from this graph's captured source, never a cached UI selection.
    pub fn assembly(&self, scope: &[InstanceId]) -> Option<&phoxal_tooling::source::Assembly> {
        match self.sources.get(scope)? {
            Definition::Assembly(component) => Some(component),
            _ => None,
        }
    }
    pub fn computing_body(&self, scope: &[InstanceId], capability: &ObjectId) -> Option<&ObjectId> {
        self.assembly(scope)?
            .computing
            .iter()
            .find(|model| &model.id == capability)
            .and_then(|model| model.body.as_ref())
    }
    pub fn battery_body(&self, scope: &[InstanceId], capability: &ObjectId) -> Option<&ObjectId> {
        self.assembly(scope)?
            .batteries
            .iter()
            .find(|model| &model.id == capability)
            .and_then(|model| model.body.as_ref())
    }
    pub fn primary(&self, scope: &[InstanceId]) -> Result<Interface, String> {
        let Some(Definition::Assembly(c)) = self.sources.get(scope) else {
            return Err("primary belongs to a System".into());
        };
        match c
            .primary
            .as_ref()
            .ok_or("choose and persist a primary attachment body")?
        {
            Primary::Body(body) => Ok(Interface {
                body: Address {
                    scope: scope.to_vec(),
                    object: body.clone(),
                },
                frame: Pose::default(),
            }),
            Primary::Child(child) => self.primary(&child_scope(scope, child)),
        }
    }
    /// Resolve the visible Mount on an exact occurrence using admitted local geometry.
    pub fn mount(&self, scope: &[InstanceId], id: &ObjectId) -> Result<Interface, String> {
        let address = Address {
            scope: scope.to_vec(),
            object: id.clone(),
        };
        let interface = self
            .mounts
            .get(&address)
            .cloned()
            .ok_or_else(|| format!("No Mount or Mount export named {address}."))??;
        if !self.bodies.contains_key(&interface.body) {
            return Err(format!("Solid {} is missing", interface.body));
        }
        Ok(interface)
    }

    pub fn endpoint(&self, scope: &[InstanceId], endpoint: &Endpoint) -> Result<Interface, String> {
        let interface = match endpoint {
            Endpoint::Solid(solid) => Interface {
                body: Address {
                    scope: scope.to_vec(),
                    object: solid.clone(),
                },
                frame: Pose::default(),
            },
            Endpoint::Body { path, solid } => {
                if path.is_empty() {
                    return Err("Included Solid requires an occurrence path".into());
                }
                let mut body_scope = scope.to_vec();
                body_scope.extend_from_slice(path);
                Interface {
                    body: Address {
                        scope: body_scope,
                        object: solid.clone(),
                    },
                    frame: Pose::default(),
                }
            }
            Endpoint::Mount { child, mount } => {
                return self.mount(&child_scope(scope, child), mount);
            }
        };
        if !self.bodies.contains_key(&interface.body) {
            return Err(format!("Solid {} is missing", interface.body));
        }
        Ok(interface)
    }
    pub fn anchor(&self, scope: &[InstanceId], target: &AnchorTarget) -> Result<Interface, String> {
        match target {
            AnchorTarget::Primary => self.primary(scope),
            AnchorTarget::Body(endpoint) => self.endpoint(scope, endpoint),
        }
    }
    pub fn world(&self, interface: &Interface) -> Result<Pose, String> {
        let body = self
            .bodies
            .get(&interface.body)
            .ok_or("interface body is missing")?;
        Ok(compose(body.pose, interface.frame))
    }
    pub fn groups(&self, nodes: &BTreeSet<Address>) -> Vec<BTreeSet<Address>> {
        self.groups_in(nodes, None)
    }
    /// Whether this assembly's own connection graph has more than one physical group.
    pub fn assembly_disconnected(&self, scope: &[InstanceId]) -> bool {
        self.disconnected_assemblies.contains(scope)
    }

    /// Mechanical groups formed by connections owned by this assembly and its descendants.
    pub fn assembly_groups(&self, scope: &[InstanceId]) -> Vec<BTreeSet<Address>> {
        let nodes = self
            .bodies
            .keys()
            .filter(|a| a.scope.starts_with(scope))
            .cloned()
            .collect();
        self.groups_in(&nodes, Some(scope))
    }
    fn groups_in(
        &self,
        nodes: &BTreeSet<Address>,
        owner: Option<&[InstanceId]>,
    ) -> Vec<BTreeSet<Address>> {
        let mut remaining = nodes.clone();
        let mut groups = Vec::new();
        while let Some(first) = remaining.pop_first() {
            let mut group = BTreeSet::from([first.clone()]);
            let mut queue = vec![first];
            while let Some(node) = queue.pop() {
                for c in &self.constraints {
                    if owner.is_some_and(|owner| !c.address.scope.starts_with(owner)) {
                        continue;
                    }
                    let other = if c.a == node {
                        &c.b
                    } else if c.b == node {
                        &c.a
                    } else {
                        continue;
                    };
                    if nodes.contains(other) && remaining.remove(other) {
                        group.insert(other.clone());
                        queue.push(other.clone());
                    }
                }
            }
            groups.push(group);
        }
        groups
    }
    fn initial_configuration(&mut self) {
        // Solve local Joint coordinates from one supporting body per connected group.
        // Includes remain explicit placements; parent attachments are validated after this pass.
        let scopes = self.sources.keys().cloned().collect::<Vec<_>>();
        for scope in scopes.into_iter().rev() {
            let Some(Definition::Assembly(c)) = self.sources.get(&scope) else {
                continue;
            };
            if c.joints.is_empty() {
                continue;
            }
            let primary = match c.primary.as_ref() {
                Some(Primary::Body(id)) => Some(id),
                _ => None,
            };
            let mut visited = BTreeSet::new();
            for object in primary
                .into_iter()
                .chain(c.solids.iter().map(|solid| &solid.id))
            {
                let start = Address {
                    scope: scope.clone(),
                    object: object.clone(),
                };
                if !visited.insert(start.clone()) {
                    continue;
                }
                let mut queue = vec![start];
                while let Some(current) = queue.pop() {
                    for constraint in self
                        .constraints
                        .iter()
                        .filter(|c| c.address.scope == scope && c.joint.is_some())
                    {
                        let joint = constraint.joint.as_ref().unwrap();
                        let motion = motion(joint.kind, joint.axis, joint.initial);
                        let relation = compose(
                            compose(constraint.frame_a, motion),
                            crate::mechanics::source(
                                crate::mechanics::rigid(constraint.frame_b).inverse(),
                            ),
                        );
                        let (other, local) = if constraint.a == current {
                            (&constraint.b, relation)
                        } else if constraint.b == current {
                            (
                                &constraint.a,
                                crate::mechanics::source(
                                    crate::mechanics::rigid(relation).inverse(),
                                ),
                            )
                        } else {
                            continue;
                        };
                        let Some(current_body) = self.bodies.get(&current) else {
                            continue;
                        };
                        let expected = compose(current_body.pose, local);
                        if !visited.insert(other.clone()) {
                            continue;
                        }
                        if let Some(body) = self.bodies.get_mut(other) {
                            body.pose = expected;
                            queue.push(other.clone());
                        }
                    }
                }
            }
        }
        for c in &self.constraints {
            let (Some(a), Some(b)) = (self.bodies.get(&c.a), self.bodies.get(&c.b)) else {
                self.issues
                    .push(format!("{} has missing bodies", c.address));
                continue;
            };
            let a = compose(a.pose, c.frame_a);
            let b = compose(b.pose, c.frame_b);
            let expected = if let Some(j) = &c.joint {
                compose(a, motion(j.kind, j.axis, j.initial))
            } else {
                a
            };
            if !coincident(expected, b) {
                self.issues.push(format!("{}: constraint frames disagree; edit the attachment or initial Joint configuration",c.address));
            }
        }
    }
}
pub fn motion(kind: JointKind, axis: [f64; 3], coordinate: f64) -> Pose {
    use glam::{DQuat, DVec3};
    match kind {
        JointKind::Fixed => Pose::default(),
        JointKind::Rotational => Pose {
            position: [0.; 3],
            rotation: DQuat::from_axis_angle(DVec3::from_array(axis), coordinate).to_array(),
        },
        JointKind::Linear => Pose {
            position: axis.map(|v| v * coordinate),
            rotation: [0., 0., 0., 1.],
        },
    }
}
pub fn coincident(a: Pose, b: Pose) -> bool {
    let d = relative(a, b);
    d.position.iter().map(|v| v * v).sum::<f64>() < 1e-12 && d.rotation[3].abs() > 1. - 1e-10
}
pub fn child_scope(scope: &[InstanceId], child: &InstanceId) -> Vec<InstanceId> {
    let mut result = scope.to_vec();
    result.push(child.clone());
    result
}

#[cfg(test)]
mod qualification {
    use super::*;
    use phoxal::model::identity::DefinitionUid;

    #[test]
    fn joint_lowering_preserves_contact_opt_out() {
        let package = tempfile::tempdir().unwrap();
        let path = package.path().join("component.xml");
        std::fs::write(
            &path,
            r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae" name="Contact opt-out">
                <solid id="housing" geometry="box" size="0.1 0.1 0.1"/>
                <solid id="shaft" geometry="box" size="0.1 0.1 0.1"/>
                <joint id="axle" kind="rotational" a="housing" b="shaft" collide="false"/>
            </component>"#,
        )
        .unwrap();
        let resolved = phoxal_tooling::resolution::resolve(path).unwrap();
        let graph = Graph::build(&resolved);
        graph.require_valid().unwrap();
        assert!(!graph.constraints[0].collide);
    }
    fn put(root: &std::path::Path, path: &str, n: u8, kind: &str, body: &str) -> PathBuf {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(
            &path,
            format!(
                "<{kind} schema=\"1\" uid=\"{}\" name=\"test\">{body}</{kind}>",
                DefinitionUid::from_bytes([n; 16]).unwrap()
            ),
        )
        .unwrap();
        path
    }
    fn include(id: &str, path: &str) -> String {
        format!("<include id=\"{id}\" ownership=\"owned\" path=\"{path}\"/>")
    }
    #[test]
    fn authoring_resolves_initial_travel_in_each_local_group() {
        let temp = tempfile::tempdir().unwrap();
        let path = put(
            temp.path(),
            "component.xml",
            204,
            "component",
            r#"<solid id="primary" geometry="box" size="0.1 0.1 0.1"/>
<solid id="base" geometry="box" size="0.1 0.1 0.1" position="0.5 0 0"/>
<solid id="end" geometry="box" size="0.1 0.1 0.1" position="0.5 0 0"/>
<primary body="primary"/>
<joint id="stroke" kind="linear" a="base" b="end" axis="1 0 0" initial="0.1"/>"#,
        );
        let resolved = phoxal_tooling::resolution::resolve(path).unwrap();
        let design = Graph::build_for_exchange(&resolved);
        design.require_valid().unwrap();
        let pose = |name| {
            design.bodies[&Address {
                scope: vec![],
                object: ObjectId::new(name).unwrap(),
            }]
                .pose
                .position
        };
        assert_eq!(pose("primary"), [0., 0., 0.]);
        assert_eq!(pose("base"), [0.5, 0., 0.]);
        assert_eq!(pose("end"), [0.6, 0., 0.]);
        assert!(
            Graph::build(&resolved)
                .issues
                .iter()
                .any(|issue| issue.contains("disconnected"))
        );
    }

    #[test]
    fn reused_unlabelled_occurrences_use_distinct_local_names_and_nested_labels() {
        let temp = tempfile::tempdir().unwrap();
        put(temp.path(), "part.xml", 201, "component", "");
        put(
            temp.path(),
            "wrapper.xml",
            202,
            "component",
            r#"<include id="nested" label="Sensor pod" ownership="owned" path="part.xml"/>"#,
        );
        let root = put(
            temp.path(),
            "system.xml",
            203,
            "system",
            &format!(
                "{}{}",
                include("left", "wrapper.xml"),
                include("right", "wrapper.xml")
            ),
        );
        let graph = Graph::build(&phoxal_tooling::resolution::resolve(root).unwrap());
        let scope = |values: &[&str]| {
            values
                .iter()
                .map(|id| InstanceId::new(*id).unwrap())
                .collect::<Vec<_>>()
        };
        assert_eq!(graph.scope_name(&scope(&["left"])), "left");
        assert_eq!(graph.scope_name(&scope(&["right"])), "right");
        assert_eq!(
            graph.scope_name(&scope(&["left", "nested"])),
            "left / Sensor pod"
        );
        assert_eq!(
            graph.scope_name(&scope(&["right", "nested"])),
            "right / Sensor pod"
        );
    }
    #[test]
    fn nested_body_attachment_resolves_the_shaft_even_when_primary_changes() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let motor = put(
            root,
            "motor.xml",
            121,
            "component",
            r#"<solid id="housing" geometry="box" size="1 1 1"/><solid id="shaft" geometry="box" size="0.1 0.1 0.1"/><joint id="axle" kind="rotational" a="housing" b="shaft"/><primary body="housing"/>"#,
        );
        put(
            root,
            "drive.xml",
            122,
            "component",
            &format!(
                "{}<primary child=\"motor\"/>",
                include("motor", "motor.xml")
            ),
        );
        put(
            root,
            "load.xml",
            127,
            "component",
            r#"<solid id="mass" geometry="sphere" radius="0.1" position="0 0 0.2"/>"#,
        );
        let system = put(
            root,
            "system.xml",
            123,
            "system",
            &format!(
                r#"{}{}<primary child="drive"/><attachment id="load_link" a="drive.motor.solid:shaft" b="load.solid:mass" frame_a="0 0 0.2"/>"#,
                include("drive", "drive.xml"),
                include("load", "load.xml")
            ),
        );
        let resolve = || Graph::build(&phoxal_tooling::resolution::resolve(&system).unwrap());
        let check = |graph: Graph| {
            graph.require_valid().unwrap();
            let link = graph
                .constraints
                .iter()
                .find(|c| c.address.object.as_str() == "load_link")
                .unwrap();
            assert_eq!(link.a.to_string(), "drive/motor/shaft");
            assert_eq!(link.b.to_string(), "load/mass");
            assert_eq!(link.frame_a.position, [0., 0., 0.2]);
        };
        check(resolve());
        let source = std::fs::read_to_string(&motor).unwrap();
        std::fs::write(
            &motor,
            source.replace("<primary body=\"housing\"", "<primary body=\"shaft\""),
        )
        .unwrap();
        check(resolve());
        let source = std::fs::read_to_string(&system).unwrap();
        std::fs::write(
            &system,
            source.replace("drive.motor.solid:shaft", "drive.motor.solid:missing"),
        )
        .unwrap();
        assert!(
            resolve()
                .issues
                .iter()
                .any(|issue| issue.contains("Solid drive/motor/missing is missing"))
        );
    }
    #[test]
    fn mount_attachments_use_published_frames_on_exact_occurrences() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        put(
            root,
            "carrier/leaf/component.xml",
            141,
            "component",
            r#"<solid id="case" geometry="box" size="0.1 0.1 0.1"/>
                <mount id="pin" body="case" position="0 0 0.03"
                    rotation="0 0 0.7071067811865475 0.7071067811865476"/>"#,
        );
        put(
            root,
            "carrier/component.xml",
            142,
            "component",
            r#"<include id="leaf" path="leaf/component.xml" ownership="owned"/>
                <mount_export id="tool" child="leaf" mount="pin"/>"#,
        );
        let includes = r#"<include id="left" path="carrier/component.xml" ownership="owned"/>
            <include id="right" path="carrier/component.xml" ownership="owned"
                position="2 0 0" rotation="0 0 1 0"/>"#;
        let system = put(root, "system.xml", 143, "system", includes);
        let resolved = phoxal_tooling::resolution::resolve(&system).unwrap();
        resolved.require_valid().unwrap();
        let graph = Graph::build(&resolved);
        let a = Endpoint::parse("left.mount:tool").unwrap();
        let b = Endpoint::parse("right.mount:tool").unwrap();
        let left = graph.endpoint(&[], &a).unwrap();
        let right = graph.endpoint(&[], &b).unwrap();
        assert_eq!(left.body.to_string(), "left/leaf/case");
        assert_eq!(right.body.to_string(), "right/leaf/case");
        assert_eq!(left.frame.position, [0., 0., 0.03]);
        assert_eq!(graph.world(&right).unwrap().position, [2., 0., 0.03]);
        assert!(
            graph
                .endpoint(&[], &Endpoint::parse("right.mount:pin").unwrap())
                .is_err()
        );

        let attachment = r#"<attachment id="link" a="left.mount:tool" b="right.mount:tool"
            frame_a="0 -1 0" frame_b="0 -1 0" rotation_b="0 0 1 0"/>"#;
        put(
            root,
            "system.xml",
            143,
            "system",
            &format!("{includes}{attachment}"),
        );
        let resolved = phoxal_tooling::resolution::resolve(&system).unwrap();
        resolved.require_valid().unwrap();
        let graph = Graph::build(&resolved);
        graph.require_valid().unwrap();
        let [link] = graph.constraints.as_slice() else {
            panic!("Expected one rigid Attachment");
        };
        assert_eq!(link.a, left.body);
        assert_eq!(link.b, right.body);
        let expected = Pose {
            position: [1., 0., 0.03],
            rotation: left.frame.rotation,
        };
        for (body, frame) in [(&link.a, link.frame_a), (&link.b, link.frame_b)] {
            assert!(coincident(
                compose(graph.bodies[body].pose, frame),
                expected
            ));
        }

        let broken = attachment.replace("right.mount:tool", "right.mount:pin");
        put(
            root,
            "system.xml",
            143,
            "system",
            &format!("{includes}{broken}"),
        );
        let resolved = phoxal_tooling::resolution::resolve(&system).unwrap();
        assert!(resolved.require_valid().is_err());
        let [issue] = resolved.diagnostics.as_slice() else {
            panic!("Expected one broken Attachment endpoint diagnostic");
        };
        assert_eq!(issue.path, system.canonicalize().unwrap());
        assert_eq!(issue.issue.object.as_deref(), Some("link"));
        assert_eq!(issue.issue.field.as_deref(), Some("b"));
        assert!(
            issue
                .to_string()
                .contains("No Mount or Mount export named right/pin")
        );
    }
    #[test]
    fn linked_mount_attachment_requires_exact_leaf_revision_and_geometry() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let leaf = |thickness| {
            put(
                root,
                "carrier/leaf/component.xml",
                144,
                "component",
                &format!(
                    r#"<solid id="case" geometry="cad"><cad>
                    <box id="stock" size="0.06 0.03 {thickness}"/>
                </cad></solid>
                <mount id="pin" body="case" cad_base="stock" cad_side="+Z" cad_anchor="0 0"/>"#
                ),
            )
            .canonicalize()
            .unwrap()
        };
        let owner = leaf(0.012);
        put(
            root,
            "carrier/component.xml",
            145,
            "component",
            r#"<include id="leaf" path="leaf/component.xml" ownership="owned"/>
                <mount_export id="tool" child="leaf" mount="pin"/>"#,
        );
        let system = put(
            root,
            "system.xml",
            146,
            "system",
            r#"<include id="left" path="carrier/component.xml" ownership="owned"/>
                <include id="right" path="carrier/component.xml" ownership="owned" position="0.03 0 0"/>
                <attachment id="link" a="left.mount:tool" b="right.mount:tool" frame_a="0.03 0 0"/>"#,
        );
        let root = || {
            let resolved = phoxal_tooling::resolution::resolve(&system).unwrap();
            resolved.require_valid().unwrap();
            resolved
        };
        let id = |value| ObjectId::new(value).unwrap();
        let right = [InstanceId::new("right").unwrap()];
        let resolved = root();
        let first = resolved.definitions[&owner].document.digest();
        let mut frames = MountFrames::default();
        let at = |z| Pose {
            position: [0., 0., z],
            ..Pose::default()
        };

        let independent = phoxal_tooling::resolution::resolve(&owner).unwrap();
        let unattached = Graph::build(&independent);
        assert!(unattached.mount(&[], &id("pin")).is_err());
        unattached.require_attachment_frames().unwrap();

        let graph = Graph::build(&resolved);
        assert!(graph.constraints.is_empty());
        assert!(
            graph
                .require_valid()
                .unwrap_err()
                .contains("Exact CAD face evidence")
        );
        let motion_issue = graph.require_attachment_frames().unwrap_err();
        assert!(motion_issue.contains("Attachment link endpoint a"));
        assert!(motion_issue.contains("Exact CAD face evidence"));
        frames.record(first, id("tool"), Ok(at(0.006)));
        assert!(
            Graph::build_with_mount_frames(&resolved, &frames)
                .mount(&right, &id("tool"))
                .is_err()
        );
        frames.record(first, id("pin"), Ok(at(0.006)));
        let graph = Graph::build_with_mount_frames(&resolved, &frames);
        graph.require_valid().unwrap();
        graph.require_attachment_frames().unwrap();
        let mount = graph.mount(&right, &id("tool")).unwrap();
        assert_eq!(mount.body.to_string(), "right/leaf/case");
        assert_eq!(graph.world(&mount).unwrap().position, [0.03, 0., 0.006]);

        leaf(0.02);
        let changed = root();
        let second = changed.definitions[&owner].document.digest();
        assert_ne!(first, second);
        let stale = Graph::build_with_mount_frames(&changed, &frames);
        assert!(
            stale
                .require_valid()
                .unwrap_err()
                .contains("Exact CAD face evidence")
        );
        frames.record(second, id("pin"), Err("Saved stock face was split.".into()));
        let split = Graph::build_with_mount_frames(&changed, &frames);
        assert!(
            split
                .require_attachment_frames()
                .unwrap_err()
                .contains("Saved stock face was split")
        );
        assert!(
            split
                .require_valid()
                .unwrap_err()
                .contains("Saved stock face was split")
        );
        frames.record(second, id("pin"), Ok(at(0.01)));
        let graph = Graph::build_for_exchange_with_mount_frames(&changed, &frames);
        graph.require_valid().unwrap();
        let mount = graph.mount(&right, &id("tool")).unwrap();
        assert_eq!(graph.world(&mount).unwrap().position, [0.03, 0., 0.01]);
    }
    #[test]
    fn fixed_scene_occurrences_resolve_local_and_nested_solid_anchors() {
        use phoxal_tooling::source::Placement;
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        put(
            root,
            "motor.xml",
            124,
            "component",
            r#"<solid id="housing" geometry="box" size="1 1 1"/><solid id="shaft" geometry="box" size="0.1 0.1 0.1"/><joint id="axle" kind="rotational" a="housing" b="shaft"/><primary body="housing"/>"#,
        );
        put(
            root,
            "drive.xml",
            125,
            "component",
            r#"<include id="motor" path="motor.xml" ownership="owned"/><primary child="motor"/>"#,
        );
        let scene = put(
            root,
            "scene.xml",
            126,
            "scene",
            r#"
            <include id="local" path="motor.xml" ownership="owned" placement="fixed"><anchor endpoint="solid:shaft"/></include>
            <include id="nested" path="drive.xml" ownership="owned" placement="fixed"><anchor endpoint="motor.solid:shaft"/></include>
        "#,
        );
        let resolved = phoxal_tooling::resolution::resolve(scene).unwrap();
        resolved.require_valid().unwrap();
        let graph = Graph::build(&resolved);
        graph.require_valid().unwrap();
        let anchored: Vec<_> = resolved
            .occurrences
            .iter()
            .filter_map(|occurrence| {
                let Placement::Fixed(anchor) = &occurrence.placement else {
                    return None;
                };
                let scope = &occurrence.path.instances;
                let body = graph.anchor(scope, &anchor.endpoint).unwrap().body;
                assert_ne!(body, graph.primary(scope).unwrap().body);
                Some(body.to_string())
            })
            .collect();
        assert_eq!(anchored, ["local/shaft", "nested/motor/shaft"]);
    }
    #[test]
    fn logical_children_do_not_break_connectedness_and_parent_edges_cannot_repair_child_source() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        put(
            root,
            "broken/component.xml",
            5,
            "component",
            "<solid id=\"a\" geometry=\"box\" size=\"1 1 1\"/><solid id=\"b\" geometry=\"box\" size=\"1 1 1\"/><primary body=\"a\"/>",
        );
        let system = put(
            root,
            "system.xml",
            6,
            "system",
            &format!(
                "{}<attachment id=\"external_repair\" a=\"part.solid:a\" b=\"part.solid:b\"/>",
                include("part", "broken/component.xml")
            ),
        );
        let graph = Graph::build(&phoxal_tooling::resolution::resolve(system).unwrap());
        assert!(graph.issues.iter().any(|i| i.contains("disconnected")));
        put(root, "logical/component.xml", 7, "component", "");
        put(
            root,
            "physical/component.xml",
            9,
            "component",
            r#"<solid id="body" geometry="sphere" radius="0.1"/><primary body="body"/>"#,
        );
        let wrapper = put(
            root,
            "system.xml",
            8,
            "system",
            &format!(
                "{}{}<primary child=\"physical\"/>",
                include("logical", "logical/component.xml"),
                include("physical", "physical/component.xml")
            ),
        );
        let graph = Graph::build(&phoxal_tooling::resolution::resolve(wrapper).unwrap());
        graph.require_valid().unwrap();
    }
}
