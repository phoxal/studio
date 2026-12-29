//! Source-only data. No filesystem handles, compiler processes, physics or live Hosts.
use super::contour_constraints::CadContour;
use crate::model::identity::{DefinitionUid, InstanceId, MAX_INSTANCE_DEPTH, ObjectId};
use alloc::{boxed::Box, collections::BTreeMap, string::String, sync::Arc, vec::Vec};
pub use semver::Version as DefinitionVersion;

pub const INITIAL_VERSION: DefinitionVersion = DefinitionVersion::new(0, 1, 0);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Component,
    System,
    Scene,
    Scenario,
    Behavior,
}
impl Kind {
    pub const ALL: [Self; 5] = [
        Self::Component,
        Self::System,
        Self::Scene,
        Self::Scenario,
        Self::Behavior,
    ];

    pub const fn is_assembly(self) -> bool {
        matches!(self, Self::Component | Self::System)
    }
    pub const fn is_world(self) -> bool {
        matches!(self, Self::Scene | Self::Scenario)
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Component => "Component",
            Self::System => "System",
            Self::Scene => "Scene",
            Self::Scenario => "Scenario",
            Self::Behavior => "Behavior",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "component" => Self::Component,
            "system" => Self::System,
            "scene" => Self::Scene,
            "scenario" => Self::Scenario,
            "behavior" => Self::Behavior,
            _ => return None,
        })
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Component => "component",
            Self::System => "system",
            Self::Scene => "scene",
            Self::Scenario => "scenario",
            Self::Behavior => "behavior",
        }
    }
    pub fn entry(self) -> &'static str {
        match self {
            Self::Component => "component.xml",
            Self::System => "system.xml",
            Self::Scene => "scene.xml",
            Self::Scenario => "scenario.xml",
            Self::Behavior => "behavior.xml",
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub position: [f64; 3],
    pub rotation: [f64; 4],
}
impl Default for Pose {
    fn default() -> Self {
        Self {
            position: [0.; 3],
            rotation: [0., 0., 0., 1.],
        }
    }
}
#[derive(Clone, Debug, PartialEq)]
pub enum Geometry {
    Box([f64; 3]),
    Sphere(f64),
    Cylinder {
        radius: f64,
        length: f64,
    },
    Capsule {
        radius: f64,
        length: f64,
    },
    Cad(Box<CadGeometry>),
    Imported {
        asset: String,
        scale: f64,
        up: crate::model::Axis,
        forward: crate::model::Axis,
    },
}

impl Geometry {
    /// Dimensions of a solid cylinder, including CAD stock without active cuts.
    pub fn solid_cylinder(&self) -> Option<(f64, f64)> {
        match self {
            Self::Cylinder { radius, length } => Some((*radius, *length)),
            Self::Cad(cad) if cad.active_features().next().is_none() => match &cad.base {
                CadBase::Cylinder { radius, length, .. } => Some((*radius, *length)),
                _ => None,
            },
            _ => None,
        }
    }

    pub fn requires_preparation(&self) -> bool {
        matches!(self, Self::Imported { .. } | Self::Cad(_))
    }

    pub fn external_asset(&self) -> Option<&str> {
        match self {
            Self::Imported { asset, .. } => Some(asset),
            Self::Cad(cad) => match &cad.base {
                CadBase::Step { asset, .. } => Some(asset),
                _ => None,
            },
            _ => None,
        }
    }

    pub fn external_asset_mut(&mut self) -> Option<&mut String> {
        match self {
            Self::Imported { asset, .. } => Some(asset),
            Self::Cad(cad) => match &mut cad.base {
                CadBase::Step { asset, .. } => Some(asset),
                _ => None,
            },
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct CadGeometry {
    pub parameters: Vec<CadParameter>,
    pub base: CadBase,
    pub features: Vec<CadFeature>,
}

impl CadGeometry {
    pub const MAX_PARAMETERS: usize = 32;
    pub const MAX_FEATURES: usize = 64;

    pub fn active_features(&self) -> impl Iterator<Item = &CadFeature> {
        self.features.iter().filter(|feature| !feature.suppressed)
    }

    pub fn sweeps(&self) -> impl Iterator<Item = &CadSweep> {
        let base = match &self.base {
            CadBase::Sweep { sweep, .. } => Some(sweep),
            _ => None,
        };
        base.into_iter().chain(self.features.iter().filter_map(
            |feature| match &feature.operation {
                CadOperation::Sweep { sweep, .. } => Some(sweep),
                _ => None,
            },
        ))
    }

    pub fn uses_sketch(&self, sketch: &ObjectId) -> bool {
        self.sweeps().any(|sweep| {
            &sweep.binding.sketch == sketch
                || matches!(&sweep.operation, CadSweepOperation::RevolveAboutLine { line: CadRevolutionReference::Sketch(line), .. }
                    if line.sketch.as_ref() == Some(sketch))
        }) || self.features.iter().any(|feature| {
            matches!(&feature.operation, CadOperation::Hole {
                    center: CadHoleCenter::SketchPoint { binding, .. }, ..
                } if &binding.sketch == sketch)
        })
    }

    /// Read the sweep selected by a base or feature ID, including suppressed features.
    pub fn sweep(&self, feature: &ObjectId) -> Option<&CadSweep> {
        if let CadBase::Sweep { id, sweep } = &self.base
            && id == feature
        {
            return Some(sweep);
        }
        let feature = self
            .features
            .iter()
            .find(|candidate| candidate.id() == feature)?;
        match &feature.operation {
            CadOperation::Sweep { sweep, .. } => Some(sweep),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum CadBase {
    Box {
        id: ObjectId,
        size: [f64; 3],
    },
    Cylinder {
        id: ObjectId,
        radius: f64,
        length: f64,
    },
    Step {
        id: ObjectId,
        asset: String,
    },
    Sweep {
        id: ObjectId,
        sweep: CadSweep,
    },
}

impl CadBase {
    pub fn id(&self) -> &ObjectId {
        match self {
            Self::Box { id, .. }
            | Self::Cylinder { id, .. }
            | Self::Step { id, .. }
            | Self::Sweep { id, .. } => id,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct CadFeature {
    pub id: ObjectId,
    pub suppressed: bool,
    pub operation: CadOperation,
}

impl CadFeature {
    pub fn id(&self) -> &ObjectId {
        &self.id
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum CadOperation {
    Hole {
        center: CadHoleCenter,
        diameter: CadLength,
        side: crate::model::Axis,
        depth: CadHoleDepth,
    },
    EdgeTreatment {
        base: ObjectId,
        edges: Vec<CadEdge>,
        treatment: CadEdgeTreatment,
    },
    Sweep {
        sweep: CadSweep,
        mode: CadBooleanMode,
    },
    Shell {
        base: ObjectId,
        openings: Vec<crate::model::Axis>,
        thickness: CadLength,
    },
    Repeat {
        source: ObjectId,
        placement: CadRepetition,
    },
}

/// A writable length on an existing CAD feature.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum CadFeatureLength {
    HoleDiameter,
    BlindHoleDepth,
    ChamferDistance,
    FilletRadius,
    ShellThickness,
    ExtrusionDepth,
    PatternSpacing,
    PatternSecondSpacing,
}

impl CadFeatureLength {
    pub fn label(self) -> &'static str {
        match self {
            Self::HoleDiameter => "Diameter",
            Self::BlindHoleDepth => "Blind depth",
            Self::ChamferDistance => "Chamfer distance",
            Self::FilletRadius => "Fillet radius",
            Self::ShellThickness => "Wall thickness",
            Self::ExtrusionDepth => "Extrusion depth",
            Self::PatternSpacing => "Pattern spacing",
            Self::PatternSecondSpacing => "Second spacing",
        }
    }

    pub fn valid_metres(self, value: f64) -> bool {
        let magnitude = if self.is_signed() { value.abs() } else { value };
        (1e-6..=1e3).contains(&magnitude)
    }

    pub fn is_signed(self) -> bool {
        matches!(
            self,
            Self::ExtrusionDepth | Self::PatternSpacing | Self::PatternSecondSpacing
        )
    }

    pub(super) fn attribute(self) -> &'static str {
        match self {
            Self::HoleDiameter => "diameter",
            Self::BlindHoleDepth | Self::ExtrusionDepth => "depth",
            Self::ChamferDistance => "distance",
            Self::FilletRadius => "radius",
            Self::ShellThickness => "thickness",
            Self::PatternSpacing => "spacing",
            Self::PatternSecondSpacing => "second_spacing",
        }
    }
}

impl CadOperation {
    pub const fn can_repeat(&self) -> bool {
        matches!(self, Self::Hole { .. } | Self::Sweep { .. })
    }

    /// The earlier operation referenced by a Mirror or Pattern.
    pub fn repeated_source(&self) -> Option<&ObjectId> {
        match self {
            Self::Repeat { source, .. } => Some(source),
            _ => None,
        }
    }

    pub fn name(&self) -> &'static str {
        match self {
            Self::Hole { .. } => "hole",
            Self::EdgeTreatment { treatment, .. } => treatment.name(),
            Self::Sweep { sweep, .. } => sweep.operation.name(),
            Self::Shell { .. } => "shell",
            Self::Repeat { placement, .. } => placement.name(),
        }
    }

    /// The authored lengths that can change without altering the operation or its references.
    pub fn lengths(&self) -> Vec<(CadFeatureLength, &CadLength)> {
        use CadFeatureLength::*;
        match self {
            Self::Hole {
                diameter, depth, ..
            } => {
                let mut lengths = vec![(HoleDiameter, diameter)];
                if let CadHoleDepth::Blind(length) = depth {
                    lengths.push((BlindHoleDepth, length));
                }
                lengths
            }
            Self::EdgeTreatment { treatment, .. } => match treatment {
                CadEdgeTreatment::Chamfer(distance) => vec![(ChamferDistance, distance)],
                CadEdgeTreatment::Fillet(radius) => vec![(FilletRadius, radius)],
            },
            Self::Sweep { sweep, .. } => match &sweep.operation {
                CadSweepOperation::Extrude { depth, .. } => vec![(ExtrusionDepth, depth)],
                CadSweepOperation::Revolve { .. } | CadSweepOperation::RevolveAboutLine { .. } => {
                    Vec::new()
                }
            },
            Self::Shell { thickness, .. } => vec![(ShellThickness, thickness)],
            Self::Repeat {
                placement:
                    CadRepetition::Linear {
                        spacing, second, ..
                    },
                ..
            } => {
                let mut lengths = vec![(PatternSpacing, spacing)];
                if let Some(second) = second {
                    lengths.push((PatternSecondSpacing, &second.spacing));
                }
                lengths
            }
            Self::Repeat { .. } => Vec::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum CadHoleDepth {
    Through,
    Blind(CadLength),
}

#[derive(Clone, Debug, PartialEq)]
pub enum CadHoleCenter {
    Coordinates([f64; 2]),
    SketchPoint {
        binding: CadHolePoint,
        evaluated: [f64; 2],
    },
}

impl CadHoleCenter {
    pub fn metres(&self) -> [f64; 2] {
        match self {
            Self::Coordinates(center) => *center,
            Self::SketchPoint { evaluated, .. } => *evaluated,
        }
    }
}

/// A point reference evaluated in the Solid's frame at the time the Hole was authored.
#[derive(Clone, Debug, PartialEq)]
pub struct CadHolePoint {
    pub sketch: ObjectId,
    pub point: ObjectId,
    pub solid_from_component: Pose,
}

impl CadHolePoint {
    pub fn resolve(
        self,
        sketch: &ComponentSketch,
        side: crate::model::Axis,
    ) -> Result<CadHoleCenter, String> {
        if self.sketch != sketch.id {
            return Err("Choose a Sketch from this Component".into());
        }
        let point = sketch
            .points
            .iter()
            .find(|point| point.id == self.point)
            .ok_or_else(|| format!("Sketch '{}' has no point '{}'", self.sketch, self.point))?;
        let frame = compose_sketch_frames(self.solid_from_component, sketch.plane.frame());
        let axes = side.plane_indices();
        let normal = compose_sketch_frames(
            Pose {
                position: [0.; 3],
                ..frame
            },
            Pose {
                position: [0., 0., 1.],
                ..Pose::default()
            },
        );
        if !axes.iter().all(|&axis| normal.position[axis].abs() <= 1e-8) {
            return Err("Choose a Sketch parallel to the entry face".into());
        }
        let [x, y] = point.metres();
        let position = compose_sketch_frames(
            frame,
            Pose {
                position: [x, y, sketch.offset.metres()],
                ..Pose::default()
            },
        );
        let evaluated = axes.map(|axis| position.position[axis]);
        if !evaluated.iter().all(|value| value.abs() <= 1e3) {
            return Err("The Sketch point is outside the supported Solid range".into());
        }
        Ok(CadHoleCenter::SketchPoint {
            binding: self,
            evaluated,
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum CadRepetition {
    Mirror {
        plane: CadMirrorPlane,
        offset: CadLength,
    },
    Linear {
        axis: CadPatternAxis,
        count: u8,
        spacing: CadLength,
        second: Option<CadPatternDirection>,
    },
    Circular {
        axis: CadPatternAxis,
        count: u8,
        center: [f64; 3],
        angle: CadAngle,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct CadPatternDirection {
    pub axis: CadPatternAxis,
    pub count: u8,
    pub spacing: CadLength,
}

/// A finite unit direction in the owning Solid's coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CadDirection([f64; 3]);

impl CadDirection {
    pub fn new(vector: [f64; 3]) -> Option<Self> {
        let length = vector[0].hypot(vector[1]).hypot(vector[2]);
        if !length.is_finite() || length < 1e-12 {
            return None;
        }
        let unit = if (length - 1.).abs() <= 1e-12 {
            vector
        } else {
            vector.map(|component| component / length)
        };
        Some(Self(unit.map(
            |component| if component == 0. { 0. } else { component },
        )))
    }

    pub fn vector(self) -> [f64; 3] {
        self.0
    }
}

impl core::fmt::Display for CadDirection {
    fn fmt(&self, out: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let [x, y, z] = self.0;
        write!(out, "{x} {y} {z}")
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CadPatternAxis {
    Principal(CadAxis),
    Custom(CadDirection),
}

impl CadPatternAxis {
    pub fn parallel_to(self, other: Self) -> bool {
        let a = self.direction().vector();
        let b = other.direction().vector();
        let dot = a.into_iter().zip(b).map(|(x, y)| x * y).sum::<f64>();
        dot.abs() >= 1. - 1e-8
    }

    pub fn direction(self) -> CadDirection {
        match self {
            Self::Principal(CadAxis::X) => CadDirection([1., 0., 0.]),
            Self::Principal(CadAxis::Y) => CadDirection([0., 1., 0.]),
            Self::Principal(CadAxis::Z) => CadDirection([0., 0., 1.]),
            Self::Custom(direction) => direction,
        }
    }
}

impl core::fmt::Display for CadPatternAxis {
    fn fmt(&self, out: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Principal(axis) => out.write_str(axis.name()),
            Self::Custom(direction) => direction.fmt(out),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CadMirrorPlane {
    Principal(CadPlane),
    /// Plane equation in Solid coordinates, before applying the feature's offset.
    Face {
        normal: CadDirection,
        distance_m: f64,
    },
}

impl core::fmt::Display for CadMirrorPlane {
    fn fmt(&self, out: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Principal(plane) => out.write_str(plane.name()),
            Self::Face { normal, .. } => normal.fmt(out),
        }
    }
}

impl CadRepetition {
    pub const MIN_COUNT: u8 = 2;
    pub const MAX_COUNT: u8 = 64;

    pub fn name(&self) -> &'static str {
        match self {
            Self::Mirror { .. } => "mirror",
            Self::Linear { .. } => "linear_pattern",
            Self::Circular { .. } => "circular_pattern",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum CadEdgeTreatment {
    Chamfer(CadLength),
    Fillet(CadLength),
}

impl CadEdgeTreatment {
    pub fn name(&self) -> &'static str {
        match self {
            Self::Chamfer(_) => "chamfer",
            Self::Fillet(_) => "fillet",
        }
    }

    pub fn dimension(&self) -> (&'static str, &CadLength) {
        match self {
            Self::Chamfer(distance) => ("distance", distance),
            Self::Fillet(radius) => ("radius", radius),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct CadLength {
    pub(super) expression: String,
    pub(super) metres: f64,
}

impl CadLength {
    const METRES_RANGE: core::ops::RangeInclusive<f64> = -1e3..=1e3;

    /// Evaluate a Solid-local length expression and keep the authored text.
    pub fn parse_expression(
        text: &str,
        parameters: &BTreeMap<String, f64>,
    ) -> Result<Self, String> {
        let metres = crate::quantity::parse_length(text, parameters)?;
        Self::evaluated(text, metres)
    }

    pub(super) fn evaluated(text: &str, metres: f64) -> Result<Self, String> {
        if !Self::METRES_RANGE.contains(&metres) {
            return Err("Dimension is outside the supported range".into());
        }
        Ok(Self {
            expression: text.into(),
            metres,
        })
    }

    /// Resolve unitless editor input to an explicit length before it can enter source.
    pub fn from_display_expression(
        text: &str,
        parameters: &BTreeMap<String, f64>,
        unit: crate::project::LengthDisplayUnit,
    ) -> Result<Self, String> {
        let text = text.trim();
        let (number, has_units) = crate::quantity::evaluate_length(text, parameters)?;
        let metres = if has_units {
            number
        } else {
            number * unit.metres_per_unit()
        };
        if !Self::METRES_RANGE.contains(&metres) {
            return Err("Dimension is outside the supported range".into());
        }
        let expression = if has_units {
            text.to_owned()
        } else {
            let number = format!("{number:?}");
            let number = number.strip_suffix(".0").unwrap_or(&number);
            format!("{number} {}", unit.as_str())
        };
        Ok(Self { expression, metres })
    }

    /// Create a bounded, literal SI length for an authored CAD dimension.
    pub fn literal_metres(value: f64) -> Option<Self> {
        if !Self::METRES_RANGE.contains(&value) {
            return None;
        }
        Some(Self {
            // Exponent notation keeps very small literals within the expression length limit.
            expression: format!("{value:?} m"),
            metres: value,
        })
    }

    pub fn expression(&self) -> &str {
        &self.expression
    }
    pub fn metres(&self) -> f64 {
        self.metres
    }

    /// An ordinary number with optional sign and unit, editable by a direct gesture.
    pub fn is_literal(&self) -> bool {
        crate::quantity::is_length_literal(self.expression())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct CadParameter {
    pub name: String,
    pub value: CadLength,
}

/// The selected profile projected into a Solid's fixed binding frame.
#[derive(Clone, Debug, PartialEq)]
pub struct CadSketch {
    pub id: ObjectId,
    pub plane: CadSketchPlane,
    pub offset: CadLength,
    /// Exterior boundary of the sketch's material region.
    pub profile: CadProfile,
    /// Interior boundaries use the same frame and parameter expressions.
    pub cutouts: Vec<CadProfile>,
}

impl CadSketch {
    pub const MAX_CUTOUTS: usize = 8;
}

/// Authored sketch in an integrated Component's coordinate frame.
#[derive(Clone, Debug, PartialEq)]
pub struct ComponentSketch {
    pub id: ObjectId,
    pub label: String,
    pub plane: CadSketchPlane,
    pub face_reference: Option<SketchFaceReference>,
    pub offset: CadLength,
    pub profiles: Vec<SketchProfile>,
    pub construction_lines: Vec<SketchConstructionLine>,
    pub open_paths: Vec<SketchPath>,
    pub points: Vec<SketchPoint>,
    pub point_symmetries: Vec<super::SketchPointSymmetry>,
    pub equal_diameters: Vec<SketchEqualDiameters>,
    pub line_constraints: Vec<super::SketchLineConstraint>,
    pub offsets: Vec<super::SketchOffset>,
    pub tangent_arcs: Vec<super::SketchTangentArc>,
}

/// Exact witness in the referenced Solid frame at the time the Sketch plane was picked.
#[derive(Clone, Debug, PartialEq)]
pub struct SketchFaceReference {
    pub solid: ObjectId,
    pub point: [f64; 3],
    pub normal: [f64; 3],
}

impl ComponentSketch {
    pub const MAX_PER_COMPONENT: usize = 32;
    pub const MAX_PROFILES: usize = 32;
    pub const MAX_CONSTRUCTION_LINES: usize = 64;
    pub const MAX_OPEN_PATHS: usize = 64;
    pub const MAX_POINTS: usize = 64;

    /// Candidate straight edges whose projection can define an axis in this profile plane.
    pub fn revolution_lines<'a>(
        &'a self,
        source: &'a Self,
    ) -> impl Iterator<Item = (CadRevolutionLine, [[f64; 2]; 2])> + 'a {
        source
            .straight_segments()
            .filter_map(move |(segment, endpoints)| {
                if source.axis_outline_problem(&segment.owner).is_some() {
                    return None;
                }
                revolution_line_in_profile(self, source, endpoints, true)?;
                let line = CadRevolutionLine {
                    sketch: (source.id != self.id).then(|| source.id.clone()),
                    segment,
                };
                Some((line, endpoints))
            })
    }

    fn axis_outline_problem(&self, owner: &ObjectId) -> Option<&str> {
        self.profiles
            .iter()
            .find(|outline| &outline.id == owner)
            .and_then(|outline| self.section_problem(outline))
    }

    pub fn path_drives_profile(&self, id: &ObjectId) -> bool {
        self.profiles
            .iter()
            .any(|profile| profile.source_paths.contains(id))
    }

    pub fn circle_diameter(&self, circle: &SketchCircle) -> Option<&CadLength> {
        let profile = self
            .profiles
            .iter()
            .find(|profile| profile.id == circle.profile && profile.section.is_none())?;
        let boundary = match circle.cutout {
            Some(index) => profile.cutouts.get(index)?,
            None => &profile.exterior,
        };
        match boundary {
            CadProfile::Circle { diameter, .. } => Some(diameter),
            _ => None,
        }
    }

    /// An outside circle has a named profile. An indexed cutout must still be the same boundary.
    pub fn preserves_circle_identity(&self, replacement: &Self, circle: &SketchCircle) -> bool {
        if replacement.circle_diameter(circle).is_none() {
            return false;
        }
        let Some(index) = circle.cutout else {
            return true;
        };
        let before = self
            .profiles
            .iter()
            .find(|profile| profile.id == circle.profile);
        let after = replacement
            .profiles
            .iter()
            .find(|profile| profile.id == circle.profile);
        before.zip(after).is_some_and(|(before, after)| {
            before
                .cutouts
                .get(index)
                .zip(after.cutouts.get(index))
                .is_some_and(|(before, after)| before == after)
        })
    }
}

/// A circular boundary in a Sketch region. Cutout positions are zero-based in memory.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct SketchCircle {
    pub profile: ObjectId,
    pub cutout: Option<usize>,
}

/// Two circular boundaries that share an editable diameter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SketchEqualDiameters(pub [SketchCircle; 2]);

/// A named reference position in the Sketch plane.
#[derive(Clone, Debug, PartialEq)]
pub struct SketchPoint {
    pub id: ObjectId,
    pub position: [CadLength; 2],
    /// The segment that determines both coordinates when the point follows a midpoint.
    pub midpoint: Option<super::SketchSegmentRef>,
}

impl SketchPoint {
    pub fn metres(&self) -> [f64; 2] {
        self.position.each_ref().map(CadLength::metres)
    }
}

/// An open sequence in the Sketch plane, with one authored point at each joint.
#[derive(Clone, Debug, PartialEq)]
pub struct SketchPath {
    pub id: ObjectId,
    pub start: [CadLength; 2],
    pub segments: Vec<SketchPathSegment>,
}

impl SketchPath {
    pub const MAX_SEGMENTS: usize = CadContour::MAX_SEGMENTS;
}

/// A line or a circular arc from the preceding point to this end point.
#[derive(Clone, Debug, PartialEq)]
pub struct SketchPathSegment {
    pub end: [CadLength; 2],
    pub through: Option<[CadLength; 2]>,
}

impl SketchPathSegment {
    pub fn valid_points(start: [f64; 2], through: Option<[f64; 2]>, end: [f64; 2]) -> bool {
        if !SketchConstructionLine::has_valid_length(start, end) {
            return false;
        }
        through.is_none_or(|through| {
            if !SketchConstructionLine::has_valid_length(start, through)
                || !SketchConstructionLine::has_valid_length(through, end)
            {
                return false;
            }
            let [ax, ay] = [end[0] - start[0], end[1] - start[1]];
            let [bx, by] = [through[0] - start[0], through[1] - start[1]];
            let scale = (ax * ax + ay * ay).max(bx * bx + by * by);
            (ax * by - ay * bx).abs() > 16. * f64::EPSILON * scale
        })
    }
}

/// A planar drawing reference that never contributes material to a profile.
#[derive(Clone, Debug, PartialEq)]
pub struct SketchConstructionLine {
    pub id: ObjectId,
    pub start: [CadLength; 2],
    pub end: [CadLength; 2],
}

impl SketchConstructionLine {
    pub const MIN_LENGTH_M: f64 = 1e-6;

    pub fn has_valid_length(start: [f64; 2], end: [f64; 2]) -> bool {
        let [dx, dy] = [end[0] - start[0], end[1] - start[1]];
        let length_squared = dx * dx + dy * dy;
        length_squared.is_finite() && length_squared >= Self::MIN_LENGTH_M * Self::MIN_LENGTH_M
    }

    pub fn endpoints(&self) -> [[f64; 2]; 2] {
        [&self.start, &self.end].map(|point| point.each_ref().map(CadLength::metres))
    }
}

/// One closed material region, identified within its Component Sketch.
#[derive(Clone, Debug, PartialEq)]
pub struct SketchProfile {
    pub id: ObjectId,
    pub exterior: CadProfile,
    pub cutouts: Vec<CadProfile>,
    /// Path IDs that drive the exterior. The first path anchors contour order.
    pub source_paths: Vec<ObjectId>,
    pub section: Option<super::SketchSectionLink>,
}

impl SketchProfile {
    pub const MAX_CUTOUTS: usize = CadSketch::MAX_CUTOUTS;
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CadSketchPlane {
    Principal(CadPlane),
    Custom(Pose),
}

impl CadSketchPlane {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Principal(plane) => plane.name(),
            Self::Custom(_) => "custom",
        }
    }

    pub fn axes(self) -> [CadAxis; 2] {
        match self {
            Self::Principal(plane) => plane.axes(),
            Self::Custom(_) => [CadAxis::X, CadAxis::Y],
        }
    }

    /// Rigid frame from intrinsic Sketch coordinates to the declared plane's owner.
    pub fn frame(self) -> Pose {
        use core::f64::consts::FRAC_1_SQRT_2;
        match self {
            Self::Principal(CadPlane::Xy) => Pose::default(),
            Self::Principal(CadPlane::Xz) => Pose {
                rotation: [FRAC_1_SQRT_2, 0., 0., FRAC_1_SQRT_2],
                ..Pose::default()
            },
            Self::Principal(CadPlane::Yz) => Pose {
                rotation: [0.5, 0.5, 0.5, 0.5],
                ..Pose::default()
            },
            Self::Custom(frame) => frame,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CadPlane {
    Xy,
    Xz,
    Yz,
}

impl CadPlane {
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "xy" => Some(Self::Xy),
            "xz" => Some(Self::Xz),
            "yz" => Some(Self::Yz),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Xy => "xy",
            Self::Xz => "xz",
            Self::Yz => "yz",
        }
    }

    pub fn axes(self) -> [CadAxis; 2] {
        match self {
            Self::Xy => [CadAxis::X, CadAxis::Y],
            Self::Xz => [CadAxis::X, CadAxis::Z],
            Self::Yz => [CadAxis::Y, CadAxis::Z],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CadAxis {
    X,
    Y,
    Z,
}

impl CadAxis {
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "x" => Some(Self::X),
            "y" => Some(Self::Y),
            "z" => Some(Self::Z),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::X => "x",
            Self::Y => "y",
            Self::Z => "z",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum CadProfile {
    Rectangle {
        center: [CadLength; 2],
        size: [CadLength; 2],
    },
    Circle {
        center: [CadLength; 2],
        diameter: CadLength,
    },
    Polygon(Vec<[CadLength; 2]>),
    Contour(CadContour),
}

#[derive(Clone, Debug, PartialEq)]
pub struct CadSketchBinding {
    pub sketch: ObjectId,
    pub profile: ObjectId,
    /// Frozen rigid transformation from Component coordinates to this Solid's coordinates.
    pub solid_from_component: Pose,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CadSweep {
    pub binding: CadSketchBinding,
    pub operation: CadSweepOperation,
    evaluated: Arc<EvaluatedSweep>,
}

#[derive(Clone, Debug, PartialEq)]
struct EvaluatedSweep {
    sketch: CadSketch,
    axis: Option<EvaluatedSweepAxis>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum EvaluatedSweepAxis {
    Principal(CadAxis),
    Line([[f64; 3]; 2]),
}

impl CadSweep {
    /// Resolve one authored feature against its Component-owned Sketch and profile.
    pub fn linked(
        binding: CadSketchBinding,
        sketches: &[ComponentSketch],
        operation: CadSweepOperation,
    ) -> Result<Self, String> {
        let sketch = sketches
            .iter()
            .find(|sketch| sketch.id == binding.sketch)
            .ok_or("Choose a Sketch from this Component")?;
        let profile = sketch
            .profiles
            .iter()
            .find(|profile| profile.id == binding.profile)
            .ok_or_else(|| {
                alloc::format!(
                    "Sketch '{}' has no profile '{}'",
                    sketch.id,
                    binding.profile
                )
            })?;
        if let Some(problem) = sketch.section_problem(profile) {
            let name = if sketch.label.is_empty() {
                sketch.id.as_str()
            } else {
                &sketch.label
            };
            return Err(format!(
                "The linked outline in Sketch {name} could not rebuild. {problem} Replace the source or detach the outline in the Sketch."
            ));
        }
        let frame = binding.solid_from_component;
        let valid_frame = |frame: Pose| {
            frame.position.iter().all(|value| value.abs() <= 1e3)
                && (frame
                    .rotation
                    .iter()
                    .map(|value| value * value)
                    .sum::<f64>()
                    - 1.)
                    .abs()
                    < 1e-9
        };
        if !valid_frame(frame) || !valid_frame(sketch.plane.frame()) {
            return Err(
                "Sketch and binding require finite poses with a unit rotation and supported origin"
                    .into(),
            );
        }
        let plane = if frame == Pose::default() {
            sketch.plane
        } else {
            let projected = compose_sketch_frames(frame, sketch.plane.frame());
            if !valid_frame(projected) {
                return Err("The bound Sketch plane is outside the supported Solid range".into());
            }
            CadSketchPlane::Custom(projected)
        };
        let axis = match &operation {
            CadSweepOperation::Extrude { .. } => None,
            CadSweepOperation::Revolve { axis, .. } => {
                let index = sketch
                    .plane
                    .axes()
                    .iter()
                    .position(|candidate| candidate == axis)
                    .ok_or("Choose an axis in the authored Sketch plane")?;
                Some(EvaluatedSweepAxis::Principal(plane.axes()[index]))
            }
            CadSweepOperation::RevolveAboutLine {
                line, project_axis, ..
            } => Some(EvaluatedSweepAxis::Line(line.resolve(
                sketch,
                sketches,
                *project_axis,
            )?)),
        };
        Ok(Self {
            binding,
            operation,
            evaluated: Arc::new(EvaluatedSweep {
                sketch: CadSketch {
                    id: sketch.id.clone(),
                    plane,
                    offset: sketch.offset.clone(),
                    profile: profile.exterior.clone(),
                    cutouts: profile.cutouts.clone(),
                },
                axis,
            }),
        })
    }

    pub fn evaluated_sketch(&self) -> &CadSketch {
        &self.evaluated.sketch
    }

    pub fn evaluated_axis(&self) -> Option<CadAxis> {
        match self.evaluated.axis {
            Some(EvaluatedSweepAxis::Principal(axis)) => Some(axis),
            _ => None,
        }
    }

    /// Axis endpoints in the resolved profile frame, including its plane offset.
    pub fn evaluated_axis_line(&self) -> Option<[[f64; 3]; 2]> {
        match self.evaluated.axis {
            Some(EvaluatedSweepAxis::Line(line)) => Some(line),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CadRevolutionLine {
    /// Omit for a segment in the profile's own Sketch.
    pub sketch: Option<ObjectId>,
    pub segment: super::SketchSegmentRef,
}

#[derive(Clone, Debug, PartialEq)]
pub enum CadRevolutionReference {
    Sketch(CadRevolutionLine),
    Solid(Box<CadRevolutionSolidAxis>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct CadRevolutionSolidAxis {
    /// Provenance of an exact axis captured in Component coordinates.
    pub solid: ObjectId,
    pub kind: CadRevolutionSolidGeometry,
    pub point: [f64; 3],
    pub direction: CadDirection,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CadRevolutionSolidGeometry {
    StraightEdge,
    CylindricalFace,
}

impl CadRevolutionSolidGeometry {
    pub fn label(self) -> &'static str {
        match self {
            Self::StraightEdge => "Straight edge",
            Self::CylindricalFace => "Cylindrical face",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::StraightEdge => "edge",
            Self::CylindricalFace => "cylinder",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "edge" => Some(Self::StraightEdge),
            "cylinder" => Some(Self::CylindricalFace),
            _ => None,
        }
    }
}

impl CadRevolutionReference {
    pub fn resolve(
        &self,
        profile: &ComponentSketch,
        sketches: &[ComponentSketch],
        project_axis: bool,
    ) -> Result<[[f64; 3]; 2], String> {
        match self {
            Self::Sketch(line) => line.resolve(profile, sketches, project_axis),
            Self::Solid(axis) => {
                use super::sketch_section::rotation;
                use nalgebra::Vector3;
                let frame = profile.plane.frame();
                let to_profile = rotation(frame).inverse();
                let offset = Vector3::new(0., 0., profile.offset.metres());
                let start = to_profile
                    * (Vector3::from(axis.point) - Vector3::from(frame.position))
                    - offset;
                let direction = to_profile * Vector3::from(axis.direction.vector());
                let points = [start, start + direction]
                    .map(|p| [p.x, p.y, if project_axis { 0. } else { p.z }]);
                if axis.point.iter().all(|coordinate| coordinate.abs() <= 1e3)
                    && valid_revolution_line(points)
                {
                    Ok(points)
                } else {
                    Err("The captured axis must have a direction along the profile plane and stay within the supported range".into())
                }
            }
        }
    }

    pub fn can_project(&self, profile: &ComponentSketch) -> bool {
        match self {
            Self::Sketch(line) => line.sketch_id(&profile.id) != &profile.id,
            Self::Solid(_) => true,
        }
    }
}

impl CadRevolutionLine {
    pub(super) fn source_parts(value: &str) -> Option<(Option<&str>, &str)> {
        let line = value.strip_prefix("line:")?;
        Some(
            line.split_once('/')
                .map_or((None, line), |(id, line)| (Some(id), line)),
        )
    }

    pub fn sketch_id<'a>(&'a self, profile_sketch: &'a ObjectId) -> &'a ObjectId {
        self.sketch.as_ref().unwrap_or(profile_sketch)
    }

    /// Resolve a live Sketch line in the offset profile frame.
    pub fn resolve(
        &self,
        profile: &ComponentSketch,
        sketches: &[ComponentSketch],
        project_axis: bool,
    ) -> Result<[[f64; 3]; 2], String> {
        let id = self.sketch_id(&profile.id);
        let source = if id == &profile.id {
            profile
        } else {
            sketches
                .iter()
                .find(|sketch| &sketch.id == id)
                .ok_or_else(|| format!("The Revolution axis Sketch '{id}' is unavailable"))?
        };
        if let Some(problem) = source.axis_outline_problem(&self.segment.owner) {
            return Err(format!(
                "The Revolution axis outline in Sketch '{id}' could not rebuild. {problem}"
            ));
        }
        let endpoints = source.straight_segment(&self.segment).ok_or_else(|| {
            format!(
                "Revolution axis '{}' segment {} must be a straight line in Sketch '{id}'",
                self.segment.owner,
                self.segment.edge + 1,
            )
        })?;
        revolution_line_in_profile(profile, source, endpoints, project_axis).ok_or_else(|| {
            format!("The Revolution axis in Sketch '{id}' must span at least 1 µm along the profile plane and stay within the supported range")
        })
    }
}

fn revolution_line_in_profile(
    profile: &ComponentSketch,
    source: &ComponentSketch,
    endpoints: [[f64; 2]; 2],
    project_axis: bool,
) -> Option<[[f64; 3]; 2]> {
    use super::sketch_section::rotation;
    use nalgebra::Vector3;
    let points = if source.id == profile.id {
        endpoints.map(|[x, y]| [x, y, 0.])
    } else {
        let frame = profile.plane.frame();
        let from = source.plane.frame();
        let to_profile = rotation(frame).inverse();
        let relative = to_profile * rotation(from);
        let offset = to_profile * (Vector3::from(from.position) - Vector3::from(frame.position));
        endpoints.map(|[x, y]| {
            let point = offset + relative * Vector3::new(x, y, source.offset.metres());
            let z = if project_axis {
                0.
            } else {
                point.z - profile.offset.metres()
            };
            [point.x, point.y, z]
        })
    };
    valid_revolution_line(points).then_some(points)
}

fn valid_revolution_line(points: [[f64; 3]; 2]) -> bool {
    let [[x0, y0, _], [x1, y1, _]] = points;
    points
        .iter()
        .flatten()
        .all(|coordinate| coordinate.abs() <= 1e3)
        && (x1 - x0).hypot(y1 - y0) >= 1e-6
}

fn compose_sketch_frames(a: Pose, b: Pose) -> Pose {
    let [x, y, z, w] = a.rotation;
    let [u, v, t, s] = b.rotation;
    let [px, py, pz] = b.position;
    let tx = 2. * (y * pz - z * py);
    let ty = 2. * (z * px - x * pz);
    let tz = 2. * (x * py - y * px);
    Pose {
        position: [
            a.position[0] + px + w * tx + y * tz - z * ty,
            a.position[1] + py + w * ty + z * tx - x * tz,
            a.position[2] + pz + w * tz + x * ty - y * tx,
        ],
        rotation: [
            w * u + x * s + y * t - z * v,
            w * v - x * t + y * s + z * u,
            w * t + x * v - y * u + z * s,
            w * s - x * u - y * v - z * t,
        ],
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum CadSweepOperation {
    Extrude {
        depth: CadLength,
        symmetric: bool,
    },
    Revolve {
        axis: CadAxis,
        offset: CadLength,
        angle: CadAngle,
    },
    RevolveAboutLine {
        line: CadRevolutionReference,
        project_axis: bool,
        angle: CadAngle,
    },
}

impl CadSweepOperation {
    pub fn name(&self) -> &'static str {
        match self {
            Self::Extrude { .. } => "extrude",
            Self::Revolve { .. } | Self::RevolveAboutLine { .. } => "revolve",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct CadAngle {
    pub(super) expression: String,
    pub(super) radians: f64,
}

impl CadAngle {
    /// Create a positive literal in degrees for a revolution of at most one turn.
    pub fn literal_degrees(degrees: f64) -> Option<Self> {
        Self::from_degrees(format!("{degrees:?} deg"), degrees, false).ok()
    }

    /// Create a literal for a pattern angle of at most one turn in either direction.
    pub fn literal_signed_degrees(degrees: f64) -> Option<Self> {
        Self::from_degrees(format!("{degrees:?} deg"), degrees, true).ok()
    }

    pub(super) fn parse_expression(expression: &str, signed: bool) -> Result<Self, String> {
        let degrees = crate::quantity::parse(expression, "deg")?;
        Self::from_degrees(expression.into(), degrees, signed)
    }

    fn from_degrees(expression: String, degrees: f64, signed: bool) -> Result<Self, String> {
        let magnitude = if signed { degrees.abs() } else { degrees };
        let radians = degrees.to_radians();
        if !(magnitude > 0. && magnitude <= 360.) || radians == 0. {
            return Err(if signed {
                "Use a nonzero angle between -360 and 360 degrees".into()
            } else {
                "Use an angle greater than 0 and at most 360 degrees".into()
            });
        }
        Ok(Self {
            expression,
            radians,
        })
    }

    pub fn expression(&self) -> &str {
        &self.expression
    }

    pub fn radians(&self) -> f64 {
        self.radians
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CadBooleanMode {
    Add,
    Cut,
    Intersect,
}

impl CadBooleanMode {
    pub fn name(self) -> &'static str {
        match self {
            Self::Add => "add",
            Self::Cut => "cut",
            Self::Intersect => "intersect",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum CadEdge {
    Planes {
        /// Two different local axes and their signed sides of the CAD base.
        planes: [crate::model::Axis; 2],
        /// Interior position in metres along the remaining local axis.
        at: Option<f64>,
    },
    /// The unique complete circular edge on a signed side of the CAD base.
    Rim(crate::model::Axis),
}

impl CadEdge {
    pub const MAX_SELECTION: usize = 64;

    pub fn same_reference(&self, other: &Self) -> bool {
        match (self, other) {
            (
                Self::Planes { planes: [a, b], at },
                Self::Planes {
                    planes,
                    at: other_at,
                },
            ) => (*planes == [*a, *b] || *planes == [*b, *a]) && at == other_at,
            _ => self == other,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Collider {
    Exact,
    Convex,
    Compound,
    Cylinders,
    StaticMesh,
}
#[derive(Clone, Debug, PartialEq)]
pub struct VisualMaterial {
    /// Optional sRGB override for modeled geometry.
    pub color: Option<[f64; 4]>,
    /// Optional sRGB replacement for the imported face color. Imported coverage is retained.
    pub import_color: Option<[f64; 3]>,
}
impl VisualMaterial {
    pub fn surface_color(&self, material: Option<&ResolvedMaterial>) -> [f64; 4] {
        self.color
            .or_else(|| {
                material
                    .and_then(|material| material.appearance_color)
                    .map(|[r, g, b]| [r, g, b, 1.])
            })
            .unwrap_or([0.6, 0.6, 0.6, 1.])
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PhysicalMaterial {
    pub density: f64,
    pub friction: f64,
    pub restitution: f64,
}
impl Default for PhysicalMaterial {
    fn default() -> Self {
        Self {
            density: 1000.,
            friction: 0.7,
            restitution: 0.,
        }
    }
}
impl PhysicalMaterial {
    pub fn is_valid(self) -> bool {
        self.density.is_finite()
            && self.density > 0.
            && (0.0..=4.).contains(&self.friction)
            && (0.0..=1.).contains(&self.restitution)
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct MaterialDefinition {
    pub id: ObjectId,
    pub name: String,
    pub properties: PhysicalMaterial,
    pub provenance: Option<String>,
    pub preset: Option<ObjectId>,
    pub appearance_color: Option<[f64; 3]>,
}
/// References are local to the System or Scene that owns the assignment.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum MaterialRef {
    #[default]
    Default,
    Local(ObjectId),
}

#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedMaterial {
    name: String,
    provenance: Option<String>,
    pub properties: PhysicalMaterial,
    pub appearance_color: Option<[f64; 3]>,
}

impl Default for ResolvedMaterial {
    fn default() -> Self {
        Self {
            name: "Default".into(),
            provenance: Some("Generic simulation material with assumed values.".into()),
            properties: PhysicalMaterial::default(),
            appearance_color: None,
        }
    }
}

impl ResolvedMaterial {
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn with_friction(mut self, friction: f64) -> Self {
        self.name = "Ground friction override".into();
        self.provenance = None;
        self.properties.friction = friction;
        self
    }

    pub fn provenance(&self) -> Option<&str> {
        self.provenance.as_deref()
    }
}

impl MaterialRef {
    pub fn resolve(
        &self,
        materials: &alloc::collections::BTreeMap<ObjectId, MaterialDefinition>,
    ) -> Option<ResolvedMaterial> {
        match self {
            Self::Default => Some(ResolvedMaterial::default()),
            Self::Local(id) => materials.get(id).map(|definition| ResolvedMaterial {
                name: definition.name.clone(),
                provenance: definition.provenance.clone(),
                properties: definition.properties,
                appearance_color: definition.appearance_color,
            }),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PhysicalRegion {
    /// GLB material name or authored cylinder label, according to the collision policy.
    pub material: String,
    /// An omitted region assignment inherits the material on its Solid.
    pub physical: MaterialRef,
    pub cylinder: Option<CollisionCylinder>,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CollisionCylinder {
    pub radius: f64,
    pub min_z: f64,
    pub max_z: f64,
}
#[derive(Clone, Debug, PartialEq)]
pub enum MassProperties {
    Derived,
    Manual {
        mass: f64,
        center: [f64; 3],
        inertia: [f64; 6],
    },
}
impl MassProperties {
    pub fn is_valid(&self) -> bool {
        match self {
            Self::Derived => true,
            Self::Manual {
                mass,
                center,
                inertia,
            } => {
                mass.is_finite()
                    && *mass > 0.
                    && center.iter().chain(inertia).all(|v| v.is_finite())
                    && legal_inertia(*inertia)
            }
        }
    }
}

// Symmetric tensor order: xx yy zz xy xz yz. A realizable inertia has a positive
// tensor and a positive-semidefinite second-moment tensor (triangle inequalities).
fn legal_inertia(t: [f64; 6]) -> bool {
    let [x, y, z, a, b, c] = t;
    let determinant = |x: f64, y: f64, z: f64, a: f64, b: f64, c: f64| {
        x * y * z + 2. * a * b * c - x * c * c - y * b * b - z * a * a
    };
    if x <= 0. || x * y - a * a <= 0. || determinant(x, y, z, a, b, c) <= 0. {
        return false;
    }
    let half = (x + y + z) * 0.5;
    let [x, y, z] = [half - x, half - y, half - z];
    let tolerance = 1e-12 * half.max(f64::MIN_POSITIVE);
    x >= -tolerance
        && y >= -tolerance
        && z >= -tolerance
        && x * y - a * a >= -tolerance * half
        && x * z - b * b >= -tolerance * half
        && y * z - c * c >= -tolerance * half
        && determinant(x, y, z, -a, -b, -c) >= -tolerance * half * half
}

#[derive(Clone, Debug, PartialEq)]
pub struct Solid {
    pub id: ObjectId,
    pub pose: Pose,
    pub geometry: Geometry,
    pub visual: VisualMaterial,
    pub physical: MaterialRef,
    pub regions: Vec<PhysicalRegion>,
    pub collider: Collider,
    pub mass: MassProperties,
    /// Retained manual mass properties need review after a geometry change.
    pub manual_mass_review: bool,
    pub linear_damping: f64,
    pub angular_damping: f64,
    /// Effective rolling resistance moment arm in meters.
    pub rolling_resistance_m: f64,
}

impl Solid {
    pub fn collision_cylinders(&self) -> impl Iterator<Item = (&str, CollisionCylinder)> {
        self.regions.iter().filter_map(|region| {
            region
                .cylinder
                .map(|cylinder| (region.material.as_str(), cylinder))
        })
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JointKind {
    Fixed,
    Rotational,
    Linear,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Actuation {
    pub maximum_effort: f64,
    pub maximum_speed: f64,
    pub idle_w: f64,
    pub maximum_w: f64,
    /// Additional electrical loss at stall effort, above idle power.
    pub stall_loss_w: f64,
    pub response: Option<MotorResponse>,
    pub servo: Option<MotorServo>,
}
/// Position error produces a bounded speed target. A PI loop converts speed error to effort.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MotorServo {
    pub velocity_gain: f64,
    pub position_gain: f64,
    pub integral_gain: f64,
    pub integral_effort_limit: f64,
}
#[derive(Clone, Debug, PartialEq)]
pub struct MotorResponse {
    /// Available effort at zero speed in N or N m, on the input side of the transmission.
    pub stall_effort: f64,
    /// Speed at zero motoring effort in m/s or rad/s, on the input side.
    pub no_load_speed: f64,
    /// Optional intermediate point in input-side [speed, effort] units.
    pub rated_point: Option<[f64; 2]>,
    pub effort_rate: Option<f64>,
    /// Input speed relative to Joint speed.
    pub gear_ratio: f64,
    pub efficiency: f64,
}
impl MotorResponse {
    pub fn valid_rated_point(&self) -> bool {
        self.rated_point.is_none_or(|[speed, effort]| {
            speed > 0. && speed < self.no_load_speed && effort > 0. && effort < self.stall_effort
        })
    }
    pub fn joint_stall_effort(&self) -> f64 {
        self.stall_effort * self.gear_ratio * self.efficiency
    }
    pub fn joint_no_load_speed(&self) -> f64 {
        self.no_load_speed / self.gear_ratio
    }
    pub fn joint_effort_rate(&self) -> Option<f64> {
        self.effort_rate
            .map(|rate| rate * self.gear_ratio * self.efficiency)
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct Encoder {
    pub period_ns: u64,
    pub freshness_ns: u64,
    pub resolution: f64,
    pub power_w: f64,
    pub measurement: MeasurementModel<1>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct MeasurementModel<const N: usize> {
    pub bias: [f64; N],
    pub noise: [f64; N],
    pub range: Option<[f64; N]>,
    pub delay_ns: u64,
}
impl<const N: usize> Default for MeasurementModel<N> {
    fn default() -> Self {
        Self {
            bias: [0.; N],
            noise: [0.; N],
            range: None,
            delay_ns: 0,
        }
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct Brake {
    pub damping: f64,
    pub maximum_effort: f64,
}
#[derive(Clone, Debug, PartialEq)]
pub struct JointMechanics {
    pub rest: f64,
    pub stiffness: f64,
    pub damping: f64,
    pub friction: f64,
    pub maximum_effort: f64,
    pub stop: Option<CompliantStop>,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CompliantStop {
    pub margin: f64,
    pub stiffness: f64,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Joint {
    pub id: ObjectId,
    pub kind: JointKind,
    pub a: ObjectId,
    pub b: ObjectId,
    pub frame_a: Pose,
    pub frame_b: Pose,
    pub collide: bool,
    pub axis: [f64; 3],
    pub initial: f64,
    pub limits: Option<[f64; 2]>,
    pub actuation: Option<Actuation>,
    pub encoder: Option<Encoder>,
    pub brake: Option<Brake>,
    pub mechanics: Option<JointMechanics>,
}
impl Joint {
    pub fn position_target_limits(&self) -> Option<[f64; 2]> {
        self.limits.filter(|[low, high]| {
            self.kind == JointKind::Linear
                || self.kind == JointKind::Rotational
                    && *low > -std::f64::consts::PI
                    && *high < std::f64::consts::PI
        })
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reference {
    Owned(String),
    External(String),
    Library(InstanceId),
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Endpoint {
    Solid(ObjectId),
    /// An included Solid, addressed relative to the containing assembly or placement.
    Body {
        path: Vec<InstanceId>,
        solid: ObjectId,
    },
    /// A visible Mount on a direct child, as authored by a rigid Attachment.
    Mount {
        child: InstanceId,
        mount: ObjectId,
    },
}
impl Endpoint {
    /// Parse an authored Solid reference or a direct child's visible Mount.
    pub fn parse(text: &str) -> Option<Self> {
        if let Some(id) = text.strip_prefix("solid:") {
            return Some(Self::Solid(ObjectId::new(id).ok()?));
        }
        if let Some((child, mount)) = text.rsplit_once(".mount:") {
            return Some(Self::Mount {
                child: InstanceId::new(child).ok()?,
                mount: ObjectId::new(mount).ok()?,
            });
        }
        let (path, solid) = text.rsplit_once(".solid:")?;
        Some(Self::Body {
            path: path
                .split('.')
                .map(InstanceId::new)
                .collect::<Result<_, _>>()
                .ok()?,
            solid: ObjectId::new(solid).ok()?,
        })
    }

    /// The first included occurrence on the path to the endpoint.
    pub fn child(&self) -> Option<&InstanceId> {
        match self {
            Self::Solid(_) => None,
            Self::Body { path, .. } => path.first(),
            Self::Mount { child, .. } => Some(child),
        }
    }
}
impl core::fmt::Display for Endpoint {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Solid(solid) => write!(f, "solid:{solid}"),
            Self::Body { path, solid } => {
                for instance in path {
                    write!(f, "{instance}.")?;
                }
                write!(f, "solid:{solid}")
            }
            Self::Mount { child, mount } => write!(f, "{child}.mount:{mount}"),
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Primary {
    Body(ObjectId),
    Child(InstanceId),
}
/// A named mechanical frame in the coordinate system of a local Solid.
#[derive(Clone, Debug, PartialEq)]
pub struct Mount {
    pub id: ObjectId,
    pub body: ObjectId,
    pub placement: MountPlacement,
}

/// Authored placement relative to the Mount's local Solid.
#[derive(Clone, Debug, PartialEq)]
pub enum MountPlacement {
    Local(Pose),
    StockFace {
        base: ObjectId,
        side: crate::model::Axis,
        /// Metres along the two unselected Solid axes in ascending X/Y/Z order.
        anchor_m: [f64; 2],
        /// Signed metres along the selected side's outward normal.
        offset_m: f64,
        /// Mount orientation in Solid-local XYZW coordinates.
        rotation: [f64; 4],
    },
}

impl MountPlacement {
    pub const MAX_STOCK_ANCHOR_M: f64 = 1000.;
}
/// A named mounting interface exposed from a direct child of a composite Component.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MountExport {
    pub id: ObjectId,
    pub child: InstanceId,
    pub mount: ObjectId,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Attachment {
    pub id: ObjectId,
    pub a: Endpoint,
    pub b: Endpoint,
    pub frame_a: Pose,
    pub frame_b: Pose,
    pub collide: bool,
    pub method: AttachmentMethod,
    /// Acknowledged imported endpoint geometry, independent of path and occurrence identity.
    pub geometry_a: Option<[u8; 32]>,
    pub geometry_b: Option<[u8; 32]>,
}
impl Attachment {
    pub(super) fn mount_children(&self) -> Result<Option<[&InstanceId; 2]>, &'static str> {
        match (&self.a, &self.b) {
            (Endpoint::Mount { child: a, .. }, Endpoint::Mount { child: b, .. }) => {
                Ok(Some([a, b]))
            }
            (Endpoint::Mount { .. }, _) | (_, Endpoint::Mount { .. }) => {
                Err("A rigid Attachment must use Mounts at both ends")
            }
            _ => Ok(None),
        }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AttachmentMethod {
    #[default]
    Explicit,
    /// A rigid offset maintained when the placed occurrence is moved.
    Placement,
    Contact,
    ShaftBore,
    Fastener,
}
#[derive(Clone, Debug, PartialEq)]
pub enum AnchorTarget {
    Primary,
    Body(Endpoint),
}
#[derive(Clone, Debug, PartialEq)]
pub struct Anchor {
    pub endpoint: AnchorTarget,
    pub pose: Pose,
}
#[derive(Clone, Debug, PartialEq)]
pub enum Placement {
    Free,
    Fixed(Anchor),
}
#[derive(Clone, Debug, PartialEq)]
pub struct Include {
    pub id: InstanceId,
    pub reference: Reference,
    pub expected_uid: Option<DefinitionUid>,
    pub package_entry: Option<String>,
    pub label: Option<String>,
    pub pose: Pose,
    pub placement: Placement,
    pub parameters: BTreeMap<String, String>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResourceKind {
    ChargingStorage,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ResourceTarget {
    Local {
        object: ObjectId,
        member: String,
    },
    Child {
        child: RelativeOccurrencePath,
        member: ObjectId,
    },
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResourceBoundary {
    pub id: ObjectId,
    /// Authored boundaries expose charging storage.
    pub kind: ResourceKind,
    pub target: ResourceTarget,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Assignment {
    pub requirement: ResourceTarget,
    pub provider: ResourceTarget,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Driver {
    pub manifest: String,
    pub tick_ns: u64,
    pub memory_bytes: u64,
    pub fuel_per_callback: u64,
    pub configuration: Option<DriverConfiguration>,
    pub hardware_requirements: Vec<super::HardwareRequirement>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct DriverConfiguration {
    pub type_id: String,
    pub values: Vec<ConfigurationValue>,
}
pub(crate) const MAX_DRIVER_CONFIGURATION_FIELDS: usize = 8;

impl DriverConfiguration {
    pub(crate) fn with_overrides(&self, overrides: &Self) -> Result<Self, String> {
        if self.type_id != overrides.type_id {
            return Err(alloc::format!(
                "Driver configuration type {} must match the Component type {}",
                overrides.type_id,
                self.type_id
            ));
        }
        let mut effective = self.clone();
        for setting in &overrides.values {
            if let Some(existing) = effective
                .values
                .iter_mut()
                .find(|value| value.name == setting.name)
            {
                if existing.unit != setting.unit {
                    return Err(alloc::format!(
                        "Driver configuration field {} must use the Component unit {}",
                        setting.name,
                        existing.unit
                    ));
                }
                *existing = setting.clone();
            } else {
                effective.values.push(setting.clone());
            }
        }
        if effective.values.len() > MAX_DRIVER_CONFIGURATION_FIELDS {
            return Err("Combined Driver configuration exceeds the qualified field limit".into());
        }
        Ok(effective)
    }
}
/// One public port and its admitted physical simulation provider.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SimulationMapping {
    pub port: PortPath,
    pub provider: SimulationProvider,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SimulationProvider {
    Custom,
    Light {
        targets: Vec<ObjectId>,
        continuous: bool,
    },
    VacuumCommand(ObjectId),
    VacuumState(ObjectId),
    ButtonContact(ObjectId),
    RotationalActuator(ObjectId),
    RotationalEncoder(ObjectId),
    Battery,
    RgbCamera(ObjectId),
    DepthCamera(ObjectId),
}

impl SimulationProvider {
    pub fn direction(&self) -> Option<phoxal::port::Direction> {
        match self {
            Self::Custom => None,
            Self::Light { .. } | Self::RotationalActuator(_) | Self::VacuumCommand(_) => {
                Some(phoxal::port::Direction::Input)
            }
            Self::ButtonContact(_)
            | Self::VacuumState(_)
            | Self::RotationalEncoder(_)
            | Self::Battery
            | Self::RgbCamera(_)
            | Self::DepthCamera(_) => Some(phoxal::port::Direction::Output),
        }
    }

    pub fn targets(&self) -> &[ObjectId] {
        match self {
            Self::Light { targets, .. } => targets,
            Self::Custom | Self::Battery => &[],
            Self::ButtonContact(target)
            | Self::VacuumCommand(target)
            | Self::VacuumState(target)
            | Self::RotationalActuator(target)
            | Self::RotationalEncoder(target)
            | Self::RgbCamera(target)
            | Self::DepthCamera(target) => core::slice::from_ref(target),
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::Custom => "Custom simulation port",
            Self::Light { .. } => "Light",
            Self::VacuumCommand(_) => "Vacuum command",
            Self::VacuumState(_) => "Vacuum grip state",
            Self::ButtonContact(_) => "Button contact",
            Self::RotationalActuator(_) => "Rotational actuator",
            Self::RotationalEncoder(_) => "Rotational Encoder",
            Self::Battery => "Battery",
            Self::RgbCamera(_) => "RGB Camera",
            Self::DepthCamera(_) => "Depth Camera",
        }
    }
}

/// A field path in an authored Rust port set, relative to its program.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct PortPath(String);
impl PortPath {
    pub fn new(path: &str) -> Option<Self> {
        phoxal::port::valid_path(path).then(|| Self(path.into()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}
impl core::fmt::Display for PortPath {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(self.as_str())
    }
}
pub(super) fn rust_identifier(segment: &str) -> bool {
    let mut bytes = segment.bytes();
    bytes
        .next()
        .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
        && bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_')
        && !matches!(segment, "_" | "crate" | "self" | "Self" | "super")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProgramKind {
    Behavior,
    Controller,
}
impl ProgramKind {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Behavior => "Behavior",
            Self::Controller => "Controller",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Program {
    pub kind: ProgramKind,
    pub id: ObjectId,
    pub code: ProgramCode,
    pub settings: BTreeMap<String, ProgramSetting>,
    pub memory_bytes: u64,
    pub fuel_per_callback: u64,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProgramSetting {
    Literal(String),
    Design(DesignSetting),
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DesignSetting {
    CadParameter {
        solid: Endpoint,
        name: String,
    },
    CylinderRadius {
        solid: Endpoint,
        region: Option<String>,
    },
    OriginDistance {
        a: Endpoint,
        b: Endpoint,
    },
    CylinderCenterDistance {
        a: Endpoint,
        a_region: String,
        b: Endpoint,
        b_region: String,
    },
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProgramCode {
    Behavior(Reference),
    Controller(String),
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct RelativeOccurrencePath {
    first: InstanceId,
    descendants: Vec<InstanceId>,
}

impl RelativeOccurrencePath {
    /// Parse stable occurrence IDs separated by slashes.
    pub fn parse(path: &str) -> Option<Self> {
        let mut segments = path.split('/');
        let first = InstanceId::new(segments.next()?).ok()?;
        let mut descendants = Vec::new();
        for segment in segments {
            if descendants.len() + 1 == MAX_INSTANCE_DEPTH {
                return None;
            }
            descendants.push(InstanceId::new(segment).ok()?);
        }
        Some(Self { first, descendants })
    }

    pub fn first(&self) -> &InstanceId {
        &self.first
    }

    pub fn direct(&self) -> Option<&InstanceId> {
        self.descendants.is_empty().then_some(&self.first)
    }

    pub fn instances(&self) -> impl Iterator<Item = &InstanceId> {
        core::iter::once(&self.first).chain(&self.descendants)
    }

    pub fn from_instances(instances: &[InstanceId]) -> Option<Self> {
        let (first, descendants) = instances.split_first()?;
        if instances.len() > MAX_INSTANCE_DEPTH {
            return None;
        }
        Some(Self {
            first: first.clone(),
            descendants: descendants.to_vec(),
        })
    }
}

impl From<InstanceId> for RelativeOccurrencePath {
    fn from(first: InstanceId) -> Self {
        Self {
            first,
            descendants: Vec::new(),
        }
    }
}

impl core::fmt::Display for RelativeOccurrencePath {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{}", self.first)?;
        for id in &self.descendants {
            write!(f, "/{id}")?;
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct PortReference<Owner = RelativeOccurrencePath> {
    pub owner: Owner,
    pub port: PortPath,
}
impl PortReference<RelativeOccurrencePath> {
    /// Parse a System endpoint such as `drive.light.set` or `arm/shoulder.motor.set`.
    pub fn parse(value: &str) -> Option<Self> {
        Self::parse_with(value, RelativeOccurrencePath::parse)
    }
}
impl<Owner> PortReference<Owner> {
    pub(super) fn parse_with(
        value: &str,
        parse_owner: impl FnOnce(&str) -> Option<Owner>,
    ) -> Option<Self> {
        let (owner, port) = value.split_once('.')?;
        Some(Self {
            owner: parse_owner(owner)?,
            port: PortPath::new(port)?,
        })
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PortExport {
    pub port: PortPath,
    pub target: PortReference,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Controller {
    Program(Program),
    Exports(Vec<PortExport>),
}
impl<Owner: core::fmt::Display> core::fmt::Display for PortReference<Owner> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{}.{}", self.owner, self.port)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Connection {
    pub id: ObjectId,
    pub from: PortReference,
    pub to: PortReference,
    pub confirmation: Option<u128>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScenarioConnection {
    pub id: ObjectId,
    pub scenario_port: PortPath,
    pub controller: PortReference<InstanceId>,
    pub observes: bool,
}
pub use phoxal::api::ConfigurationValue;
/// Local Battery selection for a standalone Component.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum PowerSource {
    #[default]
    Automatic,
    /// Leave the Component unpowered when used outside a System.
    Inherit,
    Battery(ObjectId),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Power {
    pub source: PowerSource,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Battery {
    pub id: ObjectId,
    /// Optional physical mounting on the owning Component.
    pub body: Option<ObjectId>,
    pub capacity_j: f64,
    pub initial_j: f64,
    pub maximum_w: f64,
    pub voltage: f64,
    pub configurable: bool,
}
pub const BATTERY_CHARGE_PARAMETER: &str = "battery_charge";
pub const BATTERY_CAPACITY_PARAMETER: &str = "battery_capacity_j";

pub fn is_battery_parameter(name: &str) -> bool {
    matches!(name, BATTERY_CHARGE_PARAMETER | BATTERY_CAPACITY_PARAMETER)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChargeRole {
    Source,
    Receiver,
}
/// Narrow storage endpoint for the built-in dock model, never a Driver resource handle.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChargeStorage {
    SystemPower,
    Local(ObjectId),
    Integrated,
}
/// Qualified ideal dock interface owned by a local Solid and resolved finite Battery.
#[derive(Clone, Debug, PartialEq)]
pub struct ChargePort {
    pub id: ObjectId,
    pub body: ObjectId,
    pub storage: ChargeStorage,
    pub role: ChargeRole,
    pub pose: Pose,
    pub maximum_w: f64,
    pub reach: f64,
    pub alignment: f64,
    pub maximum_speed: f64,
}
/// Contact sampled on one local Solid, optionally restricted to another local Solid.
#[derive(Clone, Debug, PartialEq)]
pub struct ContactSensor {
    pub id: ObjectId,
    pub body: ObjectId,
    pub against: Option<ObjectId>,
    pub period_ns: u64,
    pub freshness_ns: u64,
    pub power_w: f64,
    pub force: Option<ContactForce>,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ContactForce {
    pub axis: [f64; 3],
    pub range_n: f64,
}
#[derive(Clone, Debug, PartialEq)]
pub struct PerceptionSensor {
    pub id: ObjectId,
    pub body: ObjectId,
    pub pose: Pose,
    pub period_ns: u64,
    pub freshness_ns: u64,
    pub power_w: f64,
    pub min_m: f64,
    pub max_m: f64,
    pub rays: u16,
    pub field_of_view_deg: f64,
    pub delay_ns: u64,
    pub range_measurement: RangeMeasurement,
    pub camera: Option<CameraModel>,
}
/// Bounded ranging error around the geometric return before output quantization.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RangeMeasurement {
    pub resolution_m: f64,
    pub error_m: f64,
    pub error_ratio: f64,
}
impl RangeMeasurement {
    pub fn valid(self, max_m: f64) -> bool {
        (self.resolution_m == 0. || (1e-9..=max_m).contains(&self.resolution_m))
            && (0. ..=max_m).contains(&self.error_m)
            && (0. ..=1.).contains(&self.error_ratio)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CameraKind {
    Depth,
    Rgb,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CameraModel {
    pub kind: CameraKind,
    pub width: u16,
    pub height: u16,
    pub intrinsics: [f64; 4],
    pub stereo: Option<StereoDepth>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StereoDepth {
    pub baseline_m: f64,
    pub focal_px: f64,
    pub disparity_step_px: f64,
}
impl StereoDepth {
    pub fn valid(self) -> bool {
        (0.001..=2.).contains(&self.baseline_m)
            && (1. ..=1e6).contains(&self.focal_px)
            && (1e-6..=1.).contains(&self.disparity_step_px)
    }
}

impl CameraModel {
    pub fn pixel_count(self) -> usize {
        usize::from(self.width) * usize::from(self.height)
    }
    pub fn valid(self) -> bool {
        let [fx, fy, cx, cy] = self.intrinsics;
        (1..=phoxal::physical::MAX_NATIVE_CAMERA_PIXELS).contains(&self.pixel_count())
            && [fx, fy, cx, cy].iter().all(|v| v.is_finite())
            && (0.25..=1e6).contains(&fx)
            && (0.25..=1e6).contains(&fy)
            && (0. ..=f64::from(self.width)).contains(&cx)
            && (0. ..=f64::from(self.height)).contains(&cy)
            && self
                .stereo
                .is_none_or(|stereo| self.kind == CameraKind::Depth && stereo.valid())
    }
}
impl PerceptionSensor {
    /// Sector endpoints are included. A full scan omits the duplicated seam ray.
    pub fn scan_angles(&self) -> (f64, f64) {
        let span = self.field_of_view_deg.to_radians();
        let intervals = if self.field_of_view_deg == 360. {
            self.rays
        } else {
            self.rays.saturating_sub(1).max(1)
        };
        (-0.5 * span, span / f64::from(intervals))
    }
    pub fn resource_kind(&self) -> phoxal::driver::ResourceKind {
        use phoxal::driver::ResourceKind;
        match self.camera.map(|model| model.kind) {
            Some(CameraKind::Depth) => ResourceKind::DepthCamera,
            Some(CameraKind::Rgb) => ResourceKind::RgbCamera,
            None if self.rays == 1 => ResourceKind::DistanceSensor,
            None => ResourceKind::Lidar,
        }
    }
    pub fn label(&self) -> &'static str {
        if let Some(camera) = self.camera {
            return match camera.kind {
                CameraKind::Depth => "Depth camera",
                CameraKind::Rgb => "RGB camera",
            };
        }
        if self.rays == 1 {
            "Distance sensor"
        } else {
            "LiDAR"
        }
    }
}
/// Binary, powered indicator output with optional direct emission along local +Z.
#[derive(Clone, Debug, PartialEq)]
pub struct Light {
    pub id: ObjectId,
    pub body: ObjectId,
    pub pose: Pose,
    pub color: [f64; 3],
    pub power_w: f64,
    pub beam: Option<LightBeam>,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LightBeam {
    pub peak_cd: f64,
    pub half_intensity_deg: f64,
    pub range_m: f64,
    pub emitter_radius_m: f64,
}
impl LightBeam {
    /// Bevy's squared cosine interpolation reaches half intensity at the specified angle.
    pub fn cutoff_cos(self) -> f64 {
        let half = self.half_intensity_deg.to_radians().cos();
        (half - std::f64::consts::FRAC_1_SQRT_2) / (1. - std::f64::consts::FRAC_1_SQRT_2)
    }
    pub fn direct_lux(self, distance_m: f64, angle_cos: f64, incidence_cos: f64) -> f64 {
        let cutoff = self.cutoff_cos();
        let angular = ((angle_cos - cutoff) / (1. - cutoff)).clamp(0., 1.);
        let range = (1. - (distance_m / self.range_m).powi(4)).clamp(0., 1.);
        self.peak_cd * angular.powi(2) * range.powi(2) * incidence_cos.clamp(0., 1.)
            / distance_m.powi(2).max(1e-4)
    }
}
/// A powered suction cup facing +Z in its Solid-local frame.
#[derive(Clone, Debug, PartialEq)]
pub struct Vacuum {
    pub id: ObjectId,
    pub body: ObjectId,
    pub pose: Pose,
    pub radius: f64,
    pub max_force_n: f64,
    pub engage_ns: u64,
    pub power_w: f64,
}
impl Vacuum {
    pub const MAX_RADIUS_M: f64 = 10.;
    pub const MAX_FORCE_N: f64 = 1e6;
    pub const MAX_ENGAGE_NS: u64 = 60_000_000_000;
    pub const MAX_POWER_W: f64 = 1e6;
}
/// Ideal six-axis sample in an explicitly authored local sensor frame.
#[derive(Clone, Debug, PartialEq)]
pub struct Imu {
    pub id: ObjectId,
    pub body: ObjectId,
    pub pose: Pose,
    pub period_ns: u64,
    pub freshness_ns: u64,
    pub power_w: f64,
    /// Gyroscope XYZ followed by accelerometer XYZ, both in the sensor frame.
    pub measurement: MeasurementModel<6>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Computing {
    pub id: ObjectId,
    /// Optional physical mounting; the resource is owned by the System.
    pub body: Option<ObjectId>,
    pub profile: String,
    pub target: Option<super::HostTarget>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SystemHost {
    pub component: RelativeOccurrencePath,
    pub computing: ObjectId,
}
/// Deliberate source exposure of a physical initial Joint coordinate, not a Rust API mirror.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExposedParameter {
    pub name: String,
    pub joint: ObjectId,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Integration {
    pub children: Vec<Include>,
    pub attachments: Vec<Attachment>,
    pub behaviors: Vec<Program>,
    pub controller: Option<Controller>,
    pub system_host: Option<SystemHost>,
    pub connections: Vec<Connection>,
    pub driver: Option<Driver>,
    pub driver_configurations: BTreeMap<RelativeOccurrencePath, DriverConfiguration>,
    pub requirements: Vec<ResourceBoundary>,
    pub providers: Vec<ResourceBoundary>,
    pub assignments: Vec<Assignment>,
}
impl Integration {
    pub fn programs(&self) -> impl Iterator<Item = &Program> {
        self.behaviors.iter().chain(self.controller_program())
    }

    pub fn controller_program(&self) -> Option<&Program> {
        match &self.controller {
            Some(Controller::Program(program)) => Some(program),
            _ => None,
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Procurement {
    Purchased {
        manufacturer: Option<String>,
        part_number: Option<String>,
        product_url: Option<String>,
    },
    Manufactured {
        material: Option<String>,
    },
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Assembly {
    pub(super) owner: AssemblyKind,
    pub category: String,
    pub tags: Vec<String>,
    pub procurement: Option<Procurement>,
    pub self_collision: SelfCollision,
    pub solids: Vec<Solid>,
    pub sketches: Vec<ComponentSketch>,
    pub cad_parameters: Vec<CadParameter>,
    pub joints: Vec<Joint>,
    pub mounts: Vec<Mount>,
    pub mount_exports: Vec<MountExport>,
    pub primary: Option<Primary>,
    pub batteries: Vec<Battery>,
    pub power: Power,
    pub computing: Vec<Computing>,
    pub(crate) connectivity: super::PhysicalConnectivity,
    pub charge_ports: Vec<ChargePort>,
    pub contact_sensors: Vec<ContactSensor>,
    pub perception_sensors: Vec<PerceptionSensor>,
    pub imus: Vec<Imu>,
    pub lights: Vec<Light>,
    pub vacuums: Vec<Vacuum>,
    pub simulation_mappings: Vec<SimulationMapping>,
    pub parameters: Vec<ExposedParameter>,
    pub integration: Integration,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum AssemblyKind {
    Component,
    #[default]
    System,
}

impl Assembly {
    pub const MAX_CAD_PARAMETERS: usize = 32;

    pub fn kind(&self) -> Kind {
        match self.owner {
            AssemblyKind::Component => Kind::Component,
            AssemblyKind::System => Kind::System,
        }
    }

    /// A named contact pair honors explicit exclusions on its local Joints.
    pub fn excludes_local_contact(&self, first: &ObjectId, second: &ObjectId) -> bool {
        self.joints.iter().any(|joint| {
            !joint.collide
                && ((&joint.a == first && &joint.b == second)
                    || (&joint.b == first && &joint.a == second))
        })
    }

    pub fn has_physical_connectivity(&self) -> bool {
        self.connectivity != super::PhysicalConnectivity::default()
    }

    /// Authored cables in this System, in source order.
    pub fn physical_wires(&self) -> &[super::Wire] {
        &self.connectivity.wires
    }

    /// An occurrence can only configure its own selected, explicitly configurable battery.
    pub fn configurable_battery(&self) -> Option<&Battery> {
        let battery = match &self.power.source {
            PowerSource::Battery(id) => self.batteries.iter().find(|battery| &battery.id == id),
            PowerSource::Automatic => match self.batteries.as_slice() {
                [battery] => Some(battery),
                _ => None,
            },
            _ => None,
        };
        battery.filter(|battery| battery.configurable)
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SelfCollision {
    #[default]
    Authored,
    Off,
}
impl SelfCollision {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Authored => "authored",
            Self::Off => "off",
        }
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct Environment {
    pub gravity: [f64; 3],
    pub step_ns: u64,
    pub solver: SolverQuality,
    pub seed: u64,
    pub ground: bool,
    pub ground_material: MaterialRef,
    pub lighting: WorldLighting,
}
impl Environment {
    pub const STEP_NS_RANGE: core::ops::RangeInclusive<u64> = 100_000..=100_000_000;
    pub const DEFAULT_SCENE_STEP_NS: u64 = 2_000_000;
    pub const DEFAULT_SCENARIO_STEP_NS: u64 = 12_000_000;
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SolverQuality {
    #[default]
    Standard,
    High,
}
impl SolverQuality {
    pub fn label(self) -> &'static str {
        match self {
            Self::Standard => "Standard",
            Self::High => "High",
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WorldLighting {
    pub sun_lux: f64,
    pub azimuth_deg: f64,
    pub elevation_deg: f64,
    pub shadows: bool,
    pub ambient: f64,
    pub background: f64,
    pub exposure_ev: f64,
}
impl WorldLighting {
    pub fn sun_direction(self) -> [f64; 3] {
        let (yaw_sin, yaw_cos) = self.azimuth_deg.to_radians().sin_cos();
        let (pitch_sin, pitch_cos) = self.elevation_deg.to_radians().sin_cos();
        [yaw_cos * pitch_cos, yaw_sin * pitch_cos, pitch_sin]
    }
}
impl Default for WorldLighting {
    fn default() -> Self {
        Self {
            sun_lux: 30_000.,
            azimuth_deg: -143.13010235415598,
            elevation_deg: 50.19442890773481,
            shadows: true,
            ambient: 1600.,
            background: 1.,
            exposure_ev: 12.,
        }
    }
}
impl Default for Environment {
    fn default() -> Self {
        Self {
            gravity: [0., 0., -9.80665],
            step_ns: Self::DEFAULT_SCENE_STEP_NS,
            solver: SolverQuality::Standard,
            seed: 1,
            ground: true,
            ground_material: MaterialRef::Default,
            lighting: WorldLighting::default(),
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TestProgram {
    pub id: ObjectId,
    pub manifest: String,
    pub timeout_ns: u64,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scene {
    pub environment: Environment,
    pub occurrences: Vec<Include>,
    pub frames: Vec<SceneFrame>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct SceneFrame {
    pub id: ObjectId,
    pub label: Option<String>,
    pub pose: Pose,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SceneReference {
    Local(String),
    Library(InstanceId),
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceLink {
    pub reference: SceneReference,
    pub uid: DefinitionUid,
    pub step_ns: Option<u64>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpawnTemplate {
    pub id: InstanceId,
    pub path: String,
    pub uid: DefinitionUid,
}
#[derive(Clone, Debug, PartialEq)]
pub struct PlacementOverride {
    pub occurrence: InstanceId,
    pub pose: Option<Pose>,
    pub placement: Option<Placement>,
    pub parameters: BTreeMap<String, String>,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scenario {
    pub participants: Vec<Include>,
    pub attachments: Vec<Attachment>,
    pub template: Option<SourceLink>,
    pub spawn_templates: Vec<SpawnTemplate>,
    pub overrides: Vec<PlacementOverride>,
    pub program: Option<TestProgram>,
    pub connections: Vec<ScenarioConnection>,
}
#[derive(Clone, Debug, PartialEq)]
pub enum Definition {
    Assembly(Box<Assembly>),
    Scene(Scene),
    Scenario(Box<Scenario>),
    Behavior { entry: Option<String> },
}
impl Definition {
    pub fn kind(&self) -> Kind {
        match self {
            Self::Assembly(assembly) => assembly.kind(),
            Self::Scene(_) => Kind::Scene,
            Self::Scenario(_) => Kind::Scenario,
            Self::Behavior { .. } => Kind::Behavior,
        }
    }
    pub fn attachments(&self) -> &[Attachment] {
        match self {
            Self::Assembly(assembly) => &assembly.integration.attachments,
            Self::Scenario(scenario) => &scenario.attachments,
            _ => &[],
        }
    }

    pub fn children(&self) -> &[Include] {
        match self {
            Self::Assembly(s) => &s.integration.children,
            Self::Scene(s) => &s.occurrences,
            Self::Scenario(s) => s.participants.as_slice(),
            Self::Behavior { .. } => &[],
        }
    }
    pub fn integration(&self) -> Option<&Integration> {
        match self {
            Self::Assembly(s) => Some(&s.integration),
            Self::Scene(_) | Self::Scenario(_) | Self::Behavior { .. } => None,
        }
    }
    pub fn world(&self) -> Option<&Scene> {
        match self {
            Self::Scene(scene) => Some(scene),
            Self::Assembly(_) | Self::Scenario(_) | Self::Behavior { .. } => None,
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Header {
    pub uid: Option<DefinitionUid>,
    pub version: DefinitionVersion,
    pub origin: Option<DefinitionOrigin>,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DefinitionOrigin {
    pub uid: DefinitionUid,
    pub version: DefinitionVersion,
}
