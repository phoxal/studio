use super::{
    AnchorTarget, Assignment, Attachment, AttachmentMethod, Battery, CadBase, CadOperation,
    CameraKind, ChargePort, ChargeRole, ChargeStorage, Collider, Computing, Connection,
    ContactSensor, Controller, DRIVER_MANIFEST, Definition, DesignSetting, Driver,
    DriverConfiguration, Endpoint, Environment, ExposedParameter, Geometry, Imu, Include, Joint,
    JointKind, Kind, Light, MassProperties, MaterialDefinition, MaterialRef, MeasurementModel,
    Mount, MountExport, MountPlacement, PerceptionSensor, Placement, PlacementOverride, PortExport,
    PortPath, Pose, Power, PowerSource, Primary, ProgramSetting, Reference, RelativeOccurrencePath,
    ResourceBoundary, ResourceTarget, ScenarioConnection, SceneFrame, SelfCollision, Solid,
    SolverQuality, SourceDocument, SourceLink, SpawnTemplate, SystemHost, TestProgram, Vacuum,
};
use super::{
    CadBooleanMode, CadContourSegment, CadEdge, CadEdgeTreatment, CadFeature, CadFeatureLength,
    CadGeometry, CadHoleCenter, CadHoleDepth, CadLength, CadMirrorPlane, CadProfile, CadRepetition,
    CadSketch, CadSketchBinding, CadSketchPlane, CadSweep, CadSweepOperation, ComponentSketch,
    SketchProfile,
};
use crate::format::Diagnostic;
use crate::{
    format::xml::escape,
    model::{
        Axis,
        identity::{InstanceId, ObjectId},
    },
};
use alloc::{format, string::ToString};
use core::fmt::Write as _;

/// A source-owned relationship and the operation needed to review or repair it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RemovalDependency {
    Object(ObjectId, String),
    Primary,
    Power,
    SystemHost,
    Parameter(String),
    Assignment(ResourceTarget, String),
    DriverConfiguration(RelativeOccurrencePath),
}
impl RemovalDependency {
    pub fn description(&self) -> String {
        match self {
            Self::Object(_, label) | Self::Assignment(_, label) => label.clone(),
            Self::Power => "Selected Component power supply".into(),
            Self::SystemHost => "Selected System Host".into(),
            Self::Primary => "primary interface".into(),
            Self::Parameter(name) => format!("exposed parameter {name}"),
            Self::DriverConfiguration(component) => format!("Driver configuration for {component}"),
        }
    }
}

/// Authored sRGB appearance, independent of physical material and imported opacity.
#[derive(Clone, Debug)]
pub enum SolidAppearance {
    PhysicalMaterial,
    SurfaceColor([f64; 4]),
    ImportedColors,
    ImportedColorOverride([f64; 3]),
}

#[derive(Clone, Debug)]
pub enum Edit {
    RenameRoot(String),
    Rename {
        id: ObjectId,
        label: String,
    },
    AddSolid(Solid),
    ReplaceSolid(Solid),
    SetSolidAppearance {
        id: ObjectId,
        appearance: SolidAppearance,
    },
    UpsertSketch(ComponentSketch),
    SetComponentCadParameter {
        name: String,
        expression: String,
    },
    SetCadParameter {
        solid: ObjectId,
        name: String,
        expression: String,
    },
    AddCadHole {
        solid: ObjectId,
        feature: ObjectId,
        side: Axis,
        center: CadHoleCenter,
        diameter: CadLength,
        depth: CadHoleDepth,
    },
    AddCadEdgeTreatment {
        solid: ObjectId,
        feature: ObjectId,
        edges: Vec<CadEdge>,
        treatment: CadEdgeTreatment,
    },
    SetCadEdgeTreatment {
        solid: ObjectId,
        feature: ObjectId,
        edges: Vec<CadEdge>,
        treatment: CadEdgeTreatment,
    },
    AddCadShell {
        solid: ObjectId,
        feature: ObjectId,
        openings: Vec<Axis>,
        thickness: CadLength,
    },
    AddCadBooleanSweep {
        solid: ObjectId,
        feature: ObjectId,
        binding: CadSketchBinding,
        operation: CadSweepOperation,
        mode: CadBooleanMode,
    },
    AddCadRepetition {
        solid: ObjectId,
        feature: ObjectId,
        source: ObjectId,
        placement: CadRepetition,
    },
    SetCadRepetition {
        solid: ObjectId,
        feature: ObjectId,
        source: ObjectId,
        placement: CadRepetition,
    },
    SetCadFeatureSuppressed {
        solid: ObjectId,
        feature: ObjectId,
        suppressed: bool,
    },
    RemoveCadFeature {
        solid: ObjectId,
        feature: ObjectId,
    },
    RenameCadFeature {
        solid: ObjectId,
        feature: ObjectId,
        label: String,
    },
    SetCadFeatureLengths {
        solid: ObjectId,
        feature: ObjectId,
        lengths: Vec<(CadFeatureLength, String)>,
    },
    SetCadSweepOperation {
        solid: ObjectId,
        feature: ObjectId,
        operation: CadSweepOperation,
    },
    SetCadSweepProfile {
        solid: ObjectId,
        feature: ObjectId,
        sketch: ObjectId,
        profile: ObjectId,
        operation: CadSweepOperation,
    },
    ReplaceJoint(Joint),
    ReplaceInclude(Include),
    SetPrimary(Primary),
    SetParameter(ExposedParameter),
    RemoveParameter(String),
    ClearPrimary,
    SetMaterial(MaterialDefinition),
    ReplaceMaterialUses {
        from: ObjectId,
        to: MaterialRef,
    },
    SetEnvironment(Environment),
    SetFrame(SceneFrame),
    SetProgram(TestProgram),
    SetTemplate(SourceLink),
    ClearTemplate,
    SetSpawnTemplate(SpawnTemplate),
    SetPlacementOverride(PlacementOverride),
    SetCategory(String),
    SetSelfCollision(SelfCollision),
    AddBehavior {
        id: ObjectId,
        source: Reference,
    },
    SetProgramSetting {
        program: ObjectId,
        name: String,
        value: Option<ProgramSetting>,
    },
    SetConnection(Connection),
    SetWire(super::Wire),
    AddScenarioConnection(ScenarioConnection),
    AddControllerProgram {
        id: ObjectId,
        entry: String,
    },
    AddControllerExport(PortExport),
    SetDriver(Option<Driver>),
    SetDriverConfiguration {
        component: RelativeOccurrencePath,
        configuration: Option<DriverConfiguration>,
    },
    SetBattery(Battery),
    SetPower(Power),
    SetSystemHost(Option<SystemHost>),
    SetComputing(Computing),
    SetChargePort(ChargePort),
    SetContactSensor(ContactSensor),
    SetButtonContactMapping {
        port: PortPath,
        sensor: ObjectId,
    },
    SetPerceptionSensor(PerceptionSensor),
    SetImu(Imu),
    SetLight(Light),
    SetVacuum(Vacuum),
    SetRequirement(ResourceBoundary),
    SetProvider(ResourceBoundary),
    SetAssignment(Assignment),
    RemoveAssignment(ResourceTarget),
    AddInclude(Include),
    SetOccurrenceParameter {
        child: InstanceId,
        name: String,
        value: Option<String>,
    },
    AddJoint(Joint),
    SetMount(Mount),
    SetMountExport(MountExport),
    AddAttachment(Attachment),
    ReplaceAttachment(Attachment),
    SetPose {
        id: ObjectId,
        pose: Pose,
    },
    Remove(ObjectId),
    Reorder {
        id: ObjectId,
        before: Option<ObjectId>,
    },
}
fn geometry_acknowledgment(field: &str, digest: Option<[u8; 32]>) -> String {
    digest
        .map(|digest| {
            let value = digest
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>();
            format!(" {field}=\"{value}\"")
        })
        .unwrap_or_default()
}
fn vector(values: &[f64]) -> String {
    values
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(" ")
}
fn pose(p: Pose, position: &str, rotation: &str) -> String {
    format!(
        " {position}=\"{}\" {rotation}=\"{}\"",
        vector(&p.position),
        vector(&p.rotation)
    )
}
fn reference(value: &Reference) -> String {
    match value {
        Reference::Owned(p) => format!("ownership=\"owned\" path=\"{}\"", escape(p)),
        Reference::External(p) => format!("ownership=\"external\" path=\"{}\"", escape(p)),
        Reference::Library(id) => format!("ownership=\"library\" dependency=\"{id}\""),
    }
}
fn program_setting_fields(value: &ProgramSetting) -> Vec<(&'static str, String)> {
    match value {
        ProgramSetting::Literal(value) => vec![("value", value.clone())],
        ProgramSetting::Design(DesignSetting::CadParameter { solid, name }) => {
            vec![("solid", solid.to_string()), ("parameter", name.clone())]
        }
        ProgramSetting::Design(DesignSetting::CylinderRadius { solid, region }) => {
            let mut fields = vec![
                ("measure", "cylinder_radius".into()),
                ("solid", solid.to_string()),
            ];
            fields.extend(region.iter().map(|name| ("region", name.clone())));
            fields
        }
        ProgramSetting::Design(DesignSetting::OriginDistance { a, b }) => vec![
            ("measure", "origin_distance".into()),
            ("a", a.to_string()),
            ("b", b.to_string()),
        ],
        ProgramSetting::Design(DesignSetting::CylinderCenterDistance {
            a,
            a_region,
            b,
            b_region,
        }) => vec![
            ("measure", "cylinder_center_distance".into()),
            ("a", a.to_string()),
            ("a_region", a_region.clone()),
            ("b", b.to_string()),
            ("b_region", b_region.clone()),
        ],
    }
}

fn configuration_values(configuration: &DriverConfiguration) -> String {
    configuration
        .values
        .iter()
        .map(|value| {
            format!(
                "<value name=\"{}\" si=\"{}\" unit=\"{}\"/>",
                escape(&value.name),
                value.value,
                escape(&value.unit)
            )
        })
        .collect()
}
fn anchor_target(value: &AnchorTarget) -> String {
    match value {
        AnchorTarget::Primary => "primary".into(),
        AnchorTarget::Body(body) => body.to_string(),
    }
}
fn mount_anchor(placement: &Placement) -> bool {
    matches!(placement, Placement::Fixed(anchor)
        if matches!(anchor.endpoint, AnchorTarget::Body(Endpoint::Mount { .. })))
}
pub fn resource_target(value: &ResourceTarget) -> String {
    match value {
        ResourceTarget::Local { object, member } => format!("{object}.{member}"),
        ResourceTarget::Child { child, member } => format!("{child}.{member}"),
    }
}
fn execution_member(target: &ResourceTarget) -> bool {
    matches!(target, ResourceTarget::Local { member, .. } if member == "execution")
}
fn material_assignment(reference: &MaterialRef) -> String {
    match reference {
        MaterialRef::Default => String::new(),
        MaterialRef::Local(id) => format!(" physical_material=\"{id}\""),
    }
}
#[derive(Clone, Copy)]
struct SketchRecord<'a> {
    tag: &'static str,
    attributes: [Option<&'a str>; 5],
}

impl<'a> SketchRecord<'a> {
    const FIELDS: [&'static str; 5] = ["x", "y", "through_x", "through_y", "axis"];

    fn point([x, y]: &'a [CadLength; 2]) -> Self {
        Self {
            tag: "point",
            attributes: [Some(x.expression()), Some(y.expression()), None, None, None],
        }
    }

    fn segment(segment: &'a CadContourSegment) -> Self {
        let [x, y] = segment
            .start
            .each_ref()
            .map(|coordinate| coordinate.as_ref().map(CadLength::expression));
        match &segment.through {
            Some([u, v]) => Self {
                tag: "arc",
                attributes: [x, y, Some(u.expression()), Some(v.expression()), None],
            },
            None => Self {
                tag: "line",
                attributes: [x, y, None, None, segment.axis.map(|axis| axis.name())],
            },
        }
    }

    fn write(self, output: &mut String) {
        write!(output, "<{}", self.tag).expect("Writing to a String cannot fail");
        for (field, value) in Self::FIELDS.into_iter().zip(self.attributes) {
            if let Some(value) = value {
                write!(output, " {field}=\"{}\"", escape(value))
                    .expect("Writing to a String cannot fail");
            }
        }
        output.push_str("/>");
    }
}

fn write_cad_profile(content: &mut String, profile: &CadProfile) {
    match profile {
        CadProfile::Rectangle {
            center: [x, y],
            size: [width, height],
        } => {
            write!(
                content,
                "<rectangle x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\"/>",
                escape(x.expression()),
                escape(y.expression()),
                escape(width.expression()),
                escape(height.expression())
            )
            .expect("Writing to a String cannot fail");
        }
        CadProfile::Circle {
            center: [x, y],
            diameter,
        } => {
            write!(
                content,
                "<circle x=\"{}\" y=\"{}\" diameter=\"{}\"/>",
                escape(x.expression()),
                escape(y.expression()),
                escape(diameter.expression())
            )
            .expect("Writing to a String cannot fail");
        }
        CadProfile::Polygon(points) => {
            content.push_str("<polygon>");
            for point in points {
                SketchRecord::point(point).write(content);
            }
            content.push_str("</polygon>");
        }
        CadProfile::Contour(contour) => {
            content.push_str("<contour>");
            for segment in contour.segments() {
                SketchRecord::segment(segment).write(content);
            }
            content.push_str("</contour>");
        }
    }
}

fn write_cad_cutout(content: &mut String, profile: &CadProfile) {
    content.push_str("<cutout>");
    write_cad_profile(content, profile);
    content.push_str("</cutout>");
}

fn record_indentation(source: &str, offset: usize) -> (&str, &str) {
    source[..offset]
        .rsplit_once('\n')
        .filter(|(_, indent)| {
            indent.len() <= 128 && indent.bytes().all(|byte| matches!(byte, b' ' | b'\t'))
        })
        .map_or(("", ""), |(prefix, indent)| {
            (if prefix.ends_with('\r') { "\r\n" } else { "\n" }, indent)
        })
}

fn after_inline_comments(source: &str, mut offset: usize) -> usize {
    loop {
        let rest = source[offset..].trim_start_matches([' ', '\t']);
        let Some(comment_end) = rest
            .strip_prefix("<!--")
            .and_then(|comment| comment.find("-->"))
        else {
            return offset;
        };
        offset = source.len() - rest.len() + "<!--".len() + comment_end + "-->".len();
    }
}

fn unique_child(
    source: &crate::format::xml::Syntax,
    parent: usize,
    name: &str,
    id: Option<&ObjectId>,
) -> Option<usize> {
    let mut candidates = source.elements().iter().enumerate().filter(|(_, entry)| {
        entry.parent() == Some(parent)
            && entry.name() == name
            && id.is_none_or(|id| {
                entry
                    .attribute("id")
                    .is_some_and(|value| value.value() == id.as_str())
            })
    });
    let (index, _) = candidates.next()?;
    candidates.next().is_none().then_some(index)
}

fn solid_issue(document: &SourceDocument, index: usize) -> Option<Diagnostic> {
    let elements = document.syntax().elements();
    let span = elements[index].span();
    document
        .issues()
        .iter()
        .find(|issue| span.contains(&elements[issue.element].span().start))
        .map(|issue| issue.diagnostic.clone())
}

fn cad_solid<'a>(
    document: &'a SourceDocument,
    id: &ObjectId,
) -> Option<(&'a Solid, &'a CadGeometry)> {
    let Definition::Assembly(assembly) = document.definition() else {
        return None;
    };
    let solid = assembly.solids.iter().find(|solid| &solid.id == id)?;
    match &solid.geometry {
        Geometry::Cad(cad) => Some((solid, cad)),
        _ => None,
    }
}

struct CadFeatureTarget<'a> {
    solid_index: usize,
    feature_index: usize,
    solid: &'a Solid,
    cad: &'a CadGeometry,
    feature: &'a CadFeature,
}

struct CadSolidTarget<'a> {
    solid_index: usize,
    cad_index: usize,
    solid: &'a Solid,
    cad: &'a CadGeometry,
}

fn cad_inputs_changed(before: &CadGeometry, after: &CadGeometry) -> bool {
    let same_base = match (&before.base, &after.base) {
        (
            CadBase::Sweep { id: left, sweep: a },
            CadBase::Sweep {
                id: right,
                sweep: b,
            },
        ) => left == right && same_sweep_shape(a, b),
        _ => before.base == after.base,
    };
    !same_base
        || !before
            .active_features()
            .map(Some)
            .chain(core::iter::once(None))
            .zip(
                after
                    .active_features()
                    .map(Some)
                    .chain(core::iter::once(None)),
            )
            .all(|(a, b)| match (a, b) {
                (Some(a), Some(b)) => match (&a.operation, &b.operation) {
                    (
                        CadOperation::Sweep {
                            sweep: left,
                            mode: left_mode,
                        },
                        CadOperation::Sweep {
                            sweep: right,
                            mode: right_mode,
                        },
                    ) => {
                        a.id() == b.id() && left_mode == right_mode && same_sweep_shape(left, right)
                    }
                    _ => a == b,
                },
                (None, None) => true,
                _ => false,
            })
}

fn same_sweep_shape(a: &CadSweep, b: &CadSweep) -> bool {
    same_evaluated_sketch(a.evaluated_sketch(), b.evaluated_sketch())
        && same_evaluated_sweep(&a.operation, &b.operation)
        && a.evaluated_axis() == b.evaluated_axis()
        && a.evaluated_axis_line() == b.evaluated_axis_line()
}

fn same_evaluated_profile(before: &CadProfile, after: &CadProfile) -> bool {
    let point = |pair: &[CadLength; 2]| pair.each_ref().map(CadLength::metres);
    match (before, after) {
        (
            CadProfile::Rectangle {
                center: before_center,
                size: before_size,
            },
            CadProfile::Rectangle {
                center: after_center,
                size: after_size,
            },
        ) => point(before_center) == point(after_center) && point(before_size) == point(after_size),
        (
            CadProfile::Circle {
                center: before_center,
                diameter: before_diameter,
            },
            CadProfile::Circle {
                center: after_center,
                diameter: after_diameter,
            },
        ) => {
            point(before_center) == point(after_center)
                && before_diameter.metres() == after_diameter.metres()
        }
        (CadProfile::Polygon(before), CadProfile::Polygon(after)) => {
            before.iter().map(point).eq(after.iter().map(point))
        }
        (CadProfile::Contour(before), CadProfile::Contour(after)) => {
            before.evaluated_segments().eq(after.evaluated_segments())
        }
        _ => false,
    }
}

fn same_evaluated_sketch(before: &CadSketch, after: &CadSketch) -> bool {
    before.plane == after.plane
        && before.offset.metres() == after.offset.metres()
        && same_evaluated_profile(&before.profile, &after.profile)
        && before.cutouts.len() == after.cutouts.len()
        && before
            .cutouts
            .iter()
            .zip(&after.cutouts)
            .all(|(before, after)| same_evaluated_profile(before, after))
}

fn same_evaluated_sweep(before: &CadSweepOperation, after: &CadSweepOperation) -> bool {
    match (before, after) {
        (
            CadSweepOperation::Extrude {
                depth: before,
                symmetric: before_symmetric,
            },
            CadSweepOperation::Extrude {
                depth: after,
                symmetric: after_symmetric,
            },
        ) => before.metres() == after.metres() && before_symmetric == after_symmetric,
        (
            CadSweepOperation::Revolve {
                axis: before_axis,
                offset: before_offset,
                angle: before_angle,
            },
            CadSweepOperation::Revolve {
                axis,
                offset,
                angle,
            },
        ) => {
            before_axis == axis
                && before_offset.metres() == offset.metres()
                && before_angle.radians() == angle.radians()
        }
        (
            CadSweepOperation::RevolveAboutLine { angle: before, .. },
            CadSweepOperation::RevolveAboutLine { angle: after, .. },
        ) => before.radians() == after.radians(),
        _ => false,
    }
}

fn solid(s: &Solid) -> String {
    let geometry = match &s.geometry {
        Geometry::Box(size) => format!("geometry=\"box\" size=\"{}\"", vector(size)),
        Geometry::Sphere(r) => format!("geometry=\"sphere\" radius=\"{r}\""),
        Geometry::Cylinder { radius, length } => {
            format!("geometry=\"cylinder\" radius=\"{radius}\" length=\"{length}\"")
        }
        Geometry::Capsule { radius, length } => {
            format!("geometry=\"capsule\" radius=\"{radius}\" length=\"{length}\"")
        }
        Geometry::Cad(_) => "geometry=\"cad\"".into(),
        Geometry::Imported {
            asset,
            scale,
            up,
            forward,
        } => format!(
            "geometry=\"{}\" asset=\"{}\" scale=\"{scale}\" up=\"{}\" forward=\"{}\"",
            crate::model::GeometryFormat::from_path(std::path::Path::new(asset))
                .map_or("glb", crate::model::GeometryFormat::name),
            escape(asset),
            up.name(),
            forward.name()
        ),
    };
    let mass = match &s.mass {
        MassProperties::Derived => String::new(),
        MassProperties::Manual {
            mass,
            center,
            inertia,
        } => format!(
            " mass=\"{mass}\" center=\"{}\" inertia=\"{}\"",
            vector(center),
            vector(inertia)
        ),
    };
    let review = if s.manual_mass_review {
        r#" manual_mass_review="true""#
    } else {
        ""
    };
    let collider = match s.collider {
        Collider::Exact => "exact",
        Collider::Convex => "convex",
        Collider::Compound => "compound",
        Collider::Cylinders => "cylinders",
        Collider::StaticMesh => "static_mesh",
    };
    let regions = s
        .regions
        .iter()
        .filter(|region| region.cylinder.is_some() || region.physical != MaterialRef::Default)
        .map(|r| {
            if let Some(cylinder) = r.cylinder {
                return format!(
                    "<collision_cylinder region=\"{}\" radius=\"{}\" min_z=\"{}\" max_z=\"{}\"{}/>",
                    escape(&r.material),
                    cylinder.radius,
                    cylinder.min_z,
                    cylinder.max_z,
                    material_assignment(&r.physical)
                );
            }
            format!(
                "<material_region material=\"{}\"{}/>",
                escape(&r.material),
                material_assignment(&r.physical)
            )
        })
        .collect::<String>();
    let mut content = regions;
    if let Geometry::Cad(cad) = &s.geometry {
        content.push_str("<cad>");
        for parameter in &cad.parameters {
            write!(
                content,
                "<parameter name=\"{}\" value=\"{}\"/>",
                escape(&parameter.name),
                escape(parameter.value.expression())
            )
            .expect("Writing to a String cannot fail");
        }
        match &cad.base {
            CadBase::Box { id, size } => {
                write!(content, "<box id=\"{id}\" size=\"{}\"/>", vector(size))
            }
            CadBase::Cylinder { id, radius, length } => {
                write!(
                    content,
                    "<cylinder id=\"{id}\" radius=\"{radius}\" length=\"{length}\"/>"
                )
            }
            CadBase::Step { id, asset } => {
                write!(content, "<step id=\"{id}\" asset=\"{}\"/>", escape(asset))
            }
            CadBase::Sweep { id, sweep } => write_sweep(&mut content, id, sweep, None, ""),
        }
        .expect("Writing to a String cannot fail");
        for feature in &cad.features {
            let id = feature.id();
            let suppression = if feature.suppressed {
                r#" suppressed="true""#
            } else {
                ""
            };
            match &feature.operation {
                CadOperation::Hole {
                    center,
                    diameter,
                    side,
                    depth,
                } => write_cad_hole(
                    &mut content,
                    id,
                    suppression,
                    *side,
                    center,
                    diameter,
                    depth,
                ),
                CadOperation::EdgeTreatment {
                    base,
                    edges,
                    treatment,
                } => {
                    write_cad_edge_treatment(&mut content, id, suppression, base, edges, treatment)
                }
                CadOperation::Sweep { sweep, mode } => {
                    write_sweep(&mut content, id, sweep, Some(mode.name()), suppression)
                }
                CadOperation::Shell {
                    base,
                    openings,
                    thickness,
                } => write_cad_shell(&mut content, id, suppression, base, openings, thickness),
                CadOperation::Repeat { source, placement } => {
                    write_cad_repetition(&mut content, id, suppression, source, placement)
                }
            }
            .expect("Writing to a String cannot fail");
        }
        content.push_str("</cad>");
    }
    let ending = if content.is_empty() {
        "/>".to_string()
    } else {
        format!(">{content}</solid>")
    };
    let mut dynamics = String::new();
    for (name, value) in [
        ("linear_damping", s.linear_damping),
        ("angular_damping", s.angular_damping),
        ("rolling_resistance_m", s.rolling_resistance_m),
    ] {
        if value != 0. {
            write!(dynamics, " {name}=\"{value}\"").expect("writing to a String cannot fail");
        }
    }
    let color_override = s.visual.import_color.map_or_else(String::new, |color| {
        format!(" color_override=\"{}\"", vector(&color))
    });
    let color = s.visual.color.map_or_else(String::new, |color| {
        format!(" color=\"{}\"", vector(&color))
    });
    format!(
        "<solid id=\"{}\" {geometry}{}{}{color}{color_override} collider=\"{collider}\"{mass}{review}{dynamics}{ending}",
        s.id,
        pose(s.pose, "position", "rotation"),
        material_assignment(&s.physical),
    )
}

fn write_cad_hole(
    content: &mut String,
    id: &ObjectId,
    suppression: &str,
    side: Axis,
    center: &CadHoleCenter,
    diameter: &CadLength,
    depth: &CadHoleDepth,
) -> core::fmt::Result {
    let depth = match depth {
        CadHoleDepth::Through => "through",
        CadHoleDepth::Blind(length) => length.expression(),
    };
    write!(content, "<hole id=\"{id}\"{suppression}")?;
    match center {
        CadHoleCenter::Coordinates(center) => write!(content, " center=\"{}\"", vector(center))?,
        CadHoleCenter::SketchPoint { binding, .. } => write!(
            content,
            " sketch=\"{}\" point=\"{}\"{}",
            binding.sketch,
            binding.point,
            pose(
                binding.solid_from_component,
                "binding_position",
                "binding_rotation"
            ),
        )?,
    }
    write!(
        content,
        " diameter=\"{}\" side=\"{}\" depth=\"{}\"/>",
        escape(diameter.expression()),
        side.name(),
        escape(depth),
    )
}

fn write_cad_edge_treatment(
    content: &mut String,
    id: &ObjectId,
    suppression: &str,
    base: &ObjectId,
    edges: &[CadEdge],
    treatment: &CadEdgeTreatment,
) -> core::fmt::Result {
    let (field, value) = treatment.dimension();
    let name = treatment.name();
    write!(
        content,
        "<{name} id=\"{id}\"{suppression} feature=\"{base}\" {field}=\"{}\">",
        escape(value.expression()),
    )?;
    for edge in edges {
        write_cad_edge(content, edge)?;
    }
    write!(content, "</{name}>")
}

fn write_cad_edge(content: &mut String, edge: &CadEdge) -> core::fmt::Result {
    match edge {
        CadEdge::Planes { planes, at } => {
            let [a, b] = planes.map(Axis::name);
            write!(content, "<edge planes=\"{a} {b}\"")?;
            if let Some(at) = at {
                write!(content, " at=\"{at}\"")?;
            }
            write!(content, "/>")
        }
        CadEdge::Rim(side) => write!(content, "<edge rim=\"{}\"/>", side.name()),
    }
}

fn write_cad_shell(
    content: &mut String,
    id: &ObjectId,
    suppression: &str,
    base: &ObjectId,
    openings: &[Axis],
    thickness: &CadLength,
) -> core::fmt::Result {
    let sides = openings
        .iter()
        .map(|side| side.name())
        .collect::<Vec<_>>()
        .join(" ");
    write!(
        content,
        "<shell id=\"{id}\"{suppression} feature=\"{base}\" open=\"{sides}\" thickness=\"{}\"/>",
        escape(thickness.expression()),
    )
}

fn write_cad_repetition(
    content: &mut String,
    id: &ObjectId,
    suppression: &str,
    source: &ObjectId,
    placement: &CadRepetition,
) -> core::fmt::Result {
    write!(
        content,
        "<{} id=\"{id}\"{suppression} feature=\"{source}\"",
        placement.name(),
    )?;
    for (attribute, value) in repetition_attributes(placement) {
        write!(content, " {attribute}=\"{}\"", escape(&value))?;
    }
    content.write_str("/>")
}

fn repetition_attributes(placement: &CadRepetition) -> Vec<(&'static str, String)> {
    match placement {
        CadRepetition::Mirror { plane, offset } => {
            let mut attributes = vec![
                ("plane", plane.to_string()),
                ("offset", offset.expression().to_owned()),
            ];
            if let CadMirrorPlane::Face { distance_m, .. } = plane {
                attributes.push(("plane_distance", format!("{distance_m} m")));
            }
            attributes
        }
        CadRepetition::Linear {
            axis,
            count,
            spacing,
            second,
        } => {
            let mut attributes = vec![
                ("axis", axis.to_string()),
                ("count", count.to_string()),
                ("spacing", spacing.expression().to_owned()),
            ];
            if let Some(second) = second {
                attributes.extend([
                    ("second_axis", second.axis.to_string()),
                    ("second_count", second.count.to_string()),
                    ("second_spacing", second.spacing.expression().to_owned()),
                ]);
            }
            attributes
        }
        CadRepetition::Circular {
            axis,
            count,
            center,
            angle,
        } => vec![
            ("axis", axis.to_string()),
            ("count", count.to_string()),
            ("center", vector(center)),
            ("angle", angle.expression().to_owned()),
        ],
    }
}

fn component_sketch_record(sketch: &ComponentSketch) -> String {
    let plane = sketch.plane.name();
    let frame = match sketch.plane {
        CadSketchPlane::Principal(_) => String::new(),
        CadSketchPlane::Custom(frame) => pose(frame, "origin", "rotation"),
    };
    let mut content = format!(
        "<sketch id=\"{}\" label=\"{}\" plane=\"{plane}\" offset=\"{}\"{frame}",
        sketch.id,
        escape(&sketch.label),
        escape(sketch.offset.expression())
    );
    if let Some(reference) = &sketch.face_reference {
        write!(
            content,
            " reference_solid=\"{}\" reference_point=\"{}\" reference_normal=\"{}\"",
            reference.solid,
            vector(&reference.point),
            vector(&reference.normal)
        )
        .expect("Writing to a String cannot fail");
    }
    if sketch.profiles.is_empty()
        && sketch.construction_lines.is_empty()
        && sketch.open_paths.is_empty()
        && sketch.points.is_empty()
    {
        content.push_str("/>");
        return content;
    }
    content.push('>');
    for profile in &sketch.profiles {
        write!(content, "<profile id=\"{}\"", profile.id).expect("Writing to a String cannot fail");
        if let Some(section) = &profile.section {
            write!(content, " section_solid=\"{}\"", section.solid)
                .expect("Writing to a String cannot fail");
            if let Some(face) = section.face {
                write!(content, " section_face=\"{}\"", face.name())
                    .expect("Writing to a String cannot fail");
            }
        }
        if profile.source_paths.is_empty() {
            content.push('>');
            write_cad_profile(&mut content, &profile.exterior);
        } else {
            content.push_str(" paths=\"");
            for (index, path) in profile.source_paths.iter().enumerate() {
                if index > 0 {
                    content.push(' ');
                }
                content.push_str(path.as_str());
            }
            content.push_str("\">");
        }
        for cutout in &profile.cutouts {
            write_cad_cutout(&mut content, cutout);
        }
        content.push_str("</profile>");
    }
    for line in &sketch.construction_lines {
        write!(
            content,
            "<construction_line id=\"{}\" x=\"{}\" y=\"{}\" end_x=\"{}\" end_y=\"{}\"/>",
            line.id,
            escape(line.start[0].expression()),
            escape(line.start[1].expression()),
            escape(line.end[0].expression()),
            escape(line.end[1].expression()),
        )
        .expect("Writing to a String cannot fail");
    }
    for path in &sketch.open_paths {
        if let Some(relation) = sketch
            .tangent_arcs
            .iter()
            .find(|relation| relation.target == path.id)
        {
            let end = &path.segments[0].end;
            write!(
                content,
                "<tangent_arc id=\"{}\" source=\"{}\" at_start=\"{}\" end_x=\"{}\" end_y=\"{}\"/>",
                path.id,
                relation.source,
                relation.at_start,
                escape(end[0].expression()),
                escape(end[1].expression()),
            )
            .expect("Writing to a String cannot fail");
            continue;
        }
        write!(
            content,
            "<open_path id=\"{}\" x=\"{}\" y=\"{}\">",
            path.id,
            escape(path.start[0].expression()),
            escape(path.start[1].expression()),
        )
        .expect("Writing to a String cannot fail");
        for segment in &path.segments {
            write!(
                content,
                "<path_segment end_x=\"{}\" end_y=\"{}\"",
                escape(segment.end[0].expression()),
                escape(segment.end[1].expression()),
            )
            .expect("Writing to a String cannot fail");
            if let Some([x, y]) = &segment.through {
                write!(
                    content,
                    " through_x=\"{}\" through_y=\"{}\"",
                    escape(x.expression()),
                    escape(y.expression()),
                )
                .expect("Writing to a String cannot fail");
            }
            content.push_str("/>");
        }
        content.push_str("</open_path>");
    }
    for point in &sketch.points {
        if let Some(midpoint) = &point.midpoint {
            write!(
                content,
                "<sketch_point id=\"{}\" midpoint=\"{}\" edge=\"{}\"/>",
                point.id,
                midpoint.owner,
                midpoint.edge + 1,
            )
        } else {
            write!(
                content,
                "<sketch_point id=\"{}\" x=\"{}\" y=\"{}\"/>",
                point.id,
                escape(point.position[0].expression()),
                escape(point.position[1].expression()),
            )
        }
        .expect("Writing to a String cannot fail");
    }
    for relation in &sketch.point_symmetries {
        write!(
            content,
            "<point_symmetry first=\"{}\" second=\"{}\"",
            relation.first, relation.second,
        )
        .expect("Writing to a String cannot fail");
        match &relation.axis {
            super::SketchSymmetryAxis::Segment(line) => {
                write!(
                    content,
                    " line=\"{}\" edge=\"{}\"/>",
                    line.owner,
                    line.edge + 1
                )
            }
            axis => write!(
                content,
                " axis=\"{}\"/>",
                axis.name().expect("an origin axis")
            ),
        }
        .expect("Writing to a String cannot fail");
    }
    for relation in &sketch.equal_diameters {
        content.push_str("<equal_diameters");
        for (prefix, circle) in ["first", "second"].into_iter().zip(&relation.0) {
            write!(content, " {prefix}=\"{}\"", circle.profile)
                .expect("Writing to a String cannot fail");
            if let Some(index) = circle.cutout {
                write!(content, " {prefix}_cutout=\"{}\"", index + 1)
                    .expect("Writing to a String cannot fail");
            }
        }
        content.push_str("/>");
    }
    for constraint in &sketch.line_constraints {
        write!(
            content,
            "<line_constraint kind=\"{}\" reference=\"{}\" reference_edge=\"{}\" driven=\"{}\" driven_edge=\"{}\" reversed=\"{}\"/>",
            constraint.relation.name(),
            constraint.reference.owner,
            constraint.reference.edge + 1,
            constraint.driven.owner,
            constraint.driven.edge + 1,
            constraint.reversed,
        )
        .expect("Writing to a String cannot fail");
    }
    for relation in &sketch.offsets {
        content.push_str("<offset");
        for (prefix, reference) in [("source", &relation.source), ("target", &relation.target)] {
            write!(content, " {prefix}=\"{}\"", reference.owner)
                .expect("Writing to a String cannot fail");
            if let Some(index) = reference.cutout {
                write!(content, " {prefix}_cutout=\"{}\"", index + 1)
                    .expect("Writing to a String cannot fail");
            }
        }
        if let Some(index) = relation.edge {
            write!(content, " source_edge=\"{}\"", index + 1)
                .expect("Writing to a String cannot fail");
        }
        write!(
            content,
            " distance=\"{}\"/>",
            escape(relation.distance.expression())
        )
        .expect("Writing to a String cannot fail");
    }
    content.push_str("</sketch>");
    content
}

fn write_sweep(
    content: &mut String,
    id: &ObjectId,
    sweep: &CadSweep,
    mode: Option<&str>,
    suppression: &str,
) -> core::fmt::Result {
    write!(
        content,
        "<{} id=\"{id}\"{suppression} sketch=\"{}\" profile=\"{}\"",
        sweep.operation.name(),
        sweep.binding.sketch,
        sweep.binding.profile,
    )?;
    if sweep.binding.solid_from_component != Pose::default() {
        content.push_str(&pose(
            sweep.binding.solid_from_component,
            "binding_position",
            "binding_rotation",
        ));
    }
    match &sweep.operation {
        CadSweepOperation::Extrude { depth, symmetric } => {
            write!(content, " depth=\"{}\"", escape(depth.expression()))?;
            if *symmetric {
                content.push_str(" symmetric=\"true\"");
            }
        }
        CadSweepOperation::Revolve {
            axis,
            offset,
            angle,
        } => {
            write!(
                content,
                " axis=\"{}\" axis_offset=\"{}\" angle=\"{}\"",
                axis.name(),
                escape(offset.expression()),
                escape(angle.expression())
            )?;
        }
        CadSweepOperation::RevolveAboutLine {
            line,
            project_axis,
            angle,
        } => {
            write!(
                content,
                " axis=\"{}\" angle=\"{}\"",
                sweep_axis_reference(line),
                escape(angle.expression())
            )?;
            if let super::CadRevolutionReference::Solid(axis) = line {
                write!(
                    content,
                    " axis_point=\"{}\" axis_direction=\"{}\"",
                    vector(&axis.point),
                    axis.direction
                )?;
            }
            if !project_axis {
                content.push_str(" project_axis=\"false\"");
            }
        }
    }
    if let Some(mode) = mode {
        write!(content, " mode=\"{mode}\"")?;
    }
    content.push_str("/>");
    Ok(())
}

fn sweep_axis_reference(line: &super::CadRevolutionReference) -> String {
    match line {
        super::CadRevolutionReference::Sketch(line) => sweep_axis_line(line),
        super::CadRevolutionReference::Solid(axis) => {
            format!("{}:{}", axis.kind.name(), axis.solid)
        }
    }
}

fn sweep_axis_line(line: &super::CadRevolutionLine) -> String {
    let mut axis = String::from("line:");
    if let Some(sketch) = &line.sketch {
        write!(&mut axis, "{sketch}/").unwrap();
    }
    axis.push_str(line.segment.owner.as_str());
    if line.segment.edge != 0 {
        write!(&mut axis, ":{}", line.segment.edge + 1).unwrap();
    }
    axis
}
fn include(c: &Include) -> String {
    let label = c
        .label
        .as_ref()
        .map(|s| format!(" label=\"{}\"", escape(s)))
        .unwrap_or_default();
    let package = c
        .package_entry
        .as_ref()
        .map_or_else(String::new, |path| format!(" package=\"{}\"", escape(path)));
    let uid = c
        .expected_uid
        .as_ref()
        .map_or_else(String::new, |uid| format!(" uid=\"{uid}\""));
    let mut children = String::new();
    for (name, value) in &c.parameters {
        children.push_str(&format!(
            "<parameter name=\"{}\" value=\"{}\"/>",
            escape(name),
            escape(value)
        ));
    }
    let placement = match &c.placement {
        Placement::Free => "",
        Placement::Fixed(a) => {
            children.push_str(&format!(
                "<anchor endpoint=\"{}\"{}/>",
                anchor_target(&a.endpoint),
                pose(a.pose, "position", "rotation")
            ));
            " placement=\"fixed\""
        }
    };
    format!(
        "<include id=\"{}\" {}{uid}{package}{label}{}{placement}>{children}</include>",
        c.id,
        reference(&c.reference),
        pose(c.pose, "position", "rotation")
    )
}
fn measurement_end<const N: usize>(parent: &str, model: &MeasurementModel<N>) -> String {
    if model == &MeasurementModel::default() {
        return "/>".into();
    }
    let range = model
        .range
        .map(|range| format!(" range=\"{}\"", vector(&range)))
        .unwrap_or_default();
    format!(
        "><measurement bias=\"{}\" noise=\"{}\" delay_ns=\"{}\"{range}/></{parent}>",
        vector(&model.bias),
        vector(&model.noise),
        model.delay_ns
    )
}
fn joint(j: &Joint) -> String {
    let kind = match j.kind {
        JointKind::Fixed => "fixed",
        JointKind::Rotational => "rotational",
        JointKind::Linear => "linear",
    };
    let bounds = j
        .limits
        .map(|[min, max]| format!(" min=\"{min}\" max=\"{max}\""))
        .unwrap_or_default();
    let mut features = String::new();
    let effort = if j.kind == JointKind::Linear {
        "max_force"
    } else {
        "max_torque"
    };
    if let Some(a) = &j.actuation {
        let mut models = String::new();
        if let Some(response) = &a.response {
            let rated = response
                .rated_point
                .map_or_else(String::new, |[speed, effort]| {
                    format!(" rated_speed=\"{speed}\" rated_effort=\"{effort}\"")
                });

            let rate = response
                .effort_rate
                .map(|rate| format!(" effort_rate=\"{rate}\""))
                .unwrap_or_default();
            let transmission = if response.gear_ratio != 1. || response.efficiency != 1. {
                format!(
                    " gear_ratio=\"{}\" efficiency=\"{}\"",
                    response.gear_ratio, response.efficiency
                )
            } else {
                String::new()
            };
            models.push_str(&format!(
                "<motor_response stall_effort=\"{}\" no_load_speed=\"{}\"{rated}{rate}{transmission}/>",
                response.stall_effort, response.no_load_speed
            ));
        }
        if let Some(servo) = a.servo {
            models.push_str(&format!(
                "<servo velocity_gain=\"{}\" position_gain=\"{}\" integral_gain=\"{}\" integral_effort_limit=\"{}\"/>",
                servo.velocity_gain, servo.position_gain, servo.integral_gain, servo.integral_effort_limit
            ));
        }
        let ending = if models.is_empty() {
            "/>".into()
        } else {
            format!(">{models}</actuation>")
        };
        let loss = if a.stall_loss_w > 0. {
            format!(" stall_loss_w=\"{}\"", a.stall_loss_w)
        } else {
            String::new()
        };
        features.push_str(&format!(
            "<actuation {effort}=\"{}\" max_speed=\"{}\" idle_w=\"{}\" max_w=\"{}\"{loss}{ending}",
            a.maximum_effort, a.maximum_speed, a.idle_w, a.maximum_w
        ));
    }
    if let Some(e) = &j.encoder {
        features.push_str(&format!(
            "<encoder period_ns=\"{}\" freshness_ns=\"{}\" resolution=\"{}\" power_w=\"{}\"{}",
            e.period_ns,
            e.freshness_ns,
            e.resolution,
            e.power_w,
            measurement_end("encoder", &e.measurement)
        ));
    }
    if let Some(b) = &j.brake {
        features.push_str(&format!(
            "<brake damping=\"{}\" {effort}=\"{}\"/>",
            b.damping, b.maximum_effort
        ));
    }
    if let Some(model) = &j.mechanics {
        let stop = model
            .stop
            .map(|stop| {
                format!(
                    " stop_margin=\"{}\" stop_stiffness=\"{}\"",
                    stop.margin, stop.stiffness
                )
            })
            .unwrap_or_default();
        features.push_str(&format!(
            "<mechanics rest=\"{}\" stiffness=\"{}\" damping=\"{}\" friction=\"{}\" max_effort=\"{}\"{stop}/>",
            model.rest, model.stiffness, model.damping, model.friction, model.maximum_effort
        ));
    }
    let collision = if j.collide { "" } else { " collide=\"false\"" };
    format!(
        "<joint id=\"{}\" kind=\"{kind}\" a=\"{}\" b=\"{}\"{}{} axis=\"{}\" initial=\"{}\"{bounds}{collision}>{features}</joint>",
        j.id,
        j.a,
        j.b,
        pose(j.frame_a, "frame_a", "rotation_a"),
        pose(j.frame_b, "frame_b", "rotation_b"),
        vector(&j.axis),
        j.initial
    )
}
impl SourceDocument {
    /// Relationships that must be reviewed before removing an authored object.
    pub fn removal_dependencies(&self, id: &ObjectId) -> Vec<RemovalDependency> {
        let mut references = Vec::new();
        let child = |child: &InstanceId| child.as_str() == id.as_str();
        let resource = |target: &ResourceTarget| match target {
            ResourceTarget::Local { object, .. } => object == id,
            ResourceTarget::Child { child: target, .. } => child(target.first()),
        };
        if let Definition::Assembly(component) = self.definition() {
            if matches!(&component.power.source, PowerSource::Battery(battery) if battery == id) {
                references.push(RemovalDependency::Power);
            }

            let elements = self.syntax().elements();
            let target = self
                .object_element(id.as_str())
                .map(|index| elements[index].name());
            if target == Some("sketch") {
                for feature in elements.iter().filter(|feature| {
                    let axis_sketch = feature
                        .attribute("axis")
                        .and_then(|field| super::CadRevolutionLine::source_parts(field.value()))
                        .and_then(|(sketch, _)| sketch);
                    matches!(feature.name(), "extrude" | "revolve")
                        && (axis_sketch == Some(id.as_str())
                            || feature
                                .attribute("sketch")
                                .is_some_and(|field| field.value() == id.as_str()))
                }) {
                    let solid = feature.parent().and_then(|cad| elements[cad].parent());
                    if let Some(solid) = solid
                        .and_then(|solid| elements[solid].attribute("id"))
                        .and_then(|field| ObjectId::new(field.value()).ok())
                    {
                        let feature_id = feature.attribute("id").map_or("unnamed", |a| a.value());
                        references.push(RemovalDependency::Object(
                            solid.clone(),
                            format!("CAD feature {} / {feature_id}", self.object_name(&solid)),
                        ));
                    }
                }
            }
            if target == Some("solid") {
                for sketch in &component.sketches {
                    if sketch.profiles.iter().any(|profile| {
                        profile
                            .section
                            .as_ref()
                            .is_some_and(|section| &section.solid == id)
                    }) {
                        references.push(RemovalDependency::Object(
                            sketch.id.clone(),
                            format!("Linked outline in Sketch {}", self.object_name(&sketch.id)),
                        ));
                    }
                }
            }
            let mount_reference = match target {
                Some("solid") => Some(("mount", "body", "Mount")),
                Some("include") => Some(("mount_export", "child", "Mount export")),
                _ => None,
            };
            if let Some((kind, field, label)) = mount_reference {
                for element in elements.iter().filter(|element| {
                    element.parent() == Some(0)
                        && element.name() == kind
                        && element
                            .attribute(field)
                            .is_some_and(|value| value.value() == id.as_str())
                }) {
                    if let Some(reference) = element
                        .attribute("id")
                        .and_then(|value| ObjectId::new(value.value()).ok())
                    {
                        let description = format!("{label} {}", self.object_name(&reference));
                        references.push(RemovalDependency::Object(reference, description));
                    }
                }
            }

            for joint in &component.joints {
                if &joint.a == id || &joint.b == id {
                    references.push(RemovalDependency::Object(
                        joint.id.clone(),
                        format!("Joint {}", self.object_name(&joint.id)),
                    ));
                }
            }
            for parameter in &component.parameters {
                if &parameter.joint == id {
                    references.push(RemovalDependency::Parameter(parameter.name.clone()));
                }
            }
            for battery in &component.batteries {
                if battery.body.as_ref() == Some(id) {
                    references.push(RemovalDependency::Object(
                        battery.id.clone(),
                        format!("Battery {}", self.object_name(&battery.id)),
                    ));
                }
            }
            for port in &component.charge_ports {
                if &port.body == id
                    || matches!(&port.storage,ChargeStorage::Local(battery) if battery==id)
                {
                    references.push(RemovalDependency::Object(
                        port.id.clone(),
                        format!("dock port {}", self.object_name(&port.id)),
                    ));
                }
            }
            for sensor in &component.contact_sensors {
                if &sensor.body == id || sensor.against.as_ref() == Some(id) {
                    references.push(RemovalDependency::Object(
                        sensor.id.clone(),
                        format!("ContactSensor {}", self.object_name(&sensor.id)),
                    ));
                }
            }
            for sensor in &component.perception_sensors {
                if &sensor.body == id {
                    references.push(RemovalDependency::Object(
                        sensor.id.clone(),
                        format!("{} {}", sensor.label(), self.object_name(&sensor.id)),
                    ));
                }
            }
            for light in &component.lights {
                if &light.body == id {
                    references.push(RemovalDependency::Object(
                        light.id.clone(),
                        format!("Light {}", self.object_name(&light.id)),
                    ));
                }
            }
            for vacuum in &component.vacuums {
                if &vacuum.body == id {
                    references.push(RemovalDependency::Object(
                        vacuum.id.clone(),
                        format!("Vacuum {}", self.object_name(&vacuum.id)),
                    ));
                }
            }
            for sensor in &component.imus {
                if &sensor.body == id {
                    references.push(RemovalDependency::Object(
                        sensor.id.clone(),
                        format!("IMU {}", self.object_name(&sensor.id)),
                    ));
                }
            }
            for computer in &component.computing {
                if computer.body.as_ref() == Some(id) {
                    references.push(RemovalDependency::Object(
                        computer.id.clone(),
                        format!("Computing {}", self.object_name(&computer.id)),
                    ));
                }
            }
            let connectivity = &component.connectivity;
            for interface in &connectivity.interfaces {
                if interface.host.as_ref() == Some(id) {
                    references.push(RemovalDependency::Object(
                        interface.id.clone(),
                        format!("Host interface {}", interface.id),
                    ));
                }
            }
            for route in &connectivity.routes {
                if &route.from == id || &route.to == id {
                    references.push(RemovalDependency::Object(
                        route.id.clone(),
                        format!("Interface route {}", route.id),
                    ));
                }
            }
            for wire in &connectivity.wires {
                if child(wire.from.occurrence.first()) || child(wire.to.occurrence.first()) {
                    references.push(RemovalDependency::Object(
                        wire.id.clone(),
                        format!("Wire {}", wire.id),
                    ));
                }
            }
            if component
                .primary
                .as_ref()
                .is_some_and(|primary| match primary {
                    Primary::Body(body) => body == id,
                    Primary::Child(target) => child(target),
                })
            {
                references.push(RemovalDependency::Primary);
            }
        }
        if let Some(integration) = self.definition().integration() {
            if integration
                .system_host
                .as_ref()
                .is_some_and(|host| child(host.component.first()))
            {
                references.push(RemovalDependency::SystemHost);
            }
            if let Some(driver) = &integration.driver {
                for requirement in &driver.hardware_requirements {
                    if &requirement.interface == id {
                        references.push(RemovalDependency::Object(
                            requirement.id.clone(),
                            format!("Driver hardware requirement {}", requirement.id),
                        ));
                    }
                }
            }
            for connection in &integration.connections {
                if child(connection.from.owner.first()) || child(connection.to.owner.first()) {
                    references.push(RemovalDependency::Object(
                        connection.id.clone(),
                        format!("Connection {} to {}", connection.from, connection.to),
                    ));
                }
            }
            for component in integration.driver_configurations.keys() {
                if child(component.first()) {
                    references.push(RemovalDependency::DriverConfiguration(component.clone()));
                }
            }
            for attachment in &integration.attachments {
                if attachment.a.child().is_some_and(child)
                    || attachment.b.child().is_some_and(child)
                {
                    references.push(RemovalDependency::Object(
                        attachment.id.clone(),
                        format!("attachment {}", self.object_name(&attachment.id)),
                    ));
                }
            }
            for (kind, boundaries) in [
                ("requirement", &integration.requirements),
                ("provider", &integration.providers),
            ] {
                for boundary in boundaries {
                    if resource(&boundary.target) {
                        references.push(RemovalDependency::Object(
                            boundary.id.clone(),
                            format!("{kind} {}", self.object_name(&boundary.id)),
                        ));
                    }
                }
            }
        }
        let assignments = self
            .definition()
            .integration()
            .map_or(&[][..], |integration| integration.assignments.as_slice());
        for assignment in assignments {
            if resource(&assignment.requirement) || resource(&assignment.provider) {
                references.push(RemovalDependency::Assignment(
                    assignment.requirement.clone(),
                    format!(
                        "assignment {} to {}",
                        resource_target(&assignment.requirement),
                        resource_target(&assignment.provider)
                    ),
                ));
            }
        }
        references
    }
    fn removal_references(&self, id: &ObjectId) -> Vec<String> {
        self.removal_dependencies(id)
            .into_iter()
            .map(|dependency| dependency.description())
            .collect()
    }
    /// Copy transactions alone create a fresh identity; normal editing retains it.
    pub fn reidentify(
        &self,
        uid: &crate::model::identity::DefinitionUid,
    ) -> Result<Self, Diagnostic> {
        Self::parse(
            self.syntax()
                .set_attribute(0, "uid", uid.as_str())?
                .source(),
        )
    }
    /// Copy a Library definition with a new UID while retaining the exact upstream identity.
    pub fn customize(
        &self,
        uid: &crate::model::identity::DefinitionUid,
    ) -> Result<Self, Diagnostic> {
        let upstream = self
            .header()
            .uid
            .as_ref()
            .filter(|upstream| *upstream != uid)
            .ok_or_else(|| {
                self.syntax()
                    .diagnostic(0, "Customize requires a distinct definition UID")
            })?;
        let version = self.header().version.to_string();
        let source = self
            .syntax()
            .set_attribute(0, "uid", uid.as_str())?
            .set_attribute(0, "version", &version)?
            .set_attribute(0, "from-uid", upstream.as_str())?
            .set_attribute(0, "from-version", &version)?;
        Self::parse(source.source())
    }
    /// Rebase a Behavior source when copying its owning System.
    pub fn rebase_behavior(
        &self,
        id: &ObjectId,
        reference: &Reference,
    ) -> Result<Self, Diagnostic> {
        let element = self
            .object_element(id.as_str())
            .filter(|&element| self.syntax().elements()[element].name() == "behavior")
            .ok_or_else(|| {
                self.syntax()
                    .diagnostic(0, "Behavior occurrence is unavailable")
            })?;
        let (field, other, value) = match reference {
            Reference::Owned(path) | Reference::External(path) => {
                ("path", "dependency", path.as_str())
            }
            Reference::Library(alias) => ("dependency", "path", alias.as_str()),
        };
        let syntax = self.syntax();
        let record = &syntax.elements()[element];
        let next = if let Some(attribute) = record.attribute(other) {
            syntax.edit(&[(attribute.span(), format!("{field}=\"{}\"", escape(value)))])?
        } else {
            syntax.set_attribute(element, field, value)?
        };
        Self::parse(next.source())
    }

    /// A complete authoring action produces another owned immutable revision.
    pub fn apply(&self, edit: &Edit) -> Result<Self, Diagnostic> {
        let next = self.edit_source(edit)?;
        if self.linked_section_changed(&next) {
            return self.finish_component_cad_edit(next);
        }
        Ok(next)
    }

    fn linked_section_changed(&self, next: &Self) -> bool {
        let (Definition::Assembly(before), Definition::Assembly(after)) =
            (self.definition(), next.definition())
        else {
            return false;
        };
        before.sketches.iter().any(|sketch| {
            sketch
                .profiles
                .iter()
                .filter(|profile| profile.section.is_some())
                .any(|profile| {
                    let updated = after
                        .sketches
                        .iter()
                        .find(|candidate| candidate.id == sketch.id)
                        .and_then(|candidate| {
                            candidate
                                .profiles
                                .iter()
                                .find(|candidate| candidate.id == profile.id)
                        });
                    updated != Some(profile)
                })
        })
    }

    fn edit_source(&self, edit: &Edit) -> Result<Self, Diagnostic> {
        if matches!(
            edit,
            Edit::SetBattery(_)
                | Edit::SetChargePort(_)
                | Edit::SetContactSensor(_)
                | Edit::SetButtonContactMapping { .. }
                | Edit::SetPerceptionSensor(_)
                | Edit::SetLight(_)
                | Edit::SetVacuum(_)
                | Edit::SetImu(_)
                | Edit::SetComputing(_)
        ) && (self.kind() != Kind::Component || self.is_composite_component())
        {
            return Err(self.syntax().diagnostic(
                0,
                "Physical capabilities belong to an integrated Component.",
            ));
        }
        let missing = || {
            self.syntax()
                .diagnostic(0, "selected source object no longer exists")
        };
        let element = |id: &ObjectId| self.object_element(id.as_str()).ok_or_else(missing);
        let syntax = match edit {
            Edit::SetMount(mount) => {
                return self.set_mount(mount);
            }
            Edit::SetMountExport(export) => {
                return self.set_mount_record(
                    &export.id,
                    "mount_export",
                    &[
                        ("child", export.child.as_str()),
                        ("mount", export.mount.as_str()),
                    ],
                    &[],
                );
            }
            Edit::SetSelfCollision(policy) => {
                if !self.kind().is_assembly() {
                    return Err(self
                        .syntax()
                        .diagnostic(0, "only a Component or System owns internal contact policy"));
                }
                self.syntax()
                    .set_attribute(0, "self_collision", policy.as_str())?
            }
            Edit::SetCategory(category) => {
                if !self.kind().is_assembly() {
                    return Err(self
                        .syntax()
                        .diagnostic(0, "only a Component or System owns a category"));
                }
                self.syntax()
                    .set_attribute(0, "category", category.trim())?
            }
            Edit::SetTemplate(link) => {
                if self.kind() != Kind::Scenario {
                    return Err(self
                        .syntax()
                        .diagnostic(0, "only Scenario references a Scene template"));
                }
                let step = link
                    .step_ns
                    .map_or_else(String::new, |ns| format!(" step_ns=\"{ns}\""));
                let source = match &link.reference {
                    super::SceneReference::Local(path) => format!("path=\"{}\"", escape(path)),
                    super::SceneReference::Library(alias) => format!("dependency=\"{alias}\""),
                };
                let record = format!("<template {source} uid=\"{}\"{step}/>", link.uid);
                if let Some(i) = self
                    .syntax()
                    .elements()
                    .iter()
                    .position(|element| element.name() == "template")
                {
                    self.replace_record(i, "template", &record)?
                } else {
                    self.syntax().append_child(0, &record)?
                }
            }
            Edit::ClearTemplate => {
                let Some(index) = self
                    .syntax()
                    .elements()
                    .iter()
                    .position(|element| element.name() == "template")
                else {
                    return Ok(self.clone());
                };
                self.syntax().remove_element(index)?
            }
            Edit::SetSpawnTemplate(template) => {
                if self.kind() != Kind::Scenario {
                    return Err(self
                        .syntax()
                        .diagnostic(0, "only Scenario declares spawn templates"));
                }
                let record = format!(
                    "<spawn_template id=\"{}\" path=\"{}\" uid=\"{}\"/>",
                    template.id,
                    escape(&template.path),
                    template.uid
                );
                match self.object_element(template.id.as_str()) {
                    Some(i) => self.replace_record(i, "spawn_template", &record)?,
                    None => self.syntax().append_child(0, &record)?,
                }
            }
            Edit::SetPlacementOverride(value) => {
                if self.kind() != Kind::Scenario {
                    return Err(self
                        .syntax()
                        .diagnostic(0, "placement overrides belong to Scenario"));
                }
                if value.placement.as_ref().is_some_and(mount_anchor) {
                    return Err(self
                        .syntax()
                        .diagnostic(0, "A placement anchor requires a Solid"));
                }
                let existing = self.syntax().elements().iter().position(|element| {
                    element.name() == "override"
                        && element
                            .attribute("occurrence")
                            .is_some_and(|id| id.value() == value.occurrence.as_str())
                });
                if value.pose.is_none() && value.placement.is_none() && value.parameters.is_empty()
                {
                    return match existing {
                        Some(index) => Self::parse(self.syntax().remove_element(index)?.source()),
                        None => Ok(self.clone()),
                    };
                }
                let transform = value
                    .pose
                    .map_or_else(String::new, |value| pose(value, "position", "rotation"));
                let mut children = value
                    .parameters
                    .iter()
                    .map(|(name, value)| {
                        format!(
                            "<parameter name=\"{}\" value=\"{}\"/>",
                            escape(name),
                            escape(value)
                        )
                    })
                    .collect::<String>();
                let placement = match &value.placement {
                    Some(Placement::Fixed(anchor)) => {
                        children.push_str(&format!(
                            "<anchor endpoint=\"{}\"{}/>",
                            anchor_target(&anchor.endpoint),
                            pose(anchor.pose, "position", "rotation")
                        ));
                        " placement=\"fixed\""
                    }
                    Some(Placement::Free) => " placement=\"free\"",
                    None => "",
                };
                let record = format!(
                    "<override occurrence=\"{}\"{transform}{placement}>{children}</override>",
                    value.occurrence
                );
                if let Some(i) = existing {
                    self.replace_record(i, "override", &record)?
                } else {
                    self.syntax().append_child(0, &record)?
                }
            }
            Edit::SetProgram(scenario) => {
                if self.kind() != Kind::Scenario {
                    return Err(self
                        .syntax()
                        .diagnostic(0, "test programs belong to standalone Scenario source"));
                }
                let record = format!(
                    "<program id=\"{}\" manifest=\"{}\" timeout_ns=\"{}\"/>",
                    scenario.id,
                    escape(&scenario.manifest),
                    scenario.timeout_ns
                );
                if let Some(i) = self.object_element(scenario.id.as_str()) {
                    self.replace_record(i, "program", &record)?
                } else if let Some(i) = self
                    .syntax()
                    .elements()
                    .iter()
                    .position(|element| element.name() == "program")
                {
                    self.replace_record(i, "program", &record)?
                } else {
                    self.syntax().append_child(0, &record)?
                }
            }
            Edit::SetFrame(frame) => {
                if self.kind() != Kind::Scene {
                    return Err(self.syntax().diagnostic(0, "Frames belong to the Scene"));
                }
                let label = frame
                    .label
                    .as_ref()
                    .map(|label| format!(" label=\"{}\"", escape(label)))
                    .unwrap_or_default();
                let record = format!(
                    "<frame id=\"{}\"{label}{}/>",
                    frame.id,
                    pose(frame.pose, "position", "rotation"),
                );
                match self.object_element(frame.id.as_str()) {
                    Some(i) => {
                        let element = &self.syntax().elements()[i];
                        if element.name() != "frame" {
                            return Err(self.syntax().diagnostic(i, "source record type changed"));
                        }
                        self.syntax().edit(&[(element.span(), record)])?
                    }
                    None => self.syntax().append_child(0, &record)?,
                }
            }
            Edit::SetDriver(driver) => {
                if self.kind() != Kind::Component || self.is_composite_component() {
                    return Err(self
                        .syntax()
                        .diagnostic(0, "Only an integrated Component can own a Driver"));
                }
                if driver
                    .as_ref()
                    .is_some_and(|driver| driver.manifest != DRIVER_MANIFEST)
                {
                    return Err(self.syntax().diagnostic(
                        0,
                        "Driver source must be driver/Cargo.toml beside this Component",
                    ));
                }
                let old = self
                    .syntax()
                    .elements()
                    .iter()
                    .position(|e| e.parent() == Some(0) && e.name() == "driver");
                match (old, driver) {
                    (Some(i), None) => {
                        if let Definition::Assembly(assembly) = self.definition()
                            && !assembly.simulation_mappings.is_empty()
                        {
                            return Err(self.syntax().diagnostic(
                                i,
                                "Remove the simulation mappings in component.xml before removing their Driver",
                            ));
                        }
                        self.syntax().remove_element(i)?
                    }
                    (None, None) => return Ok(self.clone()),
                    (old, Some(d)) => {
                        let record = format!(
                            "<driver manifest=\"{}\" tick_ns=\"{}\" memory_bytes=\"{}\" fuel_per_callback=\"{}\">{}{}</driver>",
                            escape(&d.manifest),
                            d.tick_ns,
                            d.memory_bytes,
                            d.fuel_per_callback,
                            d.configuration
                                .as_ref()
                                .map(|config| format!(
                                    "<configuration type=\"{}\">{}</configuration>",
                                    escape(&config.type_id),
                                    configuration_values(config)
                                ))
                                .unwrap_or_default(),
                            d.hardware_requirements.iter().map(|requirement| format!(
                                "<hardware_requirement id=\"{}\" interface=\"{}\" kind=\"{}\"/>",
                                requirement.id,
                                requirement.interface,
                                requirement.kind.name(),
                            )).collect::<String>()
                        );
                        if let Some(i) = old {
                            self.replace_record(i, "driver", &record)?
                        } else {
                            self.syntax().append_child(0, &record)?
                        }
                    }
                }
            }
            Edit::SetDriverConfiguration {
                component,
                configuration,
            } => {
                if self.kind() != Kind::System {
                    return Err(self.syntax().diagnostic(
                        0,
                        "A System owns Driver configuration overrides for its Components",
                    ));
                }
                let component_text = component.to_string();
                let existing = self.syntax().elements().iter().position(|element| {
                    element.parent() == Some(0)
                        && element.name() == "driver_configuration"
                        && element
                            .attribute("component")
                            .is_some_and(|attribute| attribute.value() == component_text)
                });
                match (existing, configuration) {
                    (Some(index), None) => self.syntax().remove_element(index)?,
                    (None, None) => return Ok(self.clone()),
                    (existing, Some(configuration)) => {
                        if !self
                            .definition()
                            .children()
                            .iter()
                            .any(|child| &child.id == component.first())
                        {
                            return Err(self.syntax().diagnostic(
                                0,
                                "Choose a Component occurrence within this System",
                            ));
                        }
                        let record = format!(
                            "<driver_configuration component=\"{component_text}\" type=\"{}\">{}</driver_configuration>",
                            escape(&configuration.type_id),
                            configuration_values(configuration),
                        );
                        let syntax = if let Some(index) = existing {
                            self.replace_record(index, "driver_configuration", &record)?
                        } else {
                            self.syntax().append_child(0, &record)?
                        };
                        let document = Self::parse(syntax.source())?;
                        if document.definition().integration().and_then(|integration| {
                            integration.driver_configurations.get(component)
                        }) != Some(configuration)
                        {
                            return Err(document
                                .syntax()
                                .diagnostic(0, "Invalid Driver configuration values"));
                        }
                        return Ok(document);
                    }
                }
            }
            Edit::SetSystemHost(host) => {
                if self.kind() != Kind::System {
                    return Err(self
                        .syntax()
                        .diagnostic(0, "The Host selection belongs to a System"));
                }
                let previous =
                    self.syntax().elements().iter().position(|element| {
                        element.parent() == Some(0) && element.name() == "host"
                    });
                match (previous, host) {
                    (None, None) => return Ok(self.clone()),
                    (Some(index), None) => self.syntax().remove_element(index)?,
                    (previous, Some(host)) => {
                        if !self
                            .definition()
                            .children()
                            .iter()
                            .any(|child| &child.id == host.component.first())
                        {
                            return Err(self.syntax().diagnostic(
                                0,
                                "Choose a Computing capability within this System's Components",
                            ));
                        }
                        let record = format!(
                            "<host component=\"{}\" computing=\"{}\"/>",
                            host.component, host.computing
                        );
                        if let Some(index) = previous {
                            self.replace_record(index, "host", &record)?
                        } else {
                            self.syntax().append_child(0, &record)?
                        }
                    }
                }
            }
            Edit::SetPower(power) => {
                if self.kind() != Kind::Component {
                    return Err(self
                        .syntax()
                        .diagnostic(0, "Only a Component can author a power selection. A System uses its sole modeled Battery automatically."));
                }
                let old = self
                    .syntax()
                    .elements()
                    .iter()
                    .position(|e| e.name() == "power");
                if power == &Power::default() {
                    match old {
                        Some(index) => self.syntax().remove_element(index)?,
                        None => return Ok(self.clone()),
                    }
                } else {
                    let source = match &power.source {
                        PowerSource::Automatic => String::new(),
                        PowerSource::Inherit => " inherit=\"true\"".into(),
                        PowerSource::Battery(id) => format!(" battery=\"{id}\""),
                    };
                    let record = format!("<power{source}/>");
                    match old {
                        Some(index) => self.replace_record(index, "power", &record)?,
                        None => self.syntax().append_child(0, &record)?,
                    }
                }
            }
            Edit::SetBattery(b) => {
                let body = b
                    .body
                    .as_ref()
                    .map_or_else(String::new, |id| format!(" body=\"{id}\""));
                let configurable = if b.configurable {
                    " configurable=\"true\""
                } else {
                    ""
                };
                let record = format!(
                    "<battery id=\"{}\"{body} capacity_j=\"{}\" initial_j=\"{}\" max_w=\"{}\" voltage=\"{}\"{configurable}/>",
                    b.id, b.capacity_j, b.initial_j, b.maximum_w, b.voltage
                );
                if let Some(i) = self.object_element(b.id.as_str()) {
                    self.replace_record(i, "battery", &record)?
                } else {
                    self.syntax().append_child(0, &record)?
                }
            }
            Edit::SetChargePort(port) => {
                let record = format!(
                    "<charge_port id=\"{}\" body=\"{}\"{} role=\"{}\" max_w=\"{}\" reach=\"{}\" alignment=\"{}\" max_speed=\"{}\"{}/>",
                    port.id,
                    port.body,
                    match &port.storage {
                        ChargeStorage::SystemPower => String::new(),
                        ChargeStorage::Local(battery) => format!(" battery=\"{battery}\""),
                        ChargeStorage::Integrated => " storage=\"integrated\"".into(),
                    },
                    match port.role {
                        ChargeRole::Source => "source",
                        ChargeRole::Receiver => "receiver",
                    },
                    port.maximum_w,
                    port.reach,
                    port.alignment,
                    port.maximum_speed,
                    pose(port.pose, "position", "rotation")
                );
                if let Some(i) = self.object_element(port.id.as_str()) {
                    self.replace_record(i, "charge_port", &record)?
                } else {
                    self.syntax().append_child(0, &record)?
                }
            }
            Edit::SetContactSensor(sensor) => {
                let against = sensor
                    .against
                    .as_ref()
                    .map_or_else(String::new, |id| format!(" against=\"{id}\""));
                let model = sensor.force.map_or_else(String::new, |force| {
                    format!(
                        " axis=\"{}\" range_n=\"{}\"",
                        vector(&force.axis),
                        force.range_n
                    )
                });
                let record = format!(
                    "<contact_sensor id=\"{}\" body=\"{}\" period_ns=\"{}\" freshness_ns=\"{}\" power_w=\"{}\"{against}{model}/>",
                    sensor.id, sensor.body, sensor.period_ns, sensor.freshness_ns, sensor.power_w
                );
                if let Some(i) = self.object_element(sensor.id.as_str()) {
                    self.replace_record(i, "contact_sensor", &record)?
                } else {
                    self.syntax().append_child(0, &record)?
                }
            }
            Edit::SetButtonContactMapping { port, sensor } => {
                let syntax = self.syntax();
                let record = format!(r#"<map_button port="{port}" target="{sensor}"/>"#);
                let simulation = syntax.elements().iter().position(|element| {
                    element.parent() == Some(0) && element.name() == "simulation"
                });
                if let Some(simulation) = simulation {
                    let existing = syntax.elements().iter().position(|element| {
                        element.parent() == Some(simulation)
                            && element
                                .attribute("port")
                                .is_some_and(|value| value.value() == port.as_str())
                    });
                    match existing {
                        Some(index) if syntax.elements()[index].name() == "map_button" => {
                            syntax.set_attribute(index, "target", sensor.as_str())?
                        }
                        Some(index) => {
                            return Err(syntax.diagnostic(
                                index,
                                "This port already has a different simulation provider.",
                            ));
                        }
                        None => syntax.append_child(simulation, &record)?,
                    }
                } else {
                    syntax.append_child(0, &format!("<simulation>\n{record}\n</simulation>"))?
                }
            }
            Edit::SetPerceptionSensor(sensor) => {
                let (element, model) = if let Some(camera) = sensor.camera {
                    let format = match camera.kind {
                        CameraKind::Depth => "depth",
                        CameraKind::Rgb => "rgb",
                    };
                    let stereo = camera.stereo.map_or_else(String::new, |model| {
                        format!(
                            " stereo=\"{}\"",
                            vector(&[model.baseline_m, model.focal_px, model.disparity_step_px,])
                        )
                    });
                    (
                        "camera",
                        format!(
                            "format=\"{format}\" width=\"{}\" height=\"{}\" intrinsics=\"{}\"{stereo}",
                            camera.width,
                            camera.height,
                            vector(&camera.intrinsics)
                        ),
                    )
                } else {
                    (
                        "range_sensor",
                        format!(
                            "rays=\"{}\" field_of_view_deg=\"{}\" resolution_m=\"{}\" error_m=\"{}\" error_ratio=\"{}\"",
                            sensor.rays,
                            sensor.field_of_view_deg,
                            sensor.range_measurement.resolution_m,
                            sensor.range_measurement.error_m,
                            sensor.range_measurement.error_ratio
                        ),
                    )
                };
                let record = format!(
                    "<{element} id=\"{}\" body=\"{}\" position=\"{}\" rotation=\"{}\" period_ns=\"{}\" freshness_ns=\"{}\" power_w=\"{}\" min_m=\"{}\" max_m=\"{}\" delay_ns=\"{}\" {model}/>",
                    sensor.id,
                    sensor.body,
                    vector(&sensor.pose.position),
                    vector(&sensor.pose.rotation),
                    sensor.period_ns,
                    sensor.freshness_ns,
                    sensor.power_w,
                    sensor.min_m,
                    sensor.max_m,
                    sensor.delay_ns
                );
                if let Some(i) = self.object_element(sensor.id.as_str()) {
                    self.replace_record(i, element, &record)?
                } else {
                    self.syntax().append_child(0, &record)?
                }
            }
            Edit::SetLight(light) => {
                let beam = light.beam.map_or_else(String::new, |beam| format!(
                    " peak_cd=\"{}\" half_intensity_deg=\"{}\" range_m=\"{}\" emitter_radius_m=\"{}\"",
                    beam.peak_cd, beam.half_intensity_deg, beam.range_m, beam.emitter_radius_m
                ));
                let record = format!(
                    "<light id=\"{}\" body=\"{}\" model=\"indicator\"{} color=\"{} {} {}\" power_w=\"{}\"{beam}/>",
                    light.id,
                    light.body,
                    pose(light.pose, "position", "rotation"),
                    light.color[0],
                    light.color[1],
                    light.color[2],
                    light.power_w
                );
                if let Some(i) = self.object_element(light.id.as_str()) {
                    self.replace_record(i, "light", &record)?
                } else {
                    self.syntax().append_child(0, &record)?
                }
            }
            Edit::SetVacuum(vacuum) => {
                let record = format!(
                    "<vacuum id=\"{}\" body=\"{}\"{} radius=\"{}\" max_force_n=\"{}\" engage_ns=\"{}\" power_w=\"{}\"/>",
                    vacuum.id,
                    vacuum.body,
                    pose(vacuum.pose, "position", "rotation"),
                    vacuum.radius,
                    vacuum.max_force_n,
                    vacuum.engage_ns,
                    vacuum.power_w,
                );
                if let Some(i) = self.object_element(vacuum.id.as_str()) {
                    self.replace_record(i, "vacuum", &record)?
                } else {
                    self.syntax().append_child(0, &record)?
                }
            }
            Edit::SetImu(sensor) => {
                let record = format!(
                    "<imu id=\"{}\" body=\"{}\" model=\"ideal\"{} period_ns=\"{}\" freshness_ns=\"{}\" power_w=\"{}\"{}",
                    sensor.id,
                    sensor.body,
                    pose(sensor.pose, "position", "rotation"),
                    sensor.period_ns,
                    sensor.freshness_ns,
                    sensor.power_w,
                    measurement_end("imu", &sensor.measurement)
                );
                if let Some(i) = self.object_element(sensor.id.as_str()) {
                    self.replace_record(i, "imu", &record)?
                } else {
                    self.syntax().append_child(0, &record)?
                }
            }
            Edit::SetComputing(c) => {
                let body = c
                    .body
                    .as_ref()
                    .map_or_else(String::new, |id| format!(" body=\"{id}\""));
                let target = c.target.as_ref().map_or_else(String::new, |target| {
                    format!(
                        " os=\"{}\" arch=\"{}\" environment=\"{}\" rust_target=\"{}\"",
                        target.os, target.arch, target.environment, target.rust_target
                    )
                });
                let record = format!(
                    "<computing id=\"{}\"{body} profile=\"{}\"{target}/>",
                    c.id,
                    escape(&c.profile)
                );
                if let Some(i) = self.object_element(c.id.as_str()) {
                    self.replace_record(i, "computing", &record)?
                } else {
                    self.syntax().append_child(0, &record)?
                }
            }
            Edit::SetRequirement(r) | Edit::SetProvider(r) => {
                if !self.kind().is_assembly() {
                    return Err(self
                        .syntax()
                        .diagnostic(0, "only a Component or System can expose resources"));
                }
                if execution_member(&r.target) {
                    return Err(self.syntax().diagnostic(0, super::EXECUTION_ALIAS));
                }
                let tag = if matches!(edit, Edit::SetRequirement(_)) {
                    "requirement"
                } else {
                    "provider"
                };
                let record = format!(
                    "<{tag} id=\"{}\" kind=\"charging_storage\" target=\"{}\"/>",
                    r.id,
                    escape(&resource_target(&r.target))
                );
                if let Some(i) = self.object_element(r.id.as_str()) {
                    self.replace_record(i, tag, &record)?
                } else {
                    self.syntax().append_child(0, &record)?
                }
            }
            Edit::AddBehavior { id, source } => {
                if self.kind() != Kind::System {
                    return Err(self
                        .syntax()
                        .diagnostic(0, "Behaviors are attached to a System"));
                }
                if let Some(index) = self.object_element(id.as_str()) {
                    return Err(self
                        .syntax()
                        .diagnostic(index, format!("{id} is already in use")));
                }
                let reference = match source {
                    Reference::Owned(path) | Reference::External(path) => {
                        format!("path=\"{}\"", escape(path))
                    }
                    Reference::Library(alias) => format!("dependency=\"{alias}\""),
                };
                self.syntax()
                    .append_child(0, &format!("<behavior id=\"{id}\" {reference}/>"))?
            }
            Edit::SetProgramSetting {
                program,
                name,
                value,
            } => return self.set_program_setting(program, name, value.as_ref()),
            Edit::AddControllerProgram { id, entry } => {
                let syntax = self.syntax();
                if self.kind() != Kind::System {
                    return Err(syntax.diagnostic(0, "A Rust Controller belongs to a System"));
                }
                if syntax
                    .elements()
                    .iter()
                    .any(|e| e.parent() == Some(0) && e.name() == "controller")
                {
                    return Err(syntax.diagnostic(0, "This System already has a Controller"));
                }
                if let Some(i) = self.object_element(id.as_str()) {
                    return Err(syntax.diagnostic(i, format!("{id} is already in use")));
                }
                syntax.append_child(
                    0,
                    &format!("<controller id=\"{id}\" entry=\"{}\"/>", escape(entry)),
                )?
            }
            Edit::AddControllerExport(export) => return self.add_controller_export(export),
            Edit::SetWire(wire) => {
                if self.kind() != Kind::System {
                    return Err(self
                        .syntax()
                        .diagnostic(0, "Physical cables belong to the System."));
                }
                let syntax = self.syntax();
                if wire.from == wire.to {
                    return Err(syntax.diagnostic(0, "A cable needs two different interfaces."));
                }
                if let Some(index) = self.object_element(wire.id.as_str()) {
                    if syntax.elements()[index].name() != "wire" {
                        return Err(
                            syntax.diagnostic(index, format!("{} is already in use.", wire.id))
                        );
                    }
                    syntax
                        .set_attribute(index, "from", &wire.from.to_string())?
                        .set_attribute(index, "to", &wire.to.to_string())?
                } else {
                    syntax.append_child(
                        0,
                        &format!(
                            r#"<wire id="{}" from="{}" to="{}"/>"#,
                            wire.id, wire.from, wire.to
                        ),
                    )?
                }
            }
            Edit::SetConnection(connection) => {
                if self.kind() != Kind::System {
                    return Err(self.syntax().diagnostic(0, "Connections between Behaviors, Controllers and Components belong to a System"));
                }
                let original = self.syntax();
                let index = self.object_element(connection.id.as_str());
                if self.definition().integration().is_some_and(|integration| {
                    integration
                        .connections
                        .iter()
                        .any(|other| other.id != connection.id && other.to == connection.to)
                }) {
                    return Err(original
                        .diagnostic(index.unwrap_or(0), "this input already has a producer"));
                }
                let from = connection.from.to_string();
                let to = connection.to.to_string();
                let confirmation = connection.confirmation.map(|value| value.to_string());
                let syntax = if let Some(index) = index {
                    let record = &original.elements()[index];
                    if record.name() != "connection" {
                        return Err(original.diagnostic(index, "source record type changed"));
                    }
                    let mut edits = Vec::new();
                    let mut additions = Vec::new();
                    for (field, value) in [
                        ("from", Some(from.as_str())),
                        ("to", Some(to.as_str())),
                        ("confirmation", confirmation.as_deref()),
                    ] {
                        match (record.attribute(field), value) {
                            (Some(attribute), Some(value)) if attribute.value() != value => {
                                edits.push((attribute.value_span(), escape(value)));
                            }
                            (Some(attribute), None) => {
                                edits.push((attribute.span(), String::new()));
                            }
                            (None, Some(value)) => additions.push((field, value)),
                            _ => {}
                        }
                    }
                    let mut syntax = original.edit(&edits)?;
                    for (field, value) in additions {
                        syntax = syntax.set_attribute(index, field, value)?;
                    }
                    syntax
                } else {
                    let confirmation = confirmation
                        .map(|value| format!(" confirmation=\"{value}\""))
                        .unwrap_or_default();
                    original.append_child(
                        0,
                        &format!(
                            "<connection id=\"{}\" from=\"{}\" to=\"{}\"{confirmation}/>",
                            connection.id,
                            escape(&from),
                            escape(&to),
                        ),
                    )?
                };
                let next = Self::parse(syntax.source())?;
                let index = next.object_element(connection.id.as_str());
                if let Some(issue) = next
                    .issues()
                    .iter()
                    .find(|issue| Some(issue.element) == index)
                {
                    return Err(issue.diagnostic.clone());
                }
                if !next
                    .definition()
                    .integration()
                    .is_some_and(|integration| integration.connections.contains(connection))
                {
                    return Err(syntax.diagnostic(index.unwrap_or(0), "invalid System Connection"));
                }
                return Ok(next);
            }
            Edit::AddScenarioConnection(connection) => {
                if self.kind() != Kind::Scenario {
                    return Err(self
                        .syntax()
                        .diagnostic(0, "Scenario connections belong to a Scenario"));
                }
                if let Some(index) = self.object_element(connection.id.as_str()) {
                    return Err(self
                        .syntax()
                        .diagnostic(index, format!("{} is already in use", connection.id)));
                }
                let scenario = format!("scenario.{}", connection.scenario_port);
                let controller = connection.controller.to_string();
                let (from, to) = if connection.observes {
                    (&controller, &scenario)
                } else {
                    (&scenario, &controller)
                };
                let syntax = self.syntax().append_child(
                    0,
                    &format!(
                        "<connection id=\"{}\" from=\"{}\" to=\"{}\"/>",
                        connection.id,
                        escape(from),
                        escape(to),
                    ),
                )?;
                let next = Self::parse(syntax.source())?;
                let index = next.object_element(connection.id.as_str());
                if let Some(issue) = next
                    .issues()
                    .iter()
                    .find(|issue| Some(issue.element) == index)
                {
                    return Err(issue.diagnostic.clone());
                }
                if !matches!(
                    next.definition(),
                    Definition::Scenario(scenario) if scenario.connections.contains(connection)
                ) {
                    return Err(
                        syntax.diagnostic(index.unwrap_or(0), "invalid Scenario connection")
                    );
                }
                return Ok(next);
            }
            Edit::SetAssignment(a) => {
                if !self.kind().is_assembly() {
                    return Err(self
                        .syntax()
                        .diagnostic(0, "Resource assignments belong to a Component or System"));
                }
                if execution_member(&a.requirement) || execution_member(&a.provider) {
                    return Err(self.syntax().diagnostic(0, super::EXECUTION_ALIAS));
                }
                let requirement = resource_target(&a.requirement);
                let record = format!(
                    "<assign requirement=\"{}\" provider=\"{}\"/>",
                    escape(&requirement),
                    escape(&resource_target(&a.provider))
                );
                if let Some(i) = self.syntax().elements().iter().position(|e| {
                    e.parent() == Some(0)
                        && e.name() == "assign"
                        && e.attribute("requirement")
                            .is_some_and(|v| v.value() == requirement)
                }) {
                    self.replace_record(i, "assign", &record)?
                } else {
                    self.syntax().append_child(0, &record)?
                }
            }
            Edit::RemoveAssignment(target) => {
                let requirement = resource_target(target);
                let i = self
                    .syntax()
                    .elements()
                    .iter()
                    .position(|e| {
                        e.parent() == Some(0)
                            && e.name() == "assign"
                            && e.attribute("requirement")
                                .is_some_and(|v| v.value() == requirement)
                    })
                    .ok_or_else(missing)?;
                self.syntax().remove_element(i)?
            }
            Edit::RemoveParameter(name) => {
                let index = self
                    .syntax()
                    .elements()
                    .iter()
                    .position(|element| {
                        element.parent() == Some(0)
                            && element.name() == "expose"
                            && element
                                .attribute("name")
                                .is_some_and(|value| value.value() == name)
                    })
                    .ok_or_else(missing)?;
                self.syntax().remove_element(index)?
            }
            Edit::SetParameter(parameter) => {
                if self.kind() != Kind::Component || self.is_composite_component() {
                    return Err(self.syntax().diagnostic(
                        0,
                        "Exposed Joint coordinates belong to an integrated Component",
                    ));
                }
                let old = self.syntax().elements().iter().position(|element| {
                    element.parent() == Some(0)
                        && element.name() == "expose"
                        && element
                            .attribute("name")
                            .is_some_and(|value| value.value() == parameter.name)
                });
                let record = format!(
                    "<expose name=\"{}\" joint=\"{}\"/>",
                    escape(&parameter.name),
                    parameter.joint
                );
                if let Some(index) = old {
                    self.replace_record(index, "expose", &record)?
                } else {
                    self.syntax().append_child(0, &record)?
                }
            }
            Edit::SetMaterial(material) => {
                if self.kind() == Kind::Scenario {
                    return Err(self
                        .syntax()
                        .diagnostic(0, "Edit physical materials in their Scene or System"));
                }
                let provenance = material
                    .provenance
                    .as_ref()
                    .map(|value| format!(" provenance=\"{}\"", escape(value)))
                    .unwrap_or_default();
                let preset = material
                    .preset
                    .as_ref()
                    .map(|id| format!(" preset=\"{id}\""))
                    .unwrap_or_default();
                let appearance = material.appearance_color.map_or_else(String::new, |color| {
                    format!(" appearance_color=\"{}\"", vector(&color))
                });
                let record = format!(
                    "<physical_material id=\"{}\" name=\"{}\" density=\"{}\" friction=\"{}\" restitution=\"{}\"{provenance}{preset}{appearance}/>",
                    material.id,
                    escape(&material.name),
                    material.properties.density,
                    material.properties.friction,
                    material.properties.restitution,
                );
                match self.object_element(material.id.as_str()) {
                    Some(index) => self.replace_record(index, "physical_material", &record)?,
                    None => self.syntax().append_child(0, &record)?,
                }
            }
            Edit::ReplaceMaterialUses { from, to } => {
                if !self.materials().contains_key(from)
                    || matches!(to, MaterialRef::Local(id) if !self.materials().contains_key(id))
                {
                    return Err(self
                        .syntax()
                        .diagnostic(0, "Choose physical materials from this definition"));
                }
                let changes = self
                    .syntax()
                    .elements()
                    .iter()
                    .filter_map(|element| {
                        let attribute = element.attribute("physical_material")?;
                        if attribute.value() != from.as_str() {
                            return None;
                        }
                        Some(match to {
                            MaterialRef::Default if element.name() == "material_region" => {
                                (element.span(), String::new())
                            }
                            MaterialRef::Default => (attribute.span(), String::new()),
                            MaterialRef::Local(id) => (attribute.value_span(), id.to_string()),
                        })
                    })
                    .collect::<Vec<_>>();
                self.syntax().edit(&changes)?
            }
            Edit::SetEnvironment(e) => {
                if self.kind() != Kind::Scene {
                    return Err(self
                        .syntax()
                        .diagnostic(0, "only Scene owns an environment"));
                }
                let lighting = e.lighting;
                let solver = if e.solver == SolverQuality::High {
                    " solver=\"high\""
                } else {
                    ""
                };
                let record = format!(
                    "<environment gravity=\"{}\" step_ns=\"{}\"{solver} seed=\"{}\" ground=\"{}\"{} sun_lux=\"{}\" sun_azimuth_deg=\"{}\" sun_elevation_deg=\"{}\" sun_shadows=\"{}\" ambient_light=\"{}\" sky_brightness=\"{}\" exposure_ev=\"{}\"/>",
                    vector(&e.gravity),
                    e.step_ns,
                    e.seed,
                    e.ground,
                    material_assignment(&e.ground_material),
                    lighting.sun_lux,
                    lighting.azimuth_deg,
                    lighting.elevation_deg,
                    lighting.shadows,
                    lighting.ambient,
                    lighting.background,
                    lighting.exposure_ev
                );
                if let Some(i) = self
                    .syntax()
                    .elements()
                    .iter()
                    .position(|e| e.name() == "environment")
                {
                    self.replace_record(i, "environment", &record)?
                } else {
                    self.syntax().append_child(0, &record)?
                }
            }
            Edit::RenameRoot(name) => self.syntax().set_attribute(0, "name", name)?,
            Edit::Rename { id, label } => {
                self.syntax().set_attribute(element(id)?, "label", label)?
            }
            Edit::AddSolid(s) | Edit::ReplaceSolid(s) => {
                if self.kind() != Kind::Component || self.is_composite_component() {
                    return Err(self
                        .syntax()
                        .diagnostic(0, "Local Solids require an integrated Component"));
                }
                if matches!(edit, Edit::ReplaceSolid(_)) {
                    self.replace_record(element(&s.id)?, "solid", &solid(s))?
                } else {
                    self.syntax().append_child(0, &solid(s))?
                }
            }
            Edit::SetSolidAppearance { id, appearance } => {
                return self.set_solid_appearance(id, appearance);
            }
            Edit::UpsertSketch(sketch) => return self.upsert_sketch(sketch),
            Edit::SetCadSweepOperation {
                solid,
                feature,
                operation,
            } => {
                return self.set_cad_sweep(solid, feature, operation, None);
            }
            Edit::SetCadSweepProfile {
                solid,
                feature,
                sketch,
                profile,
                operation,
            } => {
                return self.set_cad_sweep(solid, feature, operation, Some((sketch, profile)));
            }
            Edit::SetComponentCadParameter { name, expression } => {
                return self.set_component_cad_parameter(name, expression);
            }
            Edit::SetCadParameter {
                solid,
                name,
                expression,
            } => {
                return self.set_cad_parameter(solid, name, expression);
            }
            Edit::AddCadHole {
                solid,
                feature,
                side,
                center,
                diameter,
                depth,
            } => {
                return self.add_cad_hole(solid, feature, *side, center, diameter, depth);
            }
            Edit::AddCadEdgeTreatment {
                solid,
                feature,
                edges,
                treatment,
            } => {
                return self.add_cad_edge_treatment(solid, feature, edges, treatment);
            }
            Edit::SetCadEdgeTreatment {
                solid,
                feature,
                edges,
                treatment,
            } => {
                return self.set_cad_edge_treatment(solid, feature, edges, treatment);
            }
            Edit::AddCadShell {
                solid,
                feature,
                openings,
                thickness,
            } => {
                return self.add_cad_shell(solid, feature, openings, thickness);
            }
            Edit::AddCadBooleanSweep {
                solid,
                feature,
                binding,
                operation,
                mode,
            } => {
                return self.add_cad_boolean_sweep(solid, feature, binding, operation, *mode);
            }
            Edit::AddCadRepetition {
                solid,
                feature,
                source,
                placement,
            } => {
                return self.add_cad_repetition(solid, feature, source, placement);
            }
            Edit::SetCadRepetition {
                solid,
                feature,
                source,
                placement,
            } => {
                return self.set_cad_repetition(solid, feature, source, placement);
            }
            Edit::SetCadFeatureSuppressed {
                solid,
                feature,
                suppressed,
            } => {
                return self.set_cad_feature_suppressed(solid, feature, *suppressed);
            }
            Edit::RemoveCadFeature { solid, feature } => {
                return self.remove_cad_feature(solid, feature);
            }
            Edit::RenameCadFeature {
                solid,
                feature,
                label,
            } => {
                let owner = self.cad_feature_owner(solid)?;
                let elements = self.syntax().elements();
                let index = elements
                    .iter()
                    .position(|element| {
                        element.parent() == Some(owner.cad_index)
                            && element
                                .attribute("id")
                                .is_some_and(|id| id.value() == feature.as_str())
                    })
                    .ok_or_else(|| {
                        self.syntax()
                            .diagnostic(owner.cad_index, format!("Unknown CAD feature '{feature}'"))
                    })?;
                self.syntax().set_attribute(index, "label", label.trim())?
            }
            Edit::SetCadFeatureLengths {
                solid,
                feature,
                lengths,
            } => {
                return self.set_cad_feature_lengths(solid, feature, lengths);
            }
            Edit::AddJoint(j) | Edit::ReplaceJoint(j) => {
                if self.kind() != Kind::Component || self.is_composite_component() {
                    return Err(self
                        .syntax()
                        .diagnostic(0, "Local Joints require an integrated Component"));
                }
                if matches!(edit, Edit::ReplaceJoint(_)) {
                    self.replace_record(element(&j.id)?, "joint", &joint(j))?
                } else {
                    self.syntax().append_child(0, &joint(j))?
                }
            }
            Edit::ReplaceInclude(c) => {
                if !self.can_include_components() {
                    return Err(self
                        .syntax()
                        .diagnostic(0, "This definition cannot compose Component occurrences"));
                }
                let id = ObjectId::new(c.id.as_str()).map_err(|_| missing())?;
                self.replace_record(element(&id)?, "include", &include(c))?
            }
            Edit::ClearPrimary => {
                if !self.kind().is_assembly() {
                    return Err(self
                        .syntax()
                        .diagnostic(0, "only a Component or System exposes a primary body"));
                }
                let Some(i) = self
                    .syntax()
                    .elements()
                    .iter()
                    .position(|e| e.name() == "primary")
                else {
                    return Ok(self.clone());
                };
                self.syntax().remove_element(i)?
            }
            Edit::SetPrimary(primary) => {
                if !self.kind().is_assembly() {
                    return Err(self
                        .syntax()
                        .diagnostic(0, "only a Component or System exposes a primary body"));
                }
                let requires_child = self.kind() == Kind::System || self.is_composite_component();
                if requires_child != matches!(primary, Primary::Child(_)) {
                    return Err(self.syntax().diagnostic(
                        0,
                        if requires_child {
                            "Choose a primary body from an included Component"
                        } else {
                            "Choose a local Solid as the primary body"
                        },
                    ));
                }
                let record = match primary {
                    Primary::Body(id) => format!("<primary body=\"{id}\"/>"),
                    Primary::Child(id) => format!("<primary child=\"{id}\"/>"),
                };
                if let Some(i) = self
                    .syntax()
                    .elements()
                    .iter()
                    .position(|e| e.name() == "primary")
                {
                    self.replace_record(i, "primary", &record)?
                } else {
                    self.syntax().append_child(0, &record)?
                }
            }
            Edit::SetOccurrenceParameter { child, name, value } => {
                if self.kind() == Kind::Component
                    && super::is_battery_parameter(name)
                    && value.is_some()
                {
                    return Err(self
                        .syntax()
                        .diagnostic(0, "Battery settings belong to the containing System"));
                }
                let index = self
                    .object_element(child.as_str())
                    .filter(|index| self.syntax().elements()[*index].name() == "include")
                    .ok_or_else(|| {
                        self.syntax()
                            .diagnostic(0, "Expected a direct System occurrence")
                    })?;
                let parameter = self.syntax().elements().iter().position(|element| {
                    element.parent() == Some(index)
                        && element.name() == "parameter"
                        && element
                            .attribute("name")
                            .is_some_and(|attr| attr.value() == name)
                });
                match (parameter, value) {
                    (Some(parameter), Some(value)) => {
                        self.syntax().set_attribute(parameter, "value", value)?
                    }
                    (Some(parameter), None) => self.syntax().remove_element(parameter)?,
                    (None, Some(value)) => self.syntax().append_child(
                        index,
                        &format!(
                            "<parameter name=\"{}\" value=\"{}\"/>",
                            escape(name),
                            escape(value)
                        ),
                    )?,
                    (None, None) => return Ok(self.clone()),
                }
            }
            Edit::AddInclude(c) => {
                if mount_anchor(&c.placement) {
                    return Err(self
                        .syntax()
                        .diagnostic(0, "A placement anchor requires a Solid"));
                }
                if !self.can_include_components() {
                    return Err(self
                        .syntax()
                        .diagnostic(0, "This definition cannot compose Component occurrences"));
                }
                self.syntax().append_child(0, &include(c))?
            }
            Edit::AddAttachment(a) | Edit::ReplaceAttachment(a) => {
                if !matches!(self.kind(), Kind::System | Kind::Scenario)
                    && !self.is_composite_component()
                {
                    return Err(self.syntax().diagnostic(
                        0,
                        "Attaching participants requires a composite Component, System or Scenario",
                    ));
                }
                if a.a.child().is_none() || a.b.child().is_none() {
                    return Err(self
                        .syntax()
                        .diagnostic(0, "Attachment endpoints must belong to included Components"));
                }
                if let Some(children) = a
                    .mount_children()
                    .map_err(|message| self.syntax().diagnostic(0, message))?
                {
                    let includes = self.definition().children();
                    for child in children {
                        if includes
                            .iter()
                            .filter(|include| &include.id == child)
                            .count()
                            != 1
                        {
                            return Err(self.syntax().diagnostic(
                                0,
                                format!(
                                    "Mount endpoint requires a unique direct child named {child}"
                                ),
                            ));
                        }
                    }
                }
                let record = format!(
                    "<attachment id=\"{}\" a=\"{}\" b=\"{}\"{}{} collide=\"{}\"{}{}{}/>",
                    a.id,
                    a.a,
                    a.b,
                    pose(a.frame_a, "frame_a", "rotation_a"),
                    pose(a.frame_b, "frame_b", "rotation_b"),
                    a.collide,
                    match a.method {
                        AttachmentMethod::Explicit => "",
                        AttachmentMethod::Placement => " method=\"placement\"",
                        AttachmentMethod::Contact => " method=\"contact\"",
                        AttachmentMethod::ShaftBore => " method=\"shaft_bore\"",
                        AttachmentMethod::Fastener => " method=\"fastener\"",
                    },
                    geometry_acknowledgment("geometry_a", a.geometry_a),
                    geometry_acknowledgment("geometry_b", a.geometry_b)
                );
                if matches!(edit, Edit::ReplaceAttachment(_)) {
                    self.replace_record(element(&a.id)?, "attachment", &record)?
                } else {
                    self.syntax().append_child(0, &record)?
                }
            }
            Edit::SetPose { id, pose: p } => {
                let i = element(id)?;
                if !["solid", "include"].contains(&self.syntax().elements()[i].name()) {
                    return Err(self
                        .syntax()
                        .diagnostic(i, "pose belongs to a Solid or occurrence"));
                }
                self.syntax()
                    .set_attribute(i, "position", &vector(&p.position))?
                    .set_attribute(i, "rotation", &vector(&p.rotation))?
            }
            Edit::Remove(id) => {
                let index = element(id)?;
                if let Definition::Assembly(assembly) = self.definition()
                    && let Some(mapping) = assembly
                        .simulation_mappings
                        .iter()
                        .find(|mapping| mapping.provider.targets().contains(id))
                {
                    return Err(self.syntax().diagnostic(
                        index,
                        format!("{} is mapped to {}. Update its simulation mapping in component.xml before removing it.", mapping.provider.label(), mapping.port),
                    ));
                }
                if self.syntax().elements()[index].name() == "physical_material"
                    && self.syntax().elements().iter().any(|element| {
                        element
                            .attribute("physical_material")
                            .is_some_and(|value| value.value() == id.as_str())
                    })
                {
                    return Err(self.syntax().diagnostic(index, "reassign every Solid, region or ground using this physical material before removing it"));
                }
                let references = self.removal_references(id);
                if !references.is_empty() {
                    return Err(self.syntax().diagnostic(index, format!(
                        "Cannot remove {} ({id}). Remove or retarget these relationships first: {}",
                        self.object_name(id), references.join("; ")
                    )));
                }
                self.syntax().remove_element(index)?
            }
            Edit::Reorder { id, before } => {
                let i = element(id)?;
                let e = &self.syntax().elements()[i];
                let Some(parent) = e.parent() else {
                    return Err(self.syntax().diagnostic(i, "cannot reorder root"));
                };
                if before.as_ref() == Some(id) {
                    return Ok(self.clone());
                }
                let at = if let Some(before) = before {
                    let j = element(before)?;
                    if self.syntax().elements()[j].parent() != Some(parent) {
                        return Err(self
                            .syntax()
                            .diagnostic(j, "reorder must stay within the same owner"));
                    }
                    self.syntax().elements()[j].span().start
                } else {
                    let p = &self.syntax().elements()[parent];
                    p.span().start + self.source()[p.span()].rfind("</").ok_or_else(missing)?
                };
                self.syntax().edit(&[
                    (e.span(), String::new()),
                    (at..at, format!("{}\n", &self.source()[e.span()])),
                ])?
            }
        };
        Self::parse(syntax.source())
    }

    fn upsert_sketch(&self, sketch: &ComponentSketch) -> Result<Self, Diagnostic> {
        let source = self.syntax();
        if self.kind() != Kind::Component || self.is_composite_component() {
            return Err(source.diagnostic(0, "Sketches belong to integrated Components"));
        }
        let selected = self.object_element(sketch.id.as_str());
        if let Some(index) = selected {
            let record = &source.elements()[index];
            if record.name() != "sketch" || record.parent() != Some(0) {
                return Err(source.diagnostic(index, "The Sketch ID is already in use"));
            }
        }
        let index = selected.unwrap_or(0);
        if sketch.profiles.len() > ComponentSketch::MAX_PROFILES {
            return Err(source.diagnostic(
                index,
                format!(
                    "A Sketch can have up to {} profiles",
                    ComponentSketch::MAX_PROFILES
                ),
            ));
        }
        if sketch.construction_lines.len() > ComponentSketch::MAX_CONSTRUCTION_LINES {
            return Err(source.diagnostic(
                index,
                format!(
                    "A Sketch can have up to {} construction lines",
                    ComponentSketch::MAX_CONSTRUCTION_LINES
                ),
            ));
        }
        if sketch.open_paths.len() > ComponentSketch::MAX_OPEN_PATHS {
            return Err(source.diagnostic(
                index,
                format!(
                    "A Sketch can have up to {} open paths",
                    ComponentSketch::MAX_OPEN_PATHS
                ),
            ));
        }
        if sketch.points.len() > ComponentSketch::MAX_POINTS {
            return Err(source.diagnostic(
                index,
                format!(
                    "A Sketch can have up to {} points",
                    ComponentSketch::MAX_POINTS
                ),
            ));
        }
        if sketch
            .profiles
            .iter()
            .any(|profile| profile.cutouts.len() > SketchProfile::MAX_CUTOUTS)
        {
            return Err(source.diagnostic(
                index,
                format!(
                    "A profile can have up to {} cutouts",
                    SketchProfile::MAX_CUTOUTS
                ),
            ));
        }
        if let Definition::Assembly(assembly) = self.definition()
            && assembly.sketches.contains(sketch)
            && self
                .issues()
                .iter()
                .all(|issue| issue.object.as_deref() != Some(sketch.id.as_str()))
        {
            return Ok(self.clone());
        }
        let mut resolved = sketch.clone();
        if resolved
            .point_symmetries
            .iter()
            .any(|relation| relation.axis.segment().is_some())
            || resolved.points.iter().any(|point| point.midpoint.is_some())
        {
            resolved
                .evaluate_line_constraints()
                .map_err(|message| source.diagnostic(index, message))?;
        }
        resolved
            .evaluate_derived_geometry()
            .map_err(|message| source.diagnostic(index, message))?;
        if let Definition::Assembly(component) = self.definition()
            && let Some(previous) = component
                .sketches
                .iter()
                .find(|prior| prior.id == sketch.id)
        {
            for solid in &component.solids {
                let Geometry::Cad(cad) = &solid.geometry else {
                    continue;
                };
                for sweep in cad.sweeps() {
                    if let CadSweepOperation::RevolveAboutLine {
                        line: super::CadRevolutionReference::Sketch(line),
                        ..
                    } = &sweep.operation
                        && line.sketch_id(&sweep.binding.sketch) == &sketch.id
                        && !previous.preserves_revolution_axis(&resolved, &line.segment)
                    {
                        return Err(source.diagnostic(index, format!(
                            "Changing '{}' segment {} would change the Revolution axis in {}. Choose a different axis in that feature first.",
                            line.segment.owner, line.segment.edge + 1, self.object_name(&solid.id),
                        )));
                    }
                }
            }
        }
        let record = component_sketch_record(&resolved);
        let syntax = if let Some(index) = selected {
            source.edit(&[(source.elements()[index].span(), record)])?
        } else {
            source.append_child(0, &record)?
        };
        let next = Self::parse(syntax.source())?;
        if let Some(issue) = next
            .issues()
            .iter()
            .find(|issue| issue.object.as_deref() == Some(sketch.id.as_str()))
        {
            return Err(issue.diagnostic.clone());
        }
        self.finish_component_cad_edit(next)
    }

    fn set_solid_appearance(
        &self,
        id: &ObjectId,
        appearance: &SolidAppearance,
    ) -> Result<Self, Diagnostic> {
        let syntax = self.syntax();
        let index = self
            .object_element(id.as_str())
            .filter(|&index| syntax.elements()[index].name() == "solid")
            .ok_or_else(|| syntax.diagnostic(0, format!("No local Solid named {id}.")))?;
        let solid = match self.definition() {
            Definition::Assembly(assembly) => assembly.solids.iter().find(|solid| solid.id == *id),
            _ => None,
        }
        .ok_or_else(|| {
            syntax.diagnostic(
                index,
                "Resolve this Solid's source errors before editing its appearance.",
            )
        })?;
        let imported = matches!(solid.geometry, Geometry::Imported { .. });
        let current_color = solid.visual.color.as_ref().map(<[_; 4]>::as_slice);
        let (attribute, current, requested): (&str, Option<&[f64]>, Option<&[f64]>) =
            match (appearance, imported) {
                (SolidAppearance::PhysicalMaterial, false) => ("color", current_color, None),
                (SolidAppearance::SurfaceColor(color), false) => {
                    ("color", current_color, Some(color))
                }
                (SolidAppearance::ImportedColors, true) => (
                    "color_override",
                    solid.visual.import_color.as_ref().map(<[_; 3]>::as_slice),
                    None,
                ),
                (SolidAppearance::ImportedColorOverride(color), true) => (
                    "color_override",
                    solid.visual.import_color.as_ref().map(<[_; 3]>::as_slice),
                    Some(color),
                ),
                (SolidAppearance::SurfaceColor(_) | SolidAppearance::PhysicalMaterial, true) => {
                    return Err(syntax.diagnostic(
                        index,
                        "For an imported Solid, use imported colors or an RGB override.",
                    ));
                }
                _ => {
                    return Err(syntax.diagnostic(
                        index,
                        "This Solid has authored geometry. Set its surface color.",
                    ));
                }
            };
        if current == requested {
            return Ok(self.clone());
        }
        let next = if let Some(channels) = requested {
            if channels
                .iter()
                .any(|channel| !(0.0..=1.0).contains(channel))
            {
                return Err(
                    syntax.diagnostic(index, "sRGB color channels must be between 0 and 1.")
                );
            }
            syntax.set_attribute(index, attribute, &vector(channels))?
        } else {
            let span = syntax.elements()[index]
                .attribute(attribute)
                .expect("an imported override is present in the source")
                .span();
            let start = syntax.source().as_bytes()[..span.start]
                .iter()
                .rposition(|byte| !byte.is_ascii_whitespace())
                .map_or(span.start, |position| position + 1);
            syntax.edit(&[(start..span.end, String::new())])?
        };
        Self::parse(next.source())
    }

    fn set_component_cad_parameter(
        &self,
        name: &str,
        expression: &str,
    ) -> Result<Self, Diagnostic> {
        let source = self.syntax();
        if self.kind() != Kind::Component || self.is_composite_component() {
            return Err(source.diagnostic(
                0,
                "Component CAD parameters belong to integrated Components",
            ));
        }
        let matching = |element: &crate::format::xml::Element| {
            element.parent() == Some(0)
                && element.name() == "cad_parameter"
                && element
                    .attribute("name")
                    .is_some_and(|field| field.value() == name)
        };
        let mut found = source
            .elements()
            .iter()
            .enumerate()
            .filter(|(_, element)| matching(element));
        let syntax = if let Some((index, element)) = found.next() {
            if found.next().is_some() {
                return Err(
                    source.diagnostic(index, "Choose a unique Component CAD parameter name")
                );
            }
            if element
                .attribute("value")
                .is_some_and(|value| value.value() == expression)
            {
                return Ok(self.clone());
            }
            source.set_attribute(index, "value", expression)?
        } else {
            source.append_child(
                0,
                &format!(
                    "<cad_parameter name=\"{}\" value=\"{}\"/>",
                    escape(name),
                    escape(expression)
                ),
            )?
        };
        let next = Self::parse(syntax.source())?;
        if let Some(issue) = next
            .issues()
            .iter()
            .find(|issue| matching(&next.syntax().elements()[issue.element]))
        {
            return Err(issue.diagnostic.clone());
        }
        self.finish_component_cad_edit(next)
    }

    fn finish_component_cad_edit(&self, next: Self) -> Result<Self, Diagnostic> {
        let Definition::Assembly(before) = self.definition() else {
            return Ok(next);
        };
        if let Some(issue) = next.issues().iter().find(|issue| {
            !self.issues().iter().any(|old| {
                old.object == issue.object
                    && old.field == issue.field
                    && old.diagnostic.message == issue.diagnostic.message
            })
        }) {
            return Err(issue.diagnostic.clone());
        }
        let syntax = next.syntax();
        let mut edits = Vec::new();
        for solid in &before.solids {
            let Geometry::Cad(before_cad) = &solid.geometry else {
                continue;
            };
            if solid.mass == MassProperties::Derived || solid.manual_mass_review {
                continue;
            }
            let Some((_, after_cad)) = cad_solid(&next, &solid.id) else {
                continue;
            };
            if !cad_inputs_changed(before_cad, after_cad) {
                continue;
            }
            let index = unique_child(syntax, 0, "solid", Some(&solid.id)).ok_or_else(|| {
                syntax.diagnostic(0, "Choose an unambiguous Solid in this Component")
            })?;
            let element = &syntax.elements()[index];
            if let Some(flag) = element.attribute("manual_mass_review") {
                edits.push((flag.value_span(), "true".to_string()));
            } else {
                let open = element.opening_span();
                let at = open.end
                    - if syntax.source()[open].ends_with("/>") {
                        2
                    } else {
                        1
                    };
                edits.push((at..at, " manual_mass_review=\"true\"".to_string()));
            }
        }
        if edits.is_empty() {
            return Ok(next);
        }
        Self::parse(syntax.edit(&edits)?.source())
    }

    fn set_mount(&self, mount: &Mount) -> Result<Self, Diagnostic> {
        match &mount.placement {
            MountPlacement::Local(pose) => self.set_mount_record(
                &mount.id,
                "mount",
                &[
                    ("body", mount.body.as_str()),
                    ("position", &vector(&pose.position)),
                    ("rotation", &vector(&pose.rotation)),
                ],
                &["cad_base", "cad_side", "cad_anchor", "normal_offset"],
            ),
            MountPlacement::StockFace {
                base,
                side,
                anchor_m,
                offset_m,
                rotation,
            } => {
                let anchor = vector(anchor_m);
                let rotation = vector(rotation);
                let offset = offset_m.to_string();
                let mut fields = vec![
                    ("body", mount.body.as_str()),
                    ("cad_base", base.as_str()),
                    ("cad_side", side.name()),
                    ("cad_anchor", anchor.as_str()),
                    ("rotation", rotation.as_str()),
                ];
                let clear: &[_] = if *offset_m == 0. {
                    &["position", "normal_offset"]
                } else {
                    fields.push(("normal_offset", &offset));
                    &["position"]
                };
                self.set_mount_record(&mount.id, "mount", &fields, clear)
            }
        }
    }

    fn set_mount_record(
        &self,
        id: &ObjectId,
        kind: &str,
        fields: &[(&str, &str)],
        clear: &[&str],
    ) -> Result<Self, Diagnostic> {
        let original = self.syntax();
        let syntax = if let Some(index) = self.object_element(id.as_str()) {
            let record = &original.elements()[index];
            if record.parent() != Some(0) || record.name() != kind {
                return Err(original.diagnostic(index, "source record type changed"));
            }
            let mut edits = clear
                .iter()
                .filter_map(|field| record.attribute(field))
                .map(|attribute| (attribute.span(), String::new()))
                .collect::<Vec<_>>();
            let mut append = String::new();
            for &(field, value) in fields {
                match record.attribute(field) {
                    Some(attribute) if attribute.value() != value => {
                        edits.push((attribute.value_span(), escape(value)));
                    }
                    Some(_) => {}
                    None => write!(append, " {field}=\"{}\"", escape(value))
                        .expect("Writing to a String cannot fail"),
                }
            }
            if !append.is_empty() {
                let opening = record.opening_span();
                let suffix = if self.source()[opening.clone()].ends_with("/>") {
                    2
                } else {
                    1
                };
                let at = opening.end - suffix;
                edits.push((at..at, append));
            }
            original.edit(&edits)?
        } else {
            let mut record = format!("<{kind} id=\"{id}\"");
            for &(name, value) in fields {
                write!(&mut record, " {name}=\"{}\"", escape(value))
                    .expect("Writing to a String cannot fail");
            }
            record.push_str("/>");
            original.append_child(0, &record)?
        };
        let next = Self::parse(syntax.source())?;
        if let Some(issue) = next
            .issues()
            .iter()
            .find(|issue| issue.object.as_deref() == Some(id.as_str()))
        {
            return Err(issue.diagnostic.clone());
        }
        Ok(next)
    }

    fn add_controller_export(&self, export: &PortExport) -> Result<Self, Diagnostic> {
        let original = self.syntax();
        if self.kind() != Kind::System {
            return Err(original.diagnostic(0, "Public Controller ports belong to a System"));
        }
        let mut controllers = original
            .elements()
            .iter()
            .enumerate()
            .filter(|(_, element)| element.parent() == Some(0) && element.name() == "controller");
        let controller = controllers.next();
        if let Some((duplicate, _)) = controllers.next() {
            return Err(original.diagnostic(duplicate, "a System owns one public Controller"));
        }
        let record = format!(
            "<export_port port=\"{}\" target=\"{}\"/>",
            escape(export.port.as_str()),
            escape(&export.target.to_string()),
        );
        let (index, syntax) = if let Some((index, element)) = controller {
            if element.attribute("entry").is_some() {
                return Err(original.diagnostic(
                    index,
                    "an executable Controller declares its public ports in Rust",
                ));
            }
            (index, original.append_child(index, &record)?)
        } else {
            (
                original.elements().len(),
                original.append_child(0, &format!("<controller>\n  {record}\n</controller>"))?,
            )
        };
        let next = Self::parse(syntax.source())?;
        if let Some(issue) = next.issues().iter().find(|issue| {
            issue.element == index
                || next.syntax().elements()[issue.element].parent() == Some(index)
        }) {
            return Err(issue.diagnostic.clone());
        }
        if !matches!(
            next.definition().integration().and_then(|integration| integration.controller.as_ref()),
            Some(Controller::Exports(exports)) if exports.last() == Some(export)
        ) {
            return Err(syntax.diagnostic(index, "invalid public Controller export"));
        }
        Ok(next)
    }

    fn set_program_setting(
        &self,
        program: &ObjectId,
        name: &str,
        value: Option<&ProgramSetting>,
    ) -> Result<Self, Diagnostic> {
        let original = self.syntax();
        if self.kind() != Kind::System {
            return Err(original.diagnostic(0, "Program settings belong to a System"));
        }
        let mut owners = original.elements().iter().enumerate().filter(|(_, entry)| {
            entry.parent() == Some(0)
                && entry
                    .attribute("id")
                    .is_some_and(|value| value.value() == program.as_str())
        });
        let (index, _) = owners
            .next()
            .filter(|(_, entry)| {
                entry.name() == "behavior"
                    || entry.name() == "controller" && entry.attribute("entry").is_some()
            })
            .ok_or_else(|| original.diagnostic(0, "Choose a Behavior or executable Controller"))?;
        if let Some((duplicate, _)) = owners.next() {
            return Err(original.diagnostic(duplicate, "This program ID is already in use"));
        }
        let mut matches = original.elements().iter().enumerate().filter(|(_, entry)| {
            entry.parent() == Some(index)
                && entry.name() == "setting"
                && entry
                    .attribute("name")
                    .is_some_and(|field| field.value() == name)
        });
        let setting = matches.next();
        if let Some((duplicate, _)) = matches.next() {
            return Err(original.diagnostic(duplicate, "use a unique Rust settings field name"));
        }
        let syntax = match (setting, value.map(program_setting_fields)) {
            (Some((setting, entry)), Some(fields)) => {
                let mut edits = Vec::new();
                for key in super::PROGRAM_SETTING_VALUE_FIELDS {
                    let Some(attribute) = entry.attribute(key) else {
                        continue;
                    };
                    match fields.iter().find(|(field, _)| *field == key) {
                        Some((_, value)) if attribute.value() != value => {
                            edits.push((attribute.value_span(), escape(value)));
                        }
                        None => edits.push((attribute.span(), String::new())),
                        _ => {}
                    }
                }
                let mut next = original.edit(&edits)?;
                for (key, value) in fields {
                    if entry.attribute(key).is_none() {
                        next = next.set_attribute(setting, key, &value)?;
                    }
                }
                Some(next)
            }
            (Some((setting, _)), None) => Some(original.remove_element(setting)?),
            (None, Some(fields)) => {
                let mut element = format!("<setting name=\"{}\"", escape(name));
                for (key, value) in fields {
                    write!(element, " {key}=\"{}\"", escape(&value)).unwrap();
                }
                element.push_str("/>");
                Some(original.append_child(index, &element)?)
            }
            (None, None) => None,
        };
        let next = match syntax {
            Some(syntax) => Self::parse(syntax.source())?,
            None => self.clone(),
        };
        if let Some(issue) = next.issues().iter().find(|issue| {
            issue.element == index
                || next.syntax().elements()[issue.element].parent() == Some(index)
        }) {
            return Err(issue.diagnostic.clone());
        }
        Ok(next)
    }

    fn set_cad_parameter(
        &self,
        id: &ObjectId,
        name: &str,
        expression: &str,
    ) -> Result<Self, Diagnostic> {
        let original = self.syntax();
        if self.kind() != Kind::Component || self.is_composite_component() {
            return Err(original.diagnostic(
                0,
                "CAD parameters belong to a local Solid in an integrated Component",
            ));
        }
        let solid_index = unique_child(original, 0, "solid", Some(id)).ok_or_else(|| {
            original.diagnostic(0, "Choose an unambiguous Solid in this Component")
        })?;
        if let Some(issue) = solid_issue(self, solid_index) {
            return Err(issue);
        }
        let unsupported =
            || original.diagnostic(solid_index, "Choose a Solid with authored CAD geometry");
        let (solid, before) = cad_solid(self, id).ok_or_else(unsupported)?;
        let cad = unique_child(original, solid_index, "cad", None).ok_or_else(unsupported)?;
        let children = original
            .elements()
            .iter()
            .enumerate()
            .filter(|(_, element)| element.parent() == Some(cad));
        let parameters = children
            .clone()
            .take_while(|(_, element)| element.name() == "parameter");
        let mut matching = parameters.clone().filter(|(_, element)| {
            element
                .attribute("name")
                .is_some_and(|field| field.value() == name)
        });
        let syntax = if let Some((index, parameter)) = matching.next() {
            if matching.next().is_some() {
                return Err(original.diagnostic(index, "Choose a unique CAD parameter name"));
            }
            if parameter
                .attribute("value")
                .is_some_and(|value| value.value() == expression)
            {
                return Ok(self.clone());
            }
            original.set_attribute(index, "value", expression)?
        } else {
            let record = format!(
                "<parameter name=\"{}\" value=\"{}\"/>",
                escape(name),
                escape(expression)
            );
            let (at, neighbor) = if let Some((_, last)) = parameters.last() {
                let span = last.span();
                (span.end, span.start)
            } else {
                let first = children.clone().next().ok_or_else(unsupported)?.1;
                (
                    original.elements()[cad].opening_span().end,
                    first.span().start,
                )
            };
            let (newline, indent) = record_indentation(original.source(), neighbor);
            original.edit(&[(at..at, format!("{newline}{indent}{record}"))])?
        };
        let next = Self::parse(syntax.source())?;
        if let Some(issue) = solid_issue(&next, solid_index) {
            return Err(issue);
        }
        let (_, after) = cad_solid(&next, id).ok_or_else(unsupported)?;
        if !solid.manual_mass_review
            && solid.mass != MassProperties::Derived
            && cad_inputs_changed(before, after)
        {
            let flagged = syntax.set_attribute(solid_index, "manual_mass_review", "true")?;
            return Self::parse(flagged.source());
        }
        Ok(next)
    }

    fn cad_feature_owner(&self, id: &ObjectId) -> Result<CadSolidTarget<'_>, Diagnostic> {
        let original = self.syntax();
        if self.kind() != Kind::Component || self.is_composite_component() {
            return Err(original.diagnostic(
                0,
                "CAD features belong to a local Solid in an integrated Component",
            ));
        }
        let solid_index = unique_child(original, 0, "solid", Some(id)).ok_or_else(|| {
            original.diagnostic(0, "Choose an unambiguous Solid in this Component")
        })?;
        if let Some(issue) = solid_issue(self, solid_index) {
            return Err(issue);
        }
        let unsupported =
            || original.diagnostic(solid_index, "Choose a Solid with authored CAD geometry");
        let (solid, cad) = cad_solid(self, id).ok_or_else(unsupported)?;
        let cad_index = unique_child(original, solid_index, "cad", None).ok_or_else(unsupported)?;
        Ok(CadSolidTarget {
            solid_index,
            cad_index,
            solid,
            cad,
        })
    }

    /// CAD display labels are scoped to a Solid and do not enter its geometry recipe.
    pub fn cad_feature_labels(&self, solid: &ObjectId) -> impl Iterator<Item = (&str, &str)> {
        let parent = self
            .cad_feature_owner(solid)
            .ok()
            .map(|owner| owner.cad_index);
        self.syntax().elements().iter().filter_map(move |element| {
            if element.parent()? != parent? {
                return None;
            }
            let label = element.attribute("label")?.value();
            let id = element.attribute("id")?.value();
            (!label.is_empty()).then_some((id, label))
        })
    }

    fn cad_feature_target(
        &self,
        id: &ObjectId,
        feature_id: &ObjectId,
        base_error: &str,
    ) -> Result<CadFeatureTarget<'_>, Diagnostic> {
        let CadSolidTarget {
            solid_index,
            cad_index,
            solid,
            cad,
        } = self.cad_feature_owner(id)?;
        let original = self.syntax();
        if feature_id == cad.base.id() {
            return Err(
                original.diagnostic(cad_index, format!("CAD base '{feature_id}' {base_error}"))
            );
        }
        let unknown_feature = || {
            original.diagnostic(
                cad_index,
                format!("Unknown CAD feature '{feature_id}' in Solid '{id}'"),
            )
        };
        let feature = cad
            .features
            .iter()
            .find(|feature| feature.id() == feature_id)
            .ok_or_else(unknown_feature)?;
        let feature_index = unique_child(
            original,
            cad_index,
            feature.operation.name(),
            Some(feature_id),
        )
        .ok_or_else(unknown_feature)?;
        Ok(CadFeatureTarget {
            solid_index,
            feature_index,
            solid,
            cad,
            feature,
        })
    }

    fn add_cad_hole(
        &self,
        id: &ObjectId,
        feature: &ObjectId,
        side: Axis,
        center: &CadHoleCenter,
        diameter: &CadLength,
        depth: &CadHoleDepth,
    ) -> Result<Self, Diagnostic> {
        let owner = self.cad_feature_owner(id)?;
        if matches!(depth, CadHoleDepth::Blind(length) if length.expression() == "through") {
            return Err(self
                .syntax()
                .diagnostic(owner.cad_index, "Blind hole depth must remain a length"));
        }
        let mut record = String::new();
        write_cad_hole(&mut record, feature, "", side, center, diameter, depth)
            .expect("Writing to a String cannot fail");
        self.append_cad_feature(owner, &record)
    }

    fn add_cad_edge_treatment(
        &self,
        id: &ObjectId,
        feature: &ObjectId,
        edges: &[CadEdge],
        treatment: &CadEdgeTreatment,
    ) -> Result<Self, Diagnostic> {
        let owner = self.cad_feature_owner(id)?;
        if !(1..=CadEdge::MAX_SELECTION).contains(&edges.len()) {
            return Err(self.syntax().diagnostic(
                owner.cad_index,
                format!(
                    "Select 1 to {} edges for this feature",
                    CadEdge::MAX_SELECTION
                ),
            ));
        }
        let mut record = String::new();
        write_cad_edge_treatment(
            &mut record,
            feature,
            "",
            owner.cad.base.id(),
            edges,
            treatment,
        )
        .expect("Writing to a String cannot fail");
        self.append_cad_feature(owner, &record)
    }

    fn add_cad_shell(
        &self,
        id: &ObjectId,
        feature: &ObjectId,
        openings: &[Axis],
        thickness: &CadLength,
    ) -> Result<Self, Diagnostic> {
        let owner = self.cad_feature_owner(id)?;
        if !(1..=6).contains(&openings.len()) {
            return Err(self.syntax().diagnostic(
                owner.cad_index,
                "Select one or more distinct signed sides such as +Z",
            ));
        }
        let mut record = String::new();
        write_cad_shell(
            &mut record,
            feature,
            "",
            owner.cad.base.id(),
            openings,
            thickness,
        )
        .expect("Writing to a String cannot fail");
        self.append_cad_feature(owner, &record)
    }

    fn set_cad_edge_treatment(
        &self,
        id: &ObjectId,
        feature_id: &ObjectId,
        edges: &[CadEdge],
        treatment: &CadEdgeTreatment,
    ) -> Result<Self, Diagnostic> {
        let target = self.cad_feature_target(id, feature_id, "is not an edge treatment")?;
        let syntax = self.syntax();
        let error = |message: &str| syntax.diagnostic(target.feature_index, message);
        let CadOperation::EdgeTreatment {
            edges: old_edges,
            treatment: old_treatment,
            ..
        } = &target.feature.operation
        else {
            return Err(error("Choose an existing fillet or chamfer"));
        };
        if treatment.name() != old_treatment.name() {
            return Err(error("Keep the existing edge treatment type"));
        }
        if !(1..=CadEdge::MAX_SELECTION).contains(&edges.len()) {
            return Err(error(
                "Select at least one edge within the supported selection limit",
            ));
        }
        let field = match treatment {
            CadEdgeTreatment::Fillet(_) => CadFeatureLength::FilletRadius,
            CadEdgeTreatment::Chamfer(_) => CadFeatureLength::ChamferDistance,
        };
        let mut next = self.set_cad_feature_lengths(
            id,
            feature_id,
            &[(field, treatment.dimension().1.expression().to_owned())],
        )?;
        if old_edges == edges {
            return Ok(next);
        }
        let index = target.feature_index;
        let syntax = next.syntax();
        let existing = syntax
            .elements()
            .iter()
            .filter(|element| element.parent() == Some(index) && element.name() == "edge")
            .map(crate::format::xml::Element::span)
            .collect::<Vec<_>>();
        let mut replacement = String::new();
        for edge in edges {
            write_cad_edge(&mut replacement, edge).expect("Writing to a String cannot fail");
        }
        let mut records = existing.into_iter();
        let first = records
            .next()
            .ok_or_else(|| error("The existing edges are unavailable"))?;
        let mut edits = vec![(first, replacement)];
        edits.extend(records.map(|span| (span, String::new())));
        let mut changed = syntax.edit(&edits)?;
        if !target.feature.suppressed
            && !target.solid.manual_mass_review
            && target.solid.mass != MassProperties::Derived
        {
            changed = changed.set_attribute(target.solid_index, "manual_mass_review", "true")?;
        }
        next = Self::parse(changed.source())?;
        if let Some(issue) = solid_issue(&next, target.solid_index) {
            return Err(issue);
        }
        Ok(next)
    }

    fn add_cad_boolean_sweep(
        &self,
        id: &ObjectId,
        feature: &ObjectId,
        binding: &CadSketchBinding,
        operation: &CadSweepOperation,
        mode: CadBooleanMode,
    ) -> Result<Self, Diagnostic> {
        let owner = self.cad_feature_owner(id)?;
        let Definition::Assembly(assembly) = self.definition() else {
            unreachable!("A local CAD Solid is owned by an integrated Component");
        };
        let sweep = CadSweep::linked(binding.clone(), &assembly.sketches, operation.clone())
            .map_err(|message| self.syntax().diagnostic(owner.cad_index, message))?;
        let mut record = String::new();
        write_sweep(&mut record, feature, &sweep, Some(mode.name()), "")
            .expect("Writing to a String cannot fail");
        self.append_cad_feature(owner, &record)
    }

    fn add_cad_repetition(
        &self,
        id: &ObjectId,
        feature: &ObjectId,
        source: &ObjectId,
        placement: &CadRepetition,
    ) -> Result<Self, Diagnostic> {
        let owner = self.cad_feature_owner(id)?;
        let mut record = String::new();
        write_cad_repetition(&mut record, feature, "", source, placement)
            .expect("Writing to a String cannot fail");
        self.append_cad_feature(owner, &record)
    }

    fn set_cad_repetition(
        &self,
        id: &ObjectId,
        feature_id: &ObjectId,
        source: &ObjectId,
        placement: &CadRepetition,
    ) -> Result<Self, Diagnostic> {
        let CadFeatureTarget {
            solid_index,
            feature_index,
            solid,
            feature,
            ..
        } = self.cad_feature_target(id, feature_id, "is not a repetition")?;
        let original = self.syntax();
        let CadOperation::Repeat {
            source: old_source,
            placement: old_placement,
        } = &feature.operation
        else {
            return Err(original.diagnostic(feature_index, "Choose a Pattern or Mirror feature"));
        };
        if old_placement.name() != placement.name() {
            return Err(original.diagnostic(feature_index, "Keep the existing repetition type"));
        }
        if old_source == source && old_placement == placement {
            return Ok(self.clone());
        }
        let old_attributes = repetition_attributes(old_placement);
        let attributes = repetition_attributes(placement);
        let record = &original.elements()[feature_index];
        let removals = old_attributes
            .iter()
            .filter(|(name, _)| !attributes.iter().any(|(new_name, _)| new_name == name))
            .filter_map(|(name, _)| {
                record
                    .attribute(name)
                    .map(|attribute| (attribute.span(), String::new()))
            })
            .collect::<Vec<_>>();
        let mut syntax = original.edit(&removals)?;
        for (name, value) in attributes
            .iter()
            .filter(|attribute| !old_attributes.contains(attribute))
        {
            syntax = syntax.set_attribute(feature_index, name, value)?;
        }
        if old_source != source {
            syntax = syntax.set_attribute(feature_index, "feature", source.as_str())?;
        }
        if !feature.suppressed && !solid.manual_mass_review && solid.mass != MassProperties::Derived
        {
            syntax = syntax.set_attribute(solid_index, "manual_mass_review", "true")?;
        }
        let next = Self::parse(syntax.source())?;
        if let Some(issue) = solid_issue(&next, solid_index) {
            return Err(issue);
        }
        Ok(next)
    }

    fn append_cad_feature(
        &self,
        owner: CadSolidTarget<'_>,
        record: &str,
    ) -> Result<Self, Diagnostic> {
        let CadSolidTarget {
            solid_index,
            cad_index,
            solid,
            ..
        } = owner;
        let original = self.syntax();
        let last = original
            .elements()
            .iter()
            .rfind(|element| element.parent() == Some(cad_index))
            .ok_or_else(|| {
                original.diagnostic(cad_index, "Choose a Solid with an existing CAD base")
            })?;
        let span = last.span();
        let (newline, indent) = record_indentation(original.source(), span.start);
        let offset = after_inline_comments(original.source(), span.end);
        let mut syntax =
            original.edit(&[(offset..offset, format!("{newline}{indent}{record}"))])?;
        if !solid.manual_mass_review && solid.mass != MassProperties::Derived {
            syntax = syntax.set_attribute(solid_index, "manual_mass_review", "true")?;
        }
        let next = Self::parse(syntax.source())?;
        if let Some(issue) = solid_issue(&next, solid_index) {
            return Err(issue);
        }
        Ok(next)
    }

    fn set_cad_feature_suppressed(
        &self,
        id: &ObjectId,
        feature_id: &ObjectId,
        suppressed: bool,
    ) -> Result<Self, Diagnostic> {
        let CadFeatureTarget {
            solid_index,
            feature_index,
            solid,
            feature,
            ..
        } = self.cad_feature_target(id, feature_id, "cannot be suppressed")?;
        if feature.suppressed == suppressed {
            return Ok(self.clone());
        }
        let original = self.syntax();
        let mut syntax = original.set_attribute(
            feature_index,
            "suppressed",
            if suppressed { "true" } else { "false" },
        )?;
        if !solid.manual_mass_review && solid.mass != MassProperties::Derived {
            syntax = syntax.set_attribute(solid_index, "manual_mass_review", "true")?;
        }
        let next = Self::parse(syntax.source())?;
        if let Some(issue) = solid_issue(&next, solid_index) {
            return Err(issue);
        }
        Ok(next)
    }

    fn remove_cad_feature(&self, id: &ObjectId, feature_id: &ObjectId) -> Result<Self, Diagnostic> {
        let CadFeatureTarget {
            solid_index,
            feature_index,
            solid,
            cad,
            feature,
        } = self.cad_feature_target(id, feature_id, "cannot be removed")?;
        let original = self.syntax();
        let dependents = cad
            .features
            .iter()
            .filter(|candidate| candidate.operation.repeated_source() == Some(feature_id))
            .map(|candidate| candidate.id.as_str())
            .collect::<Vec<_>>();
        if !dependents.is_empty() {
            return Err(original.diagnostic(
                feature_index,
                format!(
                    "Remove dependent CAD features {} before removing '{feature_id}'.",
                    dependents.join(", ")
                ),
            ));
        }
        let mut syntax = original.remove_element(feature_index)?;
        if !feature.suppressed && !solid.manual_mass_review && solid.mass != MassProperties::Derived
        {
            syntax = syntax.set_attribute(solid_index, "manual_mass_review", "true")?;
        }
        let next = Self::parse(syntax.source())?;
        if let Some(issue) = solid_issue(&next, solid_index) {
            return Err(issue);
        }
        Ok(next)
    }

    fn set_cad_feature_lengths(
        &self,
        id: &ObjectId,
        feature_id: &ObjectId,
        lengths: &[(CadFeatureLength, String)],
    ) -> Result<Self, Diagnostic> {
        let CadFeatureTarget {
            solid_index,
            feature_index,
            solid,
            feature,
            ..
        } = self.cad_feature_target(id, feature_id, "has no editable feature lengths")?;
        let original = self.syntax();
        let before = feature.operation.lengths();
        let element = &original.elements()[feature_index];
        let mut edits = Vec::new();
        let mut seen = Vec::new();
        for (field, expression) in lengths {
            let invalid = || {
                original.diagnostic(
                    feature_index,
                    format!(
                        "{} is unavailable on CAD feature '{feature_id}'",
                        field.label()
                    ),
                )
            };
            if !before.iter().any(|(length, _)| length == field) {
                return Err(invalid());
            }
            if seen.contains(field) {
                return Err(original.diagnostic(
                    feature_index,
                    format!("Specify {} only once", field.label()),
                ));
            }
            seen.push(*field);
            let attribute = element.attribute(field.attribute()).ok_or_else(invalid)?;
            if attribute.value() != expression {
                edits.push((attribute.value_span(), escape(expression)));
            }
        }
        if edits.is_empty() {
            return Ok(self.clone());
        }
        let syntax = original.edit(&edits)?;
        let next = Self::parse(syntax.source())?;
        let after = next.cad_feature_target(id, feature_id, "has no editable feature lengths")?;
        let updated = after.feature.operation.lengths();
        if before.len() != updated.len() {
            return Err(original.diagnostic(feature_index, "Blind hole depth must remain a length"));
        }
        if !feature.suppressed
            && !solid.manual_mass_review
            && solid.mass != MassProperties::Derived
            && before
                .iter()
                .zip(updated)
                .any(|((_, old), (_, new))| old.metres() != new.metres())
        {
            let flagged = syntax.set_attribute(solid_index, "manual_mass_review", "true")?;
            return Self::parse(flagged.source());
        }
        Ok(next)
    }

    fn set_cad_sweep(
        &self,
        solid: &ObjectId,
        feature: &ObjectId,
        operation: &CadSweepOperation,
        profile: Option<(&ObjectId, &ObjectId)>,
    ) -> Result<Self, Diagnostic> {
        let owner = self.cad_feature_owner(solid)?;
        let original = self.syntax();
        let sweep = owner.cad.sweep(feature).ok_or_else(|| {
            original.diagnostic(
                owner.cad_index,
                format!("CAD feature '{feature}' is not a Sketch operation"),
            )
        })?;
        if sweep.operation == *operation
            && profile.is_none_or(|(sketch, profile)| {
                sketch == &sweep.binding.sketch && profile == &sweep.binding.profile
            })
        {
            return Ok(self.clone());
        }
        let tag = operation.name();
        if tag != sweep.operation.name() {
            return Err(
                original.diagnostic(owner.cad_index, "Keep the existing feature operation type")
            );
        }
        let index =
            unique_child(original, owner.cad_index, tag, Some(feature)).ok_or_else(|| {
                original.diagnostic(
                    owner.cad_index,
                    format!("CAD feature '{feature}' no longer exists"),
                )
            })?;
        let line_axis;
        let project_axis = !matches!(
            operation,
            CadSweepOperation::RevolveAboutLine {
                project_axis: false,
                ..
            }
        );
        let fields: &[(&str, &str)] = match operation {
            CadSweepOperation::Extrude { depth, symmetric } => &[
                ("depth", depth.expression()),
                ("symmetric", if *symmetric { "true" } else { "false" }),
            ],
            CadSweepOperation::Revolve {
                axis,
                offset,
                angle,
            } => &[
                ("axis", axis.name()),
                ("axis_offset", offset.expression()),
                ("angle", angle.expression()),
            ],
            CadSweepOperation::RevolveAboutLine { line, angle, .. } => {
                line_axis = sweep_axis_reference(line);
                &[
                    ("axis", &line_axis),
                    ("axis_offset", "0 m"),
                    ("angle", angle.expression()),
                ]
            }
        };
        let mut syntax = original.clone();
        if let CadSweepOperation::RevolveAboutLine {
            line: super::CadRevolutionReference::Solid(axis),
            ..
        } = operation
        {
            syntax = syntax
                .set_attribute(index, "axis_point", &vector(&axis.point))?
                .set_attribute(index, "axis_direction", &axis.direction.to_string())?;
        } else {
            let record = &syntax.elements()[index];
            let removals = ["axis_point", "axis_direction"]
                .into_iter()
                .filter_map(|field| {
                    record
                        .attribute(field)
                        .map(|attribute| (attribute.span(), String::new()))
                })
                .collect::<Vec<_>>();
            if !removals.is_empty() {
                syntax = syntax.edit(&removals)?;
            }
        }
        if !project_axis || syntax.elements()[index].attribute("project_axis").is_some() {
            syntax = syntax.set_attribute(
                index,
                "project_axis",
                if project_axis { "true" } else { "false" },
            )?;
        }
        let binding = profile
            .map(|(sketch, profile)| [("sketch", sketch.as_str()), ("profile", profile.as_str())]);
        for (field, value) in fields.iter().copied().chain(binding.into_iter().flatten()) {
            if syntax.elements()[index]
                .attribute(field)
                .is_none_or(|attribute| attribute.value() != value)
            {
                syntax = syntax.set_attribute(index, field, value)?;
            }
        }
        let next = Self::parse(syntax.source())?;
        if let Some(issue) = solid_issue(&next, owner.solid_index) {
            return Err(issue);
        }
        self.finish_component_cad_edit(next)
    }

    fn replace_record(
        &self,
        i: usize,
        kind: &str,
        record: &str,
    ) -> Result<crate::format::xml::Syntax, Diagnostic> {
        let old = &self.syntax().elements()[i];
        if old.name() != kind {
            return Err(self.syntax().diagnostic(i, "source record type changed"));
        }
        let syntax = self.syntax().edit(&[(old.span(), record.into())])?;
        if let Some(label) = old.attribute("label") {
            syntax.set_attribute(i, "label", label.value())
        } else {
            Ok(syntax)
        }
    }
    /// Explicit advanced-source edit, preserving invalid semantic drafts without admission.
    pub fn replace_source(&self, text: &str) -> Result<Self, Diagnostic> {
        Self::parse(text)
    }
}
