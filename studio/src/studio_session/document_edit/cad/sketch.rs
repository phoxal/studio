//! Save a Component-owned Sketch independently of its Solid consumers.

use super::{Plane, component};
use crate::source::{
    CadContour, CadContourAxis, CadContourSegment, CadLength, CadPlane, CadProfile, CadSketchPlane,
    ComponentSketch, Edit, Pose, SketchBoundaryRef, SketchCircle, SketchConstructionLine,
    SketchEqualDiameters, SketchLineConstraint, SketchLineRelation, SketchOffset, SketchPath,
    SketchPathSegment, SketchPoint, SketchPointSymmetry, SketchProfile, SketchSegmentRef,
    SketchSymmetryAxis, SketchTangentArc, SourceDocument,
};
use phoxal::model::identity::ObjectId;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const MIN_POINTS: usize = 3;
const MAX_POINTS: usize = 64;

/// Save or replace one independent Sketch by local ID. Existing features follow its profile IDs.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(in crate::studio_session) struct Sketch {
    sketch: String,
    label: String,
    plane: SketchPlane,
    /// Signed offset from the specified plane. Omit for zero.
    offset: Option<String>,
    #[schemars(length(max = ComponentSketch::MAX_PROFILES))]
    profiles: Vec<Region>,
    /// Omit to keep existing construction lines, or send an empty array to clear them.
    #[schemars(length(max = ComponentSketch::MAX_CONSTRUCTION_LINES))]
    construction_lines: Option<Vec<ConstructionLine>>,
    /// Omit to keep existing open paths, or send an empty array to clear them.
    #[schemars(length(max = ComponentSketch::MAX_OPEN_PATHS))]
    open_paths: Option<Vec<OpenPath>>,
    /// Omit to keep existing points, or send an empty array to clear them.
    #[schemars(length(max = ComponentSketch::MAX_POINTS))]
    #[serde(skip_serializing_if = "Option::is_none")]
    points: Option<Vec<Point>>,
    /// Omit to keep the existing point symmetries.
    #[schemars(length(max = ComponentSketch::MAX_POINT_SYMMETRIES))]
    #[serde(skip_serializing_if = "Option::is_none")]
    point_symmetries: Option<Vec<PointSymmetry>>,
    /// Omit to keep Equal relationships on the same boundaries.
    /// If a referenced cutout changes, supply the replacement relationships or an empty array.
    equal_diameters: Option<Vec<[Circle; 2]>>,
    /// Omit to keep line relationships on the same geometry.
    /// If a referenced polygon, contour or open path changes, supply the replacement relationships or an empty array.
    #[schemars(length(max = ComponentSketch::MAX_LINE_CONSTRAINTS))]
    line_constraints: Option<Vec<LineConstraint>>,
    /// Omit to keep existing offset relationships, or send an empty array to detach them.
    #[schemars(length(max = ComponentSketch::MAX_OFFSETS))]
    #[serde(skip_serializing_if = "Option::is_none")]
    offsets: Option<Vec<Offset>>,
    /// Omit to keep existing tangent arcs, or send an empty array to detach them.
    #[schemars(length(max = ComponentSketch::MAX_OPEN_PATHS))]
    #[serde(skip_serializing_if = "Option::is_none")]
    tangent_arcs: Option<Vec<TangentArc>>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct TangentArc {
    source: String,
    #[serde(default)]
    at_start: bool,
    target: String,
}

impl TangentArc {
    fn authored(self) -> Result<SketchTangentArc, String> {
        Ok(SketchTangentArc {
            source: ObjectId::new(self.source).map_err(|error| error.to_string())?,
            at_start: self.at_start,
            target: ObjectId::new(self.target).map_err(|error| error.to_string())?,
        })
    }
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Offset {
    source: BoundaryAddress,
    /// Optional one-based source segment position for a single-curve offset.
    source_edge: Option<usize>,
    target: BoundaryAddress,
    /// Signed length toward the left of the source's ordered geometry.
    distance: String,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct BoundaryAddress {
    owner: String,
    /// Optional one-based cutout position within the named profile.
    cutout: Option<usize>,
}

impl Offset {
    fn authored(self, values: &BTreeMap<String, f64>) -> Result<SketchOffset, String> {
        let boundary = |address: BoundaryAddress| {
            Ok::<_, String>(SketchBoundaryRef {
                owner: ObjectId::new(address.owner).map_err(|error| error.to_string())?,
                cutout: address
                    .cutout
                    .map(|i| i.checked_sub(1).ok_or("Cutouts start at 1"))
                    .transpose()?,
            })
        };
        Ok(SketchOffset {
            source: boundary(self.source)?,
            edge: self
                .source_edge
                .map(|i| i.checked_sub(1).ok_or("Segments start at 1"))
                .transpose()?,
            target: boundary(self.target)?,
            distance: CadLength::parse_expression(&self.distance, values)?,
        })
    }

    fn from_source(relation: &SketchOffset) -> Self {
        let address = |reference: &SketchBoundaryRef| BoundaryAddress {
            owner: reference.owner.to_string(),
            cutout: reference.cutout.map(|i| i + 1),
        };
        Self {
            source: address(&relation.source),
            source_edge: relation.edge.map(|i| i + 1),
            target: address(&relation.target),
            distance: relation.distance.expression().into(),
        }
    }
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct LineConstraint {
    kind: LineRelation,
    reference: SegmentAddress,
    driven: SegmentAddress,
    #[serde(default)]
    reversed: bool,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum LineRelation {
    Parallel,
    Perpendicular,
    Equal,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SegmentAddress {
    owner: String,
    /// One-based segment position. Use 1 for a construction line.
    edge: usize,
}

impl SegmentAddress {
    fn authored(self) -> Result<SketchSegmentRef, String> {
        Ok(SketchSegmentRef {
            owner: ObjectId::new(self.owner).map_err(|error| error.to_string())?,
            edge: self.edge.checked_sub(1).ok_or("Segments start at 1")?,
        })
    }

    fn from_source(member: &SketchSegmentRef) -> Self {
        Self {
            owner: member.owner.to_string(),
            edge: member.edge + 1,
        }
    }
}

impl LineConstraint {
    fn authored(self) -> Result<SketchLineConstraint, String> {
        Ok(SketchLineConstraint {
            relation: match self.kind {
                LineRelation::Parallel => SketchLineRelation::Parallel,
                LineRelation::Perpendicular => SketchLineRelation::Perpendicular,
                LineRelation::Equal => SketchLineRelation::Equal,
            },
            reference: self.reference.authored()?,
            driven: self.driven.authored()?,
            reversed: self.reversed,
        })
    }

    fn from_source(constraint: &SketchLineConstraint) -> Self {
        Self {
            kind: match constraint.relation {
                SketchLineRelation::Parallel => LineRelation::Parallel,
                SketchLineRelation::Perpendicular => LineRelation::Perpendicular,
                SketchLineRelation::Equal => LineRelation::Equal,
            },
            reference: SegmentAddress::from_source(&constraint.reference),
            driven: SegmentAddress::from_source(&constraint.driven),
            reversed: constraint.reversed,
        }
    }
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Circle {
    profile: String,
    /// One-based cutout position. Omit for the outside boundary.
    cutout: Option<usize>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum SketchPlane {
    Principal {
        plane: Plane,
    },
    /// A fixed, Component-local plane frame. Positive local Z is its normal.
    Custom {
        position_m: [f64; 3],
        /// A unit quaternion in XYZW order.
        rotation_xyzw: [f64; 4],
    },
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Region {
    id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    exterior: Option<Profile>,
    #[serde(skip_serializing_if = "Option::is_none")]
    section_solid: Option<String>,
    /// With a source Solid, a signed stock side or an extrusion start or end denotes a projection.
    #[serde(skip_serializing_if = "Option::is_none")]
    section_face: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(length(max = ComponentSketch::MAX_OPEN_PATHS))]
    source_paths: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(length(max = SketchProfile::MAX_CUTOUTS))]
    cutouts: Vec<Profile>,
}

/// A material boundary in Sketch-plane coordinates.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(in crate::studio_session) enum Profile {
    Rectangle {
        width: String,
        height: String,
        center: Option<[String; 2]>,
    },
    Circle {
        diameter: String,
        center: Option<[String; 2]>,
    },
    Polygon {
        /// Vertices in order. The last vertex joins the first one.
        #[schemars(length(min = MIN_POINTS, max = MAX_POINTS))]
        points: Vec<[String; 2]>,
    },
    Contour {
        /// The next segment's start is this segment's end, including at closure.
        #[schemars(length(min = CadContour::MIN_SEGMENTS, max = CadContour::MAX_SEGMENTS))]
        segments: Vec<Segment>,
    },
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(in crate::studio_session) struct Segment {
    /// Two length expressions. A null coordinate inherits the value of its constrained group.
    start: [Option<String>; 2],
    /// A point on a circular arc. Omit for a straight segment.
    through: Option<[String; 2]>,
    axis: Option<ContourAxis>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum ContourAxis {
    Horizontal,
    Vertical,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ConstructionLine {
    id: String,
    start: [String; 2],
    end: [String; 2],
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Point {
    id: String,
    /// Exact coordinates for a free point, or the evaluated coordinates returned by inspection.
    #[serde(skip_serializing_if = "Option::is_none")]
    position: Option<[String; 2]>,
    /// Choose a Sketch segment to determine both coordinates.
    #[serde(skip_serializing_if = "Option::is_none")]
    midpoint: Option<SegmentAddress>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct PointSymmetry {
    first: String,
    second: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    axis: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    line: Option<SegmentAddress>,
}

impl PointSymmetry {
    fn authored(self) -> Result<SketchPointSymmetry, String> {
        Ok(SketchPointSymmetry {
            first: ObjectId::new(self.first).map_err(|error| error.to_string())?,
            second: ObjectId::new(self.second).map_err(|error| error.to_string())?,
            axis: match (self.axis.as_deref(), self.line) {
                (Some(axis), None) => {
                    SketchSymmetryAxis::parse(axis).ok_or("Use the x or y axis")?
                }
                (None, Some(line)) => SketchSymmetryAxis::Segment(line.authored()?),
                _ => return Err("Choose one origin axis or mirror line".into()),
            },
        })
    }
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct OpenPath {
    id: String,
    start: [String; 2],
    #[schemars(length(min = 1, max = SketchPath::MAX_SEGMENTS))]
    segments: Vec<PathSegment>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct PathSegment {
    end: [String; 2],
    through: Option<[String; 2]>,
}

impl Sketch {
    pub(in crate::studio_session) fn into_edit(
        self,
        document: &SourceDocument,
    ) -> Result<Edit, String> {
        let component = component(document)?;
        let id = ObjectId::new(self.sketch).map_err(|error| error.to_string())?;
        let previous = component.sketches.iter().find(|sketch| sketch.id == id);
        let values = component
            .cad_parameters
            .iter()
            .map(|parameter| (parameter.name.clone(), parameter.value.metres()))
            .collect();
        let mut profiles = Vec::with_capacity(self.profiles.len());
        for region in self.profiles {
            profiles.push(region.authored(&values)?);
        }
        let construction_lines = match self.construction_lines {
            Some(lines) => lines
                .into_iter()
                .map(|line| {
                    Ok(SketchConstructionLine {
                        id: ObjectId::new(line.id).map_err(|error| error.to_string())?,
                        start: coordinates(&line.start, &values)?,
                        end: coordinates(&line.end, &values)?,
                    })
                })
                .collect::<Result<_, String>>()?,
            None => previous.map_or_else(Vec::new, |sketch| sketch.construction_lines.clone()),
        };
        let open_paths = match self.open_paths {
            Some(paths) => paths
                .into_iter()
                .map(|path| path.authored(&values))
                .collect::<Result<_, _>>()?,
            None => previous.map_or_else(Vec::new, |sketch| sketch.open_paths.clone()),
        };
        let keep_points = self.points.is_none();
        let points = match self.points {
            Some(points) => points
                .into_iter()
                .map(|point| {
                    let midpoint = point.midpoint.map(SegmentAddress::authored).transpose()?;
                    let position = match point.position {
                        Some(position) => coordinates(&position, &values)?,
                        None if midpoint.is_some() => std::array::from_fn(|_| {
                            CadLength::literal_metres(0.).expect("valid zero length")
                        }),
                        None => {
                            return Err(
                                "Supply coordinates or midpoint geometry for the point.".into()
                            );
                        }
                    };
                    if midpoint.is_some() && position.iter().any(|length| !length.is_literal()) {
                        return Err("A midpoint point cannot have coordinate expressions.".into());
                    }
                    Ok(SketchPoint {
                        id: ObjectId::new(point.id).map_err(|error| error.to_string())?,
                        position,
                        midpoint,
                    })
                })
                .collect::<Result<_, String>>()?,
            None => previous.map_or_else(Vec::new, |sketch| sketch.points.clone()),
        };
        let keep_point_symmetries = self.point_symmetries.is_none();
        let point_symmetries = match self.point_symmetries {
            Some(relations) => relations
                .into_iter()
                .map(PointSymmetry::authored)
                .collect::<Result<_, _>>()?,
            None => previous.map_or_else(Vec::new, |sketch| sketch.point_symmetries.clone()),
        };
        let keep_equal_diameters = self.equal_diameters.is_none();
        let equal_diameters = match self.equal_diameters {
            Some(relations) => relations
                .into_iter()
                .map(|pair| {
                    let circle = |member: Circle| {
                        Ok::<_, String>(SketchCircle {
                            profile: ObjectId::new(member.profile)
                                .map_err(|error| error.to_string())?,
                            cutout: member
                                .cutout
                                .map(|index| index.checked_sub(1).ok_or("Cutouts start at 1"))
                                .transpose()?,
                        })
                    };
                    let [first, second] = pair;
                    Ok(SketchEqualDiameters([circle(first)?, circle(second)?]))
                })
                .collect::<Result<_, String>>()?,
            None => previous.map_or_else(Vec::new, |sketch| sketch.equal_diameters.clone()),
        };
        let plane = match self.plane {
            SketchPlane::Principal { plane } => CadSketchPlane::Principal(plane.into()),
            SketchPlane::Custom {
                position_m,
                rotation_xyzw,
            } => CadSketchPlane::Custom(Pose {
                position: position_m,
                rotation: rotation_xyzw,
            }),
        };
        let keep_line_constraints = self.line_constraints.is_none();
        let line_constraints = match self.line_constraints {
            Some(constraints) => constraints
                .into_iter()
                .map(LineConstraint::authored)
                .collect::<Result<_, _>>()?,
            None => previous.map_or_else(Vec::new, |sketch| sketch.line_constraints.clone()),
        };
        let inherit_offsets = self.offsets.is_none();
        let offsets = match self.offsets {
            Some(relations) => relations
                .into_iter()
                .map(|relation| relation.authored(&values))
                .collect::<Result<_, _>>()?,
            None => previous.map_or_else(Vec::new, |sketch| sketch.offsets.clone()),
        };
        let tangent_arcs = match self.tangent_arcs {
            Some(relations) => relations
                .into_iter()
                .map(TangentArc::authored)
                .collect::<Result<_, _>>()?,
            None => previous.map_or_else(Vec::new, |sketch| sketch.tangent_arcs.clone()),
        };
        let replacement = ComponentSketch {
            id,
            label: super::super::name_for_edit(self.label)?,
            plane,
            face_reference: previous
                .filter(|sketch| sketch.plane == plane)
                .and_then(|sketch| sketch.face_reference.clone()),
            offset: CadLength::parse_expression(self.offset.as_deref().unwrap_or("0 m"), &values)?,
            profiles,
            construction_lines,
            open_paths,
            points,
            point_symmetries,
            equal_diameters,
            line_constraints,
            offsets,
            tangent_arcs,
        };
        if let Some(previous) = previous {
            if keep_points {
                for segment in previous
                    .points
                    .iter()
                    .filter_map(|point| point.midpoint.as_ref())
                {
                    if !previous.preserves_midpoint_identity(&replacement, segment) {
                        return Err(format!(
                            "Cannot keep a midpoint on {} segment {} after replacing its geometry. Supply points for the intended segment or coordinates.",
                            segment.owner,
                            segment.edge + 1
                        ));
                    }
                }
            }
            if inherit_offsets {
                check_inherited_offsets(previous, &replacement)?;
            }
            check_inherited_relationships(
                previous,
                &replacement,
                keep_line_constraints,
                keep_equal_diameters,
            )?;
            if keep_point_symmetries {
                for line in previous
                    .point_symmetries
                    .iter()
                    .filter_map(|relation| relation.axis.segment())
                {
                    if !previous.preserves_segment_identity(&replacement, line) {
                        return Err(format!(
                            "Cannot keep the mirror line on {} segment {} after replacing its geometry. Supply point_symmetries for the intended line, or [] to detach it.",
                            line.owner,
                            line.edge + 1
                        ));
                    }
                }
            }
        }
        Ok(Edit::UpsertSketch(replacement))
    }
}

fn check_inherited_relationships(
    previous: &ComponentSketch,
    replacement: &ComponentSketch,
    keep_line_constraints: bool,
    keep_equal_diameters: bool,
) -> Result<(), String> {
    if keep_line_constraints {
        for constraint in &previous.line_constraints {
            for segment in [&constraint.reference, &constraint.driven] {
                if !previous.preserves_segment_identity(replacement, segment) {
                    return Err(format!(
                        "Cannot keep the line relationship on {} segment {} after replacing its geometry. Supply line_constraints for the intended segments, or [] to clear them.",
                        segment.owner,
                        segment.edge + 1,
                    ));
                }
            }
        }
    }
    if keep_equal_diameters {
        for circle in previous.equal_diameters.iter().flat_map(|pair| &pair.0) {
            if !previous.preserves_circle_identity(replacement, circle) {
                let target = circle.cutout.map_or_else(
                    || circle.profile.to_string(),
                    |index| format!("{} cutout {}", circle.profile, index + 1),
                );
                return Err(format!(
                    "Cannot keep the Equal diameter relationship on {target} after replacing its geometry. Supply equal_diameters for the intended circles, or [] to clear them.",
                ));
            }
        }
    }
    Ok(())
}

fn check_inherited_offsets(
    previous: &ComponentSketch,
    replacement: &ComponentSketch,
) -> Result<(), String> {
    for relation in &previous.offsets {
        for reference in [&relation.source, &relation.target] {
            let Some(index) = reference.cutout else {
                continue;
            };
            let old = previous.profiles.iter().find(|p| p.id == reference.owner);
            let new = replacement
                .profiles
                .iter()
                .find(|p| p.id == reference.owner);
            if !old.zip(new).is_some_and(|(old, new)| {
                new.cutouts.len() == old.cutouts.len()
                    && (new.cutouts[index] == old.cutouts[index]
                        || !new
                            .cutouts
                            .iter()
                            .any(|cutout| cutout == &old.cutouts[index]))
            }) {
                return Err(format!(
                    "Cannot keep the offset on {} cutout {} after replacing its geometry. Supply offsets for the intended boundaries, or [] to detach them.",
                    reference.owner,
                    index + 1,
                ));
            }
        }
        if let Some(edge) = relation.edge
            && relation.source.cutout.is_none()
        {
            let owner = &relation.source.owner;
            let path_unchanged = previous
                .open_paths
                .iter()
                .find(|p| &p.id == owner)
                .is_some_and(|path| replacement.open_paths.contains(path));
            let exterior = |sketch: &ComponentSketch| {
                sketch
                    .profiles
                    .iter()
                    .position(|profile| &profile.id == owner)
            };
            let profile_unchanged =
                exterior(previous)
                    .zip(exterior(replacement))
                    .is_some_and(|(old, new)| {
                        let old = &previous.profiles[old].exterior;
                        let new = &replacement.profiles[new].exterior;
                        old == new
                            || matches!(
                                (old, new),
                                (CadProfile::Rectangle { .. }, CadProfile::Rectangle { .. })
                            )
                    });
            if !path_unchanged && !profile_unchanged {
                return Err(format!(
                    "Cannot keep the offset on {owner} segment {} after replacing its geometry. Supply offsets for the intended boundaries, or [] to detach them.",
                    edge + 1,
                ));
            }
        }
    }
    Ok(())
}

impl From<&ComponentSketch> for Sketch {
    fn from(sketch: &ComponentSketch) -> Self {
        let plane = match sketch.plane {
            CadSketchPlane::Principal(plane) => SketchPlane::Principal {
                plane: match plane {
                    CadPlane::Xy => Plane::Xy,
                    CadPlane::Xz => Plane::Xz,
                    CadPlane::Yz => Plane::Yz,
                },
            },
            CadSketchPlane::Custom(pose) => SketchPlane::Custom {
                position_m: pose.position,
                rotation_xyzw: pose.rotation,
            },
        };
        Self {
            sketch: sketch.id.to_string(),
            label: sketch.label.clone(),
            plane,
            offset: Some(sketch.offset.expression().into()),
            profiles: sketch
                .profiles
                .iter()
                .map(|profile| Region {
                    id: profile.id.to_string(),
                    section_solid: profile.section.as_ref().map(|link| link.solid.to_string()),
                    section_face: profile
                        .section
                        .as_ref()
                        .and_then(|link| link.face)
                        .map(|face| face.name().into()),
                    exterior: profile
                        .source_paths
                        .is_empty()
                        .then(|| (&profile.exterior).into()),
                    source_paths: profile
                        .source_paths
                        .iter()
                        .map(ObjectId::to_string)
                        .collect(),
                    cutouts: profile.cutouts.iter().map(Profile::from).collect(),
                })
                .collect(),
            construction_lines: Some(
                sketch
                    .construction_lines
                    .iter()
                    .map(|line| ConstructionLine {
                        id: line.id.to_string(),
                        start: expressions(&line.start),
                        end: expressions(&line.end),
                    })
                    .collect(),
            ),
            open_paths: Some(
                sketch
                    .open_paths
                    .iter()
                    .map(|path| OpenPath {
                        id: path.id.to_string(),
                        start: expressions(&path.start),
                        segments: path
                            .segments
                            .iter()
                            .map(|segment| PathSegment {
                                end: expressions(&segment.end),
                                through: segment.through.as_ref().map(expressions),
                            })
                            .collect(),
                    })
                    .collect(),
            ),
            points: (!sketch.points.is_empty()).then(|| {
                sketch
                    .points
                    .iter()
                    .map(|point| Point {
                        id: point.id.to_string(),
                        position: Some(expressions(&point.position)),
                        midpoint: point.midpoint.as_ref().map(SegmentAddress::from_source),
                    })
                    .collect()
            }),
            point_symmetries: (!sketch.point_symmetries.is_empty()).then(|| {
                sketch
                    .point_symmetries
                    .iter()
                    .map(|relation| PointSymmetry {
                        first: relation.first.to_string(),
                        second: relation.second.to_string(),
                        axis: relation.axis.name().map(str::to_owned),
                        line: relation.axis.segment().map(SegmentAddress::from_source),
                    })
                    .collect()
            }),
            equal_diameters: Some(
                sketch
                    .equal_diameters
                    .iter()
                    .map(|relation| {
                        relation.0.each_ref().map(|member| Circle {
                            profile: member.profile.to_string(),
                            cutout: member.cutout.map(|index| index + 1),
                        })
                    })
                    .collect(),
            ),
            offsets: (!sketch.offsets.is_empty())
                .then(|| sketch.offsets.iter().map(Offset::from_source).collect()),
            tangent_arcs: (!sketch.tangent_arcs.is_empty()).then(|| {
                sketch
                    .tangent_arcs
                    .iter()
                    .map(|relation| TangentArc {
                        source: relation.source.to_string(),
                        at_start: relation.at_start,
                        target: relation.target.to_string(),
                    })
                    .collect()
            }),
            line_constraints: Some(
                sketch
                    .line_constraints
                    .iter()
                    .map(LineConstraint::from_source)
                    .collect(),
            ),
        }
    }
}

impl From<&CadProfile> for Profile {
    fn from(profile: &CadProfile) -> Self {
        match profile {
            CadProfile::Rectangle {
                center,
                size: [width, height],
            } => Self::Rectangle {
                width: width.expression().into(),
                height: height.expression().into(),
                center: Some(expressions(center)),
            },
            CadProfile::Circle { center, diameter } => Self::Circle {
                diameter: diameter.expression().into(),
                center: Some(expressions(center)),
            },
            CadProfile::Polygon(points) => Self::Polygon {
                points: points.iter().map(expressions).collect(),
            },
            CadProfile::Contour(contour) => Self::Contour {
                segments: contour
                    .segments()
                    .iter()
                    .map(|segment| Segment {
                        start: segment
                            .start
                            .each_ref()
                            .map(|value| value.as_ref().map(|value| value.expression().into())),
                        through: segment.through.as_ref().map(expressions),
                        axis: match segment.axis {
                            Some(CadContourAxis::Horizontal) => Some(ContourAxis::Horizontal),
                            Some(CadContourAxis::Vertical) => Some(ContourAxis::Vertical),
                            None => None,
                        },
                    })
                    .collect(),
            },
        }
    }
}

fn expressions(point: &[CadLength; 2]) -> [String; 2] {
    point.each_ref().map(|value| value.expression().into())
}

impl Region {
    fn authored(self, values: &BTreeMap<String, f64>) -> Result<SketchProfile, String> {
        let id = ObjectId::new(self.id).map_err(|error| error.to_string())?;
        let outline = match (self.exterior, self.source_paths.is_empty()) {
            (Some(outline), true) => outline
                .authored(values)
                .map_err(|error| format!("Profile {id}. {error}"))?,
            (None, false) => CadProfile::Polygon(Vec::new()),
            _ => return Err(format!("Profile {id}. Supply an exterior or source paths.")),
        };
        let cutouts = self
            .cutouts
            .into_iter()
            .enumerate()
            .map(|(index, cutout)| {
                cutout
                    .authored(values)
                    .map_err(|error| format!("Profile {id}, cutout {}. {error}", index + 1))
            })
            .collect::<Result<_, _>>()?;
        let section = match (self.section_solid, self.section_face) {
            (Some(solid), face) => Some(crate::source::SketchSectionLink {
                solid: ObjectId::new(solid).map_err(|error| error.to_string())?,
                face: face
                    .as_deref()
                    .map(|name| {
                        crate::source::SketchProjectedFace::parse(name)
                            .ok_or("Choose a stock side or an extrusion end.")
                    })
                    .transpose()?,
                problem: None,
            }),
            (None, Some(_)) => {
                return Err(format!(
                    "Profile {id}. A linked face requires a source Solid."
                ));
            }
            (None, None) => None,
        };
        Ok(SketchProfile {
            id,
            exterior: outline,
            cutouts,
            section,
            source_paths: self
                .source_paths
                .into_iter()
                .map(|path| ObjectId::new(path).map_err(|error| error.to_string()))
                .collect::<Result<_, _>>()?,
        })
    }
}

impl OpenPath {
    fn authored(self, values: &BTreeMap<String, f64>) -> Result<SketchPath, String> {
        let id = ObjectId::new(self.id).map_err(|error| error.to_string())?;
        if !(1..=SketchPath::MAX_SEGMENTS).contains(&self.segments.len()) {
            return Err(format!(
                "Open path {id} needs 1 to {} segments.",
                SketchPath::MAX_SEGMENTS
            ));
        }
        let segments = self
            .segments
            .into_iter()
            .map(|segment| {
                Ok(SketchPathSegment {
                    end: coordinates(&segment.end, values)?,
                    through: segment
                        .through
                        .as_ref()
                        .map(|point| coordinates(point, values))
                        .transpose()?,
                })
            })
            .collect::<Result<_, String>>()?;
        Ok(SketchPath {
            id,
            start: coordinates(&self.start, values)?,
            segments,
        })
    }
}

impl Profile {
    pub(super) fn authored(self, values: &BTreeMap<String, f64>) -> Result<CadProfile, String> {
        let center_at = |center: Option<[String; 2]>| {
            if let Some(point) = center {
                coordinates(&point, values).map_err(|error| format!("Profile center. {error}"))
            } else {
                let zero = CadLength::literal_metres(0.).expect("Valid profile origin");
                Ok([zero.clone(), zero])
            }
        };
        match self {
            Self::Rectangle {
                width,
                height,
                center,
            } => Ok(CadProfile::Rectangle {
                center: center_at(center)?,
                size: [
                    positive_length("Rectangle width", &width, values)?,
                    positive_length("Rectangle height", &height, values)?,
                ],
            }),
            Self::Circle { diameter, center } => Ok(CadProfile::Circle {
                center: center_at(center)?,
                diameter: positive_length("Circle diameter", &diameter, values)?,
            }),
            Self::Polygon { points } => {
                if !(MIN_POINTS..=MAX_POINTS).contains(&points.len()) {
                    return Err(format!(
                        "Use {MIN_POINTS} to {MAX_POINTS} polygon vertices."
                    ));
                }
                let points = points
                    .iter()
                    .enumerate()
                    .map(|(index, point)| {
                        coordinates(point, values)
                            .map_err(|error| format!("Polygon vertex {}. {error}", index + 1))
                    })
                    .collect::<Result<_, _>>()?;
                Ok(CadProfile::Polygon(points))
            }
            Self::Contour { segments } => {
                let segments = segments
                    .into_iter()
                    .map(|segment| {
                        let [first, second] = segment.start.map(|value| {
                            value
                                .as_deref()
                                .map(|value| CadLength::parse_expression(value, values))
                                .transpose()
                        });
                        Ok(CadContourSegment {
                            start: [first?, second?],
                            through: segment
                                .through
                                .as_ref()
                                .map(|point| coordinates(point, values))
                                .transpose()?,
                            axis: match segment.axis {
                                Some(ContourAxis::Horizontal) => Some(CadContourAxis::Horizontal),
                                Some(ContourAxis::Vertical) => Some(CadContourAxis::Vertical),
                                None => None,
                            },
                        })
                    })
                    .collect::<Result<_, String>>()?;
                CadContour::new(segments)
                    .map(CadProfile::Contour)
                    .map_err(|error| error.to_string())
            }
        }
    }
}

fn coordinates(
    [first, second]: &[String; 2],
    values: &BTreeMap<String, f64>,
) -> Result<[CadLength; 2], String> {
    Ok([
        CadLength::parse_expression(first, values)?,
        CadLength::parse_expression(second, values)?,
    ])
}

pub(super) fn positive_length(
    field: &str,
    expression: &str,
    values: &BTreeMap<String, f64>,
) -> Result<CadLength, String> {
    let length = CadLength::parse_expression(expression, values)
        .map_err(|error| format!("{field}. {error}"))?;
    if length.metres() < 1e-6 {
        return Err(format!("{field} must be from 1 µm to 1,000 m."));
    }
    Ok(length)
}
