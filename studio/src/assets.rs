//! Frozen static assets prepared from the authoritative resolved source, outside the UI schedule.
pub(crate) mod attachment_fit;
pub(crate) mod clearance;
mod export;
pub(crate) mod measurement;
pub(crate) mod mount_frames;
pub(crate) mod replacement;
pub(crate) mod step;
use crate::imported;
pub(crate) use export::{
    EdgeReference, PlanarFace, SolidExport, export, pick, pick_cad_base, pick_planar_face,
    pick_reference, pick_stock_face, pick_surface_point, planar_face, resolve_stock_face,
    sketch_section,
};
pub(crate) use step::PlanarCurve;

use crate::preparation::Job;
use crate::{
    assembly::MountFrames,
    model::{GeometryFormat, GltfSettings},
    resolution::ResolvedRoot,
    source::{
        CadBase, CadEdge, CadGeometry, CadHoleDepth, CadOperation, CadProfile, CadRepetition,
        CadSketchPlane, CadSweep, CadSweepOperation, Definition, Geometry,
    },
};

use bevy::math::{DQuat, DVec3};
use phoxal::model::identity::{ObjectId, SourceDigest};
use sha2::{Digest, Sha256};
use std::time::SystemTime;
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Key {
    File(PathBuf, u64, &'static str, &'static str, GeometryFormat),
    Cad {
        source: PathBuf,
        model: [u8; 32],
        base: Option<PathBuf>,
    },
}

impl Key {
    pub(crate) fn file_path(&self) -> Option<&Path> {
        match self {
            Self::File(path, ..) => Some(path),
            Self::Cad { .. } => None,
        }
    }

    pub(crate) fn input_path(&self) -> Option<&Path> {
        match self {
            Self::File(path, ..) => Some(path),
            Self::Cad { base, .. } => base.as_deref(),
        }
    }

    fn diagnostic_path(&self) -> &Path {
        match self {
            Self::File(path, ..) | Self::Cad { source: path, .. } => path,
        }
    }
}

#[derive(Clone)]
pub(crate) enum Request {
    File(GltfSettings),
    Cad(String),
}

pub type Prepared = BTreeMap<Key, Arc<imported::Asset>>;

pub(crate) fn imported_geometry(asset: &imported::Asset) -> Geometry {
    let digest: String = asset
        .source_digest
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let extension = asset.source_format().name();
    Geometry::Imported {
        asset: format!("assets/{digest}.{extension}"),
        scale: asset.settings.unit_scale,
        up: asset.settings.source_up,
        forward: asset.settings.source_forward,
    }
}

pub(crate) fn decode_file(
    source: &Path,
    format: GeometryFormat,
    settings: GltfSettings,
    cancel: &AtomicBool,
) -> Result<imported::Asset, String> {
    let bytes: Arc<[u8]> = crate::file_io::read(source, imported::MAX_SOURCE_BYTES)
        .map_err(|error| error.to_string())?
        .into();
    match format {
        GeometryFormat::Glb => imported::decode(bytes, settings, cancel),
        GeometryFormat::Step => {
            let prepared = step::prepare(&bytes, cancel)?;
            imported::decode_step(
                bytes,
                prepared.mesh.into(),
                &prepared.mass_report,
                &prepared.display_edges,
                settings,
                cancel,
            )
        }
    }
}

type Stamp = (Key, Option<(u64, SystemTime)>);

#[derive(Debug)]
pub(crate) struct LoadFailure {
    pub location: Option<PathBuf>,
    pub message: String,
}

impl From<String> for LoadFailure {
    fn from(message: String) -> Self {
        Self {
            location: None,
            message,
        }
    }
}

impl std::fmt::Display for LoadFailure {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if let Some(location) = &self.location {
            write!(out, "{}: ", location.display())?;
        }
        out.write_str(&self.message)
    }
}

#[derive(Default)]
pub struct Preview {
    pub ready: Prepared,
    pub(crate) mount_frames: MountFrames,
    pub(crate) errors: Vec<LoadFailure>,
    stamp: Vec<Stamp>,
    job: Option<Job<(Prepared, Vec<LoadFailure>)>>,
    mount_sources: BTreeSet<SourceDigest>,
    mount_job: Option<Job<MountFrames>>,
}
pub fn key(source: &Path, g: &Geometry) -> Option<Key> {
    if let Geometry::Cad(cad) = g {
        return cad_key(source, cad, &cad_model(cad));
    }
    let Key::File(path, scale, up, forward, format) = source_key(source, g)? else {
        return None;
    };
    Some(Key::File(
        path.canonicalize().ok()?,
        scale,
        up,
        forward,
        format,
    ))
}

pub(crate) fn source_key(source: &Path, g: &Geometry) -> Option<Key> {
    let Geometry::Imported {
        asset,
        scale,
        up,
        forward,
    } = g
    else {
        return None;
    };
    Some(Key::File(
        source.parent()?.join(asset),
        scale.to_bits(),
        up.name(),
        forward.name(),
        GeometryFormat::from_path(Path::new(asset))?,
    ))
}
fn cad_key(source: &Path, cad: &CadGeometry, model: &str) -> Option<Key> {
    let base = match &cad.base {
        CadBase::Box { .. } | CadBase::Cylinder { .. } | CadBase::Sweep { .. } => None,
        CadBase::Step { asset, .. } => Some(source.parent()?.join(asset).canonicalize().ok()?),
    };
    Some(cad_key_for_base(source, cad, model, base))
}

fn cad_key_for_base(source: &Path, cad: &CadGeometry, model: &str, base: Option<PathBuf>) -> Key {
    let mut revision = Sha256::new();
    revision.update(model);
    if let CadBase::Step { asset, .. } = &cad.base {
        revision.update(asset);
    }
    Key::Cad {
        source: source.into(),
        model: revision.finalize().into(),
        base,
    }
}

/// A placement preview exists before its immutable input is published inside the package.
pub(crate) fn import_preview_key(source: &Path, geometry: &Geometry) -> Option<Key> {
    if let Geometry::Cad(cad) = geometry
        && let CadBase::Step { asset, .. } = &cad.base
    {
        let base = source.parent()?.join(asset);
        return Some(cad_key_for_base(source, cad, &cad_model(cad), Some(base)));
    }
    source_key(source, geometry)
}

fn cad_model(cad: &CadGeometry) -> String {
    let mut report = String::from("cad-v9\n");
    match &cad.base {
        CadBase::Box { id, size } => {
            let [x, y, z] = size.map(|length| length * 1000.);
            writeln!(report, "box {id} {x} {y} {z}")
        }
        CadBase::Cylinder { id, radius, length } => {
            writeln!(
                report,
                "cylinder {id} {} {}",
                radius * 1000.,
                length * 1000.
            )
        }
        CadBase::Step { id, .. } => writeln!(report, "step {id}"),
        CadBase::Sweep { id, sweep } => {
            write!(report, "{} {id} ", sweep.operation.name())
                .expect("Writing to a String cannot fail");
            worker_sweep(&mut report, sweep)
        }
    }
    .expect("Writing to a String cannot fail");
    for feature in cad.active_features() {
        let id = feature.id();
        match &feature.operation {
            CadOperation::Hole {
                center,
                diameter,
                side,
                depth,
            } => {
                let [x, y] = center.metres().map(|length| length * 1000.);
                write!(
                    report,
                    "hole {id} {} {x} {y} {} ",
                    side.name(),
                    diameter.metres() * 1000.
                )
                .expect("Writing to a String cannot fail");
                match depth {
                    CadHoleDepth::Through => writeln!(report, "through"),
                    CadHoleDepth::Blind(length) => writeln!(report, "{}", length.metres() * 1000.),
                }
            }
            CadOperation::EdgeTreatment {
                base,
                edges,
                treatment,
            } => {
                write!(
                    report,
                    "{} {id} {base} {} {}",
                    treatment.name(),
                    treatment.dimension().1.metres() * 1000.,
                    edges.len(),
                )
                .expect("Writing to a String cannot fail");
                for edge in edges {
                    match edge {
                        CadEdge::Planes { planes, at } => {
                            let [a, b] = planes.map(crate::model::Axis::name);
                            let at = at.map_or_else(|| "any".into(), |at| (at * 1000.).to_string());
                            write!(report, " {a} {b} {at}")
                        }
                        CadEdge::Rim(side) => write!(report, " rim {}", side.name()),
                    }
                    .expect("Writing to a String cannot fail");
                }
                writeln!(report)
            }
            CadOperation::Sweep { sweep, mode } => {
                write!(report, "{} {id} {} ", sweep.operation.name(), mode.name())
                    .expect("Writing to a String cannot fail");
                worker_sweep(&mut report, sweep)
            }
            CadOperation::Shell {
                base,
                openings,
                thickness,
            } => {
                write!(
                    report,
                    "shell {id} {base} {} {}",
                    thickness.metres() * 1000.,
                    openings.len()
                )
                .expect("Writing to a String cannot fail");
                for side in openings {
                    write!(report, " {}", side.name()).expect("Writing to a String cannot fail");
                }
                writeln!(report)
            }
            CadOperation::Repeat { source, placement } => {
                let operation = if matches!(
                    placement,
                    CadRepetition::Linear {
                        second: Some(_),
                        ..
                    }
                ) {
                    "grid_pattern"
                } else {
                    placement.name()
                };
                write!(report, "{operation} {id} {source} ")
                    .expect("Writing to a String cannot fail");
                match placement {
                    CadRepetition::Mirror { plane, offset } => {
                        let distance = match plane {
                            crate::source::CadMirrorPlane::Principal(_) => 0.,
                            crate::source::CadMirrorPlane::Face { distance_m, .. } => *distance_m,
                        };
                        writeln!(
                            report,
                            "{} {}",
                            plane.to_string().replace(' ', ","),
                            (distance + offset.metres()) * 1000.,
                        )
                    }
                    CadRepetition::Linear {
                        axis,
                        count,
                        spacing,
                        second,
                    } => {
                        write!(
                            report,
                            "{} {count} {}",
                            axis.to_string().replace(' ', ","),
                            spacing.metres() * 1000.
                        )
                        .expect("Writing to a String cannot fail");
                        if let Some(second) = second {
                            write!(
                                report,
                                " {} {} {}",
                                second.axis.to_string().replace(' ', ","),
                                second.count,
                                second.spacing.metres() * 1000.
                            )
                            .expect("Writing to a String cannot fail");
                        }
                        writeln!(report)
                    }
                    CadRepetition::Circular {
                        axis,
                        count,
                        center,
                        angle,
                    } => {
                        let [x, y, z] = center.map(|value| value * 1000.);
                        writeln!(
                            report,
                            "{} {count} {x} {y} {z} {}",
                            axis.to_string().replace(' ', ","),
                            angle.radians()
                        )
                    }
                }
            }
        }
        .expect("Writing to a String cannot fail");
    }
    report
}

fn worker_sweep(report: &mut String, sweep: &CadSweep) -> std::fmt::Result {
    let sketch = sweep.evaluated_sketch();
    let start = match &sweep.operation {
        CadSweepOperation::Extrude {
            depth,
            symmetric: true,
        } => -depth.metres() / 2.,
        _ => 0.,
    };
    let offset = (sketch.offset.metres() + start) * 1000.;
    match sketch.plane {
        CadSketchPlane::Principal(plane) => write!(report, "{} {offset} ", plane.name())?,
        CadSketchPlane::Custom(pose) => {
            let rotation = DQuat::from_array(pose.rotation);
            let basis = [rotation * DVec3::Z, rotation * DVec3::X];
            write!(report, "custom {offset} ")?;
            for coordinate in pose.position {
                write!(report, "{} ", coordinate * 1000.)?;
            }
            for direction in basis {
                for coordinate in direction.to_array() {
                    write!(report, "{coordinate} ")?;
                }
            }
        }
    }
    match &sweep.operation {
        CadSweepOperation::Extrude { depth, .. } => write!(report, "{} ", depth.metres() * 1000.)?,
        CadSweepOperation::Revolve { offset, angle, .. } => {
            let axis = sweep.evaluated_axis().expect("validated revolution axis");
            let index = sketch
                .plane
                .axes()
                .into_iter()
                .position(|candidate| candidate == axis)
                .expect("validated revolution axis in the sketch plane");
            write!(
                report,
                "{index} {} {} ",
                offset.metres() * 1000.,
                angle.radians()
            )?;
        }
        CadSweepOperation::RevolveAboutLine { angle, .. } => {
            let [[x0, y0, z0], [x1, y1, z1]] = sweep
                .evaluated_axis_line()
                .expect("validated Sketch axis line")
                .map(|point| point.map(|coordinate| coordinate * 1000.));
            if z0 == 0. && z1 == 0. {
                write!(report, "line {x0} {y0} {x1} {y1} {} ", angle.radians())?;
            } else {
                write!(
                    report,
                    "line3d {x0} {y0} {z0} {x1} {y1} {z1} {} ",
                    angle.radians()
                )?;
            }
        }
    }
    if !sketch.cutouts.is_empty() {
        write!(report, "region {} ", sketch.cutouts.len())?;
    }
    worker_profile(report, &sketch.profile)?;
    for cutout in &sketch.cutouts {
        write!(report, " ")?;
        worker_profile(report, cutout)?;
    }
    writeln!(report)
}

fn worker_profile(report: &mut String, profile: &CadProfile) -> std::fmt::Result {
    let polygon = |report: &mut String, points: &[[f64; 2]]| -> std::fmt::Result {
        write!(report, "polygon {}", points.len())?;
        for &[x, y] in points {
            write!(report, " {} {}", x * 1000., y * 1000.)?;
        }
        Ok(())
    };
    match profile {
        CadProfile::Rectangle {
            center: [x, y],
            size: [width, height],
        } => {
            let [x, y, w, h] = [
                x.metres(),
                y.metres(),
                width.metres() / 2.,
                height.metres() / 2.,
            ];
            polygon(
                report,
                &[
                    [x - w, y - h],
                    [x + w, y - h],
                    [x + w, y + h],
                    [x - w, y + h],
                ],
            )
        }
        CadProfile::Circle {
            center: [x, y],
            diameter,
        } => {
            write!(
                report,
                "circle {} {} {}",
                x.metres() * 1000.,
                y.metres() * 1000.,
                diameter.metres() * 1000.
            )
        }
        CadProfile::Polygon(points) => {
            let points = points
                .iter()
                .map(|[x, y]| [x.metres(), y.metres()])
                .collect::<Vec<_>>();
            polygon(report, &points)
        }
        CadProfile::Contour(contour) => {
            let segments = contour.evaluated_segments();
            write!(report, "contour {}", segments.len())?;
            for ([x, y], through) in segments {
                let kind = if through.is_some() { "arc" } else { "line" };
                write!(report, " {kind} {} {}", x * 1000., y * 1000.)?;
                if let Some([x, y]) = through {
                    write!(report, " {} {}", x * 1000., y * 1000.)?;
                }
            }
            Ok(())
        }
    }
}

pub fn requests(root: &ResolvedRoot) -> BTreeMap<Key, Request> {
    let mut result = BTreeMap::new();
    for source in root.definitions.values() {
        if let Definition::Assembly(c) = source.document.definition() {
            for s in &c.solids {
                if let Geometry::Cad(cad) = &s.geometry {
                    let model = cad_model(cad);
                    if let Some(key) = cad_key(&source.path, cad, &model)
                        && key.input_path().is_none_or(|path| {
                            path.starts_with(&source.package) && root.assets.contains(path)
                        })
                    {
                        result.insert(key, Request::Cad(model));
                    }
                } else if let Geometry::Imported {
                    scale, up, forward, ..
                } = s.geometry
                    && let Some(key) = key(&source.path, &s.geometry)
                    && key
                        .file_path()
                        .is_some_and(|path| root.assets.contains(path))
                {
                    result.insert(
                        key,
                        Request::File(GltfSettings {
                            unit_scale: scale,
                            source_up: up,
                            source_forward: forward,
                        }),
                    );
                }
            }
        }
    }
    result
}
pub(crate) const MAX_PREPARED_BYTES: usize = 256 * 1024 * 1024;

pub fn prepare(
    requests: BTreeMap<Key, Request>,
    cancel: &AtomicBool,
) -> Result<(Prepared, Vec<String>), String> {
    let (ready, errors) = prepare_missing(requests, Prepared::new(), cancel)?;
    Ok((
        ready,
        errors.into_iter().map(|error| error.to_string()).collect(),
    ))
}

fn prepare_missing(
    requests: BTreeMap<Key, Request>,
    mut ready: Prepared,
    cancel: &AtomicBool,
) -> Result<(Prepared, Vec<LoadFailure>), String> {
    let mut errors = Vec::new();
    let mut total = ready
        .values()
        .map(|asset| asset.retained_bytes())
        .sum::<usize>();
    for (key, request) in requests {
        if cancel.load(Ordering::Acquire) {
            return Err("Asset preparation cancelled".into());
        }
        if ready.contains_key(&key) {
            continue;
        }
        let result: Result<Arc<imported::Asset>, String> = (|| {
            let asset = match (&key, request) {
                (Key::File(path, _, _, _, format), Request::File(settings)) => {
                    decode_file(path, *format, settings, cancel)?
                }
                (Key::Cad { base, .. }, Request::Cad(model)) => {
                    let base = base
                        .as_ref()
                        .map(|path| crate::file_io::read(path, imported::MAX_SOURCE_BYTES))
                        .transpose()
                        .map_err(|error| error.to_string())?;
                    decode_cad(&model, base.as_deref(), cancel)?
                }
                _ => return Err("Asset request does not match its source".into()),
            };
            total += asset.retained_bytes();
            if total > MAX_PREPARED_BYTES {
                return Err("Asset closure exceeds 256 MiB prepared bound".into());
            }
            Ok(Arc::new(asset))
        })();
        match result {
            Ok(asset) => {
                ready.insert(key, asset);
            }
            Err(message) => errors.push(LoadFailure {
                location: Some(key.diagnostic_path().to_owned()),
                message,
            }),
        }
    }
    Ok((ready, errors))
}

fn decode_cad(
    model: &str,
    base: Option<&[u8]>,
    cancel: &AtomicBool,
) -> Result<imported::Asset, String> {
    let evaluated = step::evaluate(model, base, false, cancel)?;
    decode_evaluated_cad(evaluated.source, evaluated.prepared, base, cancel)
}

fn decode_evaluated_cad(
    source: Vec<u8>,
    prepared: step::PreparedStep,
    base: Option<&[u8]>,
    cancel: &AtomicBool,
) -> Result<imported::Asset, String> {
    let asset = imported::decode_step(
        source.into(),
        prepared.mesh.into(),
        &prepared.mass_report,
        &prepared.display_edges,
        GeometryFormat::Step.settings(),
        cancel,
    )?;
    Ok(match base {
        Some(bytes) => asset.with_cad_base(bytes),
        None => asset,
    })
}

pub(crate) fn import_step_base(
    source: &Path,
    cancel: &AtomicBool,
) -> Result<(CadGeometry, Arc<[u8]>, imported::Asset), String> {
    let base: Arc<[u8]> = crate::file_io::read(source, imported::MAX_SOURCE_BYTES)
        .map_err(|error| error.to_string())?
        .into();
    import_step_base_bytes(base, cancel, || {})
}

pub(crate) enum StepImport {
    Cad(Box<CadGeometry>, Arc<[u8]>, Arc<imported::Asset>),
    Assembly(Arc<imported::Asset>),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum StepImportStage {
    Inspect,
    Evaluate,
    Preview,
}

pub(crate) fn import_step_geometry(
    source: &Path,
    cancel: &AtomicBool,
    progress: impl Fn(StepImportStage),
) -> Result<StepImport, String> {
    let bytes: Arc<[u8]> = crate::file_io::read(source, imported::MAX_SOURCE_BYTES)
        .map_err(|error| error.to_string())?
        .into();
    progress(StepImportStage::Inspect);
    if let Some(prepared) = step::prepare_assembly_import(&bytes, cancel)? {
        progress(StepImportStage::Preview);
        let asset = imported::decode_step(
            bytes,
            prepared.mesh.into(),
            &prepared.mass_report,
            &prepared.display_edges,
            GeometryFormat::Step.settings(),
            cancel,
        )?;
        return Ok(StepImport::Assembly(Arc::new(asset)));
    }
    progress(StepImportStage::Evaluate);
    let (cad, input, asset) =
        import_step_base_bytes(bytes, cancel, || progress(StepImportStage::Preview))?;
    Ok(StepImport::Cad(Box::new(cad), input, Arc::new(asset)))
}

fn import_step_base_bytes(
    base: Arc<[u8]>,
    cancel: &AtomicBool,
    preview: impl FnOnce(),
) -> Result<(CadGeometry, Arc<[u8]>, imported::Asset), String> {
    let cad = CadGeometry {
        parameters: Vec::new(),
        base: CadBase::Step {
            id: ObjectId::new("base").expect("valid CAD feature ID"),
            asset: format!("assets/{:x}.step", Sha256::digest(&base)),
        },
        features: Vec::new(),
    };
    let evaluated = step::evaluate(&cad_model(&cad), Some(&base), false, cancel)?;
    preview();
    let asset = decode_evaluated_cad(evaluated.source, evaluated.prepared, Some(&base), cancel)?;
    Ok((cad, base, asset))
}

#[derive(Clone, Copy)]
pub(crate) enum FeaturePreviewKind {
    Added,
    Removed,
    Edges,
}

pub(crate) enum FeaturePreview {
    Added(Box<imported::Asset>),
    Removed(Box<imported::Asset>),
    Edges(Vec<[[f64; 3]; 2]>),
}

pub(crate) struct PreparedCad {
    pub(crate) key: Key,
    pub(crate) asset: Arc<imported::Asset>,
    pub(crate) feature: Option<FeaturePreview>,
}

impl PreparedCad {
    pub(crate) fn retained_bytes(&self) -> usize {
        self.asset.retained_bytes()
            + match &self.feature {
                Some(FeaturePreview::Added(asset) | FeaturePreview::Removed(asset)) => {
                    asset.retained_bytes()
                }
                Some(FeaturePreview::Edges(edges)) => edges.capacity() * size_of::<[[f64; 3]; 2]>(),
                None => 0,
            }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum CadPreviewStage {
    ReadInputs,
    Evaluate,
    PrepareDisplay,
    Validate,
}

/// Prepare a validated CAD draft with its approved package-owned input, if any.
pub(crate) fn prepare_cad_preview(
    source: &Path,
    cad: &CadGeometry,
    approved_base: Option<&Path>,
    feature_preview: Option<FeaturePreviewKind>,
    cancel: &AtomicBool,
    progress: impl Fn(CadPreviewStage),
) -> Result<PreparedCad, step::CadFailure> {
    progress(CadPreviewStage::ReadInputs);
    let model = cad_model(cad);
    let key = cad_key(source, cad, &model).ok_or("Could not identify the CAD sketch preview")?;
    if key.input_path() != approved_base {
        return Err(
            "The approved CAD base file changed. Review its package reference again.".into(),
        );
    }
    let base = approved_base
        .map(|path| crate::file_io::read(path, imported::MAX_SOURCE_BYTES))
        .transpose()
        .map_err(|error| error.to_string())?;
    progress(CadPreviewStage::Evaluate);
    let evaluated = step::evaluate(&model, base.as_deref(), feature_preview.is_some(), cancel)
        .map_err(|mut failure| {
            failure.feature = failure.feature.filter(|id| {
                id == cad.base.id() || cad.active_features().any(|entry| entry.id() == id)
            });
            failure
        })?;
    progress(CadPreviewStage::PrepareDisplay);
    let asset = decode_evaluated_cad(
        evaluated.source,
        evaluated.prepared,
        base.as_deref(),
        cancel,
    )?;
    let feature = feature_preview
        .zip(evaluated.feature_preview)
        .map(|(kind, bytes)| decode_feature_preview(kind, bytes, cancel))
        .transpose()?;
    let prepared = PreparedCad {
        key,
        asset: Arc::new(asset),
        feature,
    };
    if prepared.retained_bytes() > MAX_PREPARED_BYTES {
        return Err("Asset closure exceeds 256 MiB prepared bound".into());
    }
    Ok(prepared)
}

fn decode_feature_preview(
    kind: FeaturePreviewKind,
    bytes: Vec<u8>,
    cancel: &AtomicBool,
) -> Result<FeaturePreview, String> {
    match kind {
        FeaturePreviewKind::Added | FeaturePreviewKind::Removed => {
            let mesh = Box::new(imported::decode(
                bytes.into(),
                GeometryFormat::Step.settings(),
                cancel,
            )?);
            Ok(match kind {
                FeaturePreviewKind::Added => FeaturePreview::Added(mesh),
                _ => FeaturePreview::Removed(mesh),
            })
        }
        FeaturePreviewKind::Edges => {
            let edges: Vec<[[f64; 3]; 2]> =
                serde_json::from_slice(&bytes).map_err(|error| error.to_string())?;
            if edges.is_empty()
                || edges.len() > CadEdge::MAX_SELECTION * 24
                || edges.iter().any(|segment| {
                    segment[0] == segment[1]
                        || !segment
                            .iter()
                            .flatten()
                            .all(|coordinate| coordinate.is_finite())
                })
            {
                return Err("The CAD preview returned invalid edge segments.".into());
            }
            Ok(FeaturePreview::Edges(edges))
        }
    }
}

pub(crate) struct StockPick<T> {
    pub job: Job<T>,
    pub base_digest: Option<[u8; 32]>,
}

pub(crate) struct StockEdgeHit {
    pub reference: CadEdge,
    pub shape: StockEdgeShape,
}

pub(crate) enum StockEdgeShape {
    Line([[f64; 3]; 2]),
    Rim {
        center: [f64; 3],
        point: [f64; 3],
        outline: Vec<[f64; 3]>,
    },
}

impl StockEdgeShape {
    pub(crate) fn outline(&self) -> &[[f64; 3]] {
        match self {
            Self::Line(endpoints) => endpoints,
            Self::Rim { outline, .. } => outline,
        }
    }

    pub(crate) fn world_segments(
        &self,
        pose: crate::source::Pose,
    ) -> impl Iterator<Item = [[f64; 3]; 2]> + '_ {
        self.outline().windows(2).map(move |segment| {
            [segment[0], segment[1]].map(|point| crate::mechanics::point(pose, point))
        })
    }
}

pub(crate) fn prepare_stock_edge(
    root: &ResolvedRoot,
    source: &Path,
    cad: &CadGeometry,
    displayed: &Key,
    prepared: &imported::Asset,
    ray: step::PickRay,
) -> Result<StockPick<Option<StockEdgeHit>>, String> {
    prepare_stock_pick(
        root,
        source,
        cad,
        displayed,
        prepared,
        move |model, bytes, cancel| step::stock_edge(model, bytes, ray, cancel),
    )
}

pub(crate) fn prepare_stock_face(
    root: &ResolvedRoot,
    source: &Path,
    cad: &CadGeometry,
    displayed: &Key,
    prepared: &imported::Asset,
    ray: step::PickRay,
) -> Result<StockPick<step::StockFaceReport>, String> {
    let id = cad.base.id().clone();
    prepare_stock_pick(
        root,
        source,
        cad,
        displayed,
        prepared,
        move |model, bytes, cancel| step::stock_face(model, &id, bytes, ray, cancel),
    )
}

pub(crate) fn prepare_repeat_source(
    root: &ResolvedRoot,
    source: &Path,
    cad: &CadGeometry,
    displayed: &Key,
    prepared: &imported::Asset,
    ray: step::PickRay,
) -> Result<StockPick<Option<ObjectId>>, String> {
    prepare_stock_pick(
        root,
        source,
        cad,
        displayed,
        prepared,
        move |model, bytes, cancel| step::repeat_source(model, bytes, ray, cancel),
    )
}

pub(crate) fn resolve_stock_edge(
    root: &ResolvedRoot,
    source: &Path,
    cad: &CadGeometry,
    displayed: &Key,
    prepared: &imported::Asset,
    reference: CadEdge,
    before: Option<&ObjectId>,
) -> Result<StockPick<imported::DisplaySegment>, String> {
    let earlier = before.and_then(|id| {
        let index = cad.features.iter().position(|feature| feature.id() == id)?;
        let mut earlier = cad.clone();
        earlier.features.truncate(index);
        Some(cad_model(&earlier))
    });
    prepare_stock_pick(
        root,
        source,
        cad,
        displayed,
        prepared,
        move |model, bytes, cancel| {
            step::resolve_stock_edge(
                earlier.as_deref().unwrap_or(model),
                bytes,
                &reference,
                cancel,
            )
        },
    )
}

fn prepare_stock_pick<T: Send + 'static>(
    root: &ResolvedRoot,
    source: &Path,
    cad: &CadGeometry,
    displayed: &Key,
    prepared: &imported::Asset,
    query: impl FnOnce(&str, Option<&[u8]>, &AtomicBool) -> Result<T, String> + Send + 'static,
) -> Result<StockPick<T>, String> {
    let owner = root
        .definitions
        .get(source)
        .ok_or("The CAD Solid's source is unavailable.")?;
    let model = cad_model(cad);
    let key =
        cad_key(source, cad, &model).ok_or("The selected CAD Solid's base is unavailable.")?;
    if &key != displayed {
        return Err("Wait for the selected Solid's exact geometry to finish rebuilding.".into());
    }
    let base = key.input_path().map(Path::to_owned);
    if base
        .as_ref()
        .is_some_and(|path| !path.starts_with(&owner.package) || !root.assets.contains(path))
    {
        return Err("The CAD base file must remain inside its owning package.".into());
    }
    let base_digest = base.as_ref().map(|_| prepared.input_digest());
    let job = Job::spawn(move |cancel| {
        let bytes = base
            .as_deref()
            .map(|path| {
                let bytes = crate::file_io::read(path, imported::MAX_SOURCE_BYTES)
                    .map_err(|error| error.to_string())?;
                if Some(<[u8; 32]>::from(Sha256::digest(&bytes))) != base_digest {
                    return Err(
                        "The CAD base changed. Rebuild the Solid before selecting its geometry."
                            .into(),
                    );
                }
                Ok::<_, String>(bytes)
            })
            .transpose()?;
        query(&model, bytes.as_deref(), &cancel)
    });
    Ok(StockPick { job, base_digest })
}

impl Preview {
    pub fn is_loading(&self) -> bool {
        self.job.is_some() || self.mounts_loading()
    }
    pub(crate) fn mounts_loading(&self) -> bool {
        self.mount_job.is_some()
    }
    /// Loading and import failures are not requests to re-author valid attachments.
    /// Runtime capture still uses the strict, fully prepared geometry check below.
    pub fn attachment_reviews(
        &self,
        graph: &crate::assembly::Graph,
    ) -> BTreeMap<crate::assembly::Address, String> {
        if self.is_loading() || !self.errors.is_empty() {
            BTreeMap::new()
        } else {
            attachment_reviews(graph, &self.ready)
        }
    }
    pub fn refresh(&mut self, root: &ResolvedRoot) -> bool {
        let mount_sources = mount_frames::sources(root);
        let mounts_changed = mount_sources != self.mount_sources;
        if mounts_changed {
            self.mount_sources = mount_sources;
            self.mount_frames = MountFrames::default();
            self.mount_job = (!self.mount_sources.is_empty()).then(|| {
                let requests = mount_frames::Requests::capture(root);
                Job::spawn(move |cancel| requests.prepare(&cancel))
            });
        }
        let requests = requests(root);
        let stamp = requests
            .keys()
            .map(|key| {
                (
                    key.clone(),
                    key.input_path()
                        .and_then(|path| std::fs::metadata(path).ok())
                        .and_then(|m| Some((m.len(), m.modified().ok()?))),
                )
            })
            .collect::<Vec<_>>();
        if self.stamp == stamp {
            return mounts_changed;
        }
        self.ready.retain(|key, _| {
            let previous = self
                .stamp
                .binary_search_by(|(candidate, _)| candidate.cmp(key));
            let current = stamp.binary_search_by(|(candidate, _)| candidate.cmp(key));
            matches!((previous, current), (Ok(a), Ok(b)) if self.stamp[a] == stamp[b])
        });
        if self
            .ready
            .values()
            .map(|asset| asset.retained_bytes())
            .sum::<usize>()
            > MAX_PREPARED_BYTES
        {
            self.ready.clear();
        }
        self.stamp = stamp;
        self.errors.clear();
        self.job = (self.ready.len() != requests.len()).then(|| {
            let ready = self.ready.clone();
            Job::spawn(move |cancel| prepare_missing(requests, ready, &cancel))
        });
        true
    }
    pub(crate) fn poll_mounts(&mut self) -> bool {
        let Some(result) = self.mount_job.as_mut().and_then(Job::poll) else {
            return false;
        };
        self.mount_job = None;
        match result {
            Ok(frames) => self.mount_frames = frames,
            Err(error) => self.errors.push(error.into()),
        }
        true
    }
    pub fn poll(&mut self) -> bool {
        let Some(result) = self.job.as_mut().and_then(Job::poll) else {
            return false;
        };
        self.job = None;
        match result {
            Ok((ready, errors)) => {
                self.ready = ready;
                self.errors = errors;
            }
            Err(e) => self.errors = vec![e.into()],
        }
        true
    }
}

/// Stable acknowledgment of source geometry, excluding paths and decoder/cache identity.
fn geometry_revision(asset: &imported::Asset) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    match asset.source_format() {
        GeometryFormat::Glb => hash.update(b"phoxal.attachment.glb.geometry.v1\0"),
        GeometryFormat::Step => hash.update(b"phoxal.attachment.step.geometry.v1\0"),
    }
    hash.update(asset.source_digest);
    hash.update(asset.settings.unit_scale.to_le_bytes());
    hash.update(asset.settings.source_up.name().as_bytes());
    hash.update(asset.settings.source_forward.name().as_bytes());
    hash.finalize().into()
}
fn endpoint_geometry(
    graph: &crate::assembly::Graph,
    prepared: &Prepared,
    body: &crate::assembly::Address,
) -> Result<Option<[u8; 32]>, String> {
    let body = graph
        .bodies
        .get(body)
        .ok_or("Attachment Solid is unresolved")?;
    if !body.solid.geometry.requires_preparation() {
        return Ok(None);
    }
    let asset = key(&body.source, &body.solid.geometry).and_then(|key| prepared.get(&key))
        .ok_or("Imported endpoint geometry is not prepared; wait for import or resolve its asset error")?;
    Ok(Some(geometry_revision(asset)))
}
/// Capture both actual endpoint origins in the existing parent-owner transaction.
pub fn acknowledge_attachment(
    graph: &crate::assembly::Graph,
    prepared: &Prepared,
    scope: &[phoxal::model::identity::InstanceId],
    attachment: &mut crate::source::Attachment,
) -> Result<(), String> {
    attachment.geometry_a =
        endpoint_geometry(graph, prepared, &graph.endpoint(scope, &attachment.a)?.body)?;
    attachment.geometry_b =
        endpoint_geometry(graph, prepared, &graph.endpoint(scope, &attachment.b)?.body)?;
    Ok(())
}
/// Review advice stays separate from the mechanical graph and the captured attachment frames.
pub fn attachment_reviews(
    graph: &crate::assembly::Graph,
    prepared: &Prepared,
) -> BTreeMap<crate::assembly::Address, String> {
    let mut reviews = BTreeMap::new();
    for constraint in &graph.constraints {
        if constraint.joint.is_some() {
            continue;
        }
        let mut endpoints = Vec::new();
        for (index, body) in [&constraint.a, &constraint.b].into_iter().enumerate() {
            match endpoint_geometry(graph, prepared, body) {
                Ok(actual) if actual == constraint.geometry[index] => {}
                Ok(_) => {
                    let state = if constraint.geometry[index].is_some() {
                        "geometry changed"
                    } else {
                        "geometry has not been reviewed"
                    };
                    endpoints.push(format!("{} {state}", graph.names[body]));
                }
                Err(error) => endpoints.push(format!("{}: {error}", graph.names[body])),
            }
        }
        if !endpoints.is_empty() {
            reviews.insert(
                constraint.address.clone(),
                format!(
                    "{}. The saved attachment between {} and {} remains active. Attachment fit measures the current fit. To record the endpoint geometry, review this attachment in its owning assembly and choose Apply.",
                    endpoints.join(". "),
                    graph.names[&constraint.a],
                    graph.names[&constraint.b],
                ),
            );
        }
    }
    reviews
}

pub(crate) fn setup_warnings(
    graph: &crate::assembly::Graph,
    prepared: &Prepared,
) -> impl Iterator<Item = String> {
    attachment_reviews(graph, prepared).into_values().chain(
        graph.bodies.values().filter(|body| body.solid.manual_mass_review).map(|body| {
            format!("{}: Review manual mass and inertia for the changed CAD geometry in Solid properties.", body.address)
        }),
    )
}

#[cfg(test)]
mod qualification {
    use super::*;
    use phoxal::model::identity::DefinitionUid;

    #[test]
    #[ignore = "requires the native Open Cascade worker"]
    fn repetition_picks_the_original_feature_across_downstream_edits() {
        let cancel = AtomicBool::new(false);
        let model = "cad-v9\n\
            extrude stock xy 0 8 polygon 4 -80 -50 80 -50 80 50 -80 50\n\
            extrude round_cut cut xy 8 -8 circle -46 -24 6\n\
            extrude slot_cut cut xy 8 -8 polygon 4 29 -26 39 -26 39 -20 29 -20\n\
            hole drill +Z -17 15 8 through\n\
            extrude boss add xy 8 4 circle 35 25 10\n\
            linear_pattern row slot_cut x 2 -30\n\
            mirror reflected round_cut yz 8\n\
            linear_pattern drills drill x 2 20\n";
        for (x, y, expected) in [
            (-46., -24., Some("round_cut")),
            (34., -19.8, Some("slot_cut")),
            (34., -20., Some("slot_cut")),
            (-17., 15., Some("drill")),
            (35., 25., Some("boss")),
            (4., -19.8, None),
            (62., -24., None),
            (3., 15., None),
            (0., 0., None),
            (90., 0., None),
        ] {
            let ray = step::PickRay {
                kind: step::PickKind::Face,
                origin: [x * 0.001, y * 0.001, 0.05],
                direction: [0., 0., -1.],
                range: 0.1,
                tolerance: 0.0007,
            };
            let result = step::repeat_source(model, None, ray, &cancel).unwrap();
            assert_eq!(result.as_ref().map(ObjectId::as_str), expected, "{x}, {y}");
        }
        let revolve = "cad-v9\nbox stock 100 100 10\n\
            revolve lathe add xz 0 1 0 6.283185307179586 polygon 4 11 5 19 5 19 9 11 9\n";
        let intersect = "cad-v9\nbox stock 100 100 10\n\
            extrude trim intersect xy -5 10 polygon 4 -40 -40 40 -40 40 40 -40 40\n";
        for (model, origin, direction, expected) in [
            (revolve, [0.015, 0., 0.05], [0., 0., -1.], Some("lathe")),
            (intersect, [0.1, 0., 0.], [-1., 0., 0.], Some("trim")),
            // The common top surface belongs to both the stock and the intersection tool.
            (intersect, [0., 0., 0.05], [0., 0., -1.], None),
        ] {
            let ray = step::PickRay {
                kind: step::PickKind::Face,
                origin,
                direction,
                range: 0.2,
                tolerance: 0.0007,
            };
            let result = step::repeat_source(model, None, ray, &cancel).unwrap();
            assert_eq!(result.as_ref().map(ObjectId::as_str), expected);
        }
    }

    #[test]
    #[ignore = "requires the native Open Cascade worker"]
    fn repetition_picks_an_authored_hole_from_either_opening_on_every_axis() {
        use crate::model::Axis;
        let cancel = AtomicBool::new(false);
        for side in [
            Axis::PositiveX,
            Axis::NegativeX,
            Axis::PositiveY,
            Axis::NegativeY,
            Axis::PositiveZ,
            Axis::NegativeZ,
        ] {
            let model = format!(
                "cad-v9\nbox stock 100 100 100\nhole drill {} 17 -21 8 through\n",
                side.name()
            );
            let [u, v] = side.plane_indices();
            for sign in [1., -1.] {
                let outward = DVec3::from_array(side.vector()) * sign;
                let mut origin = (outward * 0.1).to_array();
                origin[u] = 0.017;
                origin[v] = -0.021;
                let ray = step::PickRay {
                    kind: step::PickKind::Face,
                    origin,
                    direction: (-outward).to_array(),
                    range: 0.2,
                    tolerance: 0.0007,
                };
                let result = step::repeat_source(&model, None, ray, &cancel).unwrap();
                assert_eq!(result.as_ref().map(ObjectId::as_str), Some("drill"));
            }
        }
    }

    #[test]
    #[ignore = "requires the native Open Cascade worker"]
    fn boolean_preview_mesh_covers_only_the_material_that_changes() {
        let cancel = AtomicBool::new(false);
        for (mode, start, depth, kind, expected) in [
            (
                "cut",
                -6.,
                12.,
                FeaturePreviewKind::Removed,
                [-0.004, 0.004],
            ),
            (
                "cut",
                4.,
                -12.,
                FeaturePreviewKind::Removed,
                [-0.004, 0.004],
            ),
            ("add", 4., 12., FeaturePreviewKind::Added, [0.004, 0.016]),
        ] {
            let model = format!(
                "cad-v9\nbox stock 100 60 8\nextrude sample {mode} xy {start} {depth} circle 0 0 22\n"
            );
            let evaluated = step::evaluate(&model, None, true, &cancel).unwrap();
            let cue =
                decode_feature_preview(kind, evaluated.feature_preview.unwrap(), &cancel).unwrap();
            let mesh = match (mode, cue) {
                ("cut", FeaturePreview::Removed(mesh)) | ("add", FeaturePreview::Added(mesh)) => {
                    mesh
                }
                _ => panic!("expected a material preview for {mode}"),
            };
            let (low, high) = mesh.bounds;
            assert!(
                (low[2] - expected[0]).abs() < 1e-6,
                "{mode} lower bound {low:?}"
            );
            assert!(
                (high[2] - expected[1]).abs() < 1e-6,
                "{mode} upper bound {high:?}"
            );
            assert!(
                (high[0] - low[0] - 0.022).abs() < 1e-5,
                "{mode} covered more than the bore diameter"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn preparation_uses_the_authored_format_when_an_owned_asset_is_aliased() {
        let temp = tempfile::tempdir().unwrap();
        let source = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../tests/fixtures/workbench/imported/assets/cube.glb");
        let target = temp.path().join("geometry");
        std::fs::copy(source, &target).unwrap();
        std::os::unix::fs::symlink("geometry", temp.path().join("cube.glb")).unwrap();
        let system = temp.path().join("component.xml");
        std::fs::write(
            &system,
            format!(
                r#"<component schema="1" uid="{}" name="Imported asset alias">
<solid id="cube" geometry="glb" asset="cube.glb"/>
<primary body="cube"/>
</component>"#,
                DefinitionUid::from_bytes([212; 16]).unwrap()
            ),
        )
        .unwrap();
        let root = crate::resolution::resolve(&system).unwrap();
        assert!(root.is_valid(), "{:?}", root.diagnostics);
        let (ready, errors) = prepare(requests(&root), &AtomicBool::new(false)).unwrap();
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(ready.len(), 1);
        let (key, asset) = ready.first_key_value().unwrap();
        assert_eq!(
            key.file_path(),
            Some(target.canonicalize().unwrap().as_path())
        );
        assert_eq!(asset.source_format(), GeometryFormat::Glb);
    }

    #[test]
    fn an_unreviewed_attachment_warns_while_invalid_geometry_still_refuses_capture() {
        let temp = tempfile::tempdir().unwrap();
        let source = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../tests/fixtures/workbench/imported/assets/cube.glb");
        std::fs::copy(source, temp.path().join("shape.glb")).unwrap();
        let uid = |n| DefinitionUid::from_bytes([n; 16]).unwrap();
        std::fs::write(temp.path().join("imported.xml"), format!(r#"<component schema="1" uid="{}" name="Imported">
<solid id="imported" geometry="glb" asset="shape.glb" scale="1" up="+Z" forward="+X" collider="convex" mass="1" center="0 0 0" inertia="0.01 0.01 0.01 0 0 0"/>
<primary body="imported"/></component>"#, uid(217))).unwrap();
        std::fs::write(temp.path().join("base.xml"), format!(r#"<component schema="1" uid="{}" name="Base"><solid id="base" geometry="box" size="0.1 0.1 0.1"/><primary body="base"/></component>"#, uid(218))).unwrap();
        std::fs::write(
            temp.path().join("system.xml"),
            format!(
                r#"<system schema="1" uid="{}" name="Imported attachment">
<include id="imported" ownership="owned" path="imported.xml"/>
<include id="base" ownership="owned" path="base.xml"/>
<primary child="base"/>
<attachment id="join" a="base.solid:base" b="imported.solid:imported"/>
</system>"#,
                uid(210)
            ),
        )
        .unwrap();
        let scene = temp.path().join("scene.xml");
        std::fs::write(&scene, format!(r#"<scene schema="1" uid="{}" name="Geometry review"><include id="subject" ownership="owned" path="system.xml"/></scene>"#,DefinitionUid::from_bytes([211;16]).unwrap())).unwrap();
        let root = crate::resolution::resolve(&scene).unwrap();
        let graph = crate::assembly::Graph::build(&root);
        let mut preview = Preview::default();
        preview.refresh(&root);
        assert!(preview.is_loading());
        assert!(
            preview.attachment_reviews(&graph).is_empty(),
            "Loading must not create a review warning in Console history"
        );
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !preview.poll() {
            assert!(std::time::Instant::now() < deadline);
            std::thread::yield_now();
        }
        assert!(!preview.is_loading());
        assert!(preview.errors.is_empty());
        assert_eq!(
            preview.attachment_reviews(&graph).len(),
            1,
            "A genuinely unacknowledged geometry still requires review after loading"
        );
        let cancel = AtomicBool::new(false);
        let prepared = crate::run::Prepared::capture(&scene, &cancel).unwrap();
        assert_eq!(prepared.graph.constraints.len(), 1);
        assert_eq!(prepared.setup_warnings.len(), 1);
        assert!(prepared.setup_warnings[0].contains("geometry has not been reviewed"));

        std::fs::write(temp.path().join("shape.glb"), b"invalid geometry").unwrap();
        let error = crate::run::Prepared::capture(&scene, &cancel)
            .err()
            .unwrap();
        assert!(error.contains("shape.glb"), "{error}");
    }
    /// Same external export workflow as the native editor: rewrite only the GLB JSON chunk,
    /// preserving the binary mesh buffer and producing a different valid source revision.
    fn exported_geometry(bytes: &[u8]) -> Vec<u8> {
        let length = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
        let mut json: serde_json::Value = serde_json::from_slice(&bytes[20..20 + length]).unwrap();
        json["nodes"][0]["scale"] = serde_json::json!([1.5, 1., 1.]);
        let mut json = serde_json::to_vec(&json).unwrap();
        while !json.len().is_multiple_of(4) {
            json.push(b' ');
        }
        let tail = &bytes[20 + length..];
        let mut out = b"glTF".to_vec();
        out.extend(2u32.to_le_bytes());
        out.extend(((20 + json.len() + tail.len()) as u32).to_le_bytes());
        out.extend((json.len() as u32).to_le_bytes());
        out.extend(b"JSON");
        out.extend(json);
        out.extend(tail);
        out
    }
    #[test]

    fn forwarded_imported_geometry_review_is_undoable_and_preserves_frames_and_captured_assets() {
        use crate::{documents::DocumentSession, source::*};
        use phoxal::model::identity::RunGeneration;
        let temp = tempfile::tempdir().unwrap();
        let uid = |n| DefinitionUid::from_bytes([n; 16]).unwrap();
        let asset = temp.path().join("shape.glb");
        let original = std::fs::read(
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../tests/fixtures/workbench/imported/assets/cube.glb"),
        )
        .unwrap();
        std::fs::write(&asset, &original).unwrap();
        std::fs::write(temp.path().join("leaf.xml"), format!(r#"<component schema="1" uid="{}" name="Imported leaf"><solid id="mesh" geometry="glb" asset="shape.glb" scale="1" up="+Z" forward="+X" collider="convex" mass="1" center="0 0 0" inertia="0.01 0.01 0.01 0 0 0"/><primary body="mesh"/></component>"#,uid(213))).unwrap();
        std::fs::write(temp.path().join("nested.xml"), format!(r#"<component schema="1" uid="{}" name="Nested"><include id="leaf" ownership="owned" path="leaf.xml"/><primary child="leaf"/></component>"#,uid(214))).unwrap();
        std::fs::write(temp.path().join("base.xml"), format!(r#"<component schema="1" uid="{}" name="Base"><solid id="base" geometry="box" size="0.1 0.1 0.1"/><primary body="base"/></component>"#,uid(219))).unwrap();
        let owner = temp.path().join("system.xml");
        std::fs::write(&owner, format!(r#"<system schema="1" uid="{}" name="Owner"><include id="base" ownership="owned" path="base.xml"/><primary child="base"/><include id="nested" ownership="owned" path="nested.xml"/><attachment id="join" a="base.solid:base" b="nested.leaf.solid:mesh"/></system>"#,uid(215))).unwrap();
        let scene = temp.path().join("scene.xml");
        std::fs::write(&scene, format!(r#"<scene schema="1" uid="{}" name="Scene"><environment gravity="0 0 0" ground="false"/><include id="subject" ownership="owned" path="system.xml"/></scene>"#,uid(216))).unwrap();
        let owner = owner.canonicalize().unwrap();
        let mut session = DocumentSession::open(&owner).unwrap();
        let root = crate::resolution::resolve(&owner).unwrap();
        let graph = crate::assembly::Graph::build(&root);
        graph.require_valid().unwrap();
        let cancel = AtomicBool::new(false);
        let (prepared, errors) = prepare(requests(&root), &cancel).unwrap();
        assert!(errors.is_empty());
        let Definition::Assembly(c) = session.root().definition() else {
            panic!()
        };
        let mut attachment = c.integration.attachments[0].clone();
        assert_eq!(attachment_reviews(&graph, &prepared).len(), 1);
        acknowledge_attachment(&graph, &prepared, &[], &mut attachment).unwrap();
        assert!(attachment.geometry_a.is_none());
        assert!(attachment.geometry_b.is_some());
        let old_ack = attachment.geometry_b;
        session
            .apply(&owner, &[Edit::ReplaceAttachment(attachment.clone())])
            .unwrap();
        session.save().unwrap();
        let captured = crate::run::Prepared::capture(&scene, &cancel).unwrap();
        let old_asset = captured.assets.values().next().unwrap().clone();
        let old_poses = crate::run::Simulation::new(captured.clone(), RunGeneration::INITIAL)
            .unwrap()
            .observation()
            .poses;
        std::fs::write(&asset, exported_geometry(&original)).unwrap();
        let changed = crate::resolution::resolve(&owner).unwrap();
        let changed_graph = crate::assembly::Graph::build(&changed);
        changed_graph.require_valid().unwrap();
        let (changed_assets, errors) = prepare(requests(&changed), &cancel).unwrap();
        assert!(errors.is_empty());
        let review = attachment_reviews(&changed_graph, &changed_assets);
        assert_eq!(review.len(), 1);
        let changed_endpoint = &changed_graph.constraints[0].b;
        assert_eq!(changed_endpoint.to_string(), "nested/leaf/mesh");
        assert!(review.values().next().unwrap().contains(&format!(
            "{} geometry changed",
            changed_graph.names[changed_endpoint]
        )));
        let revised = crate::run::Prepared::capture(&scene, &cancel).unwrap();
        assert_eq!(revised.setup_warnings.len(), 1);
        assert!(revised.setup_warnings[0].contains("geometry changed"));
        assert_eq!(revised.graph.constraints.len(), 1);
        assert_ne!(captured.configuration, revised.configuration);
        let mut revised_run = crate::run::Simulation::new(revised, RunGeneration::INITIAL).unwrap();
        assert_eq!(revised_run.observation().poses, old_poses);
        revised_run.step().unwrap();
        assert_eq!(&*old_asset.source, &original);
        assert_ne!(
            old_asset.bounds,
            changed_assets.values().next().unwrap().bounds
        );
        let mut old_run =
            crate::run::Simulation::new(captured.clone(), RunGeneration::INITIAL).unwrap();
        old_run.step().unwrap();
        // Reset creates from the same owned capture, never from the newly exported file.
        let reset = crate::run::Simulation::new(captured, RunGeneration::INITIAL).unwrap();
        assert_eq!(reset.observation().poses, old_poses);
        let old_frames = (attachment.frame_a, attachment.frame_b);
        acknowledge_attachment(&changed_graph, &changed_assets, &[], &mut attachment).unwrap();
        assert_ne!(attachment.geometry_b, old_ack);
        let edits = crate::mechanism_edit::attachment_edits(
            &changed_graph,
            session.root().definition(),
            &[],
            attachment.clone(),
        )
        .unwrap();
        assert_eq!(
            edits.len(),
            1,
            "geometry review must not move any source Solid or occurrence"
        );
        let before_review = session.root().source().to_owned();
        session.apply(&owner, &edits).unwrap();
        session.save().unwrap();
        let recaptured = crate::run::Prepared::capture(&scene, &cancel).unwrap();
        assert!(attachment_reviews(&recaptured.graph, &recaptured.assets).is_empty());
        assert_eq!((attachment.frame_a, attachment.frame_b), old_frames);
        session.undo().unwrap();
        assert_eq!(session.root().source(), before_review);
        session.save().unwrap();
        let unreviewed = crate::run::Prepared::capture(&scene, &cancel).unwrap();
        assert_eq!(unreviewed.setup_warnings.len(), 1);
        // A copied source/asset location with identical bytes and settings keeps its acknowledgment.
        session.redo().unwrap();
        session.save().unwrap();
        let copy = temp.path().join("copy");
        std::fs::create_dir(&copy).unwrap();
        for file in [
            "system.xml",
            "base.xml",
            "nested.xml",
            "leaf.xml",
            "shape.glb",
        ] {
            std::fs::copy(temp.path().join(file), copy.join(file)).unwrap();
        }
        let copied = crate::resolution::resolve(copy.join("system.xml")).unwrap();
        let (copied_assets, errors) = prepare(requests(&copied), &cancel).unwrap();
        assert!(errors.is_empty());
        assert!(
            attachment_reviews(&crate::assembly::Graph::build(&copied), &copied_assets).is_empty()
        );
        // Import settings, including an axis change, are part of the reviewed geometry.
        let leaf = copy.join("leaf.xml");
        let source = std::fs::read_to_string(&leaf).unwrap();
        std::fs::write(
            &leaf,
            source.replace("up=\"+Z\" forward=\"+X\"", "up=\"+Y\" forward=\"+X\""),
        )
        .unwrap();
        let rotated = crate::resolution::resolve(copy.join("system.xml")).unwrap();
        let (rotated_assets, errors) = prepare(requests(&rotated), &cancel).unwrap();
        assert!(errors.is_empty());
        assert_eq!(
            attachment_reviews(&crate::assembly::Graph::build(&rotated), &rotated_assets).len(),
            1
        );
    }
}
