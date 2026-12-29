//! Solid dimensions, appearance and physical properties for one resolved revision.

use super::document_edit::appearance::Appearance;
use super::document_edit::physics::Physics;
use crate::{assets, mechanics, source::MassProperties};
use phoxal_geometry::assembly::{Address, Graph};
use phoxal_tooling::{
    resolution::{DefinitionSource, ResolvedRoot},
    source::{Definition, Geometry, Pose},
};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::{Arc, atomic::AtomicBool};

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Report {
    root: Source,
    owner: Source,
    solid: Solid,
    findings: Vec<Finding>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Source {
    entry: PathBuf,
    uid: Option<String>,
    version: String,
    document_revision: String,
}

impl From<&DefinitionSource> for Source {
    fn from(source: &DefinitionSource) -> Self {
        let header = source.document.header();
        Self {
            entry: source.path.clone(),
            uid: header.uid.as_ref().map(ToString::to_string),
            version: header.version.to_string(),
            document_revision: super::hex(source.document.digest().as_bytes()),
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
struct Solid {
    address: String,
    id: String,
    name: String,
    authored_label: Option<String>,
    local_pose: Frame,
    initial_root_pose: Option<Frame>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    collision_cylinders: Vec<CylinderRegion>,
    appearance: Appearance,
    physics: Physics,
    collider: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    simulation: Option<SimulatedProperties>,
    geometry: Shape,
}

#[derive(Debug, Serialize, Deserialize)]
struct CylinderRegion {
    name: String,
    radius_metres: f64,
    min_z_metres: f64,
    max_z_metres: f64,
}

#[derive(Debug, Serialize, Deserialize)]
struct Frame {
    position_metres: [f64; 3],
    rotation_xyzw: [f64; 4],
}

impl From<Pose> for Frame {
    fn from(pose: Pose) -> Self {
        Self {
            position_metres: pose.position,
            rotation_xyzw: pose.rotation,
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Shape {
    Box {
        size_metres: [f64; 3],
    },
    Sphere {
        radius_metres: f64,
    },
    Cylinder {
        radius_metres: f64,
        length_metres: f64,
    },
    Capsule {
        radius_metres: f64,
        length_metres: f64,
    },
    Imported {
        asset: String,
        scale: f64,
        up: String,
        forward: String,
    },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Finding {
    AssetUnavailable { asset: String, message: String },
    InitialPoseUnavailable { message: String },
    SimulationIssue { message: String },
}

/// Preserve the editable authoring settings and report the resolved physical
/// values separately. These values belong to the simulation model.
#[derive(Debug, Serialize, Deserialize)]
struct SimulatedProperties {
    mass_kg: f64,
    mass_source: String,
    center_m: [f64; 3],
    /// In the solid's local frame about its center, xx, yy, zz, xy, xz, yz.
    inertia_kg_m2: [f64; 6],
    primary_material: ContactMaterial,
    region_count: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    mesh_sha256: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
struct ContactMaterial {
    name: String,
    density_kg_m3: f64,
    friction: f64,
    restitution: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    provenance: Option<String>,
}

fn simulation(
    root: &ResolvedRoot,
    body: &crate::assembly::Body,
    prepared: Option<&assets::Prepared>,
) -> Result<SimulatedProperties, String> {
    let s = &body.solid;
    let mesh = if s.geometry.requires_preparation() {
        let key = assets::key(&body.source, &s.geometry)
            .filter(|key| root.assets.contains(&key.path))
            .ok_or("The mesh is not available in the resolved package.")?;
        Some(if let Some(ready) = prepared {
            // A live request must use the mesh Studio is displaying, including
            // applied edits. Never read and decode a model on the UI thread.
            ready
                .get(&key)
                .cloned()
                .ok_or("Open the component and wait for its mesh to load.")?
        } else {
            let settings = assets::requests(root)
                .remove(&key)
                .ok_or("Missing mesh import settings.")?;
            Arc::new(assets::decode_file(
                &key.path,
                settings,
                &AtomicBool::new(false),
            )?)
        })
    } else {
        None
    };
    let (inertia, source) = mechanics::mass(s, &body.materials, mesh.as_deref())?;
    let MassProperties::Manual {
        mass,
        center,
        inertia,
    } = mechanics::manual_mass(inertia)
    else {
        return Err("The simulator could not calculate the inertia tensor.".into());
    };
    let material = &body.materials.primary;
    Ok(SimulatedProperties {
        mass_kg: mass,
        mass_source: source.into(),
        center_m: center,
        inertia_kg_m2: inertia,
        primary_material: ContactMaterial {
            name: material.name().into(),
            density_kg_m3: material.properties.density,
            friction: material.properties.friction,
            restitution: material.properties.restitution,
            provenance: material.provenance().map(String::from),
        },
        region_count: body.materials.regions.len(),
        mesh_sha256: mesh.map(|m| super::hex(&m.source_digest)),
    })
}

pub(super) fn inspect(
    root: &ResolvedRoot,
    address: &str,
    prepared: Option<&assets::Prepared>,
) -> Result<Report, String> {
    let address = address.parse::<Address>()?;
    let mut matches = root
        .occurrences
        .iter()
        .filter(|occurrence| occurrence.path.instances == address.scope);
    let occurrence = matches
        .next()
        .ok_or_else(|| format!("No resolved occurrence owns Solid {address}."))?;
    if matches.next().is_some() {
        return Err(format!("Solid address {address} is ambiguous."));
    }
    let owner = &root.definitions[&occurrence.source];
    let document = &owner.document;
    if let Some(issue) = document
        .issues()
        .iter()
        .find(|issue| issue.object.as_deref() == Some(address.object.as_str()))
    {
        return Err(format!("{address}: {}", issue.diagnostic));
    }
    let Definition::Assembly(assembly) = document.definition() else {
        return Err(format!(
            "No Solid at {address}. Use its occurrence path and Solid ID."
        ));
    };
    let solid = assembly
        .solids
        .iter()
        .find(|solid| solid.id == address.object)
        .ok_or_else(|| format!("No Solid at {address}. Use its occurrence path and Solid ID."))?;
    let element = document
        .object_element(solid.id.as_str())
        .ok_or_else(|| format!("The source record for Solid {address} is unavailable."))?;
    let mut findings = Vec::new();
    if let Some(asset) = solid.geometry.external_asset()
        && let Some(diagnostic) = root.diagnostics.iter().find(|diagnostic| {
            diagnostic.path == owner.path
                && diagnostic.issue.element == element
                && diagnostic.issue.field.as_deref() == Some("asset")
        })
    {
        findings.push(Finding::AssetUnavailable {
            asset: asset.into(),
            message: diagnostic.issue.diagnostic.to_string(),
        });
    }
    let graph = Graph::build_for_exchange(root);
    let initial_root_pose = match (graph.issues.first(), graph.bodies.get(&address)) {
        (None, Some(body)) => Some(body.pose.into()),
        (issue, _) => {
            findings.push(Finding::InitialPoseUnavailable {
                message: issue
                    .cloned()
                    .unwrap_or_else(|| format!("No resolved body at {address}.")),
            });
            None
        }
    };
    let simulation =
        graph
            .bodies
            .get(&address)
            .and_then(|body| match simulation(root, body, prepared) {
                Ok(properties) => Some(properties),
                Err(message) => {
                    if !findings
                        .iter()
                        .any(|issue| matches!(issue, Finding::AssetUnavailable { .. }))
                    {
                        findings.push(Finding::SimulationIssue { message });
                    }
                    None
                }
            });
    Ok(Report {
        root: (&root.definitions[&root.entry]).into(),
        owner: owner.into(),
        solid: Solid {
            address: address.to_string(),
            id: solid.id.to_string(),
            name: document.object_name(&solid.id),
            authored_label: document.syntax().elements()[element]
                .attribute("label")
                .map(|label| label.value().into()),
            local_pose: solid.pose.into(),
            initial_root_pose,
            collision_cylinders: solid
                .collision_cylinders()
                .map(|(name, cylinder)| CylinderRegion {
                    name: name.into(),
                    radius_metres: cylinder.radius,
                    min_z_metres: cylinder.min_z,
                    max_z_metres: cylinder.max_z,
                })
                .collect(),
            appearance: Appearance::from(solid),
            physics: Physics::from(solid),
            collider: solid.collider.name().into(),
            simulation,
            geometry: (&solid.geometry).into(),
        },
        findings,
    })
}

impl From<&Geometry> for Shape {
    fn from(geometry: &Geometry) -> Self {
        match geometry {
            Geometry::Box(size) => Self::Box { size_metres: *size },
            Geometry::Sphere(radius) => Self::Sphere {
                radius_metres: *radius,
            },
            Geometry::Cylinder { radius, length } => Self::Cylinder {
                radius_metres: *radius,
                length_metres: *length,
            },
            Geometry::Capsule { radius, length } => Self::Capsule {
                radius_metres: *radius,
                length_metres: *length,
            },
            Geometry::Imported {
                asset,
                scale,
                up,
                forward,
            } => Self::Imported {
                asset: asset.clone(),
                scale: *scale,
                up: up.name().into(),
                forward: forward.name().into(),
            },
        }
    }
}
