//! A shape operation is prepared off the UI thread and committed as one ordinary
//! document edit. Source meshes are immutable and the document has no feature graph.
use crate::{
    assets::{self, Prepared},
    construction, imported, mechanics,
    source::{
        Assembly, Collider, Definition, Edit, Geometry, Kind, MassProperties, Solid, SourceDocument,
    },
};
use bevy::math::{DMat3, DQuat, DVec3};
use phoxal::model::identity::{ObjectId, SourceDigest};
use phoxal_geometry::prototype::{Mesh, Operation, Profile};
use serde::Deserialize;
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Plane {
    #[default]
    Xy,
    Xz,
    Yz,
}

impl Plane {
    pub(crate) fn parse(text: &str) -> Option<Self> {
        match text {
            "xy" => Some(Self::Xy),
            "xz" => Some(Self::Xz),
            "yz" => Some(Self::Yz),
            _ => None,
        }
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Xy => "xy",
            Self::Xz => "xz",
            Self::Yz => "yz",
        }
    }

    fn rotation(self) -> DQuat {
        let (u, v) = match self {
            Self::Xy => (DVec3::X, DVec3::Y),
            Self::Xz => (DVec3::X, DVec3::Z),
            Self::Yz => (DVec3::Y, DVec3::Z),
        };
        DQuat::from_mat3(&DMat3::from_cols(u, v, u.cross(v))).normalize()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Axis {
    X,
    Y,
    #[default]
    Z,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Direction {
    #[default]
    Forward,
    Reverse,
    Symmetric,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Combine {
    Merge,
    Cut,
    Intersect,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Outline {
    Rectangle { width_m: f64, height_m: f64 },
    Circle { radius_m: f64 },
    Polygon { points_m: Vec<[f64; 2]> },
}
impl Outline {
    fn build(&self) -> Result<Profile, String> {
        match self {
            Self::Rectangle { width_m, height_m } => Profile::rectangle(*width_m, *height_m),
            Self::Circle { radius_m } => Profile::circle(*radius_m),
            Self::Polygon { points_m } => Profile::polygon(points_m),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Action {
    Box {
        size_m: [f64; 3],
    },
    Cylinder {
        radius_m: f64,
        length_m: f64,
    },
    Capsule {
        radius_m: f64,
        length_m: f64,
    },
    Sphere {
        radius_m: f64,
    },
    Extrude {
        profile: Outline,
        #[serde(default)]
        plane: Plane,
        distance_m: f64,
        #[serde(default)]
        direction: Direction,
    },
    Revolve {
        profile: Outline,
        #[serde(default)]
        axis: Axis,
        offset_m: f64,
        angle_deg: f64,
    },
    Combine {
        tool: String,
        mode: Combine,
    },
    RoundEdges {
        radius_m: f64,
    },
}
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Spec {
    pub solid: String,
    pub name: Option<String>,
    pub position_m: Option<[f64; 3]>,
    pub action: Action,
}

pub(crate) struct Product {
    pub revision: SourceDigest,
    pub solid: Solid,
    pub tool: Option<ObjectId>,
    pub asset: Option<(assets::Key, Arc<imported::Asset>)>,
    pub edits: Vec<Edit>,
    pub mass_kg: f64,
    inputs: Vec<(PathBuf, [u8; 32])>,
}
impl Product {
    /// Protect against an external GLB edit between preview and publication.
    pub fn check_inputs(&self) -> Result<(), String> {
        for (path, digest) in &self.inputs {
            use sha2::{Digest, Sha256};
            let bytes = crate::file_io::read(path, imported::MAX_SOURCE_BYTES)
                .map_err(|error| error.to_string())?;
            if <[u8; 32]>::from(Sha256::digest(&bytes)) != *digest {
                return Err(format!(
                    "{} changed during the preview. Reopen the shape tool.",
                    path.display()
                ));
            }
        }
        Ok(())
    }
}

pub(crate) fn component(document: &SourceDocument) -> Result<&Assembly, String> {
    if let Definition::Assembly(component) = document.definition()
        && document.kind() == Kind::Component
        && !document.is_composite_component()
    {
        return Ok(component);
    }
    Err("Open a component with local solids to shape it.".into())
}

impl Spec {
    pub(crate) fn inputs<'a>(&'a self, component: &'a Assembly) -> impl Iterator<Item = &'a Solid> {
        component.solids.iter().filter(|solid| match &self.action {
            Action::Combine { tool, .. } => {
                [tool.as_str(), &self.solid].contains(&solid.id.as_str())
            }
            _ => false,
        })
    }

    pub(crate) fn prepare(
        &self,
        source: &Path,
        document: &SourceDocument,
        assets: &Prepared,
        cancel: &AtomicBool,
    ) -> Result<Product, String> {
        if cancel.load(Ordering::Acquire) {
            return Err("Shape cancelled.".into());
        }
        let component = component(document)?;
        let id = ObjectId::new(&self.solid).map_err(|e| e.to_string())?;
        let existing = component.solids.iter().find(|s| s.id == id);
        let replacing = matches!(
            self.action,
            Action::Combine { .. } | Action::RoundEdges { .. }
        );
        let target =
            if replacing {
                if self.position_m.is_some() || self.name.is_some() {
                    return Err("A shape edit keeps the target’s name and placement.".into());
                }
                let target = existing.ok_or("Choose a local solid to change.")?;
                if !target.regions.is_empty() {
                    return Err(
                        "Choose a solid with one physical material and no contact proxies.".into(),
                    );
                }
                Some(target)
            } else {
                if document.object_element(id.as_str()).is_some() {
                    return Err(format!("The ID {id} is already in use."));
                }
                if self
                    .position_m
                    .is_some_and(|p| !p.into_iter().all(f64::is_finite))
                {
                    return Err("Use a finite position.".into());
                }
                if self.name.as_deref().is_some_and(|label| {
                    label.trim().is_empty() || label.chars().any(char::is_control)
                }) {
                    return Err("Give the new solid a name.".into());
                }
                None
            };
        let mut inputs = Vec::new();
        let mut operand = |s: &Solid| {
            if !s.geometry.requires_preparation() {
                return Mesh::primitive(&s.geometry);
            }
            let key = assets::key(source, &s.geometry).ok_or("The mesh file is missing.")?;
            let asset = assets
                .get(&key)
                .ok_or("Wait for the mesh to finish loading.")?;
            inputs.push((key.path, asset.source_digest));
            Mesh::from_asset(asset)
        };
        let mut tool_id = None;
        let mut pose = target.map_or_else(
            || crate::source::Pose {
                position: self.position_m.unwrap_or_default(),
                ..Default::default()
            },
            |s| s.pose,
        );
        let mut asset = None;
        let mut from_mesh = |mesh: Mesh| -> Result<Geometry, String> {
            let prepared = Arc::new(mesh.asset(cancel)?);
            let geometry = assets::imported_geometry(&prepared);
            let key = assets::source_key(source, &geometry)
                .ok_or("Choose a valid component directory.")?;
            asset = Some((key, prepared));
            Ok(geometry)
        };
        let geometry = match &self.action {
            Action::Box { size_m } => Geometry::Box(*size_m),
            Action::Sphere { radius_m } => Geometry::Sphere(*radius_m),
            Action::Cylinder { radius_m, length_m } => Geometry::Cylinder {
                radius: *radius_m,
                length: *length_m,
            },
            Action::Capsule { radius_m, length_m } => Geometry::Capsule {
                radius: *radius_m,
                length: *length_m,
            },
            Action::Extrude {
                profile,
                plane,
                distance_m,
                direction,
            } => {
                if !distance_m.is_finite() || *distance_m <= 0. {
                    return Err("Use a positive extrusion distance.".into());
                }
                let d = *distance_m;
                let (from, to) = match direction {
                    Direction::Forward => (0., d),
                    Direction::Reverse => (0., -d),
                    Direction::Symmetric => (-0.5 * d, 0.5 * d),
                };
                pose.rotation = plane.rotation().to_array();
                from_mesh(profile.build()?.extrude(from, to)?)?
            }
            Action::Revolve {
                profile,
                axis,
                offset_m,
                angle_deg,
            } => {
                let normal = match axis {
                    Axis::X => DVec3::X,
                    Axis::Y => DVec3::Y,
                    Axis::Z => DVec3::Z,
                };
                pose.rotation = DQuat::from_rotation_arc(DVec3::Z, normal).to_array();
                from_mesh(
                    profile
                        .build()?
                        .revolve(*offset_m, angle_deg.to_radians())?,
                )?
            }
            Action::RoundEdges { radius_m } => {
                let Geometry::Box(size) = target.ok_or("Choose a box.")?.geometry else {
                    return Err("Select a box to round its edges.".into());
                };
                from_mesh(Mesh::rounded_box(size, *radius_m)?)?
            }
            Action::Combine { tool, mode } => {
                let solid = target.ok_or("Choose a solid to combine.")?;
                let other = component
                    .solids
                    .iter()
                    .find(|s| s.id.as_str() == tool)
                    .ok_or("Choose a second solid.")?;
                if other.id == solid.id {
                    return Err("Choose two different solids.".into());
                }
                let uses = document.removal_dependencies(&other.id);
                if let Some(first) = uses.first() {
                    let name = document.object_name(&other.id);
                    if uses.contains(&crate::source::RemovalDependency::Primary) {
                        return Err(format!(
                            "{name} is the primary body. Keep it and choose a different solid to remove."
                        ));
                    }
                    return Err(format!(
                        "{} uses {name}. Keep {name} or remove that connection first.",
                        first.description()
                    ));
                }
                tool_id = Some(other.id.clone());
                let b = operand(other)?.transformed(mechanics::relative(solid.pose, other.pose))?;
                let op = match mode {
                    Combine::Merge => Operation::Merge,
                    Combine::Cut => Operation::Cut,
                    Combine::Intersect => Operation::Intersect,
                };
                from_mesh(operand(solid)?.combine(&b, op, cancel)?)?
            }
        };
        let collider = if asset.is_some() {
            Collider::Surface
        } else {
            Collider::Exact
        };
        let mut solid = if let Some(target) = target {
            let mut solid = target.clone();
            solid.geometry = geometry;
            solid.collider = collider;
            solid.manual_mass_review = solid.mass != MassProperties::Derived;
            if solid.visual.import_color.is_none() {
                solid.visual.import_color = solid.visual.color.map(|[r, g, b, _]| [r, g, b]);
            }
            solid
        } else {
            Solid::new(id, geometry, collider)
        };
        solid.pose = pose;
        let materials = mechanics::SolidMaterials::capture(&solid, document.materials())?;
        let prepared = asset.as_ref().map(|(_, a)| a.as_ref());
        let (mass, _) = mechanics::mass(&solid, &materials, prepared)?;
        mechanics::collision_parts(&solid, prepared)?;
        let edits = if replacing {
            let mut edits = vec![Edit::ReplaceSolid(solid.clone())];
            edits.extend(tool_id.clone().map(Edit::Remove));
            edits
        } else {
            construction::solid_placement_edits(component, solid.clone(), self.name.clone())
        };
        // Exercise the same source validation before exposing an Apply button.
        let mut candidate = document.clone();
        for edit in &edits {
            candidate = candidate.apply(edit).map_err(|e| e.to_string())?;
        }
        if let Some(issue) = candidate.issues().first() {
            return Err(issue.diagnostic.to_string());
        }
        Ok(Product {
            revision: document.digest(),
            solid,
            tool: tool_id,
            asset,
            edits,
            mass_kg: mass.mass(),
            inputs,
        })
    }
}
