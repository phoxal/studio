//! Save a Component-owned Sketch independently of its Solid consumers.

use super::{Plane, component};
use crate::source::{
    CadContour, CadContourAxis, CadContourSegment, CadLength, CadPlane, CadProfile, CadSketchPlane,
    ComponentSketch, Edit, Pose, SketchCircle, SketchConstructionLine, SketchEqualDiameters,
    SketchLineConstraint, SketchLineRelation, SketchPath, SketchPathSegment, SketchProfile,
    SketchSegmentRef, SourceDocument,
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
    /// Omit to keep Equal relationships on the same boundaries.
    /// If a referenced cutout changes, supply the replacement relationships or an empty array.
    equal_diameters: Option<Vec<[Circle; 2]>>,
    /// Omit to keep line relationships on the same geometry.
    /// If a referenced polygon, contour or open path changes, supply the replacement relationships or an empty array.
    #[schemars(length(max = ComponentSketch::MAX_LINE_CONSTRAINTS))]
    line_constraints: Option<Vec<LineConstraint>>,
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

impl LineConstraint {
    fn authored(self) -> Result<SketchLineConstraint, String> {
        let segment = |member: SegmentAddress| {
            Ok::<_, String>(SketchSegmentRef {
                owner: ObjectId::new(member.owner).map_err(|error| error.to_string())?,
                edge: member.edge.checked_sub(1).ok_or("Segments start at 1")?,
            })
        };
        Ok(SketchLineConstraint {
            relation: match self.kind {
                LineRelation::Parallel => SketchLineRelation::Parallel,
                LineRelation::Perpendicular => SketchLineRelation::Perpendicular,
                LineRelation::Equal => SketchLineRelation::Equal,
            },
            reference: segment(self.reference)?,
            driven: segment(self.driven)?,
            reversed: self.reversed,
        })
    }

    fn from_source(constraint: &SketchLineConstraint) -> Self {
        let segment = |member: &SketchSegmentRef| SegmentAddress {
            owner: member.owner.to_string(),
            edge: member.edge + 1,
        };
        Self {
            kind: match constraint.relation {
                SketchLineRelation::Parallel => LineRelation::Parallel,
                SketchLineRelation::Perpendicular => LineRelation::Perpendicular,
                SketchLineRelation::Equal => LineRelation::Equal,
            },
            reference: segment(&constraint.reference),
            driven: segment(&constraint.driven),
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
    exterior: Profile,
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
            equal_diameters,
            line_constraints,
        };
        if let Some(previous) = previous {
            check_inherited_relationships(
                previous,
                &replacement,
                keep_line_constraints,
                keep_equal_diameters,
            )?;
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
                    exterior: (&profile.exterior).into(),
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
        let outline = self
            .exterior
            .authored(values)
            .map_err(|error| format!("Profile {id}. {error}"))?;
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
        Ok(SketchProfile {
            id,
            exterior: outline,
            cutouts,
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
