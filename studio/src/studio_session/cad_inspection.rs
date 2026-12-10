//! Read-only CAD history from one resolved authoring capture.

use super::document_edit::appearance::Appearance;
use super::document_edit::cad::history::Field as LengthField;
use super::document_edit::cad::sketch::Sketch as EditableSketch;
use super::document_edit::physics::Physics;
use crate::assets::EdgeReference;
use phoxal_geometry::assembly::{Address, Graph};
use phoxal_tooling::{
    resolution::{DefinitionSource, ResolvedRoot},
    source::{
        CadBase, CadEdgeTreatment, CadGeometry, CadHoleCenter, CadLength, CadOperation, CadProfile,
        CadRepetition, CadSketchPlane, CadSweepOperation, Definition, Geometry, Kind, Pose,
    },
};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Report {
    root: Source,
    owner: Source,
    solid: Solid,
    findings: Vec<Finding>,
}

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct SketchCatalog {
    owner: Source,
    parameters: Vec<Parameter>,
    sketches: Vec<EditableSketch>,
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
    Cad(Box<History>),
}

#[derive(Debug, Serialize, Deserialize)]
struct History {
    parameters: Vec<Parameter>,
    sketches: Vec<Sketch>,
    base: Base,
    features: Vec<Feature>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Parameter {
    name: String,
    value: Length,
}

#[derive(Debug, Serialize, Deserialize)]
struct Length {
    expression: String,
    metres: f64,
}

impl From<&CadLength> for Length {
    fn from(value: &CadLength) -> Self {
        Self {
            expression: value.expression().into(),
            metres: value.metres(),
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
struct Sketch {
    id: String,
    profile_id: String,
    solid_from_component: Frame,
    plane: Plane,
    offset: Length,
    profile: Profile,
    cutouts: Vec<Profile>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Plane {
    Principal { plane: String },
    Custom { pose: Frame },
}

impl From<CadSketchPlane> for Plane {
    fn from(plane: CadSketchPlane) -> Self {
        match plane {
            CadSketchPlane::Principal(plane) => Self::Principal {
                plane: plane.name().into(),
            },
            CadSketchPlane::Custom(pose) => Self::Custom { pose: pose.into() },
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Profile {
    Rectangle,
    Circle,
    Polygon,
    Contour,
}

impl From<&CadProfile> for Profile {
    fn from(profile: &CadProfile) -> Self {
        match profile {
            CadProfile::Rectangle { .. } => Self::Rectangle,
            CadProfile::Circle { .. } => Self::Circle,
            CadProfile::Polygon(_) => Self::Polygon,
            CadProfile::Contour(_) => Self::Contour,
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
struct Base {
    id: String,
    kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    sketch: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    profile: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    asset: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    sweep: Option<Sweep>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Feature {
    id: String,
    kind: String,
    suppressed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    sketch: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    profile: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    point: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    center_m: Option<[f64; 2]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    mode: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reference_feature: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    placement: Option<RepetitionPlacement>,
    #[serde(skip_serializing_if = "Option::is_none")]
    finish: Option<Finish>,
    #[serde(skip_serializing_if = "Option::is_none")]
    sweep: Option<Sweep>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    editable_lengths: Vec<EditableLength>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    used_by: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize)]
struct EditableLength {
    field: LengthField,
    value: Length,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Sweep {
    Extrude {
        depth: Length,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        symmetric: bool,
    },
    Revolve {
        axis: String,
        axis_offset: Length,
        angle_expression: String,
        angle_deg: f64,
    },
    RevolveAboutLine {
        line: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        axis_sketch: Option<String>,
        edge: usize,
        #[serde(skip_serializing_if = "Option::is_none")]
        project_axis: Option<bool>,
        angle_expression: String,
        angle_deg: f64,
    },
    RevolveAboutSolidGeometry {
        solid: String,
        geometry: String,
        point_m: [f64; 3],
        direction: [f64; 3],
        project_axis: bool,
        angle_expression: String,
        angle_deg: f64,
    },
}

impl From<&CadSweepOperation> for Sweep {
    fn from(operation: &CadSweepOperation) -> Self {
        match operation {
            CadSweepOperation::Extrude { depth, symmetric } => Self::Extrude {
                symmetric: *symmetric,
                depth: depth.into(),
            },
            CadSweepOperation::Revolve {
                axis,
                offset,
                angle,
            } => Self::Revolve {
                axis: axis.name().into(),
                axis_offset: offset.into(),
                angle_expression: angle.expression().into(),
                angle_deg: angle.radians().to_degrees(),
            },
            CadSweepOperation::RevolveAboutLine {
                line: crate::source::CadRevolutionReference::Sketch(line),
                project_axis,
                angle,
            } => Self::RevolveAboutLine {
                line: line.segment.owner.to_string(),
                axis_sketch: line.sketch.as_ref().map(ToString::to_string),
                edge: line.segment.edge + 1,
                project_axis: (!project_axis).then_some(false),
                angle_expression: angle.expression().into(),
                angle_deg: angle.radians().to_degrees(),
            },
            CadSweepOperation::RevolveAboutLine {
                line: crate::source::CadRevolutionReference::Solid(axis),
                project_axis,
                angle,
            } => Self::RevolveAboutSolidGeometry {
                solid: axis.solid.to_string(),
                geometry: axis.kind.name().into(),
                point_m: axis.point,
                direction: axis.direction.vector(),
                project_axis: *project_axis,
                angle_expression: angle.expression().into(),
                angle_deg: angle.radians().to_degrees(),
            },
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Finish {
    Fillet {
        edges: Vec<EdgeReference>,
        radius: Length,
    },
    Chamfer {
        edges: Vec<EdgeReference>,
        distance: Length,
    },
    Shell {
        openings: Vec<String>,
        thickness: Length,
    },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum RepetitionPlacement {
    Mirror {
        plane: RepetitionDirection,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        plane_distance_m: Option<f64>,
        offset: Length,
    },
    LinearPattern {
        axis: RepetitionDirection,
        count: u8,
        spacing: Length,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        second: Option<LinearDirection>,
    },
    CircularPattern {
        axis: RepetitionDirection,
        count: u8,
        center_m: [f64; 3],
        sweep_deg: f64,
    },
}

#[derive(Debug, Serialize, Deserialize)]
struct LinearDirection {
    axis: RepetitionDirection,
    count: u8,
    spacing: Length,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(untagged)]
enum RepetitionDirection {
    Principal(String),
    Vector([f64; 3]),
}

impl From<crate::source::CadPatternAxis> for RepetitionDirection {
    fn from(axis: crate::source::CadPatternAxis) -> Self {
        match axis {
            crate::source::CadPatternAxis::Principal(axis) => Self::Principal(axis.name().into()),
            crate::source::CadPatternAxis::Custom(direction) => Self::Vector(direction.vector()),
        }
    }
}

impl From<&CadRepetition> for RepetitionPlacement {
    fn from(placement: &CadRepetition) -> Self {
        match placement {
            CadRepetition::Mirror { plane, offset } => {
                let (plane, plane_distance_m) = match plane {
                    crate::source::CadMirrorPlane::Principal(plane) => {
                        (RepetitionDirection::Principal(plane.name().into()), None)
                    }
                    crate::source::CadMirrorPlane::Face { normal, distance_m } => (
                        RepetitionDirection::Vector(normal.vector()),
                        Some(*distance_m),
                    ),
                };
                Self::Mirror {
                    plane,
                    plane_distance_m,
                    offset: offset.into(),
                }
            }
            CadRepetition::Linear {
                axis,
                count,
                spacing,
                second,
            } => Self::LinearPattern {
                axis: (*axis).into(),
                count: *count,
                spacing: spacing.into(),
                second: second.as_ref().map(|direction| LinearDirection {
                    axis: direction.axis.into(),
                    count: direction.count,
                    spacing: (&direction.spacing).into(),
                }),
            },
            CadRepetition::Circular {
                axis,
                count,
                center,
                angle,
            } => Self::CircularPattern {
                axis: (*axis).into(),
                count: *count,
                center_m: *center,
                sweep_deg: angle.radians().to_degrees(),
            },
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Finding {
    AssetUnavailable { asset: String, message: String },
    InitialPoseUnavailable { message: String },
}

pub(super) fn inspect(
    root: &ResolvedRoot,
    address: &str,
    frames: Option<&crate::assembly::MountFrames>,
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
    // A partially parsed feature list cannot be reported as the complete authored history.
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
    let graph = match frames {
        Some(frames) => Graph::build_for_exchange_with_mount_frames(root, frames),
        None => crate::assets::mount_frames::exchange_graph(
            root,
            &std::sync::atomic::AtomicBool::new(false),
        )?,
    };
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
            geometry: (&solid.geometry).into(),
        },
        findings,
    })
}

pub(super) fn sketch_catalog(root: &ResolvedRoot) -> Result<SketchCatalog, String> {
    let owner = &root.definitions[&root.entry];
    let document = &owner.document;
    let Definition::Assembly(component) = document.definition() else {
        return Err("Choose an integrated Component to inspect its Sketches.".into());
    };
    if document.kind() != Kind::Component || document.is_composite_component() {
        return Err("Choose an integrated Component to inspect its Sketches.".into());
    }
    if let Some(issue) = document.issues().iter().find(|issue| {
        document
            .syntax()
            .elements()
            .get(issue.element)
            .is_some_and(|element| matches!(element.name(), "sketch" | "cad_parameter"))
    }) {
        return Err(issue.diagnostic.to_string());
    }
    Ok(SketchCatalog {
        owner: owner.into(),
        parameters: component
            .cad_parameters
            .iter()
            .map(|parameter| Parameter {
                name: parameter.name.clone(),
                value: (&parameter.value).into(),
            })
            .collect(),
        sketches: component
            .sketches
            .iter()
            .map(EditableSketch::from)
            .collect(),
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
            Geometry::Cad(cad) => Self::Cad(Box::new(cad.as_ref().into())),
        }
    }
}

impl From<&CadGeometry> for History {
    fn from(cad: &CadGeometry) -> Self {
        let (kind, base_sweep, asset) = match &cad.base {
            CadBase::Box { .. } => ("box", None, None),
            CadBase::Cylinder { .. } => ("cylinder", None, None),
            CadBase::Step { asset, .. } => ("step", None, Some(asset.clone())),
            CadBase::Sweep { sweep, .. } => (sweep.operation.name(), Some(sweep), None),
        };
        Self {
            parameters: cad
                .parameters
                .iter()
                .map(|parameter| Parameter {
                    name: parameter.name.clone(),
                    value: (&parameter.value).into(),
                })
                .collect(),
            sketches: cad
                .sweeps()
                .map(|sweep| {
                    let sketch = sweep.evaluated_sketch();
                    Sketch {
                        id: sweep.binding.sketch.to_string(),
                        profile_id: sweep.binding.profile.to_string(),
                        solid_from_component: sweep.binding.solid_from_component.into(),
                        plane: sketch.plane.into(),
                        offset: (&sketch.offset).into(),
                        profile: (&sketch.profile).into(),
                        cutouts: sketch.cutouts.iter().map(Profile::from).collect(),
                    }
                })
                .collect(),
            base: Base {
                id: cad.base.id().to_string(),
                kind: kind.into(),
                sketch: base_sweep.map(|sweep| sweep.binding.sketch.to_string()),
                profile: base_sweep.map(|sweep| sweep.binding.profile.to_string()),
                asset,
                sweep: base_sweep.map(|sweep| (&sweep.operation).into()),
            },
            features: cad
                .features
                .iter()
                .map(|feature| {
                    let (binding, mode, reference_feature, placement, finish) = match &feature
                        .operation
                    {
                        CadOperation::Sweep { sweep, mode } => (
                            Some(&sweep.binding),
                            Some(mode.name().into()),
                            None,
                            None,
                            None,
                        ),
                        CadOperation::EdgeTreatment {
                            base,
                            edges,
                            treatment,
                        } => {
                            let edges = edges.iter().map(EdgeReference::from).collect();
                            let finish = match treatment {
                                CadEdgeTreatment::Fillet(radius) => Finish::Fillet {
                                    edges,
                                    radius: radius.into(),
                                },
                                CadEdgeTreatment::Chamfer(distance) => Finish::Chamfer {
                                    edges,
                                    distance: distance.into(),
                                },
                            };
                            (None, None, Some(base.to_string()), None, Some(finish))
                        }
                        CadOperation::Shell {
                            base,
                            openings,
                            thickness,
                        } => {
                            let finish = Finish::Shell {
                                openings: openings.iter().map(|side| side.name().into()).collect(),
                                thickness: thickness.into(),
                            };
                            (None, None, Some(base.to_string()), None, Some(finish))
                        }
                        CadOperation::Repeat { source, placement } => (
                            None,
                            None,
                            Some(source.to_string()),
                            Some(placement.into()),
                            None,
                        ),
                        CadOperation::Hole { .. } => (None, None, None, None, None),
                    };
                    let (center_m, point_binding) = match &feature.operation {
                        CadOperation::Hole { center, .. } => (
                            Some(center.metres()),
                            match center {
                                CadHoleCenter::SketchPoint { binding, .. } => Some(binding),
                                CadHoleCenter::Coordinates(_) => None,
                            },
                        ),
                        _ => (None, None),
                    };
                    Feature {
                        id: feature.id.to_string(),
                        kind: feature.operation.name().into(),
                        suppressed: feature.suppressed,
                        sketch: binding
                            .map(|value| value.sketch.to_string())
                            .or_else(|| point_binding.map(|value| value.sketch.to_string())),
                        profile: binding.map(|value| value.profile.to_string()),
                        point: point_binding.map(|value| value.point.to_string()),
                        center_m,
                        mode,
                        reference_feature,
                        placement,
                        finish,
                        sweep: match &feature.operation {
                            CadOperation::Sweep { sweep, .. } => Some((&sweep.operation).into()),
                            _ => None,
                        },
                        editable_lengths: feature
                            .operation
                            .lengths()
                            .into_iter()
                            .map(|(field, value)| EditableLength {
                                field: field.into(),
                                value: value.into(),
                            })
                            .collect(),
                        used_by: cad
                            .features
                            .iter()
                            .filter(|candidate| {
                                candidate.operation.repeated_source() == Some(feature.id())
                            })
                            .map(|dependent| dependent.id().to_string())
                            .collect(),
                    }
                })
                .collect(),
        }
    }
}
