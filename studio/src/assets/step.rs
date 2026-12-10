//! Native STEP operations receive private copies of the captured source.
use crate::{
    model::{Axis, GltfSettings, identity::ObjectId},
    source::{CadEdge, Pose},
};
use bevy::math::{DMat3, DQuat, DVec3};
use phoxal_geometry::{
    fastener::{self, Inspection},
    step_worker,
};
use std::{
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

pub(crate) const IMPORTER_UNAVAILABLE: &str = "The STEP importer is unavailable. Install phoxal-step-import beside Studio or set PHOXAL_STEP_IMPORTER to its path.";

fn importer() -> Result<PathBuf, String> {
    let executable = if cfg!(windows) {
        "phoxal-step-import.exe"
    } else {
        "phoxal-step-import"
    };
    let executable = std::env::var_os("PHOXAL_STEP_IMPORTER")
        .map(PathBuf::from)
        .or_else(|| Some(std::env::current_exe().ok()?.parent()?.join(executable)))
        .ok_or("Could not locate the Studio STEP importer")?;
    executable
        .canonicalize()
        .ok()
        .filter(|file| file.is_file())
        .ok_or_else(|| IMPORTER_UNAVAILABLE.into())
}

pub(super) struct PreparedStep {
    pub(super) mesh: Vec<u8>,
    pub(super) mass_report: String,
    pub(super) display_edges: String,
}

pub(super) struct EvaluatedCad {
    pub(super) source: Vec<u8>,
    pub(super) prepared: PreparedStep,
    pub(super) feature_preview: Option<Vec<u8>>,
}

#[derive(Debug)]
pub(crate) struct CadFailure {
    pub(crate) message: String,
    pub(crate) feature: Option<ObjectId>,
}

impl From<String> for CadFailure {
    fn from(message: String) -> Self {
        Self {
            message,
            feature: None,
        }
    }
}

impl From<&str> for CadFailure {
    fn from(message: &str) -> Self {
        message.to_owned().into()
    }
}

impl From<CadFailure> for String {
    fn from(failure: CadFailure) -> Self {
        failure.message
    }
}

pub(super) fn prepare(source: &[u8], cancel: &AtomicBool) -> Result<PreparedStep, String> {
    prepare_source(source, false, cancel)?.ok_or("STEP preparation did not return geometry".into())
}

/// Single closed solids enter the CAD evaluator. Assemblies retain their supplier geometry.
pub(super) fn prepare_assembly_import(
    source: &[u8],
    cancel: &AtomicBool,
) -> Result<Option<PreparedStep>, String> {
    prepare_source(source, true, cancel)
}

fn prepare_source(
    source: &[u8],
    classify_import: bool,
    cancel: &AtomicBool,
) -> Result<Option<PreparedStep>, String> {
    let scratch = tempfile::tempdir().map_err(|error| error.to_string())?;
    let input = scratch.path().join("source.step");
    let output = scratch.path().join("mesh.glb");
    let report = scratch.path().join("mass");
    let topology = classify_import.then(|| scratch.path().join("topology"));
    fs::write(&input, source).map_err(|error| error.to_string())?;
    run(
        scratch.path(),
        [
            OsString::from(if classify_import {
                "--prepare-import"
            } else {
                "--prepare"
            }),
            input.into_os_string(),
            output.clone().into_os_string(),
            report.clone().into_os_string(),
        ]
        .into_iter()
        .chain(topology.as_ref().map(|path| path.as_os_str().to_owned())),
        Duration::from_secs(30),
        cancel,
    )?;
    if let Some(topology) = topology {
        let reported = crate::file_io::read(&topology, 32).map_err(|error| error.to_string())?;
        match reported.as_slice() {
            b"single\n" => return Ok(None),
            b"assembly\n" => {}
            _ => return Err("The STEP worker returned an unknown import type.".into()),
        }
    }
    read_prepared(&output, &report).map(Some)
}

pub(super) fn evaluate(
    model: &str,
    base: Option<&[u8]>,
    preview: bool,
    cancel: &AtomicBool,
) -> Result<EvaluatedCad, CadFailure> {
    let scratch = tempfile::tempdir().map_err(|error| error.to_string())?;
    let input = scratch.path().join("model");
    let mesh = scratch.path().join("mesh.glb");
    let report = scratch.path().join("mass");
    let step = scratch.path().join("evaluated.step");
    let cue = preview.then(|| scratch.path().join("feature-preview"));
    fs::write(&input, model).map_err(|error| error.to_string())?;
    let base = base
        .map(|bytes| {
            let path = scratch.path().join("base.step");
            fs::write(&path, bytes).map_err(|error| error.to_string())?;
            Ok::<_, String>(path.into_os_string())
        })
        .transpose()?;
    run(
        scratch.path(),
        [
            OsString::from(if preview {
                "--evaluate-preview"
            } else {
                "--evaluate"
            }),
            input.into_os_string(),
            mesh.clone().into_os_string(),
            report.clone().into_os_string(),
            step.clone().into_os_string(),
        ]
        .into_iter()
        .chain(cue.as_ref().map(|path| path.as_os_str().to_owned()))
        .chain(base),
        Duration::from_secs(30),
        cancel,
    )
    .map_err(|message| CadFailure {
        message,
        feature: reported_feature(&report.with_extension("failure")),
    })?;
    let source = crate::file_io::read(&step, crate::imported::MAX_SOURCE_BYTES)
        .map_err(|error| format!("Could not read the evaluated CAD solid: {error}"))?;
    let feature_preview = cue
        .map(|path| crate::file_io::read(&path, crate::imported::MAX_SOURCE_BYTES))
        .transpose()
        .map_err(|error| format!("Could not read the CAD feature preview: {error}"))?;
    Ok(EvaluatedCad {
        source,
        prepared: read_prepared(&mesh, &report)?,
        feature_preview,
    })
}

fn reported_feature(path: &Path) -> Option<ObjectId> {
    let report = crate::file_io::read(path, 160).ok()?;
    let line = std::str::from_utf8(&report).ok()?;
    let id = line.strip_prefix("cad-failure-v1 ")?.strip_suffix('\n')?;
    ObjectId::new(id).ok()
}

fn read_prepared(output: &Path, report: &Path) -> Result<PreparedStep, String> {
    let mesh = crate::file_io::read(output, crate::imported::MAX_SOURCE_BYTES)
        .map_err(|error| format!("Could not read the derived STEP mesh: {error}"))?;
    let mass_report = crate::file_io::read(report, 1024)
        .map_err(|error| format!("Could not read the STEP mass report: {error}"))?;
    let mass_report =
        String::from_utf8(mass_report).map_err(|_| "Invalid STEP mass report text".to_string())?;
    let edges = output.with_extension("glb.edges");
    let display_edges = crate::file_io::read(&edges, crate::imported::MAX_DISPLAY_EDGE_BYTES)
        .map_err(|error| {
            format!("Could not read the CAD display edges. Rebuild or update the Studio STEP importer: {error}")
        })?;
    let display_edges = String::from_utf8(display_edges)
        .map_err(|_| "Invalid CAD display edge report text".to_string())?;
    Ok(PreparedStep {
        mesh,
        mass_report,
        display_edges,
    })
}

pub(crate) struct PlacedPart {
    source: Arc<[u8]>,
    transform: [f64; 12],
}

impl PlacedPart {
    pub(crate) fn new(
        source: Arc<[u8]>,
        settings: GltfSettings,
        pose: Pose,
    ) -> Result<Self, String> {
        Ok(Self {
            source,
            transform: transform(settings, pose)?,
        })
    }
}

fn transform(settings: GltfSettings, pose: Pose) -> Result<[f64; 12], String> {
    let [x, y, z] = settings.basis()?.map(DVec3::from_array);
    let basis = DMat3::from_cols(x, y, z).transpose();
    let rotation = DMat3::from_quat(DQuat::from_array(pose.rotation));
    let matrix = (rotation * basis * settings.unit_scale)
        .transpose()
        .to_cols_array_2d();
    // The native kernel works in millimetres. Authored placement is in metres.
    Ok(std::array::from_fn(|i| {
        let (row, col) = (i / 4, i % 4);
        if col == 3 {
            pose.position[row] * 1000.
        } else {
            matrix[row][col]
        }
    }))
}

pub(super) struct ExportPart {
    pub(super) name: String,
    pub(super) geometry: ExportGeometry,
    pub(super) settings: GltfSettings,
    pub(super) pose: Pose,
}

pub(super) enum ExportGeometry {
    Step(Arc<[u8]>),
    Box([f64; 3]),
    Sphere(f64),
    Cylinder { radius: f64, length: f64 },
    Capsule { radius: f64, length: f64 },
}

pub(super) const MAX_EXPORT_PARTS: usize = 128;

#[derive(Clone, Copy)]
pub(super) enum ExportKind {
    Assembly,
    Part,
    Mesh,
}

pub(super) fn export(
    name: &str,
    parts: &[ExportPart],
    kind: ExportKind,
    cancel: &AtomicBool,
) -> Result<Vec<u8>, String> {
    let scratch = tempfile::tempdir().map_err(|error| error.to_string())?;
    let (mode, operation, filename) = match kind {
        ExportKind::Assembly => ("assembly", "--export-assembly", "assembly.step"),
        ExportKind::Part => ("part", "--export-assembly", "part.step"),
        ExportKind::Mesh => ("part", "--export-mesh", "part.glb"),
    };
    let input = stage_parts(
        scratch.path(),
        name,
        parts,
        mode,
        crate::imported::MAX_SOURCE_BYTES,
        cancel,
    )?;
    let output = scratch.path().join(filename);
    run(
        scratch.path(),
        [
            OsString::from(operation),
            input.into_os_string(),
            output.clone().into_os_string(),
        ],
        Duration::from_secs(30),
        cancel,
    )?;
    crate::file_io::read(&output, crate::imported::MAX_SOURCE_BYTES)
        .map_err(|error| format!("Could not read the exported CAD model: {error}"))
}

fn stage_parts(
    directory: &Path,
    name: &str,
    parts: &[ExportPart],
    mode: &str,
    source_limit: usize,
    cancel: &AtomicBool,
) -> Result<PathBuf, String> {
    use std::fmt::Write as _;
    let quoted = |s: &str| format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""));
    let mut manifest = format!("step-assembly-v1 {mode} {} {}\n", quoted(name), parts.len());
    let mut source_bytes = 0;
    for (index, part) in parts.iter().enumerate() {
        if cancel.load(Ordering::Acquire) {
            return Err("STEP export cancelled".into());
        }
        write!(manifest, "{}", quoted(&part.name)).unwrap();
        for coefficient in transform(part.settings, part.pose)? {
            write!(manifest, " {coefficient}").unwrap();
        }
        match &part.geometry {
            ExportGeometry::Step(source) => {
                source_bytes += source.len();
                if source_bytes > source_limit {
                    return Err(format!(
                        "STEP geometry exceeds its {} MiB source budget",
                        source_limit / (1024 * 1024),
                    ));
                }
                fs::write(directory.join(format!("part-{index}.step")), source)
                    .map_err(|error| error.to_string())?;
                manifest.push_str(" step\n");
            }
            ExportGeometry::Box(size) => {
                let [x, y, z] = size.map(|length| length * 1000.);
                writeln!(manifest, " box {x} {y} {z}").unwrap();
            }
            ExportGeometry::Sphere(radius) => {
                writeln!(manifest, " sphere {}", radius * 1000.).unwrap()
            }
            ExportGeometry::Cylinder { radius, length } => {
                writeln!(manifest, " cylinder {} {}", radius * 1000., length * 1000.).unwrap();
            }
            ExportGeometry::Capsule { radius, length } => {
                writeln!(manifest, " capsule {} {}", radius * 1000., length * 1000.).unwrap();
            }
        }
    }
    let input = directory.join("assembly");
    fs::write(&input, manifest).map_err(|error| error.to_string())?;
    Ok(input)
}

#[derive(Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub(crate) enum PickKind {
    Face,
    Edge,
    Bore,
    /// A uniquely retained signed face of an authored CAD Box base.
    StockFace,
    /// A surviving planar face from a saved CAD base, for Shell.
    BaseFace,
    /// A surviving straight edge from a saved CAD base, for a fillet or chamfer.
    BaseEdge,
    #[value(skip)]
    PlanarFace,
    #[value(skip)]
    FaceAxis,
    #[value(skip)]
    Vertex,
}

impl PickKind {
    fn name(self) -> &'static str {
        match self {
            Self::Face => "face",
            Self::FaceAxis => "axis",
            Self::Vertex => "vertex",
            Self::Edge | Self::BaseEdge => "edge",
            Self::Bore => "bore",
            Self::PlanarFace | Self::StockFace | Self::BaseFace => "plane",
        }
    }
}

pub(crate) struct PickRay {
    pub(crate) kind: PickKind,
    pub(crate) origin: [f64; 3],
    pub(crate) direction: [f64; 3],
    pub(crate) range: f64,
    pub(crate) tolerance: f64,
}

#[derive(Clone, Copy, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PickAxis {
    pub(crate) origin_m: [f64; 3],
    pub(crate) direction: [f64; 3],
}

impl PickAxis {
    fn valid(self) -> bool {
        self.origin_m.into_iter().all(f64::is_finite)
            && (DVec3::from_array(self.direction).length_squared() - 1.).abs() <= 1e-8
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum PickHit {
    Face {
        surface: String,
        distance_m: f64,
        point_m: [f64; 3],
        normal: Option<[f64; 3]>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        axis: Option<PickAxis>,
        #[serde(default, skip_serializing)]
        boundary_m: Vec<Vec<[f64; 3]>>,
        #[serde(default, skip_serializing)]
        outline_m: Vec<Vec<PlanarCurve>>,
    },
    Edge {
        curve: String,
        distance_m: f64,
        point_m: [f64; 3],
        #[serde(default, skip_serializing_if = "Option::is_none")]
        axis: Option<PickAxis>,
    },
    Vertex {
        distance_m: f64,
        point_m: [f64; 3],
    },
    AmbiguousVertex {
        distance_m: f64,
    },
    Bore {
        center_m: [f64; 3],
        distance_m: f64,
        radius_m: f64,
        normal: [f64; 3],
    },
}

#[derive(Clone, Copy, serde::Deserialize)]
#[serde(untagged)]
pub(crate) enum PlanarCurve {
    Line([[f64; 3]; 2]),
    Arc([[f64; 3]; 3]),
}

/// One planar region, with the exterior first and any holes after it.
pub(crate) type PlanarOutline = Vec<Vec<PlanarCurve>>;

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum SectionTarget {
    #[default]
    Solid,
    Face,
    Edge,
}

impl SectionTarget {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Solid => "Solid",
            Self::Face => "Face",
            Self::Edge => "Edge",
        }
    }

    fn token(self) -> &'static str {
        match self {
            Self::Solid => "solid",
            Self::Face => "face",
            Self::Edge => "edge",
        }
    }
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum SectionStatus {
    Ok,
    NoTarget,
    UnsupportedCurve,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SketchSection {
    version: u8,
    status: SectionStatus,
    pub(crate) profiles: Vec<PlanarOutline>,
    pub(crate) curves: Vec<PlanarCurve>,
    pub(crate) points: Vec<[f64; 3]>,
}

pub(super) fn sketch_section(
    part: ExportPart,
    plane: Pose,
    target: SectionTarget,
    ray: PickRay,
    cancel: &AtomicBool,
) -> Result<SketchSection, String> {
    let [x, y, z] = plane.position.map(|value| value * 1000.);
    let [nx, ny, nz] = (DQuat::from_array(plane.rotation) * DVec3::Z).to_array();
    let scratch = tempfile::tempdir().map_err(|error| error.to_string())?;
    let parameters = scratch.path().join("plane");
    let output = scratch.path().join("section");
    let input = stage_parts(
        scratch.path(),
        &part.name,
        std::slice::from_ref(&part),
        "part",
        crate::imported::MAX_SOURCE_BYTES,
        cancel,
    )?;
    fs::write(
        &parameters,
        format!(
            "sketch-section-v2 {} {x} {y} {z} {nx} {ny} {nz}\n{}",
            target.token(),
            pick_ray_fields(&ray)?,
        ),
    )
    .map_err(|error| error.to_string())?;
    run(
        scratch.path(),
        [
            OsString::from("--sketch-section"),
            input.into_os_string(),
            parameters.into_os_string(),
            output.clone().into_os_string(),
        ],
        Duration::from_secs(8),
        cancel,
    )?;
    let bytes = crate::file_io::read(&output, 8 * 1024 * 1024)
        .map_err(|error| format!("Could not read the Sketch Intersect report: {error}"))?;
    let report: SketchSection = serde_json::from_slice(&bytes)
        .map_err(|error| format!("Invalid Sketch Intersect report: {error}"))?;
    if report.version != 2 {
        return Err("Unrecognized Sketch Intersect report version".into());
    }
    match report.status {
        SectionStatus::Ok => {}
        SectionStatus::NoTarget => {
            return Err(match target {
                SectionTarget::Face => "Choose the interior of a visible face.",
                SectionTarget::Edge => "Choose a visible edge away from a corner.",
                SectionTarget::Solid => "Choose a visible Solid.",
            }
            .into());
        }
        SectionStatus::UnsupportedCurve => {
            return Err("Sketch intersections support lines and circular arcs.".into());
        }
    }
    if report.profiles.len() > crate::source::ComponentSketch::MAX_PROFILES
        || report.curves.len() > crate::source::SketchPath::MAX_SEGMENTS
        || report.points.len() > crate::source::ComponentSketch::MAX_POINTS
    {
        return Err("This intersection exceeds the Sketch geometry limit.".into());
    }
    Ok(report)
}

pub(super) fn pick(
    part: ExportPart,
    ray: PickRay,
    cancel: &AtomicBool,
) -> Result<Option<PickHit>, String> {
    if matches!(
        ray.kind,
        PickKind::StockFace | PickKind::BaseFace | PickKind::BaseEdge
    ) {
        return Err("This pick requires the authored CAD history.".into());
    }
    let request = pick_request(&ray)?;
    let scratch = tempfile::tempdir().map_err(|error| error.to_string())?;
    let parameters = scratch.path().join("ray");
    let output = scratch.path().join("pick");
    let input = stage_parts(
        scratch.path(),
        &part.name,
        std::slice::from_ref(&part),
        "part",
        crate::imported::MAX_SOURCE_BYTES,
        cancel,
    )?;
    fs::write(&parameters, request).map_err(|error| error.to_string())?;
    run(
        scratch.path(),
        [
            OsString::from("--pick"),
            input.into_os_string(),
            parameters.into_os_string(),
            output.clone().into_os_string(),
        ],
        Duration::from_secs(8),
        cancel,
    )?;
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Report {
        version: u8,
        hit: Option<PickHit>,
    }
    let maximum = if ray.kind == PickKind::PlanarFace {
        256 * 1024
    } else {
        4096
    };
    let report = crate::file_io::read(&output, maximum)
        .map_err(|error| format!("Could not read the CAD pick report: {error}"))?;
    let report: Report = serde_json::from_slice(&report)
        .map_err(|error| format!("Invalid CAD pick report: {error}"))?;
    if report.version != 1 {
        return Err("Unrecognized CAD pick report version".into());
    }
    if let Some(hit) = &report.hit {
        let (kind, distance) = match hit {
            PickHit::Face {
                distance_m,
                boundary_m,
                axis,
                ..
            } => {
                if !valid_face_boundary(boundary_m) {
                    return Err("The CAD worker returned an invalid face boundary".into());
                }
                if axis.is_some_and(|axis| !axis.valid()) {
                    return Err("The CAD worker returned an invalid face axis".into());
                }
                (PickKind::Face, *distance_m)
            }
            PickHit::Edge {
                distance_m, axis, ..
            } => {
                if axis.is_some_and(|axis| !axis.valid()) {
                    return Err("The CAD worker returned an invalid edge axis".into());
                }
                (PickKind::Edge, *distance_m)
            }
            PickHit::Vertex { distance_m, .. } | PickHit::AmbiguousVertex { distance_m } => {
                (PickKind::Vertex, *distance_m)
            }
            PickHit::Bore {
                distance_m,
                radius_m,
                ..
            } => {
                if *radius_m <= 0. {
                    return Err("Invalid CAD bore radius in pick report".into());
                }
                (PickKind::Bore, *distance_m)
            }
        };
        let expected = match ray.kind {
            PickKind::PlanarFace | PickKind::FaceAxis => PickKind::Face,
            kind => kind,
        };
        if kind != expected || !(0. ..=ray.range + 1e-12).contains(&distance) {
            return Err("CAD pick report does not match the requested ray".into());
        }
    }
    Ok(report.hit)
}

fn pick_request(ray: &PickRay) -> Result<String, String> {
    Ok(format!(
        "step-pick-v1 {} {}",
        ray.kind.name(),
        pick_ray_fields(ray)?
    ))
}

fn pick_ray_fields(ray: &PickRay) -> Result<String, String> {
    let [x, y, z] = ray.origin.map(|value| value * 1000.);
    let range = ray.range * 1000.;
    let tolerance = ray.tolerance * 1000.;
    if ![x, y, z, range, tolerance].into_iter().all(f64::is_finite) || range <= 0. || tolerance < 0.
    {
        return Err("Use a finite CAD ray, positive range, and nonnegative tolerance".into());
    }
    let [dx, dy, dz] = DVec3::from_array(ray.direction)
        .try_normalize()
        .ok_or("Use a finite nonzero CAD ray direction")?
        .to_array();
    Ok(format!("{x} {y} {z} {dx} {dy} {dz} {range} {tolerance}\n"))
}

fn valid_face_boundary(boundary: &[Vec<[f64; 3]>]) -> bool {
    boundary.len() <= 64
        && boundary.iter().all(|edge| {
            (2..=25).contains(&edge.len()) && edge.iter().flatten().all(|value| value.is_finite())
        })
}

fn cad_pick_report(
    operation: &str,
    model: &str,
    base: Option<&[u8]>,
    ray: &PickRay,
    limit: usize,
    cancel: &AtomicBool,
) -> Result<Vec<u8>, String> {
    let request = pick_request(ray)?;
    let scratch = tempfile::tempdir().map_err(|error| error.to_string())?;
    let input = scratch.path().join("model");
    let parameters = scratch.path().join("ray");
    let output = scratch.path().join("pick");
    fs::write(&input, model).map_err(|error| error.to_string())?;
    fs::write(&parameters, request).map_err(|error| error.to_string())?;
    let base = base
        .map(|bytes| {
            let path = scratch.path().join("base.step");
            fs::write(&path, bytes).map_err(|error| error.to_string())?;
            Ok::<_, String>(path.into_os_string())
        })
        .transpose()?;
    run(
        scratch.path(),
        [
            OsString::from(operation),
            input.into_os_string(),
            parameters.into_os_string(),
            output.clone().into_os_string(),
        ]
        .into_iter()
        .chain(base),
        Duration::from_secs(30),
        cancel,
    )?;
    crate::file_io::read(&output, limit)
        .map_err(|error| format!("Could not read the CAD selection report: {error}"))
}

pub(super) fn repeat_source(
    model: &str,
    base: Option<&[u8]>,
    ray: PickRay,
    cancel: &AtomicBool,
) -> Result<Option<ObjectId>, String> {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Report {
        version: u8,
        feature: Option<String>,
    }
    let bytes = cad_pick_report("--pick-repeat-source", model, base, &ray, 4096, cancel)?;
    let report: Report = serde_json::from_slice(&bytes)
        .map_err(|error| format!("Invalid CAD feature pick report: {error}"))?;
    if report.version != 1 {
        return Err("Unrecognized CAD feature pick report version".into());
    }
    report
        .feature
        .map(|feature| ObjectId::new(feature).map_err(|error| error.to_string()))
        .transpose()
}

pub(super) fn stock_edge(
    model: &str,
    base: Option<&[u8]>,
    ray: PickRay,
    cancel: &AtomicBool,
) -> Result<Option<super::StockEdgeHit>, String> {
    if !matches!(ray.kind, PickKind::Edge | PickKind::BaseEdge) {
        return Err("Choose an edge ray for a CAD base reference.".into());
    }
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Report {
        version: u8,
        hit: Option<Hit>,
    }
    #[derive(serde::Deserialize)]
    #[serde(untagged)]
    enum Hit {
        Line(LineHit),
        Rim(RimHit),
    }
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct LineHit {
        planes: [String; 2],
        at_m: f64,
        point_m: [f64; 3],
        endpoints_m: [[f64; 3]; 2],
        distance_m: f64,
    }
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct RimHit {
        rim: String,
        point_m: [f64; 3],
        center_m: [f64; 3],
        rim_m: Vec<[f64; 3]>,
        distance_m: f64,
    }
    let bytes = cad_pick_report("--pick-stock-edge", model, base, &ray, 4096, cancel)?;
    let report: Report = serde_json::from_slice(&bytes)
        .map_err(|error| format!("Invalid CAD base-edge report: {error}"))?;
    if report.version != 2 {
        return Err("Unrecognized CAD base-edge report version".into());
    }
    let Some(hit) = report.hit else {
        return Ok(None);
    };
    let invalid = || "The CAD worker returned an invalid base edge".to_owned();
    let hit = match hit {
        Hit::Line(hit) => hit,
        Hit::Rim(hit) => {
            let side = Axis::parse(&hit.rim).ok_or_else(invalid)?;
            if !(0.0..=ray.range).contains(&hit.distance_m)
                || !(4..=25).contains(&hit.rim_m.len())
                || hit
                    .rim_m
                    .iter()
                    .flatten()
                    .copied()
                    .chain(hit.point_m)
                    .chain(hit.center_m)
                    .any(|coordinate| !coordinate.is_finite())
                || hit.point_m == hit.center_m
            {
                return Err(invalid());
            }
            return Ok(Some(super::StockEdgeHit {
                reference: CadEdge::Rim(side),
                shape: super::StockEdgeShape::Rim {
                    point: hit.point_m,
                    center: hit.center_m,
                    outline: hit.rim_m,
                },
            }));
        }
    };
    let [first, second] = hit.planes.each_ref().map(|value| Axis::parse(value));
    let [Some(first), Some(second)] = [first, second] else {
        return Err(invalid());
    };
    let a = first.vector().map(f64::abs);
    let b = second.vector().map(f64::abs);
    let free_axis = (0..3)
        .find(|&axis| a[axis] + b[axis] == 0.)
        .ok_or_else(invalid)?;
    let [start, end] = hit.endpoints_m;
    if a == b
        || !(0.0..=ray.range).contains(&hit.distance_m)
        || !hit.point_m.iter().all(|point| point.is_finite())
        || !hit.at_m.is_finite()
        || (hit.point_m[free_axis] - hit.at_m).abs() > 1e-10
        || !start.into_iter().chain(end).all(f64::is_finite)
        || !(start[free_axis] < hit.at_m && hit.at_m < end[free_axis])
    {
        return Err(invalid());
    }
    Ok(Some(super::StockEdgeHit {
        reference: CadEdge::Planes {
            planes: [first, second],
            at: Some(hit.at_m),
        },
        shape: super::StockEdgeShape::Line(hit.endpoints_m),
    }))
}

pub(super) fn resolve_stock_edge(
    model: &str,
    base: Option<&[u8]>,
    reference: &crate::source::CadEdge,
    cancel: &AtomicBool,
) -> Result<crate::imported::DisplaySegment, String> {
    let scratch = tempfile::tempdir().map_err(|error| error.to_string())?;
    let input = scratch.path().join("model");
    let parameters = scratch.path().join("edge");
    let output = scratch.path().join("endpoints");
    let request = match reference {
        crate::source::CadEdge::Planes { planes, at } => {
            let [first, second] = planes.map(Axis::name);
            let positioned = u8::from(at.is_some());
            let at = at.unwrap_or_default();
            format!("stock-edge-v1 {first} {second} {positioned} {at}")
        }
        crate::source::CadEdge::Rim(side) => format!("stock-rim-v1 {}", side.name()),
    };
    fs::write(&input, model).map_err(|error| error.to_string())?;
    fs::write(&parameters, request).map_err(|error| error.to_string())?;
    let base = base
        .map(|bytes| {
            let path = scratch.path().join("base.step");
            fs::write(&path, bytes).map_err(|error| error.to_string())?;
            Ok::<_, String>(path.into_os_string())
        })
        .transpose()?;
    run(
        scratch.path(),
        [
            OsString::from("--resolve-stock-edge"),
            input.into_os_string(),
            parameters.into_os_string(),
            output.clone().into_os_string(),
        ]
        .into_iter()
        .chain(base),
        Duration::from_secs(30),
        cancel,
    )?;
    let bytes = crate::file_io::read(&output, 4096).map_err(|error| error.to_string())?;
    let endpoints: crate::imported::DisplaySegment =
        serde_json::from_slice(&bytes).map_err(|error| error.to_string())?;
    if endpoints[0] == endpoints[1] || !endpoints.iter().flatten().all(|value| value.is_finite()) {
        return Err("The CAD worker returned invalid edge endpoints.".into());
    }
    Ok(endpoints)
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct StockFaceReport {
    version: u8,
    pub(crate) hit: Option<StockFaceHit>,
    pub(crate) reason: Option<StockFaceMiss>,
}

#[derive(serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct StockFaceHit {
    base_feature: String,
    pub(crate) side: String,
    pub(crate) point_m: [f64; 3],
    #[serde(skip_serializing)]
    pub(crate) boundary_m: Vec<Vec<[f64; 3]>>,
    distance_m: f64,
}

#[derive(serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum StockFaceMiss {
    NoHit,
    AmbiguousNearestFace,
    NotPlanarInterior,
    AmbiguousStockFace,
    UntrackedFace,
}

pub(super) fn stock_face(
    model: &str,
    base: &ObjectId,
    step_base: Option<&[u8]>,
    ray: PickRay,
    cancel: &AtomicBool,
) -> Result<StockFaceReport, String> {
    if !matches!(ray.kind, PickKind::StockFace | PickKind::BaseFace) {
        return Err("Choose a stock-face ray for a CAD base reference.".into());
    }
    let bytes = cad_pick_report(
        "--pick-stock-face",
        model,
        step_base,
        &ray,
        256 * 1024,
        cancel,
    )?;
    let report: StockFaceReport = serde_json::from_slice(&bytes)
        .map_err(|error| format!("Invalid CAD stock-face report: {error}"))?;
    if report.version != 1 || report.hit.is_some() == report.reason.is_some() {
        return Err("Invalid CAD stock-face report version or outcome".into());
    }
    if let Some(hit) = &report.hit
        && (hit.base_feature != base.as_str()
            || Axis::parse(&hit.side).is_none()
            || !hit.point_m.into_iter().all(f64::is_finite)
            || !valid_face_boundary(&hit.boundary_m)
            || !(0. ..=ray.range).contains(&hit.distance_m))
    {
        return Err("The CAD worker returned an invalid stock face".into());
    }
    Ok(report)
}

pub(crate) const MAX_STOCK_ANCHORS: usize = 128;

#[derive(Clone, Copy, Debug)]
pub(crate) struct StockAnchor {
    pub(crate) side: Axis,
    /// Metres on the ascending unselected Solid axes. X uses Y/Z, Y uses X/Z, and Z uses X/Y.
    pub(crate) tangent_m: [f64; 2],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum StockAnchorMiss {
    WrongBase,
    MissingFace,
    SplitFace,
    OutsideTrim,
    Boundary,
}

/// Resolve authored anchors on one CAD Box model in its Solid-local frame.
/// A successful position is on the exact retained face and strictly inside its trim.
pub(crate) fn stock_anchors(
    model: &str,
    base: &ObjectId,
    size_m: [f64; 3],
    anchors: &[StockAnchor],
    cancel: &AtomicBool,
) -> Result<Vec<Result<[f64; 3], StockAnchorMiss>>, String> {
    use std::fmt::Write as _;

    if anchors.is_empty()
        || anchors.len() > MAX_STOCK_ANCHORS
        || !size_m
            .into_iter()
            .all(|size| (1e-6..=1000.).contains(&size))
    {
        return Err(
            "Choose one supported CAD Box base and between 1 and 128 stock anchors.".into(),
        );
    }
    let mut request = format!("stock-anchors-v1 {base} {}\n", anchors.len());
    for anchor in anchors {
        let [u, v] = anchor.tangent_m;
        if ![u, v]
            .into_iter()
            .all(|value| (-1000.0..=1000.0).contains(&value))
        {
            return Err("Stock anchor coordinates must be finite and within ±1000 m.".into());
        }
        writeln!(request, "{} {u:e} {v:e}", anchor.side.name()).unwrap();
    }

    let scratch = tempfile::tempdir().map_err(|error| error.to_string())?;
    let input = scratch.path().join("model");
    let parameters = scratch.path().join("anchors");
    let output = scratch.path().join("report");
    fs::write(&input, model).map_err(|error| error.to_string())?;
    fs::write(&parameters, request).map_err(|error| error.to_string())?;
    run(
        scratch.path(),
        [
            OsString::from("--resolve-stock-anchors"),
            input.into_os_string(),
            parameters.into_os_string(),
            output.clone().into_os_string(),
        ],
        Duration::from_secs(30),
        cancel,
    )?;
    let bytes = crate::file_io::read(&output, 64 * 1024)
        .map_err(|error| format!("Could not read the CAD stock anchor report: {error}"))?;
    admit_stock_anchors(&bytes, base, size_m, anchors)
}

fn admit_stock_anchors(
    bytes: &[u8],
    base: &ObjectId,
    size_m: [f64; 3],
    anchors: &[StockAnchor],
) -> Result<Vec<Result<[f64; 3], StockAnchorMiss>>, String> {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Report {
        version: u8,
        base_feature: String,
        anchors: Vec<Anchor>,
    }

    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Anchor {
        side: String,
        tangent_m: [f64; 2],
        point_m: Option<[f64; 3]>,
        reason: Option<StockAnchorMiss>,
    }

    let invalid = || "The CAD worker returned inconsistent stock anchor evidence.".to_string();
    let report: Report = serde_json::from_slice(bytes)
        .map_err(|error| format!("Invalid CAD stock anchor report: {error}"))?;
    if report.version != 1 || report.anchors.len() != anchors.len() {
        return Err(invalid());
    }
    let actual_base = ObjectId::new(report.base_feature).map_err(|_| invalid())?;
    let changed_base = &actual_base != base;
    report
        .anchors
        .into_iter()
        .zip(anchors)
        .map(|(actual, expected)| {
            if changed_base != (actual.reason == Some(StockAnchorMiss::WrongBase))
                || actual.side != expected.side.name()
                || !actual
                    .tangent_m
                    .into_iter()
                    .zip(expected.tangent_m)
                    .all(|(a, b)| (a - b).abs() <= 1e-12)
            {
                return Err(invalid());
            }
            match (actual.point_m, actual.reason) {
                (None, Some(reason)) => Ok(Err(reason)),
                (Some(point), None) => {
                    let normal = expected.side.vector();
                    let mut tangent = expected.tangent_m.into_iter();
                    for (axis, coordinate) in point.into_iter().enumerate() {
                        let (target, tolerance) = if normal[axis] == 0. {
                            (tangent.next().expect("one signed normal"), 1e-12)
                        } else {
                            // The worker tracks this stock plane within 1e-5 mm.
                            (normal[axis] * size_m[axis] / 2., 1e-8 + 1e-12)
                        };
                        if !coordinate.is_finite() || (coordinate - target).abs() > tolerance {
                            return Err(invalid());
                        }
                    }
                    Ok(Ok(point))
                }
                _ => Err(invalid()),
            }
        })
        .collect()
}

pub(crate) fn inspect(parts: &[PlacedPart], cancel: &AtomicBool) -> Result<Inspection, String> {
    let report = query(
        "--inspect",
        parts,
        fastener::MAX_REPORT_BYTES,
        Duration::from_secs(8),
        cancel,
    )?;
    Inspection::parse(&report, parts.len())
}

pub(crate) struct PairSeparation {
    pub(crate) gap_m: f64,
    pub(crate) overlap_mm3: f64,
    pub(crate) witnesses_m: [[f64; 3]; 2],
    pub(crate) overlap_centre_m: [f64; 3],
}

pub(super) fn separation(
    parts: &[ExportPart; 2],
    timeout: Duration,
    cancel: &AtomicBool,
) -> Result<PairSeparation, String> {
    let scratch = tempfile::tempdir().map_err(|error| error.to_string())?;
    let input = stage_parts(
        scratch.path(),
        "Clearance",
        parts,
        "assembly",
        2 * crate::imported::MAX_SOURCE_BYTES,
        cancel,
    )?;
    let output = scratch.path().join("report");
    run(
        scratch.path(),
        [
            OsString::from("--separation"),
            input.into_os_string(),
            output.clone().into_os_string(),
        ],
        timeout,
        cancel,
    )?;
    let report = crate::file_io::read(&output, 1024)
        .map_err(|error| format!("Could not read the CAD separation report: {error}"))?;
    let report = std::str::from_utf8(&report).map_err(|error| error.to_string())?;
    let mut fields = report.split_ascii_whitespace();
    if fields.next() != Some("step-separation-v1") {
        return Err("Unrecognized STEP separation report".into());
    }
    let mut values = [0.; 11];
    for value in &mut values {
        *value = fields
            .next()
            .and_then(|field| field.parse::<f64>().ok())
            .filter(|value| value.is_finite())
            .ok_or("Invalid STEP separation measurement")?;
    }
    let [gap, overlap, ax, ay, az, bx, by, bz, cx, cy, cz] = values;
    if fields.next().is_some() || gap < 0. || overlap < 0. {
        return Err("Invalid STEP separation report".into());
    }
    Ok(PairSeparation {
        gap_m: gap * 0.001,
        overlap_mm3: overlap,
        witnesses_m: [[ax, ay, az], [bx, by, bz]].map(|p| p.map(|mm| mm * 0.001)),
        overlap_centre_m: [cx, cy, cz].map(|mm| mm * 0.001),
    })
}

fn query(
    mode: &str,
    parts: &[PlacedPart],
    max_report_bytes: usize,
    timeout: Duration,
    cancel: &AtomicBool,
) -> Result<String, String> {
    if !(1..=fastener::MAX_PARTS).contains(&parts.len())
        || parts.iter().map(|part| part.source.len()).sum::<usize>() > 64 * 1024 * 1024
    {
        return Err("The STEP inspection exceeds its geometry budget".into());
    }
    let scratch = tempfile::tempdir().map_err(|error| error.to_string())?;
    let output = scratch.path().join("report");
    let mut args = vec![OsString::from(mode), output.clone().into_os_string()];
    for (index, part) in parts.iter().enumerate() {
        if cancel.load(Ordering::Acquire) {
            return Err("STEP inspection cancelled".into());
        }
        let input = scratch.path().join(format!("part-{index}.step"));
        fs::write(&input, &part.source).map_err(|error| error.to_string())?;
        args.push(input.into_os_string());
        args.extend(
            part.transform
                .map(|value| OsString::from(value.to_string())),
        );
    }
    run(scratch.path(), args, timeout, cancel)?;
    let report = crate::file_io::read(&output, max_report_bytes)
        .map_err(|error| format!("Could not read the STEP inspection report: {error}"))?;
    String::from_utf8(report).map_err(|error| error.to_string())
}

fn run(
    directory: &Path,
    args: impl IntoIterator<Item = OsString>,
    timeout: Duration,
    cancel: &AtomicBool,
) -> Result<(), String> {
    if cancel.load(Ordering::Acquire) {
        return Err("STEP operation cancelled".into());
    }
    let mut command = Command::new(importer()?);
    command.args(args);
    step_worker::run(command, directory, timeout, cancel)
}
