mod manufacturing;

use super::{Key, key, prepare, requests, step};
use crate::{
    file_io::FileStamp,
    imported::{Asset, MAX_SOURCE_BYTES},
    mechanics,
    model::GeometryFormat,
    resolution::{DefinitionSource, ResolvedRoot},
    source::{CadBase, CadGeometry, Definition, Geometry, Kind, Pose},
};
use bevy::math::{DMat3, DQuat, DVec3};
use manufacturing::Format;
use phoxal::model::identity::ObjectId;
use rapier3d::{parry::query::Ray, prelude::Vector};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    io::Write as _,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};
use step::{ExportGeometry, ExportKind, ExportPart, PickHit, PickKind, PickRay};

pub(crate) struct Exported {
    pub(crate) solids: usize,
    pub(crate) frame: &'static str,
}

pub(crate) fn export(
    source: &Path,
    target: Option<&str>,
    output: &Path,
    cancel: &AtomicBool,
) -> Result<Exported, String> {
    let destination = Destination::new(output, target.is_some())?;
    let (name, parts) = exact_parts(source, target, cancel)?;
    destination.write(&name, &parts, cancel)
}

struct Destination<'a> {
    path: &'a Path,
    mesh: Option<Format>,
    kind: ExportKind,
    frame: &'static str,
}

impl<'a> Destination<'a> {
    fn new(path: &'a Path, single_solid: bool) -> Result<Self, String> {
        let mesh = Format::from_path(path);
        let (kind, frame) = match (mesh, single_solid) {
            (Some(_), true) => (ExportKind::Mesh, "print"),
            (Some(_), false) => {
                return Err("Select one Solid with --solid for STL or 3MF export".into());
            }
            (None, true) if GeometryFormat::from_path(path) == Some(GeometryFormat::Step) => {
                (ExportKind::Part, "solid")
            }
            (None, false) if GeometryFormat::from_path(path) == Some(GeometryFormat::Step) => {
                (ExportKind::Assembly, "assembly")
            }
            _ => return Err("Use .step, .stp, .stl, or .3mf for CAD export".into()),
        };
        if path.symlink_metadata().is_ok() {
            return Err(format!(
                "A file already exists at {}. Choose a new name.",
                path.display()
            ));
        }
        Ok(Self {
            path,
            mesh,
            kind,
            frame,
        })
    }

    fn write(
        self,
        name: &str,
        parts: &[ExportPart],
        cancel: &AtomicBool,
    ) -> Result<Exported, String> {
        let bytes = step::export(name, parts, self.kind, cancel)?;
        let directory = self
            .path
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let mut staged =
            tempfile::NamedTempFile::new_in(directory).map_err(|error| error.to_string())?;
        match self.mesh {
            Some(format) => manufacturing::write(format, bytes, staged.as_file_mut(), cancel)?,
            None => staged
                .write_all(&bytes)
                .map_err(|error| error.to_string())?,
        }
        if cancel.load(Ordering::Acquire) {
            return Err("CAD export cancelled".into());
        }
        staged
            .persist_noclobber(self.path)
            .map_err(|error| format!("{}: {}", self.path.display(), error.error))?;
        Ok(Exported {
            solids: parts.len(),
            frame: self.frame,
        })
    }
}

/// Export a Solid from applied source captured by the desktop, including unsaved XML.
pub(crate) struct SolidExport {
    pub(crate) name: String,
    geometry: Geometry,
    request: Option<(Key, super::Request)>,
    input: Option<(PathBuf, FileStamp)>,
}

impl SolidExport {
    pub(crate) fn supports(geometry: &Geometry) -> bool {
        match geometry {
            Geometry::Imported { asset, .. } => {
                GeometryFormat::from_path(Path::new(asset)) == Some(GeometryFormat::Step)
            }
            _ => true,
        }
    }

    pub(crate) fn capture(
        root: &ResolvedRoot,
        owner: &Path,
        id: &ObjectId,
    ) -> Result<Self, String> {
        let source = root
            .definitions
            .get(owner)
            .ok_or("The Solid owner is no longer resolved.")?;
        let document = &source.document;
        let solid = super::replacement::local_solid(document, id)?;
        if let Some(issue) = document
            .issues()
            .iter()
            .find(|issue| issue.object.as_deref() == Some(id.as_str()))
        {
            return Err(issue.diagnostic.to_string());
        }
        let geometry = &solid.geometry;
        if !Self::supports(geometry) {
            return Err("Choose an exact CAD Solid, STEP source, or primitive. GLB geometry is a display mesh.".into());
        }
        let request = if geometry.requires_preparation() {
            let key = key(owner, geometry).ok_or("The authored geometry is unavailable.")?;
            let request = requests(root)
                .remove(&key)
                .ok_or("Geometry is outside its admitted source package.")?;
            Some((key, request))
        } else {
            None
        };
        let input = request
            .as_ref()
            .and_then(|(key, _)| key.input_path())
            .map(|path| {
                let relative = geometry
                    .external_asset()
                    .ok_or("The external geometry path is missing.")?;
                let alias = owner
                    .parent()
                    .ok_or("The Solid owner has no directory.")?
                    .join(relative);
                let stamp = FileStamp::read(path)
                    .ok_or("The geometry file changed. Reopen export to review it.")?;
                Ok::<_, String>((alias, stamp))
            })
            .transpose()?;
        Ok(Self {
            name: document.object_name(id),
            geometry: geometry.clone(),
            request,
            input,
        })
    }

    pub(crate) fn matches(&self, document: &crate::source::SourceDocument, id: &ObjectId) -> bool {
        super::replacement::local_solid(document, id)
            .is_ok_and(|solid| solid.geometry == self.geometry)
    }

    fn verify_input(&self) -> Result<(), String> {
        if let Some((alias, before)) = &self.input
            && let Some(path) = self.request.as_ref().and_then(|(key, _)| key.input_path())
            && (alias.canonicalize().ok().as_deref() != Some(path)
                || FileStamp::read(path).as_ref() != Some(before))
        {
            return Err("The geometry file changed. Reopen export to review it.".into());
        }
        Ok(())
    }

    pub(crate) fn write(&self, output: &Path, cancel: &AtomicBool) -> Result<(), String> {
        let destination = Destination::new(output, true)?;
        self.verify_input()?;
        let asset = if let Some((key, request)) = &self.request {
            let (mut prepared, errors) =
                prepare(BTreeMap::from([(key.clone(), request.clone())]), cancel)?;
            self.verify_input()?;
            if !errors.is_empty() {
                return Err(errors.join("\n"));
            }
            prepared.remove(key)
        } else {
            None
        };
        let part = exact_part(
            self.name.clone(),
            &self.geometry,
            asset.as_deref(),
            Pose::default(),
        )?;
        destination.write(&self.name, &[part], cancel).map(|_| ())
    }
}

pub(crate) fn pick(
    source: &Path,
    target: &str,
    ray: PickRay,
    cancel: &AtomicBool,
) -> Result<Option<PickHit>, String> {
    let (_, mut parts) = exact_parts(source, Some(target), cancel)?;
    step::pick(
        parts.pop().expect("resolved a single named Solid"),
        ray,
        cancel,
    )
}

pub(crate) fn pick_reference(
    geometry: &Geometry,
    asset: Option<&Asset>,
    pose: Pose,
    ray: PickRay,
    cancel: &AtomicBool,
) -> Result<Option<PickHit>, String> {
    let part = exact_part("Reference Solid".into(), geometry, asset, pose)?;
    step::pick(part, ray, cancel)
}

pub(crate) fn pick_stock_face(
    source: &Path,
    target: &str,
    ray: PickRay,
    cancel: &AtomicBool,
) -> Result<step::StockFaceReport, String> {
    let (model, base, _) = box_cad(source, target)?;
    step::stock_face(&model, &base, None, ray, cancel)
}

#[derive(Serialize)]
pub(crate) struct CadBasePick {
    solid: String,
    frame: &'static str,
    owner_revision: String,
    base: String,
    #[serde(flatten)]
    witness: BaseWitness,
}

#[derive(Serialize)]
#[serde(untagged)]
enum BaseWitness {
    Face {
        hit: Option<step::StockFaceHit>,
        reason: Option<step::StockFaceMiss>,
    },
    Edge {
        hit: Option<BaseEdgeHit>,
    },
}

#[derive(Serialize)]
struct BaseEdgeHit {
    reference: EdgeReference,
    #[serde(flatten)]
    shape: BaseEdgeShape,
}

#[derive(Serialize)]
#[serde(untagged)]
enum BaseEdgeShape {
    Line { endpoints_m: [[f64; 3]; 2] },
    Rim { outline_m: Vec<[f64; 3]> },
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(untagged)]
pub(crate) enum EdgeReference {
    Line {
        planes: [String; 2],
        #[serde(skip_serializing_if = "Option::is_none")]
        at_m: Option<f64>,
    },
    Rim {
        rim: String,
    },
}

impl From<&crate::source::CadEdge> for EdgeReference {
    fn from(edge: &crate::source::CadEdge) -> Self {
        match edge {
            crate::source::CadEdge::Planes { planes, at } => Self::Line {
                planes: planes.map(|side| side.name().into()),
                at_m: *at,
            },
            crate::source::CadEdge::Rim(side) => Self::Rim {
                rim: side.name().into(),
            },
        }
    }
}

pub(crate) fn pick_cad_base(
    source: &Path,
    target: &str,
    ray: PickRay,
    cancel: &AtomicBool,
) -> Result<CadBasePick, String> {
    let root = crate::resolution::resolve(source)?;
    root.require_valid()?;
    let (owner, cad) = local_cad(&root, target)?;
    let model = super::cad_model(cad);
    let base = cad.base.id();
    let step = if let CadBase::Step { asset, .. } = &cad.base {
        let authored = owner
            .path
            .parent()
            .ok_or("The CAD Solid has no owning directory.")?
            .join(asset);
        let path = authored.canonicalize().map_err(|error| error.to_string())?;
        if !path.starts_with(&owner.package) || !root.assets.contains(&path) {
            return Err("The CAD base file must remain inside its owning package.".into());
        }
        let stamp = FileStamp::read(&path).ok_or("The STEP base is unavailable.")?;
        let bytes =
            crate::file_io::read(&path, MAX_SOURCE_BYTES).map_err(|error| error.to_string())?;
        if FileStamp::read(&path).as_ref() != Some(&stamp)
            || authored.canonicalize().as_ref().ok() != Some(&path)
        {
            return Err("The STEP base changed. Pick its geometry again.".into());
        }
        Some(bytes)
    } else {
        None
    };
    let witness = match ray.kind {
        PickKind::BaseFace => {
            let report = step::stock_face(&model, base, step.as_deref(), ray, cancel)?;
            BaseWitness::Face {
                hit: report.hit,
                reason: report.reason,
            }
        }
        PickKind::BaseEdge => BaseWitness::Edge {
            hit: step::stock_edge(&model, step.as_deref(), ray, cancel)?.map(|hit| BaseEdgeHit {
                reference: (&hit.reference).into(),
                shape: match hit.shape {
                    super::StockEdgeShape::Line(endpoints_m) => BaseEdgeShape::Line { endpoints_m },
                    super::StockEdgeShape::Rim { outline, .. } => {
                        BaseEdgeShape::Rim { outline_m: outline }
                    }
                },
            }),
        },
        _ => return Err("Choose base-face or base-edge to pick a CAD reference.".into()),
    };
    Ok(CadBasePick {
        solid: target.to_owned(),
        frame: "solid",
        owner_revision: owner
            .document
            .digest()
            .as_bytes()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect(),
        base: base.to_string(),
        witness,
    })
}

pub(crate) fn resolve_stock_face(
    source: &Path,
    target: &str,
    base: &ObjectId,
    anchor: step::StockAnchor,
    cancel: &AtomicBool,
) -> Result<Result<[f64; 3], step::StockAnchorMiss>, String> {
    let (model, _, size) = box_cad(source, target)?;
    step::stock_anchors(&model, base, size, &[anchor], cancel)?
        .into_iter()
        .next()
        .ok_or_else(|| "The CAD worker omitted the requested stock anchor".into())
}

// A Solid-local reference can be inspected during a mechanical repair.
fn box_cad(source: &Path, target: &str) -> Result<(String, ObjectId, [f64; 3]), String> {
    let root = crate::resolution::resolve(source)?;
    root.require_valid()?;
    let (_, cad) = local_cad(&root, target)?;
    if let CadBase::Box { id, size } = &cad.base {
        return Ok((super::cad_model(cad), id.clone(), *size));
    }
    Err("Stock face queries require a Solid with an authored CAD Box base.".into())
}

fn local_cad<'a>(
    root: &'a ResolvedRoot,
    target: &str,
) -> Result<(&'a DefinitionSource, &'a CadGeometry), String> {
    if !root.root().kind().is_assembly() {
        return Err("Choose a saved Component or System for a CAD base query.".into());
    }
    let address: crate::assembly::Address = target.parse()?;
    let mut occurrences = root
        .occurrences
        .iter()
        .filter(|occurrence| occurrence.path.instances == address.scope);
    let unknown = || format!("Unknown Solid {target:?}. Use its occurrence path and Solid ID.");
    let occurrence = occurrences.next().ok_or_else(unknown)?;
    if occurrences.next().is_some() {
        return Err(format!("Solid address {target:?} is ambiguous."));
    }
    let owner = &root.definitions[&occurrence.source];
    let Definition::Assembly(component) = owner.document.definition() else {
        return Err(unknown());
    };
    let solid = component
        .solids
        .iter()
        .find(|solid| solid.id == address.object)
        .ok_or_else(unknown)?;
    let Geometry::Cad(cad) = &solid.geometry else {
        return Err(format!("Solid {target:?} needs an authored CAD base."));
    };
    Ok((owner, cad))
}

/// Capture an exact surface point in the coordinate frame shared by the part pose and ray.
pub(crate) fn pick_surface_point(
    geometry: &Geometry,
    asset: Option<&Asset>,
    pose: Pose,
    origin: [f64; 3],
    direction: [f64; 3],
    range: f64,
    cancel: &AtomicBool,
) -> Result<[f64; 3], String> {
    if cancel.load(Ordering::Acquire) {
        return Err("Surface measurement cancelled".into());
    }
    if !origin.into_iter().all(f64::is_finite) || !range.is_finite() || range <= 0. {
        return Err("Use a finite measurement ray and positive range".into());
    }
    let direction = DVec3::from_array(direction)
        .try_normalize()
        .ok_or("Use a finite nonzero measurement ray direction")?
        .to_array();
    let point = if geometry.requires_preparation() {
        let part = exact_part("Reference Solid".into(), geometry, asset, pose)?;
        let ray = PickRay {
            kind: PickKind::Face,
            origin,
            direction,
            range,
            tolerance: 0.,
        };
        let Some(PickHit::Face { point_m, .. }) = step::pick(part, ray, cancel)? else {
            return Err("Choose a visible surface to measure".into());
        };
        point_m
    } else {
        let (shape, local) = mechanics::primitive(geometry)?;
        let ray = Ray::new(Vector::from_array(origin), Vector::from_array(direction));
        let distance = shape
            .cast_ray(&(mechanics::rigid(pose) * local), &ray, range, false)
            .ok_or("Choose a visible surface to measure")?;
        (ray.origin + ray.dir * distance).to_array()
    };
    if !point.into_iter().all(f64::is_finite) {
        return Err("The surface query returned an invalid measurement point".into());
    }
    Ok(point)
}

/// Capture an exact plane in the coordinate frame shared by the part pose and ray.
pub(crate) fn pick_planar_face(
    geometry: &Geometry,
    asset: Option<&Asset>,
    pose: Pose,
    origin: [f64; 3],
    direction: [f64; 3],
    range: f64,
    cancel: &AtomicBool,
) -> Result<Pose, String> {
    planar_face(geometry, asset, pose, origin, direction, range, cancel).map(|face| face.plane)
}

#[derive(Clone)]
pub(crate) struct PlanarFace {
    pub(crate) plane: Pose,
    pub(crate) boundary: Vec<Vec<[f64; 3]>>,
    pub(crate) outline: step::PlanarOutline,
}

pub(crate) fn sketch_section(
    geometry: &Geometry,
    asset: Option<&Asset>,
    pose: Pose,
    plane: Pose,
    target: step::SectionTarget,
    ray: PickRay,
    cancel: &AtomicBool,
) -> Result<step::SketchSection, String> {
    let part = exact_part("Reference Solid".into(), geometry, asset, pose)?;
    step::sketch_section(part, plane, target, ray, cancel)
}

pub(crate) fn planar_face(
    geometry: &Geometry,
    asset: Option<&Asset>,
    pose: Pose,
    origin: [f64; 3],
    direction: [f64; 3],
    range: f64,
    cancel: &AtomicBool,
) -> Result<PlanarFace, String> {
    let part = exact_part("Reference Solid".into(), geometry, asset, pose)?;
    let ray = PickRay {
        kind: PickKind::PlanarFace,
        origin,
        direction,
        range,
        tolerance: 0.,
    };
    let Some(PickHit::Face {
        surface,
        point_m: position,
        normal: Some(normal),
        boundary_m: boundary,
        outline_m: outline,
        ..
    }) = step::pick(part, ray, cancel)?
    else {
        return Err("Choose the interior of a visible flat face.".into());
    };
    if surface != "plane" || !position.into_iter().all(f64::is_finite) {
        return Err("The CAD worker returned an invalid planar face".into());
    }
    let normal = DVec3::from_array(normal)
        .try_normalize()
        .ok_or("The CAD worker returned an invalid face normal")?;
    // Prefer the caller's +X and use +Y when projecting +X would be unstable.
    let preferred = if normal.x.abs() < 0.95 {
        DVec3::X
    } else {
        DVec3::Y
    };
    let x = (preferred - normal * normal.dot(preferred)).normalize();
    let y = normal.cross(x);
    let rotation = DQuat::from_mat3(&DMat3::from_cols(x, y, normal))
        .normalize()
        .to_array();
    Ok(PlanarFace {
        plane: Pose { position, rotation },
        boundary,
        outline,
    })
}

pub(super) fn exact_part(
    name: String,
    geometry: &Geometry,
    asset: Option<&Asset>,
    pose: Pose,
) -> Result<ExportPart, String> {
    let mut settings = GeometryFormat::Step.settings();
    let geometry = match geometry {
        Geometry::Box(size) => ExportGeometry::Box(*size),
        Geometry::Sphere(radius) => ExportGeometry::Sphere(*radius),
        Geometry::Cylinder { radius, length } => ExportGeometry::Cylinder {
            radius: *radius,
            length: *length,
        },
        Geometry::Capsule { radius, length } => ExportGeometry::Capsule {
            radius: *radius,
            length: *length,
        },
        Geometry::Imported { asset, .. }
            if GeometryFormat::from_path(Path::new(asset)) != Some(GeometryFormat::Step) =>
        {
            return Err(
                "Select an exact CAD Solid or a STEP source. GLB geometry is a display mesh."
                    .into(),
            );
        }
        Geometry::Cad(_) | Geometry::Imported { .. } => {
            let prepared = asset
                .filter(|asset| asset.source_format() == GeometryFormat::Step)
                .ok_or("Exact CAD geometry is not ready")?;
            settings = prepared.settings;
            ExportGeometry::Step(prepared.source.clone())
        }
    };
    Ok(ExportPart {
        name,
        pose,
        settings,
        geometry,
    })
}

fn exchange_graph(
    source: &Path,
    cancel: &AtomicBool,
) -> Result<(ResolvedRoot, crate::assembly::Graph), String> {
    let root = crate::resolution::resolve(source)?;
    root.require_valid()?;
    if !matches!(root.root().kind(), Kind::Component | Kind::System) {
        return Err("CAD operations require a Component or System definition".into());
    }
    crate::preparation::check_cancelled(cancel)?;
    let graph = crate::assembly::Graph::build_for_exchange(&root);
    graph.require_valid()?;
    Ok((root, graph))
}

fn exact_parts(
    source: &Path,
    target: Option<&str>,
    cancel: &AtomicBool,
) -> Result<(String, Vec<ExportPart>), String> {
    let (root, graph) = exchange_graph(source, cancel)?;
    let bodies = graph
        .bodies
        .values()
        .filter(|body| target.is_none_or(|target| body.address.to_string() == target))
        .collect::<Vec<_>>();
    if bodies.is_empty() {
        return Err(target.map_or_else(
            || "The definition has no Solids to export".into(),
            |target| format!("Unknown Solid {target:?}. Use its occurrence path and Solid ID."),
        ));
    }
    if bodies.len() > step::MAX_EXPORT_PARTS {
        return Err(format!(
            "CAD export supports up to {} Solids per assembly",
            step::MAX_EXPORT_PARTS
        ));
    }
    let mut available = requests(&root);
    let mut selected = BTreeMap::new();
    let mut imported_keys = BTreeMap::new();
    for body in &bodies {
        if !body.solid.geometry.requires_preparation() {
            continue;
        }
        let key = key(&body.source, &body.solid.geometry)
            .ok_or_else(|| format!("{}: The authored geometry is unavailable", body.address))?;
        if matches!(key, Key::File(_, _, _, _, GeometryFormat::Glb)) {
            return Err(format!(
                "{}: Select an exact CAD Solid or a STEP source. GLB geometry is a display mesh.",
                body.address
            ));
        }
        if let Some(request) = available.remove(&key) {
            selected.insert(key.clone(), request);
        }
        if !selected.contains_key(&key) {
            return Err(format!(
                "{}: Geometry is outside its admitted source package",
                body.address
            ));
        }
        imported_keys.insert(body.address.clone(), key);
    }
    let (prepared, errors) = prepare(selected, cancel)?;
    if !errors.is_empty() {
        return Err(errors.join("\n"));
    }
    let parts = bodies
        .into_iter()
        .map(|body| {
            exact_part(
                format!("{} [{}]", graph.names[&body.address], body.address),
                &body.solid.geometry,
                imported_keys
                    .get(&body.address)
                    .and_then(|key| prepared.get(key))
                    .map(AsRef::as_ref),
                if target.is_some() {
                    Pose::default()
                } else {
                    body.pose
                },
            )
            .map_err(|error| format!("{}: {error}", body.address))
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok((root.root().header().name.clone(), parts))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solid_export_captures_the_applied_geometry_and_preserves_an_existing_destination() {
        let directory = tempfile::tempdir().unwrap();
        let entry = directory.path().join("component.xml");
        let saved = r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae" name="Bracket">
          <solid id="body" geometry="box" size="0.1 0.06 0.01" position="1 2 3"/>
          <primary body="body"/>
        </component>"#;
        std::fs::write(&entry, saved).unwrap();
        let mut session = crate::documents::DocumentSession::open(&entry).unwrap();
        let entry = session.entry.clone();
        let id = ObjectId::new("body").unwrap();
        let mut amended = super::super::replacement::local_solid(session.root(), &id)
            .unwrap()
            .clone();
        amended.geometry = Geometry::Box([0.2, 0.06, 0.01]);
        session
            .apply(&entry, &[crate::source::Edit::ReplaceSolid(amended)])
            .unwrap();
        let root = session.resolve().unwrap();
        let export = SolidExport::capture(&root, &entry, &id).unwrap();
        assert_eq!(export.geometry, Geometry::Box([0.2, 0.06, 0.01]));
        assert_eq!(std::fs::read_to_string(&entry).unwrap(), saved);

        let output = directory.path().join("existing.3mf");
        std::fs::write(&output, b"retained file").unwrap();
        assert!(
            export
                .write(&output, &AtomicBool::new(false))
                .unwrap_err()
                .contains("already exists")
        );
        assert_eq!(std::fs::read(output).unwrap(), b"retained file");
    }
}
