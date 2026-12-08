use super::connectivity::{InterfaceRoute, PhysicalInterface, UsbRole, Wire};
use super::document::issue;
use super::types::{AssemblyKind, MAX_DRIVER_CONFIGURATION_FIELDS};
use super::{
    Actuation, Anchor, AnchorTarget, Assembly, Assignment, Attachment, AttachmentMethod, Battery,
    Brake, CadBase, CadEdge, CadFeature, CadGeometry, CameraKind, CameraModel, ChargePort,
    ChargeRole, ChargeStorage, Collider, CollisionCylinder, CompliantStop, Computing,
    ConfigurationValue, ContactForce, ContactSensor, DRIVER_MANIFEST, Definition, Driver,
    DriverConfiguration, Encoder, Endpoint, Environment, ExposedParameter, Geometry,
    HardwareRequirement, Header, HostTarget, Imu, Include, Integration, InterfaceKind,
    InterfaceRef, Issue, Joint, JointKind, JointMechanics, Kind, Light, LightBeam, MassProperties,
    MaterialDefinition, MaterialRef, MeasurementModel, MotorResponse, MotorServo, Mount,
    MountExport, MountPlacement, PerceptionSensor, PhysicalMaterial, PhysicalRegion, Placement,
    PlacementOverride, PortPath, Pose, Power, PowerSource, Primary, Procurement, RangeMeasurement,
    Reference, RelativeOccurrencePath, ResourceBoundary, ResourceKind, ResourceTarget,
    SCHEMA_VERSION, Scenario, Scene, SceneFrame, SelfCollision, SimulationMapping,
    SimulationProvider, Solid, SolverQuality, SourceDocument, SourceLink, SpawnTemplate,
    StereoDepth, SystemHost, TestProgram, Vacuum, VisualMaterial, WorldLighting,
    is_battery_parameter,
};
use super::{
    CadAngle, CadAxis, CadBooleanMode, CadContour, CadContourAxis, CadContourError,
    CadContourSegment, CadDirection, CadEdgeTreatment, CadFeatureLength, CadHoleCenter,
    CadHoleDepth, CadHolePoint, CadLength, CadMirrorPlane, CadOperation, CadParameter,
    CadPatternAxis, CadPatternDirection, CadPlane, CadProfile, CadRepetition, CadSketchBinding,
    CadSketchPlane, CadSweep, CadSweepOperation, ComponentSketch, SketchBoundaryRef, SketchCircle,
    SketchConstructionLine, SketchEqualDiameters, SketchLineConstraint, SketchLineRelation,
    SketchOffset, SketchPath, SketchPathSegment, SketchPoint, SketchPointSymmetry, SketchProfile,
    SketchSegmentRef, SketchSymmetryAxis, SketchTangentArc,
};
use super::{DefinitionOrigin, DefinitionVersion, INITIAL_VERSION};
use crate::format::Diagnostic;
use crate::format::xml::Syntax;
use crate::model::identity::{DefinitionUid, InstanceId, ObjectId};
use alloc::{
    boxed::Box,
    collections::{BTreeMap, BTreeSet},
    string::ToString,
};
use core::str::FromStr;
#[path = "composition.rs"]
mod composition;
type Result<T> = core::result::Result<T, Issue>;
fn cad_parameter_name(name: &str) -> bool {
    !matches!(name, "pi" | "tau")
        && name.len() <= 64
        && name
            .as_bytes()
            .first()
            .is_some_and(|byte| byte.is_ascii_alphabetic() || *byte == b'_')
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

struct Reader<'a>(&'a Syntax);
impl<'a> Reader<'a> {
    fn error(&self, i: usize, f: Option<&str>, s: &str) -> Issue {
        issue(self.0, i, f, s)
    }
    fn attr(&self, i: usize, f: &str) -> Option<&'a str> {
        self.0.elements()[i].attribute(f).map(|a| a.value())
    }
    fn req(&self, i: usize, f: &str) -> Result<&'a str> {
        self.attr(i, f)
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| self.error(i, Some(f), "required field is missing"))
    }
    fn procurement(&self, i: usize) -> Result<Procurement> {
        let text = |field| {
            self.attr(i, field)
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_owned)
        };
        match self.req(i, "kind")? {
            "purchased" => {
                if self.attr(i, "material").is_some() {
                    return Err(self.error(
                        i,
                        Some("material"),
                        "Manufacturing material belongs to manufactured procurement",
                    ));
                }
                let product_url = text("product_url");
                if product_url.as_ref().is_some_and(|url| {
                    url.chars().any(|c| c.is_whitespace() || c.is_control())
                        || !url.split_once("://").is_some_and(|(scheme, address)| {
                            (scheme.eq_ignore_ascii_case("https")
                                || scheme.eq_ignore_ascii_case("http"))
                                && address
                                    .split(['/', '?', '#'])
                                    .next()
                                    .is_some_and(|host| !host.is_empty())
                        })
                }) {
                    return Err(self.error(
                        i,
                        Some("product_url"),
                        "Expected an absolute HTTP or HTTPS product URL",
                    ));
                }
                Ok(Procurement::Purchased {
                    manufacturer: text("manufacturer"),
                    part_number: text("part_number"),
                    product_url,
                })
            }
            "manufactured" => {
                if let Some(field) = ["manufacturer", "part_number", "product_url"]
                    .into_iter()
                    .find(|field| self.attr(i, field).is_some())
                {
                    return Err(self.error(
                        i,
                        Some(field),
                        "Vendor information belongs to purchased procurement",
                    ));
                }
                Ok(Procurement::Manufactured {
                    material: text("material"),
                })
            }
            _ => Err(self.error(
                i,
                Some("kind"),
                "Expected purchased or manufactured procurement",
            )),
        }
    }
    fn id(&self, i: usize, f: &str) -> Result<ObjectId> {
        ObjectId::new(self.req(i, f)?)
            .map_err(|_| self.error(i, Some(f), "invalid local object identity"))
    }
    fn instance(&self, i: usize, f: &str) -> Result<InstanceId> {
        InstanceId::new(self.req(i, f)?)
            .map_err(|_| self.error(i, Some(f), "invalid local occurrence identity"))
    }
    fn interface_kind(&self, i: usize) -> Result<InterfaceKind> {
        InterfaceKind::parse(self.req(i, "kind")?)
            .ok_or_else(|| self.error(i, Some("kind"), "expected usb, rs485, ethernet or gpio"))
    }
    fn interface_ref(&self, i: usize, field: &str) -> Result<InterfaceRef> {
        InterfaceRef::parse(self.req(i, field)?).ok_or_else(|| {
            self.error(
                i,
                Some(field),
                "expected a Component interface such as motor.bus or arm/shoulder.bus",
            )
        })
    }
    fn number(&self, i: usize, f: &str, default: Option<f64>) -> Result<f64> {
        let Some(s) = self.attr(i, f) else {
            return default.ok_or_else(|| self.error(i, Some(f), "required quantity is missing"));
        };
        s.parse::<f64>()
            .ok()
            .filter(|n| n.is_finite())
            .ok_or_else(|| self.error(i, Some(f), "expected a finite canonical SI quantity"))
    }
    fn driver_configuration(&self, i: usize) -> Result<DriverConfiguration> {
        let type_id = self.req(i, "type")?;
        if type_id.len() > 192 || type_id.chars().any(char::is_control) {
            return Err(self.error(
                i,
                Some("type"),
                "configuration exceeds the qualified type bounds",
            ));
        }
        let mut names = BTreeSet::new();
        let mut values = Vec::new();
        for node in self.children(i) {
            if self.0.elements()[node].name() != "value" {
                continue;
            }
            if values.len() == MAX_DRIVER_CONFIGURATION_FIELDS {
                return Err(self.error(
                    node,
                    None,
                    "configuration exceeds the qualified field limit",
                ));
            }
            let name = self.req(node, "name")?;
            if !names.insert(name) || name.len() > 64 || name.chars().any(char::is_control) {
                return Err(self.error(
                    node,
                    Some("name"),
                    "invalid or duplicate configuration field",
                ));
            }
            values.push(ConfigurationValue {
                name: name.into(),
                value: self.number(node, "si", None)?,
                unit: self.req(node, "unit")?.into(),
            });
        }
        Ok(DriverConfiguration {
            type_id: type_id.into(),
            values,
        })
    }
    fn positive(&self, i: usize, f: &str, default: Option<f64>) -> Result<f64> {
        let v = self.number(i, f, default)?;
        if v > 0. {
            Ok(v)
        } else {
            Err(self.error(i, Some(f), "quantity must be positive"))
        }
    }
    fn nonnegative(&self, i: usize, f: &str, default: f64) -> Result<f64> {
        let v = self.number(i, f, Some(default))?;
        if v >= 0. {
            Ok(v)
        } else {
            Err(self.error(i, Some(f), "quantity must be nonnegative"))
        }
    }
    fn measurement<const N: usize>(
        &self,
        owner: usize,
        period: u64,
        freshness: u64,
    ) -> Result<MeasurementModel<N>> {
        let Some(node) = self.named(owner, "measurement") else {
            return Ok(MeasurementModel::default());
        };
        let model = MeasurementModel {
            bias: self.array(node, "bias", Some([0.; N]))?,
            noise: self.array(node, "noise", Some([0.; N]))?,
            range: self
                .attr(node, "range")
                .map(|_| self.array(node, "range", None))
                .transpose()?,
            delay_ns: self.integer(node, "delay_ns", Some(0), false)?,
        };
        if model.bias.iter().any(|v| v.abs() > 1e9) {
            return Err(self.error(node, Some("bias"), "bias magnitude must be at most 1e9 SI"));
        }
        if model.noise.iter().any(|v| !(0.0..=1e9).contains(v)) {
            return Err(self.error(
                node,
                Some("noise"),
                "noise half-width must lie in 0..1e9 SI",
            ));
        }
        if model
            .range
            .is_some_and(|r| r.iter().any(|v| *v <= 0. || *v > 1e9))
        {
            return Err(self.error(
                node,
                Some("range"),
                "saturation range must be positive and at most 1e9 SI",
            ));
        }
        if model.delay_ns >= freshness || model.delay_ns / period >= 32 {
            return Err(self.error(
                node,
                Some("delay_ns"),
                "delivery delay must be below freshness and keep at most 32 pending samples",
            ));
        }
        Ok(model)
    }
    fn integer(&self, i: usize, f: &str, default: Option<u64>, positive: bool) -> Result<u64> {
        let v = match self.attr(i, f) {
            Some(s) => s
                .parse::<u64>()
                .map_err(|_| self.error(i, Some(f), "expected an exact unsigned integer"))?,
            None => default.ok_or_else(|| self.error(i, Some(f), "required integer is missing"))?,
        };
        if positive && v == 0 {
            return Err(self.error(i, Some(f), "integer must be positive"));
        }
        Ok(v)
    }
    fn boolean(&self, i: usize, f: &str, default: bool) -> Result<bool> {
        match self.attr(i, f) {
            None => Ok(default),
            Some("true") => Ok(true),
            Some("false") => Ok(false),
            _ => Err(self.error(i, Some(f), "expected true or false")),
        }
    }
    fn step_ns(&self, i: usize, default: Option<u64>) -> Result<u64> {
        let step = self.integer(i, "step_ns", default, true)?;
        if !Environment::STEP_NS_RANGE.contains(&step) {
            return Err(self.error(
                i,
                Some("step_ns"),
                "physics step must lie in 100000..100000000 ns (0.1 to 100 ms)",
            ));
        }
        Ok(step)
    }
    fn array<const N: usize>(
        &self,
        i: usize,
        f: &str,
        default: Option<[f64; N]>,
    ) -> Result<[f64; N]> {
        let Some(s) = self.attr(i, f) else {
            return default.ok_or_else(|| self.error(i, Some(f), "required vector is missing"));
        };
        let parts = s
            .split_whitespace()
            .map(f64::from_str)
            .collect::<core::result::Result<Vec<_>, _>>()
            .map_err(|_| self.error(i, Some(f), "invalid vector"))?;
        if parts.len() != N || parts.iter().any(|n| !n.is_finite()) {
            return Err(self.error(
                i,
                Some(f),
                "vector has incorrect dimension or nonfinite values",
            ));
        }
        Ok(core::array::from_fn(|k| parts[k]))
    }
    fn pose(&self, i: usize, position: &str, rotation: &str) -> Result<Pose> {
        Ok(Pose {
            position: self.array(i, position, Some([0.; 3]))?,
            rotation: self.rotation(i, rotation)?,
        })
    }
    fn rotation(&self, i: usize, rotation: &str) -> Result<[f64; 4]> {
        let mut q = self.array(i, rotation, Some([0., 0., 0., 1.]))?;
        let norm = q.iter().map(|v| v * v).sum::<f64>();
        if !norm.is_finite() || (norm - 1.).abs() > 1e-9 {
            return Err(self.error(i, Some(rotation), "expected unit quaternion x y z w"));
        }
        let norm = libm::sqrt(norm);
        for v in &mut q {
            *v /= norm;
        }
        if q[3] < 0. || (q[3] == 0. && q[..3].iter().find(|v| **v != 0.).is_some_and(|v| *v < 0.)) {
            for v in &mut q {
                *v = -*v;
            }
        }
        Ok(q)
    }
    fn mount_placement(&self, i: usize) -> Result<MountPlacement> {
        if !["cad_base", "cad_side", "cad_anchor", "normal_offset"]
            .iter()
            .any(|field| self.attr(i, field).is_some())
        {
            return self
                .pose(i, "position", "rotation")
                .map(MountPlacement::Local);
        }
        if self.attr(i, "position").is_some() {
            return Err(self.error(
                i,
                Some("position"),
                "A CAD-linked Mount derives its position from the stock face and anchor",
            ));
        }
        let base = self.id(i, "cad_base")?;
        let side = crate::model::Axis::parse(self.req(i, "cad_side")?).ok_or_else(|| {
            self.error(
                i,
                Some("cad_side"),
                "Choose a signed CAD Box side such as +Z",
            )
        })?;
        let anchor_m = self.array::<2>(i, "cad_anchor", None)?;
        if anchor_m
            .iter()
            .any(|coordinate| coordinate.abs() > MountPlacement::MAX_STOCK_ANCHOR_M)
        {
            return Err(self.error(
                i,
                Some("cad_anchor"),
                "Stock anchor coordinates must be within ±1000 m",
            ));
        }
        Ok(MountPlacement::StockFace {
            base,
            side,
            anchor_m,
            offset_m: self.number(i, "normal_offset", Some(0.))?,
            rotation: self.rotation(i, "rotation")?,
        })
    }
    fn children(&self, i: usize) -> Vec<usize> {
        self.0
            .elements()
            .iter()
            .enumerate()
            .filter_map(|(n, e)| (e.parent() == Some(i)).then_some(n))
            .collect()
    }
    fn named(&self, i: usize, name: &str) -> Option<usize> {
        self.children(i)
            .into_iter()
            .find(|n| self.0.elements()[*n].name() == name)
    }
    fn solid_endpoint(&self, i: usize, f: &str) -> Result<Endpoint> {
        let s = self.req(i, f)?;
        Endpoint::parse(s)
            .filter(|endpoint| !matches!(endpoint, Endpoint::Mount { .. }))
            .ok_or_else(|| {
                self.error(
                    i,
                    Some(f),
                    "endpoint must name a Solid, such as solid:base or motor.solid:shaft",
                )
            })
    }
    fn anchor(&self, i: usize) -> Result<Anchor> {
        let endpoint = if self.req(i, "endpoint")? == "primary" {
            AnchorTarget::Primary
        } else {
            AnchorTarget::Body(self.solid_endpoint(i, "endpoint")?)
        };
        Ok(Anchor {
            endpoint,
            pose: self.pose(i, "position", "rotation")?,
        })
    }
    fn storage_target(&self, i: usize, f: &str) -> Result<ResourceTarget> {
        let s = self.req(i, f)?;
        if s == "self.physical_power" {
            return Err(self.error(
                i,
                Some(f),
                "A System uses its sole modeled Battery automatically",
            ));
        }
        if s == "self.driver" {
            return Err(self.error(i, Some(f), super::SYSTEM_EXECUTION_ASSIGNMENT));
        }
        let (object, member) = s.split_once('.').ok_or_else(|| {
            self.error(
                i,
                Some(f),
                "resource target must name a local origin or Component boundary",
            )
        })?;
        if ["execution", "storage", "output", "power"].contains(&member)
            && self.0.elements().iter().any(|e| {
                ["battery", "computing", "charge_port"].contains(&e.name())
                    && e.attribute("id").is_some_and(|a| a.value() == object)
            })
        {
            if member == "execution" {
                return Err(self.error(i, Some(f), super::EXECUTION_ALIAS));
            }
            if matches!(member, "output" | "power") {
                return Err(self.error(
                    i,
                    Some(f),
                    "System power automatically supplies local capabilities",
                ));
            }
            return Ok(ResourceTarget::Local {
                object: ObjectId::new(object)
                    .map_err(|_| self.error(i, Some(f), "invalid resource origin"))?,
                member: member.to_string(),
            });
        }
        Ok(ResourceTarget::Child {
            child: RelativeOccurrencePath::parse(object).ok_or_else(|| {
                self.error(i, Some(f), "invalid Component resource occurrence path")
            })?,
            member: ObjectId::new(member).map_err(|_| {
                self.error(
                    i,
                    Some(f),
                    "private descendant resource traversal is forbidden",
                )
            })?,
        })
    }
    fn physical_properties(&self, i: usize) -> Result<PhysicalMaterial> {
        let default = PhysicalMaterial::default();
        let friction = self.nonnegative(i, "friction", default.friction)?;
        let restitution = self.nonnegative(i, "restitution", default.restitution)?;
        if friction > 4. {
            return Err(self.error(i, Some("friction"), "qualified friction range is 0..4"));
        }
        if restitution > 1. {
            return Err(self.error(i, Some("restitution"), "restitution must lie in 0..1"));
        }
        Ok(PhysicalMaterial {
            density: self.positive(i, "density", Some(default.density))?,
            friction,
            restitution,
        })
    }
    fn physical_material(&self, i: usize) -> Result<MaterialDefinition> {
        let id = self.id(i, "id")?;
        if id.as_str() == "default" {
            return Err(self.error(
                i,
                Some("id"),
                "default is reserved for the built-in material",
            ));
        }
        let bounded_text = |field, value: &'a str| {
            if value.len() > 256 || value.chars().any(char::is_control) {
                Err(self.error(
                    i,
                    Some(field),
                    "material text exceeds 256 bytes or contains a control character",
                ))
            } else {
                Ok(value.trim().to_string())
            }
        };
        let appearance_color = self
            .attr(i, "appearance_color")
            .map(|_| self.array(i, "appearance_color", None))
            .transpose()?;
        if appearance_color
            .is_some_and(|color: [f64; 3]| color.iter().any(|value| !(0.0..=1.0).contains(value)))
        {
            return Err(self.error(
                i,
                Some("appearance_color"),
                "RGB values must be within 0..1",
            ));
        }
        Ok(MaterialDefinition {
            id,
            name: bounded_text("name", self.req(i, "name")?)?,
            properties: self.physical_properties(i)?,
            appearance_color,
            preset: self
                .attr(i, "preset")
                .map(|_| self.id(i, "preset"))
                .transpose()?,
            provenance: self
                .attr(i, "provenance")
                .map(|value| bounded_text("provenance", value))
                .transpose()?,
        })
    }
    fn material_ref(
        &self,
        i: usize,
        materials: &BTreeMap<ObjectId, MaterialDefinition>,
    ) -> Result<MaterialRef> {
        if self.attr(i, "physical_material").is_none() {
            return Ok(MaterialRef::Default);
        }
        let id = self.id(i, "physical_material")?;
        if materials.contains_key(&id) {
            Ok(MaterialRef::Local(id))
        } else {
            Err(self.error(
                i,
                Some("physical_material"),
                &alloc::format!("unknown physical material {id} in this definition"),
            ))
        }
    }
    fn solid_geometry(
        &self,
        i: usize,
        sketches: &[ComponentSketch],
        component_values: &BTreeMap<String, f64>,
    ) -> Result<Geometry> {
        let authored_cad = self
            .children(i)
            .into_iter()
            .filter(|child| self.0.elements()[*child].name() == "cad")
            .collect::<Vec<_>>();
        let geometry = match self.req(i, "geometry")? {
            "box" => {
                let size = self.array::<3>(i, "size", None)?;
                if size.iter().any(|s| *s <= 0.) {
                    return Err(self.error(i, Some("size"), "dimensions must be positive"));
                }
                Geometry::Box(size)
            }
            "sphere" => Geometry::Sphere(self.positive(i, "radius", None)?),
            "cylinder" => Geometry::Cylinder {
                radius: self.positive(i, "radius", None)?,
                length: self.positive(i, "length", None)?,
            },
            "capsule" => Geometry::Capsule {
                radius: self.positive(i, "radius", None)?,
                length: self.positive(i, "length", None)?,
            },
            "cad" => {
                let [cad] = authored_cad.as_slice() else {
                    return Err(self.error(
                        i,
                        Some("geometry"),
                        "CAD geometry requires exactly one cad element",
                    ));
                };
                Geometry::Cad(Box::new(self.cad(*cad, sketches, component_values)?))
            }
            name @ ("glb" | "step") => {
                let asset = self.req(i, "asset")?;
                let format = crate::model::GeometryFormat::from_path(std::path::Path::new(asset))
                    .filter(|format| format.name() == name)
                    .ok_or_else(|| {
                        self.error(
                            i,
                            Some("asset"),
                            "file extension must match the declared geometry format",
                        )
                    })?;
                let defaults = format.settings();
                Geometry::Imported {
                    asset: asset.to_string(),
                    scale: self.positive(i, "scale", Some(defaults.unit_scale))?,
                    up: crate::model::Axis::parse(
                        self.attr(i, "up").unwrap_or(defaults.source_up.name()),
                    )
                    .ok_or_else(|| self.error(i, Some("up"), "invalid source axis"))?,
                    forward: crate::model::Axis::parse(
                        self.attr(i, "forward")
                            .unwrap_or(defaults.source_forward.name()),
                    )
                    .ok_or_else(|| self.error(i, Some("forward"), "invalid source axis"))?,
                }
            }
            _ => return Err(self.error(i, Some("geometry"), "unsupported geometry")),
        };
        if !authored_cad.is_empty() && !matches!(geometry, Geometry::Cad(_)) {
            return Err(self.error(i, Some("geometry"), "CAD features require geometry=cad"));
        }
        if let Geometry::Imported {
            scale, up, forward, ..
        } = geometry
        {
            crate::model::GltfSettings {
                unit_scale: scale,
                source_up: up,
                source_forward: forward,
            }
            .basis()
            .map_err(|e| self.error(i, None, e))?;
        }
        if let Geometry::Capsule { radius, length } = geometry
            && length < 2. * radius
        {
            return Err(self.error(
                i,
                Some("length"),
                "capsule total length must cover its two hemispheres",
            ));
        }
        Ok(geometry)
    }
    fn solid(
        &self,
        i: usize,
        materials: &BTreeMap<ObjectId, MaterialDefinition>,
        sketches: &[ComponentSketch],
        component_values: &BTreeMap<String, f64>,
    ) -> Result<Solid> {
        let geometry = self.solid_geometry(i, sketches, component_values)?;
        let color = self
            .attr(i, "color")
            .map(|_| self.array(i, "color", None))
            .transpose()?;
        if color
            .is_some_and(|color: [f64; 4]| color.iter().any(|value| !(0.0..=1.0).contains(value)))
        {
            return Err(self.error(i, Some("color"), "RGBA values must be within 0..1"));
        }
        let import_color = if self.attr(i, "color_override").is_some() {
            if !matches!(geometry, Geometry::Imported { .. }) {
                return Err(self.error(
                    i,
                    Some("color_override"),
                    "Color override is only available for imported geometry",
                ));
            }
            let value = self.array(i, "color_override", None)?;
            if value.iter().any(|v| !(0.0..=1.0).contains(v)) {
                return Err(self.error(
                    i,
                    Some("color_override"),
                    "RGB values must be within 0..1",
                ));
            }
            Some(value)
        } else {
            None
        };
        let default_collider = if matches!(geometry, Geometry::Cad(_)) {
            "convex"
        } else {
            "exact"
        };
        let collider = match self.attr(i, "collider").unwrap_or(default_collider) {
            "exact" => Collider::Exact,
            "convex" => Collider::Convex,
            "compound" => Collider::Compound,
            "cylinders" => Collider::Cylinders,
            "static_mesh" => Collider::StaticMesh,
            _ => return Err(self.error(i, Some("collider"), "unsupported collider qualification")),
        };
        if matches!(geometry, Geometry::Cad(_)) && collider != Collider::Convex {
            return Err(self.error(
                i,
                Some("collider"),
                "Authored CAD currently uses convex collision",
            ));
        }
        let mut regions: Vec<PhysicalRegion> = Vec::new();
        let mut names = BTreeSet::new();
        for child in self.children(i) {
            let proxy = match self.0.elements()[child].name() {
                "material_region" => false,
                "collision_cylinder" => true,
                _ => continue,
            };
            if !matches!(geometry, Geometry::Imported { .. })
                || if proxy {
                    collider != Collider::Cylinders
                } else {
                    !matches!(collider, Collider::Compound | Collider::StaticMesh)
                }
            {
                return Err(self.error(
                    child,
                    None,
                    "GLB material regions require Compound or Fixed triangle mesh collision. Collision cylinders require collider=cylinders on an imported Solid.",
                ));
            }
            let name_field = if proxy { "region" } else { "material" };
            let material = self.req(child, name_field)?;
            if material.trim().is_empty()
                || material.len() > 128
                || !names.insert(material)
                || regions.len() >= 64
            {
                return Err(self.error(
                    child,
                    Some(name_field),
                    "use at most 64 unique region names, each 1 to 128 bytes",
                ));
            }
            let cylinder = if proxy {
                let min_z = self.number(child, "min_z", None)?;
                let max_z = self.number(child, "max_z", None)?;
                if max_z <= min_z
                    || !(max_z - min_z).is_finite()
                    || regions.iter().any(|region| {
                        region
                            .cylinder
                            .is_some_and(|other| min_z < other.max_z && max_z > other.min_z)
                    })
                {
                    return Err(self.error(child, Some("max_z"),
                        "Collision cylinders require an ordered Z interval with no interior overlap"));
                }
                Some(CollisionCylinder {
                    radius: self.positive(child, "radius", None)?,
                    min_z,
                    max_z,
                })
            } else {
                None
            };
            if !proxy {
                self.req(child, "physical_material")?;
            }
            regions.push(PhysicalRegion {
                material: material.to_string(),
                physical: self.material_ref(child, materials)?,
                cylinder,
            });
        }
        let mass = if self.attr(i, "mass").is_some() {
            let properties = MassProperties::Manual {
                mass: self.positive(i, "mass", None)?,
                center: self.array(i, "center", Some([0.; 3]))?,
                inertia: self.array::<6>(i, "inertia", None)?,
            };
            if !properties.is_valid() {
                return Err(self.error(
                    i,
                    Some("inertia"),
                    "inertia must be positive definite and satisfy physical triangle inequalities",
                ));
            }
            properties
        } else {
            MassProperties::Derived
        };
        let manual_mass_review = self.boolean(i, "manual_mass_review", false)?;
        if manual_mass_review && mass == MassProperties::Derived {
            return Err(self.error(
                i,
                Some("manual_mass_review"),
                "Only manual mass properties can require review",
            ));
        }
        if collider == Collider::StaticMesh
            && (!matches!(geometry, Geometry::Imported { .. })
                || !matches!(mass, MassProperties::Manual { .. }))
        {
            return Err(self.error(
                i,
                Some("collider"),
                "Fixed triangle mesh requires imported GLB geometry and manual mass properties",
            ));
        }
        if collider == Collider::Cylinders
            && (regions.is_empty() || !matches!(mass, MassProperties::Manual { .. }))
        {
            return Err(self.error(
                i,
                Some("collider"),
                "Collision cylinders require one or more regions and manual mass properties",
            ));
        }
        Ok(Solid {
            id: self.id(i, "id")?,
            pose: self.pose(i, "position", "rotation")?,
            geometry,
            visual: VisualMaterial {
                color,
                import_color,
            },
            physical: self.material_ref(i, materials)?,
            regions,
            collider,
            mass,
            manual_mass_review,
            linear_damping: self.nonnegative(i, "linear_damping", 0.)?,
            angular_damping: self.nonnegative(i, "angular_damping", 0.)?,
            rolling_resistance_m: self.nonnegative(i, "rolling_resistance_m", 0.)?,
        })
    }
    fn cad(
        &self,
        i: usize,
        sketches: &[ComponentSketch],
        component_values: &BTreeMap<String, f64>,
    ) -> Result<CadGeometry> {
        let children = self.children(i);
        let parameter_count = children
            .iter()
            .take_while(|&&index| self.0.elements()[index].name() == "parameter")
            .count();
        let (parameters, issues) = self.cad_parameters(
            children[..parameter_count].iter().copied(),
            component_values,
            CadGeometry::MAX_PARAMETERS,
        );
        if let Some(issue) = issues.into_iter().next() {
            return Err(issue);
        }
        let mut values = component_values.clone();
        values.extend(
            parameters
                .iter()
                .map(|p| (p.name.clone(), p.value.metres())),
        );
        let mut ids = BTreeSet::new();
        let mut children = children[parameter_count..].iter().copied();
        let Some(base) = children.next() else {
            return Err(self.error(
                i,
                None,
                "CAD requires a box, cylinder, STEP, extrusion or revolution base",
            ));
        };
        let id = self.id(base, "id")?;
        if self.attr(base, "suppressed").is_some() {
            return Err(self.error(
                base,
                Some("suppressed"),
                &format!("CAD base '{id}' cannot be suppressed"),
            ));
        }
        if !ids.insert(id.clone()) {
            return Err(self.error(
                base,
                Some("id"),
                "CAD feature IDs must be unique within the Solid",
            ));
        }
        let base = match self.0.elements()[base].name() {
            "box" => {
                let size = self.array(base, "size", None)?;
                if size.iter().any(|value| !(1e-6..=1e3).contains(value)) {
                    return Err(self.error(
                        base,
                        Some("size"),
                        "Box dimensions must be between 0.000001 and 1000 metres",
                    ));
                }
                CadBase::Box { id, size }
            }
            "cylinder" => {
                let dimension = |name, max| {
                    let value = self.number(base, name, None)?;
                    if !(1e-6..=max).contains(&value) {
                        return Err(self.error(
                            base,
                            Some(name),
                            &format!("Cylinder {name} must be between 0.000001 and {max} metres"),
                        ));
                    }
                    Ok(value)
                };
                CadBase::Cylinder {
                    id,
                    radius: dimension("radius", 500.)?,
                    length: dimension("length", 1000.)?,
                }
            }
            "step" => {
                use crate::model::GeometryFormat;
                let asset = self.req(base, "asset")?;
                if GeometryFormat::from_path(std::path::Path::new(asset))
                    != Some(GeometryFormat::Step)
                {
                    return Err(self.error(
                        base,
                        Some("asset"),
                        "CAD base must reference a .step or .stp file",
                    ));
                }
                CadBase::Step {
                    id,
                    asset: asset.to_string(),
                }
            }
            "extrude" | "revolve" if self.attr(base, "mode").is_none() => CadBase::Sweep {
                id,
                sweep: self.cad_sweep(base, sketches, &values)?,
            },
            _ => {
                return Err(self.error(
                    base,
                    None,
                    "After parameters, use a box, cylinder, STEP, extrusion or revolution without a mode as the base",
                ));
            }
        };
        let mut features = Vec::new();
        for child in children {
            if features.len() >= CadGeometry::MAX_FEATURES {
                return Err(self.error(
                    child,
                    None,
                    "A CAD Solid can have at most 64 features after its base",
                ));
            }
            let id = self.id(child, "id")?;
            if !ids.insert(id.clone()) {
                return Err(self.error(
                    child,
                    Some("id"),
                    "CAD feature IDs must be unique within the Solid",
                ));
            }
            let suppressed = self.boolean(child, "suppressed", false).map_err(|_| {
                self.error(
                    child,
                    Some("suppressed"),
                    &format!("CAD feature '{id}' suppression expects true or false"),
                )
            })?;
            let operation = match self.0.elements()[child].name() {
                "hole" => {
                    let side = crate::model::Axis::parse(self.attr(child, "side").unwrap_or("+Z"))
                        .ok_or_else(|| {
                            self.error(child, Some("side"), "Select a signed local side such as +Z")
                        })?;
                    CadOperation::Hole {
                        center: self.cad_hole_center(child, sketches, side)?,
                        diameter: self.cad_dimension(child, "diameter", None, true, &values)?,
                        side,
                        depth: if self.req(child, "depth")? == "through" {
                            CadHoleDepth::Through
                        } else {
                            CadHoleDepth::Blind(
                                self.cad_dimension(child, "depth", None, true, &values)?,
                            )
                        },
                    }
                }
                treatment @ ("chamfer" | "fillet") => CadOperation::EdgeTreatment {
                    base: self.cad_base_reference(child, &base)?,
                    edges: self.cad_edges(child)?,
                    treatment: if treatment == "chamfer" {
                        CadEdgeTreatment::Chamfer(
                            self.cad_dimension(child, "distance", None, true, &values)?,
                        )
                    } else {
                        CadEdgeTreatment::Fillet(
                            self.cad_dimension(child, "radius", None, true, &values)?,
                        )
                    },
                },
                "extrude" | "revolve" => CadOperation::Sweep {
                    sweep: self.cad_sweep(child, sketches, &values)?,
                    mode: match self.attr(child, "mode") {
                        Some("add") => CadBooleanMode::Add,
                        Some("cut") => CadBooleanMode::Cut,
                        Some("intersect") => CadBooleanMode::Intersect,
                        _ => {
                            return Err(self.error(
                                child,
                                Some("mode"),
                                "Extrusions and revolutions after the base require mode add, cut or intersect",
                            ));
                        }
                    },
                },
                "shell" => CadOperation::Shell {
                    base: self.cad_base_reference(child, &base)?,
                    openings: self.cad_openings(child)?,
                    thickness: self.cad_dimension(child, "thickness", None, true, &values)?,
                },
                "mirror" | "linear_pattern" | "circular_pattern" => {
                    self.cad_repetition(child, &id, suppressed, &features, &values)?
                }
                _ => {
                    return Err(self.error(
                        child,
                        None,
                        "Expected an ordered CAD feature after the base",
                    ));
                }
            };
            features.push(CadFeature {
                id,
                suppressed,
                operation,
            });
        }
        Ok(CadGeometry {
            parameters,
            base,
            features,
        })
    }

    fn cad_dimension(
        &self,
        i: usize,
        field: &str,
        default: Option<&str>,
        positive: bool,
        parameters: &BTreeMap<String, f64>,
    ) -> Result<CadLength> {
        let expression = self
            .attr(i, field)
            .or(default)
            .ok_or_else(|| self.error(i, Some(field), "Required dimension is missing"))?;
        let metres = crate::quantity::parse_length(expression, parameters)
            .map_err(|error| self.error(i, Some(field), &error))?;
        let minimum = if positive { 1e-6 } else { -1e3 };
        if !(minimum..=1e3).contains(&metres) {
            return Err(self.error(i, Some(field), "Dimension is outside the supported range"));
        }
        Ok(CadLength {
            expression: expression.to_string(),
            metres,
        })
    }

    fn cad_parameters(
        &self,
        indices: impl IntoIterator<Item = usize>,
        inherited: &BTreeMap<String, f64>,
        max: usize,
    ) -> (Vec<CadParameter>, Vec<Issue>) {
        let mut names = BTreeSet::new();
        let mut records = Vec::new();
        let mut issues = Vec::new();
        for index in indices {
            let record = (|| {
                let name = self.req(index, "name")?;
                if inherited.contains_key(name) {
                    return Err(self.error(
                        index,
                        Some("name"),
                        "A Solid parameter cannot shadow a Component CAD parameter",
                    ));
                }
                if names.len() >= max || !cad_parameter_name(name) || !names.insert(name) {
                    return Err(self.error(index, Some("name"), &format!("Use up to {max} unique local parameter names with letters, digits and underscores")));
                }
                Ok((index, name, self.req(index, "value")?))
            })();
            collect(record, &mut records, &mut issues);
        }
        let mut resolver = super::cad_parameters::Resolver::new(
            records
                .iter()
                .map(|&(_, name, expression)| (name, expression)),
            inherited,
        );
        let mut parameters = Vec::new();
        for (index, name, _) in records {
            let parameter = resolver
                .resolve(name)
                .map(|value| CadParameter {
                    name: name.to_owned(),
                    value,
                })
                .map_err(|error| self.error(index, Some("value"), &error));
            collect(parameter, &mut parameters, &mut issues);
        }
        (parameters, issues)
    }

    fn component_sketches(
        &self,
        records: &[usize],
        values: &BTreeMap<String, f64>,
        issues: &mut Vec<Issue>,
    ) -> Vec<ComponentSketch> {
        let mut sketch_indices = Vec::new();
        let mut solid_inputs = BTreeMap::new();
        for &index in records {
            match self.0.elements()[index].name() {
                "sketch" => sketch_indices.push(index),
                "solid" if let Some(id) = self.attr(index, "id") => {
                    solid_inputs.entry(id).or_insert_with(|| {
                        self.named(index, "cad")
                            .into_iter()
                            .flat_map(|cad| self.children(cad))
                            .flat_map(|feature| {
                                let axis_sketch = self
                                    .attr(feature, "axis")
                                    .and_then(super::CadRevolutionLine::source_parts)
                                    .and_then(|(sketch, _)| sketch);
                                [self.attr(feature, "sketch"), axis_sketch]
                                    .into_iter()
                                    .flatten()
                            })
                            .collect::<BTreeSet<_>>()
                    });
                }
                _ => {}
            }
        }
        let max = ComponentSketch::MAX_PER_COMPONENT;
        if let Some(&first_extra) = sketch_indices.get(max) {
            issues.push(self.error(
                first_extra,
                None,
                &format!("A Component can have up to {max} Sketches"),
            ));
            sketch_indices.truncate(max);
        }
        let mut index_by_id = BTreeMap::new();
        for &index in &sketch_indices {
            if let Some(id) = self.attr(index, "id") {
                index_by_id.entry(id).or_insert(index);
            }
        }
        let mut pending = sketch_indices
            .into_iter()
            .map(|index| {
                let inputs = self
                    .children(index)
                    .into_iter()
                    .filter(|&profile| self.0.elements()[profile].name() == "profile")
                    .filter_map(|profile| self.attr(profile, "section_solid"))
                    .filter_map(|solid| solid_inputs.get(solid))
                    .flatten()
                    .filter_map(|sketch| index_by_id.get(sketch).copied())
                    .collect::<BTreeSet<_>>();
                (index, inputs)
            })
            .collect::<BTreeMap<_, _>>();
        // Resolve inputs before their consumers while retaining the authored order in the Browser.
        let mut resolved = Vec::new();
        let mut order = Vec::new();
        while !pending.is_empty() {
            let ready = pending
                .iter()
                .filter(|(_, inputs)| inputs.iter().all(|index| !pending.contains_key(index)))
                .map(|(&index, _)| index)
                .collect::<Vec<_>>();
            if ready.is_empty() {
                break;
            }
            for index in ready {
                pending.remove(&index);
                match self.component_sketch(index, values, &resolved) {
                    Ok(sketch) => {
                        order.push(index);
                        resolved.push(sketch);
                    }
                    Err(issue) => issues.push(issue),
                }
            }
        }
        // Sketches in a cycle can open with their saved outlines for repair.
        let mut sketches = pending
            .into_keys()
            .filter_map(
                |index| match self.component_sketch(index, values, &resolved) {
                    Ok(sketch) => Some((index, sketch)),
                    Err(issue) => {
                        issues.push(issue);
                        None
                    }
                },
            )
            .collect::<Vec<_>>();
        sketches.extend(order.into_iter().zip(resolved));
        sketches.sort_by_key(|(index, _)| *index);
        sketches.into_iter().map(|(_, sketch)| sketch).collect()
    }

    fn component_sketch(
        &self,
        i: usize,
        values: &BTreeMap<String, f64>,
        inputs: &[ComponentSketch],
    ) -> Result<ComponentSketch> {
        let plane = self.cad_sketch_plane(i)?;
        let offset = self.cad_dimension(i, "offset", Some("0"), false, values)?;
        let section_plane = super::sketch_section::offset_frame(plane.frame(), offset.metres());
        let mut ids = BTreeSet::new();
        let mut profiles = Vec::new();
        let mut construction_lines = Vec::new();
        let mut open_paths = Vec::new();
        let mut points = Vec::new();
        let mut point_symmetries = Vec::new();
        let mut relations = Vec::new();
        let mut line_constraints = Vec::new();
        let mut offsets = Vec::new();
        let mut tangent_arcs = Vec::new();
        for child in self.children(i) {
            let name = self.0.elements()[child].name();
            let (count, maximum, entity, duplicate) = match name {
                "point_symmetry" => {
                    if point_symmetries.len() == ComponentSketch::MAX_POINT_SYMMETRIES {
                        return Err(self.error(child, None, "Too many point symmetries"));
                    }
                    let axis = match (
                        self.attr(child, "axis"),
                        self.attr(child, "line"),
                        self.attr(child, "edge"),
                    ) {
                        (Some(axis), None, None) => {
                            SketchSymmetryAxis::parse(axis).ok_or_else(|| {
                                self.error(child, Some("axis"), "Use the x or y axis")
                            })?
                        }
                        (None, Some(_), _) => SketchSymmetryAxis::Segment(SketchSegmentRef {
                            owner: self.id(child, "line")?,
                            edge: (self.integer(child, "edge", Some(1), true)? - 1) as usize,
                        }),
                        _ => {
                            return Err(self.error(
                                child,
                                None,
                                "Choose one origin axis or mirror line",
                            ));
                        }
                    };
                    point_symmetries.push(SketchPointSymmetry {
                        first: self.id(child, "first")?,
                        second: self.id(child, "second")?,
                        axis,
                    });
                    continue;
                }
                "equal_diameters" => {
                    relations.push(child);
                    continue;
                }
                "offset" => {
                    if offsets.len() == ComponentSketch::MAX_OFFSETS {
                        return Err(self.error(child, None, "Too many Sketch offsets"));
                    }
                    let ordinal = |field| {
                        self.attr(child, field)
                            .map(|_| {
                                self.integer(child, field, None, true)
                                    .map(|i| (i - 1) as usize)
                            })
                            .transpose()
                    };
                    let reference = |owner, cutout| -> Result<SketchBoundaryRef> {
                        Ok(SketchBoundaryRef {
                            owner: self.id(child, owner)?,
                            cutout: ordinal(cutout)?,
                        })
                    };
                    offsets.push(SketchOffset {
                        source: reference("source", "source_cutout")?,
                        target: reference("target", "target_cutout")?,
                        edge: ordinal("source_edge")?,
                        distance: self.cad_dimension(child, "distance", None, false, values)?,
                    });
                    continue;
                }
                "line_constraint" => {
                    if line_constraints.len() == ComponentSketch::MAX_LINE_CONSTRAINTS {
                        return Err(self.error(
                            child,
                            None,
                            "A Sketch can have up to 64 line relationships",
                        ));
                    }
                    let relation =
                        SketchLineRelation::parse(self.req(child, "kind")?).ok_or_else(|| {
                            self.error(child, Some("kind"), "Use parallel, perpendicular or equal")
                        })?;
                    let segment = |owner, edge| -> Result<SketchSegmentRef> {
                        Ok(SketchSegmentRef {
                            owner: self.id(child, owner)?,
                            edge: (self.integer(child, edge, None, true)? - 1) as usize,
                        })
                    };
                    let reversed = self.boolean(child, "reversed", false)?;
                    if relation == SketchLineRelation::Equal && reversed {
                        return Err(self.error(
                            child,
                            Some("reversed"),
                            "Equal keeps the orientation of the second segment",
                        ));
                    }
                    line_constraints.push(SketchLineConstraint {
                        relation,
                        reference: segment("reference", "reference_edge")?,
                        driven: segment("driven", "driven_edge")?,
                        reversed,
                    });
                    continue;
                }
                "profile" => (
                    profiles.len(),
                    ComponentSketch::MAX_PROFILES,
                    "profiles",
                    "Profile IDs must be unique within a Sketch",
                ),
                "construction_line" => (
                    construction_lines.len(),
                    ComponentSketch::MAX_CONSTRUCTION_LINES,
                    "construction lines",
                    "Construction line IDs must be unique within a Sketch",
                ),
                "sketch_point" => (
                    points.len(),
                    ComponentSketch::MAX_POINTS,
                    "points",
                    "Point IDs must be unique within a Sketch",
                ),
                "open_path" | "tangent_arc" => (
                    open_paths.len(),
                    ComponentSketch::MAX_OPEN_PATHS,
                    "open paths",
                    "Open path IDs must be unique within a Sketch",
                ),
                _ => {
                    return Err(self.error(
                        child,
                        None,
                        "Use a named profile, open path, point or construction line in a Component Sketch",
                    ));
                }
            };
            if count >= maximum {
                return Err(self.error(
                    child,
                    None,
                    &format!("A Sketch can have up to {maximum} {entity}"),
                ));
            }
            let id = self.id(child, "id")?;
            if !ids.insert(id.clone()) {
                return Err(self.error(child, Some("id"), duplicate));
            }
            if name == "profile" {
                let (mut exterior, mut cutouts, source_paths) = self.cad_region(child, values)?;
                let section = if self.attr(child, "section_solid").is_some()
                    || self.attr(child, "section_face").is_some()
                {
                    if !source_paths.is_empty() {
                        return Err(self.error(
                            child,
                            Some("section_solid"),
                            "A linked outline defines its entire profile.",
                        ));
                    }
                    let face = self
                        .attr(child, "section_face")
                        .map(|name| {
                            super::SketchProjectedFace::parse(name).ok_or_else(|| {
                                self.error(
                                    child,
                                    Some("section_face"),
                                    "Choose a stock side or an extrusion end.",
                                )
                            })
                        })
                        .transpose()?;
                    let mut link = super::SketchSectionLink {
                        solid: self.id(child, "section_solid")?,
                        face,
                        problem: None,
                    };
                    match self.linked_section(&link, section_plane, values, inputs) {
                        Ok(section) => {
                            exterior = section.exterior;
                            cutouts = section.cutouts;
                        }
                        Err(error) => link.problem = Some(error),
                    }
                    Some(link)
                } else {
                    None
                };
                profiles.push(SketchProfile {
                    id,
                    exterior,
                    cutouts,
                    source_paths,
                    section,
                });
            } else if name == "open_path" {
                open_paths.push(self.sketch_path(child, id, values)?);
            } else if name == "tangent_arc" {
                let end = [
                    self.cad_dimension(child, "end_x", None, false, values)?,
                    self.cad_dimension(child, "end_y", None, false, values)?,
                ];
                tangent_arcs.push(SketchTangentArc {
                    source: self.id(child, "source")?,
                    target: id.clone(),
                    at_start: self.boolean(child, "at_start", false)?,
                });
                // The shared geometry pass resolves the arc's start and through point.
                open_paths.push(SketchPath {
                    id,
                    start: end.clone(),
                    segments: vec![SketchPathSegment {
                        through: Some(end.clone()),
                        end,
                    }],
                });
            } else if name == "sketch_point" {
                let midpoint = if self.attr(child, "midpoint").is_some() {
                    if self.attr(child, "x").is_some() || self.attr(child, "y").is_some() {
                        return Err(self.error(
                            child,
                            None,
                            "Choose coordinates or a midpoint for the point",
                        ));
                    }
                    Some(SketchSegmentRef {
                        owner: self.id(child, "midpoint")?,
                        edge: (self.integer(child, "edge", Some(1), true)? - 1) as usize,
                    })
                } else {
                    if self.attr(child, "edge").is_some() {
                        return Err(self.error(
                            child,
                            Some("edge"),
                            "An edge requires midpoint geometry",
                        ));
                    }
                    None
                };
                let position = if midpoint.is_some() {
                    std::array::from_fn(|_| {
                        CadLength::literal_metres(0.).expect("valid zero length")
                    })
                } else {
                    [
                        self.cad_dimension(child, "x", None, false, values)?,
                        self.cad_dimension(child, "y", None, false, values)?,
                    ]
                };
                points.push(SketchPoint {
                    id,
                    position,
                    midpoint,
                });
            } else {
                let line = SketchConstructionLine {
                    id,
                    start: [
                        self.cad_dimension(child, "x", None, false, values)?,
                        self.cad_dimension(child, "y", None, false, values)?,
                    ],
                    end: [
                        self.cad_dimension(child, "end_x", None, false, values)?,
                        self.cad_dimension(child, "end_y", None, false, values)?,
                    ],
                };
                let [start, end] = line.endpoints();
                if !SketchConstructionLine::has_valid_length(start, end) {
                    return Err(self.error(
                        child,
                        None,
                        "A construction line must be at least 1 µm long",
                    ));
                }
                construction_lines.push(line);
            }
        }
        let mut sketch = ComponentSketch {
            id: self.id(i, "id")?,
            label: self.attr(i, "label").unwrap_or_default().into(),
            plane,
            face_reference: self.sketch_face_reference(i, plane)?,
            offset,
            profiles,
            construction_lines,
            open_paths,
            points,
            point_symmetries,
            equal_diameters: Vec::new(),
            line_constraints,
            offsets,
            tangent_arcs,
        };
        if !sketch.line_constraints.is_empty() {
            sketch.evaluate_line_constraints().map_err(|message| {
                self.error(
                    i,
                    None,
                    &format!("Conflicting line relationship. {message}"),
                )
            })?;
        }
        let mut constrained = BTreeSet::new();
        for node in relations {
            let circle = |profile, cutout| -> Result<SketchCircle> {
                let cutout = if self.attr(node, cutout).is_some() {
                    Some((self.integer(node, cutout, None, true)? - 1) as usize)
                } else {
                    None
                };
                Ok(SketchCircle {
                    profile: self.id(node, profile)?,
                    cutout,
                })
            };
            let first = circle("first", "first_cutout")?;
            let second = circle("second", "second_cutout")?;
            for (field, member) in [("first", &first), ("second", &second)] {
                if sketch.circle_diameter(member).is_none() {
                    return Err(self.error(node, Some(field), "Select a circular Sketch boundary"));
                }
                if !constrained.insert(member.clone()) {
                    return Err(self.error(
                        node,
                        Some(field),
                        "A circle can belong to one Equal relationship",
                    ));
                }
            }
            let first_diameter = sketch.circle_diameter(&first).unwrap();
            let second_diameter = sketch.circle_diameter(&second).unwrap();
            let shared = first_diameter.expression() == second_diameter.expression()
                || (first_diameter.is_literal()
                    && second_diameter.is_literal()
                    && first_diameter.metres() == second_diameter.metres());
            if !shared {
                return Err(self.error(
                    node,
                    None,
                    "Conflicting Equal relationship: use the same diameter for both circles",
                ));
            }
            sketch
                .equal_diameters
                .push(SketchEqualDiameters([first, second]));
        }
        sketch
            .evaluate_derived_geometry()
            .map_err(|message| self.error(i, None, &message))?;
        Ok(sketch)
    }

    fn linked_section(
        &self,
        link: &super::SketchSectionLink,
        plane: Pose,
        values: &BTreeMap<String, f64>,
        inputs: &[ComponentSketch],
    ) -> std::result::Result<super::SolidSection, String> {
        let source = self
            .children(0)
            .into_iter()
            .find(|&index| {
                self.0.elements()[index].name() == "solid"
                    && self.attr(index, "id") == Some(link.solid.as_str())
            })
            .ok_or("The source Solid is missing.")?;
        let geometry = self
            .solid_geometry(source, inputs, values)
            .map_err(|error| error.diagnostic.message)?;
        let pose = self
            .pose(source, "position", "rotation")
            .map_err(|_| "The source Solid pose is invalid.")?;
        link.resolve(&geometry, pose, plane).map_err(str::to_owned)
    }

    fn sketch_path(
        &self,
        node: usize,
        id: ObjectId,
        values: &BTreeMap<String, f64>,
    ) -> Result<SketchPath> {
        let point = |node, [x, y]: [&str; 2]| -> Result<[CadLength; 2]> {
            Ok([
                self.cad_dimension(node, x, None, false, values)?,
                self.cad_dimension(node, y, None, false, values)?,
            ])
        };
        let children = self.children(node);
        if !(1..=SketchPath::MAX_SEGMENTS).contains(&children.len()) {
            return Err(self.error(node, None, "An open path requires 1 to 64 segments"));
        }
        let start = point(node, ["x", "y"])?;
        let mut previous = start.each_ref().map(CadLength::metres);
        let mut segments = Vec::with_capacity(children.len());
        for child in children {
            let end = point(child, ["end_x", "end_y"])?;
            let through = (self.attr(child, "through_x").is_some()
                || self.attr(child, "through_y").is_some())
            .then(|| point(child, ["through_x", "through_y"]))
            .transpose()?;
            let end_point = end.each_ref().map(CadLength::metres);
            let through_point = through
                .as_ref()
                .map(|point| point.each_ref().map(CadLength::metres));
            if !SketchPathSegment::valid_points(previous, through_point, end_point) {
                return Err(self.error(child, None, "Use distinct points and a non-collinear arc"));
            }
            segments.push(SketchPathSegment { end, through });
            previous = end_point;
        }
        Ok(SketchPath {
            id,
            start,
            segments,
        })
    }

    fn cad_region(
        &self,
        i: usize,
        values: &BTreeMap<String, f64>,
    ) -> Result<(CadProfile, Vec<CadProfile>, Vec<ObjectId>)> {
        let children = self.children(i);
        let (profile, cutouts, source_paths) = if let Some(paths) = self.attr(i, "paths") {
            let mut ids = paths.split_whitespace().map(|value| {
                ObjectId::new(value.to_owned())
                    .map_err(|error| self.error(i, Some("paths"), &error.to_string()))
            });
            let paths = ids
                .by_ref()
                .take(ComponentSketch::MAX_OPEN_PATHS + 1)
                .collect::<Result<Vec<_>>>()?;
            if !(1..=ComponentSketch::MAX_OPEN_PATHS).contains(&paths.len()) {
                return Err(self.error(i, Some("paths"), "Select between one and 64 paths."));
            }
            // The exterior is resolved once its path and offset dependencies are available.
            (CadProfile::Polygon(Vec::new()), children.as_slice(), paths)
        } else {
            let Some((&exterior, cutouts)) = children.split_first() else {
                return Err(self.error(i, None, "A sketch requires one exterior profile"));
            };
            if self.0.elements()[exterior].name() == "cutout" {
                return Err(self.error(
                    exterior,
                    None,
                    "Place the exterior profile before its cutouts",
                ));
            }
            (self.cad_profile(exterior, values)?, cutouts, Vec::new())
        };
        if cutouts.len() > SketchProfile::MAX_CUTOUTS {
            return Err(self.error(
                i,
                None,
                &format!(
                    "A profile can have up to {} cutouts",
                    SketchProfile::MAX_CUTOUTS
                ),
            ));
        }
        let cutouts = cutouts
            .iter()
            .map(|&cutout| {
                if self.0.elements()[cutout].name() != "cutout" {
                    return Err(self.error(
                        cutout,
                        None,
                        "A sketch requires one exterior profile followed by optional cutouts",
                    ));
                }
                let children = self.children(cutout);
                let [profile] = children.as_slice() else {
                    return Err(self.error(
                        cutout,
                        None,
                        "A cutout requires exactly one closed profile",
                    ));
                };
                self.cad_profile(*profile, values)
            })
            .collect::<Result<_>>()?;
        Ok((profile, cutouts, source_paths))
    }

    fn cad_profile(&self, p: usize, values: &BTreeMap<String, f64>) -> Result<CadProfile> {
        let length = |node, name| self.cad_dimension(node, name, None, true, values);
        let point = |node, default| {
            Ok::<_, Issue>([
                self.cad_dimension(node, "x", default, false, values)?,
                self.cad_dimension(node, "y", default, false, values)?,
            ])
        };
        Ok(match self.0.elements()[p].name() {
            "rectangle" => CadProfile::Rectangle {
                center: point(p, Some("0"))?,
                size: [length(p, "width")?, length(p, "height")?],
            },
            "circle" => CadProfile::Circle {
                center: point(p, Some("0"))?,
                diameter: length(p, "diameter")?,
            },
            "polygon" => {
                let points = self.children(p);
                if !(3..=64).contains(&points.len()) {
                    return Err(self.error(p, None, "A polygon requires 3 to 64 ordered points"));
                }
                CadProfile::Polygon(
                    points
                        .into_iter()
                        .map(|node| point(node, None))
                        .collect::<Result<_>>()?,
                )
            }
            "contour" => CadProfile::Contour(self.cad_contour(p, values)?),
            _ => {
                return Err(self.error(
                    p,
                    None,
                    "Use a rectangle, circle, polygon or contour sketch profile",
                ));
            }
        })
    }

    fn cad_sketch_plane(&self, i: usize) -> Result<CadSketchPlane> {
        let name = self.req(i, "plane")?;
        if name == "custom" {
            self.req(i, "origin")?;
            self.req(i, "rotation")?;
            let pose = self.pose(i, "origin", "rotation")?;
            if pose.position.iter().any(|value| value.abs() > 1e3) {
                return Err(self.error(i, Some("origin"), "Origin is outside the supported range"));
            }
            return Ok(CadSketchPlane::Custom(pose));
        }

        let plane = CadPlane::parse(name)
            .ok_or_else(|| self.error(i, Some("plane"), "Use an xy, xz, yz or custom plane"))?;
        for field in ["origin", "rotation"] {
            if self.attr(i, field).is_some() {
                return Err(self.error(
                    i,
                    Some(field),
                    "This field requires a custom sketch plane",
                ));
            }
        }
        Ok(CadSketchPlane::Principal(plane))
    }

    fn sketch_face_reference(
        &self,
        i: usize,
        plane: CadSketchPlane,
    ) -> Result<Option<super::SketchFaceReference>> {
        if ["reference_solid", "reference_point", "reference_normal"]
            .into_iter()
            .all(|field| self.attr(i, field).is_none())
        {
            return Ok(None);
        }
        if !matches!(plane, CadSketchPlane::Custom(_)) {
            return Err(self.error(
                i,
                Some("reference_solid"),
                "A face reference requires a custom Sketch plane",
            ));
        }
        let normal: [f64; 3] = self.array(i, "reference_normal", None)?;
        if (normal.iter().map(|value| value * value).sum::<f64>() - 1.).abs() > 1e-8 {
            return Err(self.error(
                i,
                Some("reference_normal"),
                "The face normal must have unit length",
            ));
        }
        Ok(Some(super::SketchFaceReference {
            solid: self.id(i, "reference_solid")?,
            point: self.array(i, "reference_point", None)?,
            normal,
        }))
    }

    fn cad_contour(&self, i: usize, values: &BTreeMap<String, f64>) -> Result<CadContour> {
        let children = self.children(i);
        if !(CadContour::MIN_SEGMENTS..=CadContour::MAX_SEGMENTS).contains(&children.len()) {
            return Err(self.error(i, None, &CadContourError::SegmentCount.to_string()));
        }
        let coordinate = |segment, field| self.cad_dimension(segment, field, None, false, values);
        let segments = children
            .iter()
            .map(|&segment| {
                let optional = |field| {
                    self.attr(segment, field)
                        .map(|_| coordinate(segment, field))
                        .transpose()
                };
                let start = [optional("x")?, optional("y")?];
                let (through, axis) = match self.0.elements()[segment].name() {
                    "line" => {
                        let axis = self
                            .attr(segment, "axis")
                            .map(|value| {
                                CadContourAxis::parse(value).ok_or_else(|| {
                                    self.error(segment, Some("axis"), "Use horizontal or vertical")
                                })
                            })
                            .transpose()?;
                        (None, axis)
                    }
                    "arc" => (
                        Some([
                            coordinate(segment, "through_x")?,
                            coordinate(segment, "through_y")?,
                        ]),
                        None,
                    ),
                    _ => {
                        return Err(self.error(segment, None, "Use a line or arc contour segment"));
                    }
                };
                Ok(CadContourSegment {
                    start,
                    through,
                    axis,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        CadContour::new(segments).map_err(|error| {
            let element = error.segment().map_or(i, |segment| children[segment]);
            self.error(element, error.field(), &error.to_string())
        })
    }

    fn cad_hole_center(
        &self,
        i: usize,
        sketches: &[ComponentSketch],
        side: crate::model::Axis,
    ) -> Result<CadHoleCenter> {
        let linked = ["sketch", "point", "binding_position", "binding_rotation"]
            .into_iter()
            .any(|attribute| self.attr(i, attribute).is_some());
        if !linked {
            return self
                .array(i, "center", None)
                .map(CadHoleCenter::Coordinates);
        }
        if self.attr(i, "center").is_some() {
            return Err(self.error(i, Some("center"), "Choose one hole center"));
        }
        let sketch_id = self.id(i, "sketch")?;
        let sketch = sketches
            .iter()
            .find(|sketch| sketch.id == sketch_id)
            .ok_or_else(|| self.error(i, Some("sketch"), "Choose a Sketch from this Component"))?;
        CadHolePoint {
            sketch: sketch_id,
            point: self.id(i, "point")?,
            solid_from_component: self.cad_binding_pose(i)?,
        }
        .resolve(sketch, side)
        .map_err(|message| self.error(i, Some("point"), &message))
    }

    fn cad_binding_pose(&self, i: usize) -> Result<Pose> {
        if self.attr(i, "binding_position").is_some() || self.attr(i, "binding_rotation").is_some()
        {
            self.req(i, "binding_position")?;
            self.req(i, "binding_rotation")?;
            self.pose(i, "binding_position", "binding_rotation")
        } else {
            Ok(Pose::default())
        }
    }

    fn cad_sweep(
        &self,
        i: usize,
        sketches: &[ComponentSketch],
        values: &BTreeMap<String, f64>,
    ) -> Result<CadSweep> {
        let sketch_id = self.id(i, "sketch")?;
        let profile = self.id(i, "profile")?;
        let Some(sketch) = sketches.iter().find(|sketch| sketch.id == sketch_id) else {
            return Err(self.error(i, Some("sketch"), "Choose a Sketch from this Component"));
        };
        let pose = self.cad_binding_pose(i)?;
        let operation = if self.0.elements()[i].name() == "extrude" {
            let depth = self.cad_dimension(i, "depth", None, false, values)?;
            if !CadFeatureLength::ExtrusionDepth.valid_metres(depth.metres()) {
                return Err(self.error(
                    i,
                    Some("depth"),
                    "Use a depth magnitude from 1 µm to 1,000 m",
                ));
            }
            CadSweepOperation::Extrude { depth }
        } else {
            let direction = self.req(i, "axis")?;
            let offset = self.cad_dimension(i, "axis_offset", Some("0"), false, values)?;
            let angle = self.cad_angle(i, false)?;
            let project_axis = self.boolean(i, "project_axis", true)?;
            let captured = direction.split_once(':').and_then(|(kind, id)| {
                super::CadRevolutionSolidGeometry::parse(kind).map(|kind| (kind, id))
            });
            if captured.is_none()
                && (self.attr(i, "axis_point").is_some()
                    || self.attr(i, "axis_direction").is_some())
            {
                return Err(self.error(
                    i,
                    Some("axis"),
                    "An axis point and direction require captured Solid geometry",
                ));
            }
            let sketch_line = super::CadRevolutionLine::source_parts(direction);
            if (captured.is_some() || sketch_line.is_some())
                && (offset.metres() != 0. || !offset.is_literal())
            {
                return Err(self.error(
                    i,
                    Some("axis_offset"),
                    "The selected reference supplies the axis position",
                ));
            }
            if let Some((kind, id)) = captured {
                let solid = ObjectId::new(id)
                    .map_err(|error| self.error(i, Some("axis"), &error.to_string()))?;
                let point = self.array(i, "axis_point", None)?;
                let direction = CadDirection::new(self.array(i, "axis_direction", None)?)
                    .ok_or_else(|| {
                        self.error(i, Some("axis_direction"), "Choose a nonzero axis direction")
                    })?;
                CadSweepOperation::RevolveAboutLine {
                    line: super::CadRevolutionReference::Solid(Box::new(
                        super::CadRevolutionSolidAxis {
                            solid,
                            kind,
                            point,
                            direction,
                        },
                    )),
                    project_axis,
                    angle,
                }
            } else if let Some((axis_sketch, line)) = sketch_line {
                let axis_sketch = axis_sketch
                    .map(ObjectId::new)
                    .transpose()
                    .map_err(|error| self.error(i, Some("axis"), &error.to_string()))?;
                let (owner, edge) = line.split_once(':').unwrap_or((line, "1"));
                let owner = ObjectId::new(owner)
                    .map_err(|error| self.error(i, Some("axis"), &error.to_string()))?;
                let edge = edge
                    .parse::<usize>()
                    .ok()
                    .and_then(|edge| edge.checked_sub(1))
                    .filter(|edge| *edge < SketchPath::MAX_SEGMENTS)
                    .ok_or_else(|| {
                        self.error(i, Some("axis"), "Choose a valid one-based Sketch segment")
                    })?;
                CadSweepOperation::RevolveAboutLine {
                    line: super::CadRevolutionReference::Sketch(super::CadRevolutionLine {
                        sketch: axis_sketch,
                        segment: SketchSegmentRef { owner, edge },
                    }),
                    project_axis,
                    angle,
                }
            } else {
                if !project_axis {
                    return Err(self.error(
                        i,
                        Some("project_axis"),
                        "An origin axis is already in the Sketch plane",
                    ));
                }
                let axis = sketch
                    .plane
                    .axes()
                    .into_iter()
                    .find(|axis| axis.name() == direction)
                    .ok_or_else(|| {
                        self.error(
                            i,
                            Some("axis"),
                            "Choose an origin axis or a straight line from a Component Sketch",
                        )
                    })?;
                CadSweepOperation::Revolve {
                    axis,
                    offset,
                    angle,
                }
            }
        };
        CadSweep::linked(
            CadSketchBinding {
                sketch: sketch_id,
                profile,
                solid_from_component: pose,
            },
            sketches,
            operation,
        )
        .map_err(|message| self.error(i, Some("profile"), &message))
    }

    fn cad_angle(&self, i: usize, signed: bool) -> Result<CadAngle> {
        let expression = self.attr(i, "angle").unwrap_or("360 deg");
        CadAngle::parse_expression(expression, signed)
            .map_err(|error| self.error(i, Some("angle"), &error))
    }

    fn cad_repetition(
        &self,
        i: usize,
        id: &ObjectId,
        suppressed: bool,
        prior: &[CadFeature],
        values: &BTreeMap<String, f64>,
    ) -> Result<CadOperation> {
        let source = self.id(i, "feature")?;
        let referenced = prior.iter().find(|feature| {
            feature.id() == &source && feature.operation.can_repeat()
        }).ok_or_else(|| self.error(
            i,
            Some("feature"),
            &format!("CAD feature '{id}': Choose an earlier hole or Boolean sketch feature in this Solid instead of '{source}'"),
        ))?;
        if referenced.suppressed && !suppressed {
            return Err(self.error(
                i,
                Some("feature"),
                &format!("CAD feature '{id}' repeats suppressed feature '{source}'. Suppress '{id}' first or restore '{source}'."),
            ));
        }
        let kind = self.0.elements()[i].name();
        let placement = if kind == "mirror" {
            let plane = if let Some(plane) = CadPlane::parse(self.req(i, "plane")?) {
                if self.attr(i, "plane_distance").is_some() {
                    return Err(self.error(
                        i,
                        Some("plane_distance"),
                        "Use offset with an origin plane",
                    ));
                }
                CadMirrorPlane::Principal(plane)
            } else {
                CadMirrorPlane::Face {
                    normal: self.cad_direction(i, "plane")?,
                    distance_m: self
                        .cad_dimension(i, "plane_distance", Some("0"), false, &BTreeMap::new())?
                        .metres(),
                }
            };
            let offset = self.cad_dimension(i, "offset", Some("0"), false, values)?;
            if let CadMirrorPlane::Face { distance_m, .. } = plane
                && (distance_m + offset.metres()).abs() > 1e3
            {
                return Err(self.error(
                    i,
                    Some("offset"),
                    "The offset mirror plane is outside the supported range",
                ));
            }
            CadRepetition::Mirror { plane, offset }
        } else {
            let axis = self.pattern_axis(i, "axis")?;
            let count = self.pattern_count(i, "count")?;
            if kind == "linear_pattern" {
                let spacing = self.pattern_spacing(i, "spacing", values)?;
                let second = if ["second_axis", "second_count", "second_spacing"]
                    .into_iter()
                    .any(|attribute| self.attr(i, attribute).is_some())
                {
                    let second_axis = self.pattern_axis(i, "second_axis")?;
                    if second_axis.parallel_to(axis) {
                        return Err(self.error(
                            i,
                            Some("second_axis"),
                            "Choose a direction different from the first direction. Parallel directions overlap.",
                        ));
                    }
                    let second_count = self.pattern_count(i, "second_count")?;
                    if u16::from(count) * u16::from(second_count)
                        > u16::from(CadRepetition::MAX_COUNT)
                    {
                        return Err(self.error(
                            i,
                            Some("second_count"),
                            &format!("A pattern supports up to {} total positions including the original", CadRepetition::MAX_COUNT),
                        ));
                    }
                    Some(CadPatternDirection {
                        axis: second_axis,
                        count: second_count,
                        spacing: self.pattern_spacing(i, "second_spacing", values)?,
                    })
                } else {
                    None
                };
                CadRepetition::Linear {
                    axis,
                    count,
                    spacing,
                    second,
                }
            } else {
                let center: [f64; 3] = self.array(i, "center", Some([0.; 3]))?;
                if center.iter().any(|value| value.abs() > 1e3) {
                    return Err(self.error(
                        i,
                        Some("center"),
                        "Pattern center is outside the supported range",
                    ));
                }
                CadRepetition::Circular {
                    axis,
                    count,
                    center,
                    angle: self.cad_angle(i, true)?,
                }
            }
        };
        Ok(CadOperation::Repeat { source, placement })
    }

    fn cad_direction(&self, i: usize, attribute: &str) -> Result<CadDirection> {
        CadDirection::new(self.array(i, attribute, None)?)
            .ok_or_else(|| self.error(i, Some(attribute), "Use a finite nonzero direction"))
    }

    fn pattern_axis(&self, i: usize, attribute: &str) -> Result<CadPatternAxis> {
        if let Some(axis) = CadAxis::parse(self.req(i, attribute)?) {
            Ok(CadPatternAxis::Principal(axis))
        } else {
            self.cad_direction(i, attribute).map(CadPatternAxis::Custom)
        }
    }

    fn pattern_count(&self, i: usize, attribute: &str) -> Result<u8> {
        let count = self.integer(i, attribute, None, true)?;
        let minimum = CadRepetition::MIN_COUNT;
        let maximum = CadRepetition::MAX_COUNT;
        if !(u64::from(minimum)..=u64::from(maximum)).contains(&count) {
            return Err(self.error(
                i,
                Some(attribute),
                &format!(
                    "A pattern requires {minimum} to {maximum} occurrences including the original"
                ),
            ));
        }
        Ok(count as u8)
    }

    fn pattern_spacing(
        &self,
        i: usize,
        attribute: &str,
        values: &BTreeMap<String, f64>,
    ) -> Result<CadLength> {
        let spacing = self.cad_dimension(i, attribute, None, false, values)?;
        if spacing.metres().abs() < 1e-6 {
            return Err(self.error(i, Some(attribute), "Space occurrences by at least 0.001 mm"));
        }
        Ok(spacing)
    }

    fn cad_base_reference(&self, i: usize, base: &CadBase) -> Result<ObjectId> {
        let feature = self.id(i, "feature")?;
        if &feature != base.id() {
            return Err(self.error(
                i,
                Some("feature"),
                "This reference must name the CAD base in this Solid",
            ));
        }
        Ok(feature)
    }

    fn cad_openings(&self, i: usize) -> Result<Vec<crate::model::Axis>> {
        use crate::model::Axis;
        let invalid = || {
            self.error(
                i,
                Some("open"),
                "Select one or more distinct signed sides such as +Z",
            )
        };
        let mut openings = Vec::new();
        for side in self.req(i, "open")?.split_whitespace() {
            let side = Axis::parse(side).ok_or_else(invalid)?;
            if openings.contains(&side) {
                return Err(invalid());
            }
            openings.push(side);
        }
        if openings.is_empty() {
            return Err(invalid());
        }
        Ok(openings)
    }

    fn cad_edges(&self, feature: usize) -> Result<Vec<CadEdge>> {
        let children = self.children(feature);
        if !(1..=CadEdge::MAX_SELECTION).contains(&children.len()) {
            return Err(self.error(feature, None, "Select 1 to 64 edges for this feature"));
        }
        let mut edges: Vec<CadEdge> = Vec::with_capacity(children.len());
        for child in children {
            let edge = self.cad_edge(child)?;
            let [a, b] = edge.planes;
            if edges.iter().any(|prior| {
                (prior.planes == [a, b] || prior.planes == [b, a]) && prior.at == edge.at
            }) {
                return Err(self.error(child, Some("planes"), "Select each edge only once"));
            }
            edges.push(edge);
        }
        Ok(edges)
    }

    fn cad_edge(&self, i: usize) -> Result<CadEdge> {
        use crate::model::Axis;
        let mut parts = self.req(i, "planes")?.split_whitespace();
        let planes = [
            parts.next().and_then(Axis::parse),
            parts.next().and_then(Axis::parse),
        ];
        let [Some(a), Some(b)] = planes else {
            return Err(self.error(
                i,
                Some("planes"),
                "Use two signed local planes such as +Z -Y",
            ));
        };
        if parts.next().is_some() || a.vector().map(f64::abs) == b.vector().map(f64::abs) {
            return Err(self.error(
                i,
                Some("planes"),
                "The two signed planes must use different local axes",
            ));
        }
        let at = self
            .attr(i, "at")
            .map(|_| self.number(i, "at", None))
            .transpose()?;
        Ok(CadEdge { planes: [a, b], at })
    }
    fn joint(&self, i: usize) -> Result<Joint> {
        let kind = match self.req(i, "kind")? {
            "fixed" => JointKind::Fixed,
            "rotational" => JointKind::Rotational,
            "linear" => JointKind::Linear,
            _ => return Err(self.error(i, Some("kind"), "unsupported Joint kind")),
        };
        let axis = self.array(i, "axis", Some([0., 0., 1.]))?;
        let norm = axis.iter().map(|v| v * v).sum::<f64>();
        if (norm - 1.).abs() > 1e-9 || !norm.is_finite() {
            return Err(self.error(i, Some("axis"), "Joint axis must be normalized"));
        }
        let initial = self.number(i, "initial", Some(0.))?;
        let limits = if self.attr(i, "min").is_some() || self.attr(i, "max").is_some() {
            let min = self.number(i, "min", None)?;
            let max = self.number(i, "max", None)?;
            if min > max || initial < min || initial > max {
                return Err(self.error(
                    i,
                    Some("initial"),
                    "initial coordinate must lie inside ordered limits",
                ));
            }
            Some([min, max])
        } else {
            None
        };
        let actuation = self
            .named(i, "actuation")
            .map(|n| {
                let actuation = Actuation {
                    maximum_effort: self.positive(
                        n,
                        if kind == JointKind::Linear {
                            "max_force"
                        } else {
                            "max_torque"
                        },
                        None,
                    )?,
                    maximum_speed: self.positive(n, "max_speed", None)?,
                    idle_w: self.nonnegative(n, "idle_w", 0.)?,
                    maximum_w: self.positive(n, "max_w", None)?,
                    stall_loss_w: self.nonnegative(n, "stall_loss_w", 0.)?,
                    response: self
                        .named(n, "motor_response")
                        .map(|response| -> Result<_> {
                            Ok(MotorResponse {
                                stall_effort: self.positive(response, "stall_effort", None)?,
                                no_load_speed: self.positive(response, "no_load_speed", None)?,
                                rated_point: if self.attr(response, "rated_speed").is_some()
                                    || self.attr(response, "rated_effort").is_some()
                                {
                                    Some([
                                        self.positive(response, "rated_speed", None)?,
                                        self.positive(response, "rated_effort", None)?,
                                    ])
                                } else {
                                    None
                                },
                                effort_rate: self
                                    .attr(response, "effort_rate")
                                    .map(|_| self.positive(response, "effort_rate", None))
                                    .transpose()?,
                                gear_ratio: self.positive(response, "gear_ratio", Some(1.))?,
                                efficiency: self.positive(response, "efficiency", Some(1.))?,
                            })
                        })
                        .transpose()?,
                    servo: self
                        .named(n, "servo")
                        .map(|servo| -> Result<_> {
                            Ok(MotorServo {
                                velocity_gain: self.positive(servo, "velocity_gain", None)?,
                                position_gain: self.positive(servo, "position_gain", None)?,
                                integral_gain: self.nonnegative(servo, "integral_gain", 0.)?,
                                integral_effort_limit: self.nonnegative(
                                    servo,
                                    "integral_effort_limit",
                                    0.,
                                )?,
                            })
                        })
                        .transpose()?,
                };
                if actuation.idle_w > actuation.maximum_w {
                    return Err(self.error(n, Some("idle_w"), "idle_w must not exceed max_w"));
                }
                if let Some(response) = &actuation.response
                    && !response.valid_rated_point()
                {
                    return Err(self.error(
                        self.named(n, "motor_response").unwrap(),
                        None,
                        "Rated speed and effort must lie strictly between zero and their no-load speed and stall effort, respectively",
                    ));
                }
                if let Some(servo) = actuation.servo
                    && (servo.integral_effort_limit > actuation.maximum_effort
                        || (servo.integral_gain == 0.) != (servo.integral_effort_limit == 0.))
                {
                    return Err(self.error(
                        n,
                        None,
                        "Set integral gain and integral effort limit together, within maximum effort",
                    ));
                }
                if actuation
                    .response
                    .as_ref()
                    .is_some_and(|response| {
                        response.joint_stall_effort() > actuation.maximum_effort
                            || !response.joint_stall_effort().is_finite()
                            || !response.joint_no_load_speed().is_finite()
                            || response.joint_no_load_speed() <= 0.
                            || response.joint_effort_rate().is_some_and(|rate| !rate.is_finite())
                            || !(0. ..=1.).contains(&response.efficiency)
                            || (kind == JointKind::Linear && response.gear_ratio != 1.)
                    })
                {
                    return Err(self.error(
                        n,
                        None,
                        "Motor response requires finite Joint-side values, stall effort within maximum effort, efficiency at most 1, and a rotary Joint for gearing",
                    ));
                }
                Ok(actuation)
            })
            .transpose()?;
        let encoder = self
            .named(i, "encoder")
            .map(|n| -> Result<_> {
                let period_ns = self.integer(n, "period_ns", None, true)?;
                let freshness_ns = self.integer(n, "freshness_ns", None, true)?;
                if freshness_ns < period_ns {
                    return Err(self.error(
                        n,
                        Some("freshness_ns"),
                        "sample freshness must cover its period",
                    ));
                }
                Ok(Encoder {
                    period_ns,
                    freshness_ns,
                    resolution: self.positive(n, "resolution", None)?,
                    power_w: self.nonnegative(n, "power_w", 0.)?,
                    measurement: self.measurement(n, period_ns, freshness_ns)?,
                })
            })
            .transpose()?;
        let brake = self
            .named(i, "brake")
            .map(|n| {
                if self.attr(n,"mode").unwrap_or("viscous")!="viscous" {
                    return Err(self.error(n,Some("mode"),"Only the passive viscous Brake is supported; commanded holding control is unavailable"));
                }
                Ok(Brake {
                    damping: self.nonnegative(n, "damping", 0.)?,
                    maximum_effort: self.positive(
                        n,
                        if kind == JointKind::Linear {
                            "max_force"
                        } else {
                            "max_torque"
                        },
                        None,
                    )?,
                })
            })
            .transpose()?;
        let mechanics = self
            .named(i, "mechanics")
            .map(|node| {
                let rest = self.number(node, "rest", Some(0.))?;
                if limits.is_some_and(|[low, high]| !(low..=high).contains(&rest)) {
                    return Err(self.error(
                        node,
                        Some("rest"),
                        "rest coordinate must lie inside Joint limits",
                    ));
                }
                let stop = if self.attr(node, "stop_margin").is_some()
                    || self.attr(node, "stop_stiffness").is_some()
                {
                    let margin = self.positive(node, "stop_margin", None)?;
                    let stiffness = self.positive(node, "stop_stiffness", None)?;
                    let Some([low, high]) = limits else {
                        return Err(self.error(
                            node,
                            Some("stop_margin"),
                            "compliant stops require hard travel limits",
                        ));
                    };
                    if margin * 2. >= high - low {
                        return Err(self.error(
                            node,
                            Some("stop_margin"),
                            "compliant stop bands must leave free travel between them",
                        ));
                    }
                    if kind == JointKind::Rotational
                        && (low <= -core::f64::consts::PI || high >= core::f64::consts::PI)
                    {
                        return Err(self.error(
                            node,
                            Some("stop_margin"),
                            "rotational compliant stops require hard limits inside -π..π rad",
                        ));
                    }
                    Some(CompliantStop { margin, stiffness })
                } else {
                    None
                };
                let mechanics = JointMechanics {
                    rest,
                    stiffness: self.nonnegative(node, "stiffness", 0.)?,
                    damping: self.nonnegative(node, "damping", 0.)?,
                    friction: self.nonnegative(node, "friction", 0.)?,
                    maximum_effort: self.positive(node, "max_effort", None)?,
                    stop,
                };
                if [
                    mechanics.stiffness,
                    mechanics.damping,
                    mechanics.friction,
                    mechanics.maximum_effort,
                    stop.map_or(0., |stop| stop.stiffness),
                ]
                .into_iter()
                .any(|value| value > 1e9)
                {
                    return Err(self.error(
                        node,
                        None,
                        "passive Joint coefficients and effort must be at most 1e9 SI",
                    ));
                }
                Ok(mechanics)
            })
            .transpose()?;
        if kind == JointKind::Fixed
            && (actuation.is_some()
                || encoder.is_some()
                || brake.is_some()
                || mechanics.is_some()
                || limits.is_some()
                || initial != 0.)
        {
            return Err(self.error(
                i,
                None,
                "Fixed Joints cannot carry motion coordinates or features",
            ));
        }
        Ok(Joint {
            id: self.id(i, "id")?,
            kind,
            a: self.id(i, "a")?,
            b: self.id(i, "b")?,
            frame_a: self.pose(i, "frame_a", "rotation_a")?,
            frame_b: self.pose(i, "frame_b", "rotation_b")?,
            collide: self.boolean(i, "collide", true)?,
            axis,
            initial,
            limits,
            actuation,
            encoder,
            brake,
            mechanics,
        })
    }
    fn placement(&self, i: usize, owner: Kind) -> Result<Placement> {
        let placement = match self.attr(i, "placement").unwrap_or("free") {
            "free" => {
                if self.named(i, "anchor").is_some() {
                    return Err(self.error(i, None, "Free placement cannot have an anchor"));
                }
                Placement::Free
            }
            "fixed" if owner.is_world() => {
                let n = self.named(i, "anchor").ok_or_else(|| {
                    self.error(i, None, "Fixed placement requires an explicit anchor")
                })?;
                Placement::Fixed(self.anchor(n)?)
            }
            _ => {
                return Err(self.error(
                    i,
                    Some("placement"),
                    "environment placement belongs to a Scene or Scenario",
                ));
            }
        };
        if !owner.is_world() && self.attr(i, "placement").is_some() {
            return Err(self.error(
                i,
                Some("placement"),
                "environment placement belongs to a Scene or Scenario",
            ));
        }
        Ok(placement)
    }
    fn include(&self, i: usize, owner: Kind) -> Result<Include> {
        let ownership = self.req(i, "ownership")?;
        let reference =
            match (ownership, self.attr(i, "dependency")) {
                ("owned", None) => Reference::Owned(self.req(i, "path")?.to_string()),
                ("external", None) => Reference::External(self.req(i, "path")?.to_string()),
                ("library", Some(_))
                    if self.attr(i, "path").is_none() && self.attr(i, "uid").is_none() =>
                {
                    Reference::Library(self.instance(i, "dependency")?)
                }
                _ => return Err(self.error(
                    i,
                    Some("ownership"),
                    "expected owned or external with a path, or library with a Project dependency",
                )),
            };
        let placement = self.placement(i, owner)?;
        let mut parameters = BTreeMap::new();
        for n in self.children(i) {
            if self.0.elements()[n].name() != "parameter" {
                continue;
            }
            let name = self.req(n, "name")?;
            if owner == Kind::Component && is_battery_parameter(name) {
                return Err(self.error(
                    n,
                    Some("name"),
                    "Battery settings belong to the containing System",
                ));
            }
            if parameters
                .insert(name.into(), self.req(n, "value")?.to_string())
                .is_some()
            {
                return Err(self.error(n, None, "duplicate occurrence parameter"));
            }
        }
        Ok(Include {
            id: self.instance(i, "id")?,
            package_entry: match (self.attr(i, "package"), &reference) {
                (Some(path), Reference::External(_)) => Some(path.to_string()),
                (Some(_), _) => {
                    return Err(self.error(
                        i,
                        Some("package"),
                        "package context requires an external reference",
                    ));
                }
                (None, _) => None,
            },
            reference,
            expected_uid: self
                .attr(i, "uid")
                .map(|uid| {
                    DefinitionUid::new(uid)
                        .map_err(|_| self.error(i, Some("uid"), "invalid linked definition UID"))
                })
                .transpose()?,
            label: self.attr(i, "label").map(ToString::to_string),
            pose: self.pose(i, "position", "rotation")?,
            placement,
            parameters,
        })
    }
    fn digest(&self, i: usize, field: &str) -> Result<Option<[u8; 32]>> {
        let Some(value) = self.attr(i, field) else {
            return Ok(None);
        };
        if value.len() != 64
            || !value
                .bytes()
                .all(|v| v.is_ascii_digit() || (b'a'..=b'f').contains(&v))
        {
            return Err(self.error(
                i,
                Some(field),
                "expected 64 lowercase hexadecimal digest characters",
            ));
        }
        let mut digest = [0; 32];
        for (out, pair) in digest.iter_mut().zip(value.as_bytes().as_chunks::<2>().0) {
            let digit = |v: u8| if v <= b'9' { v - b'0' } else { v - b'a' + 10 };
            *out = digit(pair[0]) * 16 + digit(pair[1]);
        }
        Ok(Some(digest))
    }
    fn attachment(&self, i: usize) -> Result<Attachment> {
        let endpoint = |attribute| {
            let text = self.req(i, attribute)?;
            let endpoint = Endpoint::parse(text).ok_or_else(|| {
                self.error(
                    i,
                    Some(attribute),
                    "Choose an included Solid such as motor.solid:shaft or a direct child Mount such as motor.mount:flange",
                )
            })?;
            if endpoint.child().is_none() {
                return Err(self.error(
                    i,
                    Some(attribute),
                    "Choose a Solid in an included Component",
                ));
            }
            Ok(endpoint)
        };
        let attachment = Attachment {
            id: self.id(i, "id")?,
            a: endpoint("a")?,
            b: endpoint("b")?,
            frame_a: self.pose(i, "frame_a", "rotation_a")?,
            frame_b: self.pose(i, "frame_b", "rotation_b")?,
            collide: self.boolean(i, "collide", false)?,
            method: match self.attr(i, "method") {
                None | Some("explicit") => AttachmentMethod::Explicit,
                Some("contact") => AttachmentMethod::Contact,
                Some("shaft_bore") => AttachmentMethod::ShaftBore,
                Some("fastener") => AttachmentMethod::Fastener,
                Some(_) => {
                    return Err(self.error(
                        i,
                        Some("method"),
                        "expected explicit, contact, shaft_bore or fastener",
                    ));
                }
            },
            geometry_a: self.digest(i, "geometry_a")?,
            geometry_b: self.digest(i, "geometry_b")?,
        };
        attachment
            .mount_children()
            .map_err(|message| self.error(i, None, message))?;
        Ok(attachment)
    }
    fn boundary(&self, i: usize) -> Result<ResourceBoundary> {
        Ok(ResourceBoundary {
            id: self.id(i, "id")?,
            kind: match self.req(i, "kind")? {
                "power" => {
                    return Err(self.error(
                        i,
                        Some("kind"),
                        "A System uses its sole modeled Battery automatically",
                    ));
                }
                "execution" => {
                    return Err(self.error(i, Some("kind"), super::EXECUTION_ALIAS));
                }
                "charging_storage" => ResourceKind::ChargingStorage,
                _ => return Err(self.error(i, Some("kind"), "unsupported resource boundary kind")),
            },
            target: self.storage_target(i, "target")?,
        })
    }
    fn assignment(&self, i: usize) -> Result<Assignment> {
        Ok(Assignment {
            requirement: self.storage_target(i, "requirement")?,
            provider: self.storage_target(i, "provider")?,
        })
    }
}
fn collect<T>(value: Result<T>, items: &mut Vec<T>, issues: &mut Vec<Issue>) {
    match value {
        Ok(v) => items.push(v),
        Err(e) => issues.push(e),
    }
}
fn set<T>(value: Result<T>, slot: &mut Option<T>, issues: &mut Vec<Issue>) {
    match value {
        Ok(v) => *slot = Some(v),
        Err(e) => issues.push(e),
    }
}

fn simulation_mappings(
    r: &Reader<'_>,
    element: usize,
    assembly: &Assembly,
    issues: &mut Vec<Issue>,
) -> Vec<SimulationMapping> {
    const MAX_MAPPED_PORTS: usize = 16;
    let mut mappings = Vec::new();
    let mut ports = BTreeSet::new();
    let mut driven_resources = BTreeSet::new();
    for i in r.children(element) {
        let kind = r.0.elements()[i].name();
        if !matches!(
            kind,
            "map_light"
                | "map_vacuum_command"
                | "map_vacuum_state"
                | "map_button"
                | "map_rotational_actuator"
                | "map_rotational_encoder"
                | "map_battery"
                | "map_rgb_camera"
                | "map_depth_camera"
                | "custom_port"
        ) {
            continue;
        }
        if mappings.len() == MAX_MAPPED_PORTS {
            issues.push(r.error(
                i,
                None,
                "a Component supports up to 16 mapped simulation ports",
            ));
            break;
        }
        let mapping = (|| {
            let port = PortPath::new(r.req(i, "port")?).ok_or_else(|| {
                r.error(
                    i,
                    Some("port"),
                    "use a named Rust port path such as button.pressed",
                )
            })?;
            if ports.contains(&port) {
                return Err(r.error(
                    i,
                    Some("port"),
                    "this port already has a simulation provider",
                ));
            }
            let provider = if kind == "custom_port" {
                SimulationProvider::Custom
            } else if kind == "map_light" {
                let continuous = match r.attr(i, "delivery") {
                    None | Some("command") => false,
                    Some("continuous") => true,
                    Some(_) => {
                        return Err(r.error(
                            i,
                            Some("delivery"),
                            "use command or continuous delivery",
                        ));
                    }
                };
                let mut targets = Vec::new();
                for name in r.req(i, "targets")?.split_ascii_whitespace() {
                    let id = ObjectId::new(name)
                        .map_err(|_| r.error(i, Some("targets"), "invalid local Light identity"))?;
                    if !assembly.lights.iter().any(|light| light.id == id) {
                        return Err(r.error(
                            i,
                            Some("targets"),
                            "each target must be a local Light",
                        ));
                    }
                    if driven_resources.contains(&id) || targets.contains(&id) {
                        return Err(r.error(
                            i,
                            Some("targets"),
                            "a Light can have only one simulation mapping",
                        ));
                    }
                    targets.push(id);
                }
                if targets.is_empty() {
                    return Err(r.error(i, Some("targets"), "name at least one local Light"));
                }
                if driven_resources.len() + targets.len() > phoxal::driver::MAX_EFFECTS {
                    return Err(r.error(
                        i,
                        Some("targets"),
                        "simulation mappings exceed the Host effect budget",
                    ));
                }
                driven_resources.extend(targets.iter().cloned());
                SimulationProvider::Light {
                    targets,
                    continuous,
                }
            } else if matches!(kind, "map_vacuum_command" | "map_vacuum_state") {
                let target = r.id(i, "target")?;
                if !assembly.vacuums.iter().any(|vacuum| vacuum.id == target) {
                    return Err(r.error(i, Some("target"), "target must be a local Vacuum"));
                }
                if kind == "map_vacuum_state" {
                    SimulationProvider::VacuumState(target)
                } else {
                    if driven_resources.contains(&target) {
                        return Err(r.error(
                            i,
                            Some("target"),
                            "a Vacuum can have only one command mapping",
                        ));
                    }
                    if driven_resources.len() == phoxal::driver::MAX_EFFECTS {
                        return Err(r.error(
                            i,
                            Some("target"),
                            "simulation mappings exceed the Host effect budget",
                        ));
                    }
                    driven_resources.insert(target.clone());
                    SimulationProvider::VacuumCommand(target)
                }
            } else if kind == "map_battery" {
                SimulationProvider::Battery
            } else if matches!(kind, "map_rgb_camera" | "map_depth_camera") {
                let target = r.id(i, "target")?;
                let (format, provider, label) = if kind == "map_rgb_camera" {
                    (
                        CameraKind::Rgb,
                        SimulationProvider::RgbCamera(target.clone()),
                        "RGB",
                    )
                } else {
                    (
                        CameraKind::Depth,
                        SimulationProvider::DepthCamera(target.clone()),
                        "depth",
                    )
                };
                if !assembly.perception_sensors.iter().any(|sensor| {
                    sensor.id == target && sensor.camera.is_some_and(|camera| camera.kind == format)
                }) {
                    return Err(r.error(
                        i,
                        Some("target"),
                        &format!("target must be a local {label} Camera"),
                    ));
                }
                provider
            } else {
                let target = r.id(i, "target")?;
                if kind == "map_button" {
                    if !assembly.contact_sensors.iter().any(|sensor| {
                        sensor.id == target && sensor.against.is_some() && sensor.force.is_none()
                    }) {
                        return Err(r.error(
                            i,
                            Some("target"),
                            "choose a local paired binary contact sensor for the Button port",
                        ));
                    }
                    SimulationProvider::ButtonContact(target)
                } else {
                    let joint = assembly
                        .joints
                        .iter()
                        .find(|joint| joint.id == target && joint.kind == JointKind::Rotational)
                        .ok_or_else(|| {
                            r.error(i, Some("target"), "target must be a local rotational Joint")
                        })?;
                    if kind == "map_rotational_encoder" {
                        if joint.encoder.is_none() {
                            return Err(r.error(i, Some("target"), "the Joint needs an Encoder"));
                        }
                        SimulationProvider::RotationalEncoder(target)
                    } else {
                        if joint
                            .actuation
                            .as_ref()
                            .and_then(|actuation| actuation.servo)
                            .is_none()
                        {
                            return Err(r.error(
                                i,
                                Some("target"),
                                "the Joint needs a velocity servo",
                            ));
                        }
                        if driven_resources.contains(&target) {
                            return Err(r.error(
                                i,
                                Some("target"),
                                "a rotational actuator can have only one simulation mapping",
                            ));
                        }
                        if driven_resources.len() == phoxal::driver::MAX_EFFECTS {
                            return Err(r.error(
                                i,
                                Some("target"),
                                "simulation mappings exceed the Host effect budget",
                            ));
                        }
                        driven_resources.insert(target.clone());
                        SimulationProvider::RotationalActuator(target)
                    }
                }
            };
            ports.insert(port.clone());
            Ok(SimulationMapping { port, provider })
        })();
        collect(mapping, &mut mappings, issues);
    }
    if mappings.is_empty() {
        issues.push(r.error(element, None, "declare at least one simulation mapping"));
    }
    mappings
}

pub(super) fn document(syntax: Syntax) -> core::result::Result<SourceDocument, Diagnostic> {
    let r = Reader(&syntax);
    let kind = Kind::parse(syntax.root().name()).ok_or_else(|| {
        syntax.diagnostic(
            0,
            "expected Component, System, Scene, Scenario or Behavior root",
        )
    })?;
    if r.attr(0, "schema") != Some(SCHEMA_VERSION) {
        return Err(syntax.diagnostic(0, alloc::format!("expected schema=\"{SCHEMA_VERSION}\"")));
    }
    let mut issues = Vec::new();
    let mut ids = BTreeSet::new();
    let mut singletons = BTreeSet::new();
    for (i, e) in syntax.elements().iter().enumerate() {
        if kind == Kind::Behavior && i != 0 {
            issues.push(r.error(i, None, "A Behavior definition contains only root metadata. Set occurrence overrides in its System."));
            continue;
        }
        match super::vocabulary::rule(e.name(), i == 0) {
            None => issues.push(r.error(i, None, "unsupported source element")),
            Some((parents, fields)) => {
                let parent = e
                    .parent()
                    .map(|n| syntax.elements()[n].name())
                    .unwrap_or("");
                if !parents.contains(&parent) {
                    issues.push(r.error(i, None, "element is illegal in this owner"));
                }
                for a in e.attributes() {
                    if !fields.contains(&a.name()) {
                        issues.push(r.error(
                            i,
                            Some(a.name()),
                            "unsupported field on this element",
                        ));
                    }
                }
            }
        }
        if let Some(id) = r.attr(i, "id")
            && !e.parent().is_some_and(|parent| {
                super::vocabulary::id_is_owner_scoped(e.name(), syntax.elements()[parent].name())
            })
            && (ObjectId::new(id).is_err() || !ids.insert(id))
        {
            issues.push(r.error(i, Some("id"), "invalid or duplicate local identity"));
        }
        if [
            "primary",
            "procurement",
            "power",
            "driver",
            "host",
            "simulation",
            "environment",
            "actuation",
            "motor_response",
            "servo",
            "encoder",
            "brake",
            "mechanics",
            "measurement",
            "anchor",
            "subject",
            "template",
            "program",
        ]
        .contains(&e.name())
            && !singletons.insert((e.parent(), e.name()))
        {
            issues.push(r.error(i, None, "duplicate singleton declaration"));
        }
    }
    for text in syntax.texts() {
        if !text.value().trim().is_empty() {
            issues.push(r.error(
                text.parent(),
                None,
                "source fields use attributes, not executable or free text",
            ));
        }
    }
    let uid = match r.req(0, "uid").and_then(|v| {
        DefinitionUid::new(v).map_err(|_| r.error(0, Some("uid"), "invalid definition identity"))
    }) {
        Ok(v) => Some(v),
        Err(e) => {
            issues.push(e);
            None
        }
    };
    let version = r.attr(0, "version").map_or(INITIAL_VERSION, |text| {
        DefinitionVersion::parse(text).unwrap_or_else(|_| {
            issues.push(r.error(0, Some("version"), "expected a semantic definition version"));
            INITIAL_VERSION
        })
    });
    let origin = match (r.attr(0, "from-uid"), r.attr(0, "from-version")) {
        (Some(from), Some(version)) => {
            match (DefinitionUid::new(from), DefinitionVersion::parse(version)) {
                (Ok(from), Ok(version)) if uid.as_ref() != Some(&from) => {
                    Some(DefinitionOrigin { uid: from, version })
                }
                _ => {
                    issues.push(r.error(
                        0,
                        Some("from-uid"),
                        "origin requires a distinct definition UID and a semantic version",
                    ));
                    None
                }
            }
        }
        (None, None) => None,
        _ => {
            issues.push(r.error(
                0,
                Some("from-uid"),
                "declare both from-uid and from-version",
            ));
            None
        }
    };
    let header = Header {
        uid,
        version,
        origin,
        name: r.attr(0, "name").unwrap_or("").to_string(),
    };
    let mut system = Assembly {
        owner: if kind == Kind::Component {
            AssemblyKind::Component
        } else {
            AssemblyKind::System
        },
        category: r
            .attr(0, "category")
            .filter(|category| !category.trim().is_empty())
            .unwrap_or("General")
            .to_string(),
        tags: r
            .attr(0, "tags")
            .unwrap_or("")
            .split(',')
            .map(str::trim)
            .filter(|tag| !tag.is_empty())
            .map(ToString::to_string)
            .collect(),
        self_collision: match r.attr(0, "self_collision").unwrap_or("authored") {
            "authored" => SelfCollision::Authored,
            "off" => SelfCollision::Off,
            _ => {
                issues.push(r.error(
                    0,
                    Some("self_collision"),
                    "self_collision must be authored or off",
                ));
                SelfCollision::Authored
            }
        },
        ..Assembly::default()
    };
    let mut integration = Integration::default();
    let mut scene = Scene::default();
    let mut scenario = Scenario::default();
    let mut materials = BTreeMap::new();
    for i in r.children(0) {
        if kind != Kind::Scenario && syntax.elements()[i].name() == "physical_material" {
            if materials.len() >= 256 {
                issues.push(r.error(
                    i,
                    None,
                    "a definition supports at most 256 physical materials",
                ));
                break;
            }
            match r.physical_material(i) {
                Ok(material) => {
                    materials.entry(material.id.clone()).or_insert(material);
                }
                Err(issue) => issues.push(issue),
            }
        }
    }
    let link_uid = |i| {
        DefinitionUid::new(r.req(i, "uid")?)
            .map_err(|_| r.error(i, Some("uid"), "invalid linked definition UID"))
    };
    let mut joint_elements = Vec::new();
    let mut attachment_elements = Vec::new();
    let component_has_includes = kind == Kind::Component && r.named(0, "include").is_some();
    let mut component_values = BTreeMap::new();
    if kind == Kind::Component && !component_has_includes {
        let records = r.children(0);
        let (parameters, parameter_issues) = r.cad_parameters(
            records
                .iter()
                .copied()
                .filter(|&index| syntax.elements()[index].name() == "cad_parameter"),
            &component_values,
            Assembly::MAX_CAD_PARAMETERS,
        );
        component_values.extend(
            parameters
                .iter()
                .map(|p| (p.name.clone(), p.value.metres())),
        );
        system.cad_parameters = parameters;
        issues.extend(parameter_issues);
        system.sketches = r.component_sketches(&records, &component_values, &mut issues);
    }
    for i in r.children(0) {
        match syntax.elements()[i].name() {
            "procurement" if kind == Kind::Component => {
                set(r.procurement(i), &mut system.procurement, &mut issues);
            }
            "include" if kind == Kind::Scene => {
                collect(r.include(i, kind), &mut scene.occurrences, &mut issues);
            }
            "include" if kind == Kind::Scenario => set(
                r.include(i, kind).and_then(|include| {
                    if scenario.local_system.is_some() {
                        return Err(r.error(
                            i,
                            None,
                            "A Scenario places one owned System. Add other occurrences to its linked Scene.",
                        ));
                    }
                    if !matches!(include.reference, Reference::Owned(_)) {
                        return Err(r.error(
                            i,
                            Some("ownership"),
                            "A Scenario must place its owned System.",
                        ));
                    }
                    if include.expected_uid.is_none() {
                        return Err(r.error(
                            i,
                            Some("uid"),
                            "A Scenario subject requires the System's exact UID.",
                        ));
                    }
                    Ok(include)
                }),
                &mut scenario.local_system,
                &mut issues,
            ),
            "include" if kind.is_assembly() => {
                collect(r.include(i, kind), &mut integration.children, &mut issues);
            }
            "attachment" if kind.is_assembly() => match r.attachment(i) {
                Ok(attachment) => {
                    integration.attachments.push(attachment);
                    attachment_elements.push(i);
                }
                Err(issue) => issues.push(issue),
            },
            "host" if kind == Kind::System => set(
                (|| {
                    let component = RelativeOccurrencePath::parse(r.req(i, "component")?)
                        .ok_or_else(|| {
                            r.error(
                                i,
                                Some("component"),
                                "use an integrated Component occurrence path",
                            )
                        })?;
                    Ok(SystemHost {
                        component,
                        computing: r.id(i, "computing")?,
                    })
                })(),
                &mut integration.system_host,
                &mut issues,
            ),
            "driver" if kind == Kind::Component && r.named(0, "include").is_none() => set(
                (|| {
                    let configurations = r
                        .children(i)
                        .into_iter()
                        .filter(|n| syntax.elements()[*n].name() == "configuration")
                        .collect::<Vec<_>>();
                    if configurations.len() > 1 {
                        return Err(r.error(
                            i,
                            None,
                            "a Driver has at most one captured configuration",
                        ));
                    }
                    let configuration = configurations
                        .first()
                        .map(|&node| r.driver_configuration(node))
                        .transpose()?;
                    let manifest = r.req(i, "manifest")?;
                    if manifest != DRIVER_MANIFEST {
                        return Err(r.error(i, Some("manifest"), "Driver source must be driver/Cargo.toml beside this Component. Move the Cargo package into driver/."));
                    }
                    let mut hardware_requirements = Vec::new();
                    for node in r.children(i) {
                        if syntax.elements()[node].name() != "hardware_requirement" {
                            continue;
                        }
                        hardware_requirements.push(HardwareRequirement {
                            id: r.id(node, "id")?,
                            interface: r.id(node, "interface")?,
                            kind: r.interface_kind(node)?,
                        });
                    }
                    Ok(Driver {
                        manifest: DRIVER_MANIFEST.to_string(),
                        tick_ns: r.integer(i, "tick_ns", None, true)?,
                        memory_bytes: r.integer(i, "memory_bytes", None, true)?,
                        fuel_per_callback: r.integer(i, "fuel_per_callback", None, true)?,
                        configuration,
                        hardware_requirements,
                    })
                })(),
                &mut integration.driver,
                &mut issues,
            ),
            "driver_configuration" if kind == Kind::System => {
                let result = (|| {
                    let component = RelativeOccurrencePath::parse(r.req(i, "component")?)
                        .ok_or_else(|| {
                            r.error(
                                i,
                                Some("component"),
                                "use a Component occurrence path such as arm/shoulder",
                            )
                        })?;
                    if integration.driver_configurations.contains_key(&component) {
                        return Err(r.error(
                            i,
                            Some("component"),
                            "a Component occurrence has at most one Driver configuration override",
                        ));
                    }
                    let configuration = r.driver_configuration(i)?;
                    integration
                        .driver_configurations
                        .insert(component, configuration);
                    Ok(())
                })();
                if let Err(issue) = result {
                    issues.push(issue);
                }
            }
            "requirement" if kind.is_assembly() => {
                collect(r.boundary(i), &mut integration.requirements, &mut issues)
            }
            "provider" if kind.is_assembly() => {
                collect(r.boundary(i), &mut integration.providers, &mut issues)
            }
            "assign" if kind.is_assembly() => {
                collect(r.assignment(i), &mut integration.assignments, &mut issues)
            }
            "solid" if kind == Kind::Component => collect(
                r.solid(i, &materials, &system.sketches, &component_values),
                &mut system.solids,
                &mut issues,
            ),
            "sketch" | "cad_parameter" if component_has_includes => issues.push(r.error(
                i,
                None,
                "Sketches and CAD parameters belong to integrated Components",
            )),
            "sketch" | "cad_parameter" if kind == Kind::Component => {}
            "joint" if kind == Kind::Component => {
                let parsed = r.joint(i);
                if parsed.is_ok() {
                    joint_elements.push(i);
                }
                collect(parsed, &mut system.joints, &mut issues);
            }
            "primary" if kind.is_assembly() => set(
                (|| match (r.attr(i, "body"), r.attr(i, "child")) {
                    (Some(_), None) if kind == Kind::Component => {
                        Ok(Primary::Body(r.id(i, "body")?))
                    }
                    (Some(_), None) => Err(r.error(
                        i,
                        Some("body"),
                        "A System chooses its primary body from an included Component",
                    )),
                    (None, Some(_)) => Ok(Primary::Child(r.instance(i, "child")?)),
                    _ => Err(r.error(
                        i,
                        None,
                        "primary requires exactly one local body or direct child",
                    )),
                })(),
                &mut system.primary,
                &mut issues,
            ),
            "power" if kind == Kind::Component => match (|| {
                let source = match (r.attr(i, "battery"), r.attr(i, "inherit")) {
                    (Some(_), None) => PowerSource::Battery(r.id(i, "battery")?),
                    (None, Some("true")) => PowerSource::Inherit,
                    (None, None) => PowerSource::Automatic,
                    _ => {
                        return Err(r.error(
                            i,
                            None,
                            "Select one local Battery or use inherit=\"true\" to disable standalone power",
                        ));
                    }
                };
                Ok(Power { source })
            })() {
                Ok(power) => system.power = power,
                Err(issue) => issues.push(issue),
            },
            "battery" if kind == Kind::Component => collect(
                (|| {
                    let capacity_j = r.positive(i, "capacity_j", None)?;
                    let initial_j = r.nonnegative(i, "initial_j", capacity_j)?;
                    if initial_j > capacity_j {
                        return Err(r.error(
                            i,
                            Some("initial_j"),
                            "stored energy exceeds capacity",
                        ));
                    }
                    Ok(Battery {
                        id: r.id(i, "id")?,
                        body: r.attr(i, "body").map(|_| r.id(i, "body")).transpose()?,
                        capacity_j,
                        initial_j,
                        maximum_w: r.positive(i, "max_w", None)?,
                        voltage: r.positive(i, "voltage", None)?,
                        configurable: r.boolean(i, "configurable", false)?,
                    })
                })(),
                &mut system.batteries,
                &mut issues,
            ),
            "charge_port" if kind == Kind::Component => collect(
                (|| {
                    let role = match r.req(i, "role")? {
                        "source" => ChargeRole::Source,
                        "receiver" => ChargeRole::Receiver,
                        _ => {
                            return Err(r.error(
                                i,
                                Some("role"),
                                "Dock port role must be source or receiver",
                            ));
                        }
                    };
                    let reach = r.positive(i, "reach", None)?;
                    let alignment = r.nonnegative(i, "alignment", 0.1)?;
                    let maximum_speed = r.nonnegative(i, "max_speed", 0.02)?;
                    if !(1e-9..=1.).contains(&reach)
                        || alignment > core::f64::consts::FRAC_PI_2
                        || maximum_speed > 1.
                    {
                        return Err(r.error(i, None, "Qualified dock limits: reach 1e-9 to 1 m, alignment at most pi/2 rad, approach speed at most 1 m/s"));
                    }
                    Ok(ChargePort {
                        id: r.id(i, "id")?,
                        body: r.id(i, "body")?,
                        storage: match (r.attr(i,"battery"),r.attr(i,"storage")) {
                            (Some(_),None)=>ChargeStorage::Local(r.id(i,"battery")?),
                            (None,None)=>ChargeStorage::SystemPower,
                            (None,Some("integrated"))=>ChargeStorage::Integrated,
                            _=>return Err(r.error(i,Some("storage"),"Use the System battery, a named local battery, or storage=integrated")),
                        },
                        role,
                        pose: r.pose(i, "position", "rotation")?,
                        maximum_w: r.positive(i, "max_w", None)?,
                        reach,
                        alignment,
                        maximum_speed,
                    })
                })(),
                &mut system.charge_ports,
                &mut issues,
            ),
            "contact_sensor" if kind == Kind::Component => collect(
                (|| {
                    let period_ns = r.integer(i, "period_ns", None, true)?;
                    let freshness_ns = r.integer(i, "freshness_ns", None, true)?;
                    if freshness_ns < period_ns {
                        return Err(r.error(
                            i,
                            Some("freshness_ns"),
                            "sample freshness must cover its period",
                        ));
                    }
                    let force = r
                        .attr(i, "range_n")
                        .map(|_| -> Result<_> {
                            let axis = r.array(i, "axis", Some([0., 0., 1.]))?;
                            let norm = axis.iter().map(|v| v * v).sum::<f64>();
                            if !norm.is_finite() || (norm - 1.).abs() > 1e-9 {
                                return Err(r.error(
                                    i,
                                    Some("axis"),
                                    "Contact force sensing axis must be normalized",
                                ));
                            }
                            Ok(ContactForce {
                                axis,
                                range_n: r.positive(i, "range_n", None)?,
                            })
                        })
                        .transpose()?;
                    if force.is_none() && r.attr(i, "axis").is_some() {
                        return Err(r.error(
                            i,
                            Some("axis"),
                            "Set range_n to enable contact force sensing",
                        ));
                    }
                    Ok(ContactSensor {
                        id: r.id(i, "id")?,
                        body: r.id(i, "body")?,
                        against: r.attr(i, "against").map(|_| r.id(i, "against")).transpose()?,
                        period_ns,
                        freshness_ns,
                        power_w: r.nonnegative(i, "power_w", 0.)?,
                        force,
                    })
                })(),
                &mut system.contact_sensors,
                &mut issues,
            ),
            sensor_element @ ("range_sensor" | "camera") if kind == Kind::Component => collect(
                (|| {
                    let period_ns = r.integer(i, "period_ns", None, true)?;
                    let freshness_ns = r.integer(i, "freshness_ns", None, true)?;
                    let min_m = r.nonnegative(i, "min_m", 0.)?;
                    let max_m = r.positive(i, "max_m", None)?;
                    let camera = if sensor_element == "camera" {
                        let kind = match r.req(i, "format")? {
                            "depth" => CameraKind::Depth,
                            "rgb" => CameraKind::Rgb,
                            _ => return Err(r.error(i, Some("format"), "Expected depth or rgb")),
                        };
                        let width = u16::try_from(r.integer(i, "width", None, true)?)
                            .map_err(|_| r.error(i, Some("width"), "Invalid image width"))?;
                        let height = u16::try_from(r.integer(i, "height", None, true)?)
                            .map_err(|_| r.error(i, Some("height"), "Invalid image height"))?;
                        let stereo = r.attr(i, "stereo").map(|_| {
                            let [baseline_m, focal_px, disparity_step_px] =
                                r.array(i, "stereo", None)?;
                            let model = StereoDepth { baseline_m, focal_px, disparity_step_px };
                            if kind != CameraKind::Depth || !model.valid() {
                                return Err(r.error(i, Some("stereo"),
                                    "Use a depth camera with valid stereo baseline, native focal length and disparity step"));
                            }
                            Ok(model)
                        }).transpose()?;
                        let model = CameraModel {
                            stereo,
                            kind,
                            width,
                            height,
                            intrinsics: r.array(i, "intrinsics", None)?,
                        };
                        if !model.valid() {
                            return Err(r.error(
                                i,
                                None,
                                "Use bounded camera dimensions and valid pinhole intrinsics",
                            ));
                        }
                        Some(model)
                    } else {
                        None
                    };
                    let rays = r.integer(i, "rays", Some(1), true)?;
                    let field_of_view_deg = r.nonnegative(i, "field_of_view_deg", 0.)?;
                    let delay_ns = r.integer(i, "delay_ns", Some(0), false)?;
                    let range_measurement = RangeMeasurement {
                        resolution_m: r.nonnegative(i, "resolution_m", 0.)?,
                        error_m: r.nonnegative(i, "error_m", 0.)?,
                        error_ratio: r.nonnegative(i, "error_ratio", 0.)?,
                    };
                    if delay_ns >= freshness_ns || delay_ns / period_ns >= 32 {
                        return Err(r.error(i, Some("delay_ns"),
                            "Delivery delay must be below freshness and keep at most 32 pending samples"));
                    }
                    if !range_measurement.valid(max_m) {
                        return Err(r.error(i, None, "Use a zero or positive range resolution up to the maximum distance, bounded absolute error, and relative error within 0..1"));
                    }
                    if freshness_ns < period_ns {
                        return Err(r.error(
                            i,
                            Some("freshness_ns"),
                            "Sample freshness must cover its period",
                        ));
                    }
                    if !(min_m < max_m && max_m <= 2000.) {
                        return Err(r.error(
                            i,
                            Some("max_m"),
                            "Use increasing sensing limits up to 2000 m",
                        ));
                    }
                    if camera.is_some_and(|model| model.kind == CameraKind::Depth && max_m > 65.) {
                        return Err(r.error(
                            i,
                            Some("max_m"),
                            "Depth camera maximum distance is 65 m",
                        ));
                    }
                    if rays > phoxal::physical::MAX_SCAN_RAYS as u64
                        || rays == 1 && field_of_view_deg != 0.
                        || rays > 1 && !(0. < field_of_view_deg && field_of_view_deg <= 360.)
                    {
                        return Err(r.error(i, Some("rays"), "Use one ray or a bounded planar scan with a field of view up to 360 degrees"));
                    }
                    Ok(PerceptionSensor {
                        id: r.id(i, "id")?,
                        body: r.id(i, "body")?,
                        pose: r.pose(i, "position", "rotation")?,
                        period_ns,
                        freshness_ns,
                        power_w: r.nonnegative(i, "power_w", 0.)?,
                        min_m,
                        max_m,
                        rays: rays as u16,
                        field_of_view_deg,
                        delay_ns,
                        range_measurement,
                        camera,
                    })
                })(),
                &mut system.perception_sensors,
                &mut issues,
            ),
            "light" if kind == Kind::Component => collect(
                (|| {
                    if r.req(i, "model")? != "indicator" {
                        return Err(r.error(
                            i,
                            Some("model"),
                            "Expected an indicator Light output. LightSensor models are unavailable.",
                        ));
                    }
                    let color = r.array(i, "color", None)?;
                    if color.iter().any(|v| !(0. ..=1.).contains(v)) {
                        return Err(r.error(
                            i,
                            Some("color"),
                            "indicator RGB values must be within 0..1",
                        ));
                    }
                    let beam = if [
                        "peak_cd",
                        "half_intensity_deg",
                        "range_m",
                        "emitter_radius_m",
                    ]
                    .iter()
                    .any(|field| r.attr(i, field).is_some())
                    {
                        let half_intensity_deg = r.number(i, "half_intensity_deg", None)?;
                        if !(1. ..=40.).contains(&half_intensity_deg) {
                            return Err(r.error(
                                i,
                                Some("half_intensity_deg"),
                                "Expected an angle within 1..40 degrees",
                            ));
                        }
                        Some(LightBeam {
                            peak_cd: r.positive(i, "peak_cd", None)?,
                            half_intensity_deg,
                            range_m: r.positive(i, "range_m", None)?,
                            emitter_radius_m: r.nonnegative(i, "emitter_radius_m", 0.)?,
                        })
                    } else {
                        None
                    };
                    Ok(Light {
                        id: r.id(i, "id")?,
                        body: r.id(i, "body")?,
                        pose: r.pose(i, "position", "rotation")?,
                        color,
                        power_w: r.positive(i, "power_w", None)?,
                        beam,
                    })
                })(),
                &mut system.lights,
                &mut issues,
            ),
            "vacuum" if kind == Kind::Component => collect(
                (|| {
                    let bounded = |field, upper, unit| {
                        let value = r.positive(i, field, None)?;
                        if value > upper {
                            return Err(r.error(
                                i,
                                Some(field),
                                &format!("Vacuum {field} must be at most {upper} {unit}"),
                            ));
                        }
                        Ok(value)
                    };
                    let engage_ns = r.integer(i, "engage_ns", None, true)?;
                    if engage_ns > Vacuum::MAX_ENGAGE_NS {
                        return Err(r.error(
                            i,
                            Some("engage_ns"),
                            "Vacuum engagement delay must be at most 60 s",
                        ));
                    }
                    Ok(Vacuum {
                        id: r.id(i, "id")?,
                        body: r.id(i, "body")?,
                        pose: r.pose(i, "position", "rotation")?,
                        radius: bounded("radius", Vacuum::MAX_RADIUS_M, "m")?,
                        max_force_n: bounded("max_force_n", Vacuum::MAX_FORCE_N, "N")?,
                        engage_ns,
                        power_w: bounded("power_w", Vacuum::MAX_POWER_W, "W")?,
                    })
                })(),
                &mut system.vacuums,
                &mut issues,
            ),
            "imu" if kind == Kind::Component => collect(
                (|| {
                    if r.req(i, "model")? != "ideal" {
                        return Err(r.error(i, Some("model"), "Only the ideal six-axis IMU model is supported; attitude, compass and noise models are unavailable"));
                    }
                    let period_ns = r.integer(i, "period_ns", None, true)?;
                    let freshness_ns = r.integer(i, "freshness_ns", None, true)?;
                    if freshness_ns < period_ns {
                        return Err(r.error(
                            i,
                            Some("freshness_ns"),
                            "sample freshness must cover its period",
                        ));
                    }
                    Ok(Imu {
                        id: r.id(i, "id")?,
                        body: r.id(i, "body")?,
                        pose: r.pose(i, "position", "rotation")?,
                        period_ns,
                        freshness_ns,
                        power_w: r.nonnegative(i, "power_w", 0.)?,
                        measurement: r.measurement(i, period_ns, freshness_ns)?,
                    })
                })(),
                &mut system.imus,
                &mut issues,
            ),
            "computing" if kind == Kind::Component => collect(
                (|| {
                    let target = if ["os", "arch", "environment", "rust_target"]
                        .iter()
                        .any(|field| r.attr(i, field).is_some())
                    {
                        Some(HostTarget {
                            os: r.id(i, "os")?,
                            arch: r.id(i, "arch")?,
                            environment: r.id(i, "environment")?,
                            rust_target: r.id(i, "rust_target")?,
                        })
                    } else {
                        None
                    };
                    Ok(Computing {
                        id: r.id(i, "id")?,
                        body: r.attr(i, "body").map(|_| r.id(i, "body")).transpose()?,
                        profile: r.req(i, "profile")?.to_string(),
                        target,
                    })
                })(),
                &mut system.computing,
                &mut issues,
            ),
            "interface" if kind == Kind::Component => collect(
                (|| {
                    let kind = r.interface_kind(i)?;
                    let usb_role = match (kind, r.attr(i, "role")) {
                        (InterfaceKind::Usb, Some("host")) => Some(UsbRole::Host),
                        (InterfaceKind::Usb, Some("device")) => Some(UsbRole::Device),
                        (InterfaceKind::Usb, _) => {
                            return Err(r.error(
                                i,
                                Some("role"),
                                "USB requires a host or device role",
                            ));
                        }
                        (_, Some(_)) => {
                            return Err(r.error(
                                i,
                                Some("role"),
                                "Only USB interfaces declare a role",
                            ));
                        }
                        _ => None,
                    };
                    let host = r.attr(i, "host").map(|_| r.id(i, "host")).transpose()?;
                    if usb_role == Some(UsbRole::Device) && host.is_some() {
                        return Err(r.error(
                            i,
                            Some("host"),
                            "A USB device port cannot supply a physical Host",
                        ));
                    }
                    Ok(PhysicalInterface {
                        id: r.id(i, "id")?,
                        kind,
                        host,
                        usb_role,
                    })
                })(),
                &mut system.connectivity.interfaces,
                &mut issues,
            ),
            "interface_route" if kind == Kind::Component => collect(
                (|| {
                    Ok(InterfaceRoute {
                        id: r.id(i, "id")?,
                        from: r.id(i, "from")?,
                        to: r.id(i, "to")?,
                    })
                })(),
                &mut system.connectivity.routes,
                &mut issues,
            ),
            "wire" if kind == Kind::System => collect(
                (|| {
                    Ok(Wire {
                        id: r.id(i, "id")?,
                        from: r.interface_ref(i, "from")?,
                        to: r.interface_ref(i, "to")?,
                    })
                })(),
                &mut system.connectivity.wires,
                &mut issues,
            ),
            "expose" if kind == Kind::Component => collect(
                (|| {
                    Ok(ExposedParameter {
                        name: r.req(i, "name")?.to_string(),
                        joint: r.id(i, "joint")?,
                    })
                })(),
                &mut system.parameters,
                &mut issues,
            ),
            "frame" if kind == Kind::Scene => collect(
                (|| {
                    let pose = r.pose(i, "position", "rotation")?;
                    let bound = phoxal::scenario::RuntimePose::MAX_POSITION_M;
                    if pose
                        .position
                        .iter()
                        .any(|coordinate| coordinate.abs() > bound)
                    {
                        return Err(r.error(
                            i,
                            Some("position"),
                            "frame position must be within ±10,000 m per axis",
                        ));
                    }
                    Ok(SceneFrame {
                        id: r.id(i, "id")?,
                        label: r.attr(i, "label").map(ToString::to_string),
                        pose,
                    })
                })(),
                &mut scene.frames,
                &mut issues,
            ),
            "environment" if kind == Kind::Scene => match (|| {
                let default = WorldLighting::default();
                let exposure_ev = r.number(i, "exposure_ev", Some(default.exposure_ev))?;
                if !(-4. ..=20.).contains(&exposure_ev) {
                    return Err(r.error(
                        i,
                        Some("exposure_ev"),
                        "Expected exposure within -4..20 EV",
                    ));
                }
                let elevation_deg =
                    r.number(i, "sun_elevation_deg", Some(default.elevation_deg))?;
                if !(-90. ..=90.).contains(&elevation_deg) {
                    return Err(r.error(
                        i,
                        Some("sun_elevation_deg"),
                        "Expected an angle within -90..90 degrees",
                    ));
                }
                let step_ns = r.step_ns(i, Some(scene.environment.step_ns))?;
                Ok(Environment {
                    gravity: r.array(i, "gravity", Some(scene.environment.gravity))?,
                    step_ns,
                    solver: match r.attr(i, "solver").unwrap_or("standard") {
                        "standard" => SolverQuality::Standard,
                        "high" => SolverQuality::High,
                        _ => {
                            return Err(r.error(
                                i,
                                Some("solver"),
                                "solver must be standard or high",
                            ));
                        }
                    },
                    seed: r.integer(i, "seed", Some(1), false)?,
                    ground: r.boolean(i, "ground", true)?,
                    ground_material: r.material_ref(i, &materials)?,
                    lighting: WorldLighting {
                        sun_lux: r.nonnegative(i, "sun_lux", default.sun_lux)?,
                        azimuth_deg: r.number(i, "sun_azimuth_deg", Some(default.azimuth_deg))?,
                        elevation_deg,
                        shadows: r.boolean(i, "sun_shadows", default.shadows)?,
                        ambient: r.nonnegative(i, "ambient_light", default.ambient)?,
                        background: r.nonnegative(i, "sky_brightness", default.background)?,
                        exposure_ev,
                    },
                })
            })() {
                Ok(v) => scene.environment = v,
                Err(e) => issues.push(e),
            },
            "template" if kind == Kind::Scenario => set(
                (|| {
                    let reference = match (r.attr(i, "path"), r.attr(i, "dependency")) {
                        (Some(_), None) => {
                            super::SceneReference::Local(r.req(i, "path")?.to_string())
                        }
                        (None, Some(_)) => {
                            super::SceneReference::Library(r.instance(i, "dependency")?)
                        }
                        _ => {
                            return Err(r.error(
                                i,
                                None,
                                "Choose one local Scene path or Project Library dependency",
                            ));
                        }
                    };
                    Ok(SourceLink {
                        reference,
                        uid: link_uid(i)?,
                        step_ns: r
                            .attr(i, "step_ns")
                            .map(|_| r.step_ns(i, None))
                            .transpose()?,
                    })
                })(),
                &mut scenario.template,
                &mut issues,
            ),
            "spawn_template" if kind == Kind::Scenario => collect(
                (|| {
                    if scenario.spawn_templates.len() >= phoxal::scenario::MAX_SPAWN_TEMPLATES {
                        return Err(r.error(
                            i,
                            None,
                            "a Scenario supports up to 32 spawn templates",
                        ));
                    }
                    Ok(SpawnTemplate {
                        id: r.instance(i, "id")?,
                        path: r.req(i, "path")?.to_string(),
                        uid: link_uid(i)?,
                    })
                })(),
                &mut scenario.spawn_templates,
                &mut issues,
            ),
            "override" if kind == Kind::Scenario => collect(
                (|| {
                    let mut parameters = BTreeMap::new();
                    for child in r.children(i) {
                        if syntax.elements()[child].name() != "parameter" {
                            continue;
                        }
                        if parameters
                            .insert(
                                r.req(child, "name")?.to_string(),
                                r.req(child, "value")?.to_string(),
                            )
                            .is_some()
                        {
                            return Err(r.error(child, None, "duplicate occurrence parameter"));
                        }
                    }
                    Ok(PlacementOverride {
                        occurrence: r.instance(i, "occurrence")?,
                        pose: (r.attr(i, "position").is_some() || r.attr(i, "rotation").is_some())
                            .then(|| r.pose(i, "position", "rotation"))
                            .transpose()?,
                        placement: r
                            .attr(i, "placement")
                            .map(|_| r.placement(i, Kind::Scenario))
                            .transpose()?,
                        parameters,
                    })
                })(),
                &mut scenario.overrides,
                &mut issues,
            ),
            "program" if kind == Kind::Scenario => set(
                (|| {
                    Ok(TestProgram {
                        id: r.id(i, "id")?,
                        manifest: r.req(i, "manifest")?.to_string(),
                        timeout_ns: r.integer(i, "timeout_ns", None, true)?,
                    })
                })(),
                &mut scenario.program,
                &mut issues,
            ),
            _ => {}
        }
    }
    let bodies: BTreeSet<_> = system.solids.iter().map(|s| &s.id).collect();
    if kind.is_assembly() {
        let declared_solids: BTreeSet<_> = r
            .children(0)
            .into_iter()
            .filter(|&i| syntax.elements()[i].name() == "solid")
            .filter_map(|i| r.id(i, "id").ok())
            .collect();
        for (joint, i) in system.joints.iter().zip(joint_elements) {
            if joint.a == joint.b
                || !declared_solids.contains(&joint.a)
                || !declared_solids.contains(&joint.b)
            {
                issues.push(r.error(i, None, "Joint endpoints must be two distinct local Solids"));
            }
        }
        for p in &system.parameters {
            if is_battery_parameter(&p.name) {
                issues.push(r.error(
                    0,
                    None,
                    "battery_charge and battery_capacity_j are reserved for configurable batteries",
                ));
            }
            if !system
                .joints
                .iter()
                .any(|j| j.id == p.joint && j.kind != JointKind::Fixed)
            {
                issues.push(r.error(
                    0,
                    None,
                    "exposed initial coordinate requires a local moving Joint",
                ));
            }
        }
        let mut exposed = BTreeSet::new();
        for p in &system.parameters {
            if !exposed.insert(&p.name) {
                issues.push(r.error(0, None, "duplicate exposed parameter name"));
            }
        }
        if let Some(Primary::Body(body)) = &system.primary
            && !bodies.contains(body)
        {
            issues.push(r.error(0, None, "primary interface must target a local Solid"));
        }
        for battery in &system.batteries {
            if battery
                .body
                .as_ref()
                .is_some_and(|body| !bodies.contains(body))
            {
                issues.push(r.error(0, None, "Battery must target a local Solid"));
            }
        }
        let mut charging_batteries = BTreeSet::new();
        for port in &system.charge_ports {
            let i = syntax
                .elements()
                .iter()
                .position(|e| {
                    e.attribute("id")
                        .is_some_and(|a| a.value() == port.id.as_str())
                })
                .unwrap();
            if !bodies.contains(&port.body) {
                issues.push(r.error(i, Some("body"), "Dock port must target a local Solid"));
            }
            if let ChargeStorage::Local(battery) = &port.storage {
                if !system.batteries.iter().any(|b| &b.id == battery) {
                    issues.push(r.error(i,Some("battery"),"Dock port local storage requires a local Battery; use an integrated charging-storage endpoint for explicit System composition"));
                }
                if !charging_batteries.insert(battery) {
                    issues.push(r.error(
                        i,
                        Some("battery"),
                        "Qualified dock supports one port per local Battery",
                    ));
                }
            }
        }
        for sensor in &system.contact_sensors {
            if !bodies.contains(&sensor.body) {
                issues.push(r.error(0, None, "ContactSensor must target a local Solid"));
            }
            if let Some(against) = &sensor.against {
                let message = if against == &sensor.body || !bodies.contains(against) {
                    Some("choose a different local Solid to measure contact against")
                } else if system.excludes_local_contact(&sensor.body, against) {
                    Some("enable collision on the Joint connecting the two contact Solids")
                } else {
                    None
                };
                if let Some(message) = message {
                    let element = r
                        .children(0)
                        .into_iter()
                        .find(|&element| r.attr(element, "id") == Some(sensor.id.as_str()))
                        .unwrap_or(0);
                    issues.push(r.error(element, Some("against"), message));
                }
            }
        }
        for sensor in &system.perception_sensors {
            if !bodies.contains(&sensor.body) {
                issues.push(r.error(0, None, "Range sensor must target a local Solid"));
            }
        }
        if system
            .perception_sensors
            .iter()
            .filter(|sensor| sensor.camera.is_none())
            .map(|sensor| usize::from(sensor.rays))
            .sum::<usize>()
            > phoxal::physical::MAX_RANGE_RETURNS_PER_DRIVER
        {
            issues.push(r.error(
                0,
                None,
                "System range sensors exceed the per-boundary ray budget",
            ));
        }
        if system
            .perception_sensors
            .iter()
            .filter_map(|sensor| sensor.camera)
            .map(CameraModel::pixel_count)
            .sum::<usize>()
            > phoxal::physical::MAX_NATIVE_CAMERA_PIXELS
        {
            issues.push(r.error(
                0,
                None,
                "System cameras exceed the per-boundary pixel budget",
            ));
        }
        for light in &system.lights {
            if !bodies.contains(&light.body) {
                issues.push(r.error(0, None, "Light must target a local Solid"));
            }
        }
        for vacuum in &system.vacuums {
            if !bodies.contains(&vacuum.body) {
                issues.push(r.error(0, None, "Vacuum must target a local Solid"));
            }
        }
        for sensor in &system.imus {
            if !bodies.contains(&sensor.body) {
                issues.push(r.error(0, None, "IMU must target a local Solid"));
            }
        }
        for computing in &system.computing {
            if computing
                .body
                .as_ref()
                .is_some_and(|body| !bodies.contains(body))
            {
                issues.push(r.error(0, None, "Computing must target a local Solid"));
            }
        }
    }
    let children: BTreeSet<_> = integration.children.iter().map(|c| &c.id).collect();
    if kind == Kind::Component {
        let has_includes = component_has_includes;
        for index in r.children(0) {
            match syntax.elements()[index].name() {
                "mount" if !has_includes => collect(
                    (|| {
                        let body = r.id(index, "body")?;
                        if !bodies.contains(&body) {
                            return Err(r.error(index, Some("body"), "Mount must name a local Solid"));
                        }
                        Ok(Mount {
                            id: r.id(index, "id")?,
                            body,
                            placement: r.mount_placement(index)?,
                        })
                    })(),
                    &mut system.mounts,
                    &mut issues,
                ),
                "mount" => issues.push(r.error(
                    index,
                    None,
                    "Mount frames belong to integrated Components. Expose a child Mount on a composite Component.",
                )),
                "mount_export" if has_includes => collect(
                    (|| {
                        let child = r.instance(index, "child")?;
                        if !children.contains(&child) {
                            return Err(r.error(index, Some("child"), "Mount export must name a direct child"));
                        }
                        Ok(MountExport {
                            id: r.id(index, "id")?,
                            child,
                            mount: r.id(index, "mount")?,
                        })
                    })(),
                    &mut system.mount_exports,
                    &mut issues,
                ),
                "mount_export" => issues.push(r.error(
                    index,
                    None,
                    "Mount exports belong to composite Components.",
                )),
                "sketch" | "cad_parameter" => {},
                name if !children.is_empty()
                    && !super::vocabulary::component_composition_record(name) =>
                {
                    issues.push(r.error(
                        index,
                        None,
                        "A composite Component contains only Component occurrences, rigid attachments, Mount exports and a child primary",
                    ));
                }
                _ => {}
            }
        }
        if !children.is_empty() && matches!(system.primary, Some(Primary::Body(_))) {
            issues.push(r.error(
                0,
                None,
                "A composite Component chooses its primary body from an included Component",
            ));
        }
    }
    if let PowerSource::Battery(id) = &system.power.source
        && !system.batteries.iter().any(|battery| &battery.id == id)
    {
        issues.push(r.error(
            0,
            None,
            "Component Power must select an existing local Battery",
        ));
    }
    if let Some(Primary::Child(child)) = &system.primary
        && !children.contains(child)
    {
        issues.push(r.error(0, None, "primary forwarding must name a direct child"));
    }
    for (attachment, index) in integration.attachments.iter().zip(attachment_elements) {
        for (field, endpoint) in [("a", &attachment.a), ("b", &attachment.b)] {
            if !endpoint
                .child()
                .is_some_and(|child| children.contains(child))
            {
                issues.push(match endpoint {
                    Endpoint::Mount { child, .. } => r.error(
                        index,
                        Some(field),
                        &format!("Mount endpoint requires a direct child named {child}"),
                    ),
                    _ => r.error(
                        0,
                        None,
                        "Attachment endpoints must belong to included Components",
                    ),
                });
            }
        }
    }
    if kind == Kind::Component
        && let Some(element) = r
            .children(0)
            .into_iter()
            .find(|i| syntax.elements()[*i].name() == "simulation")
    {
        if integration.driver.is_none() {
            issues.push(r.error(
                element,
                None,
                "simulation mappings require a Driver workspace",
            ));
        }
        system.simulation_mappings = simulation_mappings(&r, element, &system, &mut issues);
    }
    let definition = match kind {
        Kind::Component | Kind::System => {
            if kind == Kind::System {
                composition::parse(&r, &mut integration, &mut issues);
            }
            system.integration = integration;
            Definition::Assembly(Box::new(system))
        }
        Kind::Scene => Definition::Scene(scene),
        Kind::Behavior => Definition::Behavior {
            entry: match composition::entry(&r, 0) {
                Ok(entry) => Some(entry),
                Err(issue) => {
                    issues.push(issue);
                    None
                }
            },
        },
        Kind::Scenario => {
            composition::parse_scenario(&r, &mut scenario, &mut issues);
            if scenario.local_system.is_none() {
                issues.push(r.error(0, None, "Place the Scenario's owned System."));
            }
            if scenario.template.is_none() {
                issues.push(r.error(0, None, "Choose the Scene this Scenario exercises"));
            }
            Definition::Scenario(Box::new(scenario))
        }
    };
    Ok(SourceDocument::new(
        syntax, header, definition, materials, issues,
    ))
}

/// Parse Studio's bundled read-only catalog.
pub fn material_presets(source: &str) -> core::result::Result<Vec<MaterialDefinition>, Diagnostic> {
    let syntax = Syntax::parse(source)?;
    let reader = Reader(&syntax);
    let elements = syntax.elements();
    if elements[0].name() != "physical_materials"
        || reader.attr(0, "schema") != Some(SCHEMA_VERSION)
        || elements[0].attributes().len() != 1
        || elements.len() < 2
        || elements.len() > 257
        || syntax
            .texts()
            .iter()
            .any(|text| !text.value().trim().is_empty())
    {
        return Err(syntax.diagnostic(0, "expected a schema 1 physical material catalog"));
    }
    let mut ids = BTreeSet::new();
    let mut names = BTreeSet::new();
    let mut presets = Vec::new();
    for (i, element) in elements.iter().enumerate().skip(1) {
        if element.name() != "physical_material"
            || element.parent() != Some(0)
            || element.attributes().iter().any(|a| {
                ![
                    "id",
                    "name",
                    "density",
                    "friction",
                    "restitution",
                    "provenance",
                    "appearance_color",
                ]
                .contains(&a.name())
            })
        {
            return Err(syntax.diagnostic(i, "expected a physical material preset"));
        }
        let mut material = reader
            .physical_material(i)
            .map_err(|error| error.diagnostic)?;
        if !ids.insert(material.id.clone()) || !names.insert(material.name.to_lowercase()) {
            return Err(syntax.diagnostic(i, "preset ID and name must be unique"));
        }
        material.preset = Some(material.id.clone());
        presets.push(material);
    }
    presets.sort_by_cached_key(|preset| preset.name.to_lowercase());
    Ok(presets)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_scenario_include_does_not_replace_the_subject() {
        let document = SourceDocument::parse(
            r#"<scenario schema="1" uid="uid://fnhxeciiszme4lfl2ihzxdmwy4" name="Ground trial">
  <template path="ground.scene.xml" uid="uid://oj5c7gcnivjuzbxzb6eosbn7em"/>
  <include id="robot" path="system.xml" uid="uid://5kxlp5nn345u4vx2izkwd6wbve" ownership="owned"/>
  <include id="barrier" path="barrier.system.xml" uid="uid://wzxehhdqhnhn3icibe7iedvxqm" ownership="owned"/>
</scenario>"#,
        )
        .unwrap();
        let Definition::Scenario(scenario) = document.definition() else {
            panic!("expected a Scenario");
        };
        assert_eq!(scenario.local_system.as_ref().unwrap().id.as_str(), "robot");
        assert_eq!(document.issues().len(), 1);
        assert!(document.issues()[0].diagnostic.to_string().contains(
            "A Scenario places one owned System. Add other occurrences to its linked Scene."
        ));
    }
}
