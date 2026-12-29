//! Exact surface measurements and construction planes in the active definition's frame.

use super::{
    Key, Prepared, clearance, key, pick_planar_face, pick_surface_point, prepare, requests,
};
use crate::imported::Asset;
use bevy::math::{DQuat, DVec3};
use phoxal_geometry::{
    assembly::{Address, Body, Graph},
    mechanics,
};
use phoxal_tooling::{model::GeometryFormat, resolution::ResolvedRoot, source::Pose};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    ptr,
    sync::atomic::AtomicBool,
};

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct DistanceRequest {
    from: SurfaceRay,
    to: SurfaceRay,
    #[serde(skip_serializing_if = "Option::is_none")]
    from_reference: Option<Reference>,
    #[serde(skip_serializing_if = "Option::is_none")]
    to_reference: Option<Reference>,
}

impl DistanceRequest {
    pub(crate) fn resolve_reference_paths(&mut self, input: &Path) -> Result<(), String> {
        for (side, reference) in [
            ("from", self.from_reference.as_mut()),
            ("to", self.to_reference.as_mut()),
        ] {
            if let Some(reference) = reference {
                reference
                    .resolve_path(input)
                    .map_err(|error| format!("{side} reference: {error}"))?;
            }
        }
        Ok(())
    }
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PlaneRequest {
    face: SurfaceRay,
    #[serde(skip_serializing_if = "Option::is_none")]
    reference: Option<Reference>,
}

impl PlaneRequest {
    pub(crate) fn resolve_reference_path(&mut self, input: &Path) -> Result<(), String> {
        if let Some(reference) = &mut self.reference {
            reference.resolve_path(input)?;
        }
        Ok(())
    }
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Reference {
    source: PathBuf,
    position_m: [f64; 3],
    rotation_xyzw: [f64; 4],
}

impl Reference {
    fn resolve_path(&mut self, input: &Path) -> Result<(), String> {
        let directory = input.parent().unwrap_or_else(|| Path::new("."));
        self.source = crate::resolution::entry(directory.join(&self.source))?;
        Ok(())
    }

    fn pose(&self) -> Result<Pose, String> {
        let rotation = DQuat::from_array(self.rotation_xyzw);
        if !DVec3::from_array(self.position_m).is_finite()
            || !rotation.is_finite()
            || (rotation.length_squared() - 1.).abs() > 1e-9
        {
            return Err("Use a finite reference position and a unit XYZW quaternion.".into());
        }
        Ok(Pose {
            position: self.position_m,
            rotation: rotation.normalize().to_array(),
        })
    }
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(untagged)]
pub(crate) enum Request {
    Distance(Box<DistanceRequest>),
    Plane(PlaneRequest),
    Clearance(clearance::Request),
}

impl Request {
    pub(crate) fn evaluate(
        self,
        root: &ResolvedRoot,
        cancel: &AtomicBool,
    ) -> Result<Report, String> {
        match self {
            Self::Distance(request) => distance(root, *request, cancel).map(Report::Distance),
            Self::Plane(request) => plane(root, request, cancel).map(Report::Plane),
            Self::Clearance(request) => {
                clearance::report(root, request, cancel).map(Report::Clearance)
            }
        }
    }
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct SurfaceRay {
    /// Full occurrence path and Solid ID, as reported by CAD inspection.
    solid: String,
    /// Ray origin in Solid-local metres.
    origin_m: [f64; 3],
    /// Nonzero ray direction in the Solid's axes.
    direction: [f64; 3],
    /// Positive maximum ray length in metres.
    #[serde(default = "default_range_m")]
    range_m: f64,
}

fn default_range_m() -> f64 {
    10.
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(untagged)]
pub(crate) enum Report {
    Distance(DistanceReport),
    Plane(PlaneReport),
    Clearance(clearance::Report),
}

#[derive(Debug, Deserialize, Serialize)]
pub(crate) struct DistanceReport {
    frame: Frame,
    root: Revision,
    from: Witness,
    to: Witness,
    distance_m: f64,
}

#[derive(Debug, Deserialize, Serialize)]
pub(crate) struct PlaneReport {
    frame: Frame,
    root: Revision,
    solid: String,
    owner: Revision,
    plane: SketchPlane,
    normal: [f64; 3],
    #[serde(skip_serializing_if = "Option::is_none")]
    reference: Option<Box<ReferenceFrame>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    asset_input_sha256: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum SketchPlane {
    Custom {
        position_m: [f64; 3],
        rotation_xyzw: [f64; 4],
    },
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Frame {
    Root,
}

#[derive(Debug, Deserialize, Serialize)]
pub(super) struct Revision {
    entry: PathBuf,
    document_revision: String,
}

impl Revision {
    pub(super) fn capture(root: &ResolvedRoot, entry: &Path) -> Self {
        Self {
            entry: entry.to_path_buf(),
            document_revision: hex(root.definitions[entry].document.digest().as_bytes()),
        }
    }
}

#[derive(Debug, Deserialize, Serialize)]
struct Witness {
    solid: String,
    owner: Revision,
    local_point_m: [f64; 3],
    root_point_m: [f64; 3],
    #[serde(skip_serializing_if = "Option::is_none")]
    reference: Option<Box<ReferenceFrame>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    asset_input_sha256: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
struct ReferenceFrame {
    root: Revision,
    position_m: [f64; 3],
    rotation_xyzw: [f64; 4],
}

struct Target<'a> {
    root: &'a ResolvedRoot,
    body: &'a Body,
    reference: Option<Pose>,
}

impl Target<'_> {
    fn pose_in_root(&self) -> Pose {
        self.reference.map_or(self.body.pose, |reference| {
            mechanics::compose(reference, self.body.pose)
        })
    }

    fn reference_frame(&self) -> Option<Box<ReferenceFrame>> {
        self.reference.map(|pose| {
            Box::new(ReferenceFrame {
                root: Revision::capture(self.root, &self.root.entry),
                position_m: pose.position,
                rotation_xyzw: pose.rotation,
            })
        })
    }
}

struct Captured<'a> {
    root: &'a ResolvedRoot,
    graph: Graph,
    references: BTreeMap<&'a Path, (ResolvedRoot, Graph)>,
}

impl<'a> Captured<'a> {
    fn new(
        root: &'a ResolvedRoot,
        references: impl IntoIterator<Item = (&'a str, Option<&'a Reference>)>,
        cancel: &AtomicBool,
    ) -> Result<Self, String> {
        let graph = capture_graph(root, cancel)?;
        let mut sources = BTreeMap::new();
        for (side, reference) in references {
            if let Some(reference) = reference
                && let std::collections::btree_map::Entry::Vacant(slot) =
                    sources.entry(reference.source.as_path())
            {
                let capture = (|| {
                    let source = crate::resolution::resolve(&reference.source)?;
                    let graph = capture_graph(&source, cancel)?;
                    Ok::<_, String>((source, graph))
                })();
                slot.insert(capture.map_err(|error| format!("{side} reference: {error}"))?);
            }
        }
        Ok(Self {
            root,
            graph,
            references: sources,
        })
    }

    fn target(
        &self,
        ray: &SurfaceRay,
        reference: Option<&Reference>,
    ) -> Result<Target<'_>, String> {
        let (root, graph, reference) = if let Some(reference) = reference {
            let (root, graph) = &self.references[reference.source.as_path()];
            (root, graph, Some(reference.pose()?))
        } else {
            (self.root, &self.graph, None)
        };
        Ok(Target {
            root,
            body: ray.body(graph)?,
            reference,
        })
    }
}

fn capture_graph(root: &ResolvedRoot, cancel: &AtomicBool) -> Result<Graph, String> {
    if !root.root().kind().is_assembly() {
        return Err("CAD surface queries require a Component or System definition.".into());
    }
    root.require_valid()?;
    crate::preparation::check_cancelled(cancel)?;
    let graph = crate::assembly::Graph::build_for_exchange(root);
    graph.require_valid()?;
    Ok(graph)
}

fn distance(
    root: &ResolvedRoot,
    request: DistanceRequest,
    cancel: &AtomicBool,
) -> Result<DistanceReport, String> {
    let captured = Captured::new(
        root,
        [
            ("from", request.from_reference.as_ref()),
            ("to", request.to_reference.as_ref()),
        ],
        cancel,
    )?;
    let from = captured
        .target(&request.from, request.from_reference.as_ref())
        .map_err(|error| format!("from: {error}"))?;
    let to = captured
        .target(&request.to, request.to_reference.as_ref())
        .map_err(|error| format!("to: {error}"))?;
    let (prepared, [from_key, to_key]) =
        prepare_surfaces([(from.root, from.body), (to.root, to.body)], cancel)?;
    let from = request
        .from
        .hit(from, from_key.as_ref(), &prepared, cancel)?;
    let to = request.to.hit(to, to_key.as_ref(), &prepared, cancel)?;
    let distance_m =
        DVec3::from_array(from.root_point_m).distance(DVec3::from_array(to.root_point_m));
    if !distance_m.is_finite() {
        return Err("The root-frame distance is outside the supported range".into());
    }
    Ok(DistanceReport {
        frame: Frame::Root,
        root: Revision::capture(root, &root.entry),
        from,
        to,
        distance_m,
    })
}

fn plane(
    root: &ResolvedRoot,
    PlaneRequest { face, reference }: PlaneRequest,
    cancel: &AtomicBool,
) -> Result<PlaneReport, String> {
    let captured = Captured::new(root, [("face", reference.as_ref())], cancel)?;
    let target = captured.target(&face, reference.as_ref())?;
    let key = asset_key(target.body)?;
    let prepared = if let Some(key) = &key {
        let available = requests(target.root);
        prepare_selected(
            BTreeMap::from([(key.clone(), admitted(&available, key)?.clone())]),
            cancel,
        )?
    } else {
        Prepared::new()
    };
    let asset = key
        .as_ref()
        .and_then(|key| prepared.get(key))
        .map(AsRef::as_ref);
    let plane = face.plane_at(target.body, asset, target.pose_in_root(), cancel)?;
    let normal = DQuat::from_array(plane.rotation) * DVec3::Z;
    Ok(PlaneReport {
        frame: Frame::Root,
        root: Revision::capture(root, &root.entry),
        solid: target.body.address.to_string(),
        owner: Revision::capture(target.root, &target.body.source),
        plane: SketchPlane::Custom {
            position_m: plane.position,
            rotation_xyzw: plane.rotation,
        },
        normal: normal.to_array(),
        reference: target.reference_frame(),
        asset_input_sha256: input_digest(key.as_ref(), asset),
    })
}

pub(super) fn prepare_pair(
    root: &ResolvedRoot,
    [a, b]: [&Body; 2],
    cancel: &AtomicBool,
) -> Result<(Prepared, [Option<Key>; 2]), String> {
    prepare_surfaces([(root, a), (root, b)], cancel)
}

fn prepare_surfaces(
    [(a_root, a), (b_root, b)]: [(&ResolvedRoot, &Body); 2],
    cancel: &AtomicBool,
) -> Result<(Prepared, [Option<Key>; 2]), String> {
    let keys = [asset_key(a)?, asset_key(b)?];
    if keys.iter().all(Option::is_none) {
        return Ok((Prepared::new(), keys));
    }
    let a_requests = requests(a_root);
    let b_requests = (!ptr::eq(a_root, b_root)).then(|| requests(b_root));
    let mut selected = BTreeMap::new();
    for (available, key) in [
        (&a_requests, &keys[0]),
        (b_requests.as_ref().unwrap_or(&a_requests), &keys[1]),
    ] {
        if let Some(key) = key {
            let request = admitted(available, key)?;
            selected
                .entry(key.clone())
                .or_insert_with(|| request.clone());
        }
    }
    Ok((prepare_selected(selected, cancel)?, keys))
}

fn admitted<'a>(
    available: &'a BTreeMap<Key, super::Request>,
    key: &Key,
) -> Result<&'a super::Request, String> {
    available.get(key).ok_or_else(|| {
        format!(
            "{}: Geometry is outside its admitted source package",
            key.diagnostic_path().display()
        )
    })
}

fn prepare_selected(
    selected: BTreeMap<Key, super::Request>,
    cancel: &AtomicBool,
) -> Result<Prepared, String> {
    let (assets, errors) = prepare(selected, cancel)?;
    if !errors.is_empty() {
        return Err(errors.join("\n"));
    }
    Ok(assets)
}

impl SurfaceRay {
    pub(crate) fn body<'a>(&self, graph: &'a Graph) -> Result<&'a Body, String> {
        let address = self.solid.parse::<Address>()?;
        clearance::body(graph, &address)
    }

    fn hit(
        &self,
        target: Target<'_>,
        key: Option<&Key>,
        prepared: &Prepared,
        cancel: &AtomicBool,
    ) -> Result<Witness, String> {
        let asset = key.and_then(|key| prepared.get(key)).map(AsRef::as_ref);
        let local_point_m = self.point(target.body, asset, cancel)?;
        let positioned = mechanics::point(target.body.pose, local_point_m);
        let root_point_m = target
            .reference
            .map_or(positioned, |pose| mechanics::point(pose, positioned));
        Ok(Witness {
            solid: target.body.address.to_string(),
            owner: Revision::capture(target.root, &target.body.source),
            local_point_m,
            root_point_m,
            reference: target.reference_frame(),
            asset_input_sha256: input_digest(key, asset),
        })
    }

    pub(crate) fn point(
        &self,
        body: &Body,
        asset: Option<&Asset>,
        cancel: &AtomicBool,
    ) -> Result<[f64; 3], String> {
        pick_surface_point(
            &body.solid.geometry,
            asset,
            Pose::default(),
            self.origin_m,
            self.direction,
            self.range_m,
            cancel,
        )
        .map_err(|error| format!("{}: {error}", body.address))
    }

    pub(crate) fn plane(
        &self,
        body: &Body,
        asset: Option<&Asset>,
        cancel: &AtomicBool,
    ) -> Result<Pose, String> {
        self.plane_at(body, asset, Pose::default(), cancel)
    }

    fn plane_at(
        &self,
        body: &Body,
        asset: Option<&Asset>,
        pose: Pose,
        cancel: &AtomicBool,
    ) -> Result<Pose, String> {
        let direction = DQuat::from_array(pose.rotation) * DVec3::from_array(self.direction);
        pick_planar_face(
            &body.solid.geometry,
            asset,
            pose,
            mechanics::point(pose, self.origin_m),
            direction.to_array(),
            self.range_m,
            cancel,
        )
        .map_err(|error| format!("{}: {error}", body.address))
    }
}

fn input_digest(key: Option<&Key>, asset: Option<&Asset>) -> Option<String> {
    key.and_then(Key::input_path)
        .zip(asset)
        .map(|(_, asset)| hex(&asset.input_digest()))
}

pub(crate) fn asset_key(body: &Body) -> Result<Option<Key>, String> {
    let geometry = &body.solid.geometry;
    if !geometry.requires_preparation() {
        return Ok(None);
    }
    let key = key(&body.source, geometry)
        .ok_or_else(|| format!("{}: The authored geometry is unavailable", body.address))?;
    if matches!(key, Key::File(_, _, _, _, GeometryFormat::Glb)) {
        return Err(format!(
            "{}: Select an exact CAD Solid or a STEP source. GLB geometry is a display mesh.",
            body.address
        ));
    }
    Ok(Some(key))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
