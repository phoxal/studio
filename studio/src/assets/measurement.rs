//! Exact two-surface measurement in the active definition's frame.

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
        let directory = input.parent().unwrap_or_else(|| Path::new("."));
        for (side, reference) in [
            ("from", self.from_reference.as_mut()),
            ("to", self.to_reference.as_mut()),
        ] {
            if let Some(reference) = reference {
                reference.source = crate::resolution::entry(directory.join(&reference.source))
                    .map_err(|error| format!("{side} reference: {error}"))?;
            }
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

fn capture_graph(root: &ResolvedRoot, cancel: &AtomicBool) -> Result<Graph, String> {
    if !root.root().kind().is_assembly() {
        return Err("CAD distance requires a Component or System definition".into());
    }
    root.require_valid()?;
    let graph = super::mount_frames::exchange_graph(root, cancel)?;
    graph.require_valid()?;
    Ok(graph)
}

fn distance(
    root: &ResolvedRoot,
    request: DistanceRequest,
    cancel: &AtomicBool,
) -> Result<DistanceReport, String> {
    let graph = capture_graph(root, cancel)?;
    let mut references = BTreeMap::new();
    for (side, reference) in [
        ("from", &request.from_reference),
        ("to", &request.to_reference),
    ] {
        if let Some(reference) = reference
            && let std::collections::btree_map::Entry::Vacant(slot) =
                references.entry(reference.source.as_path())
        {
            let capture = (|| {
                let source = crate::resolution::resolve(&reference.source)?;
                let graph = capture_graph(&source, cancel)?;
                Ok::<_, String>((source, graph))
            })();
            slot.insert(capture.map_err(|error| format!("{side} reference: {error}"))?);
        }
    }
    let target = |ray: &SurfaceRay, reference: &Option<Reference>| {
        let (root, graph, reference) = if let Some(reference) = reference {
            let (root, graph) = &references[reference.source.as_path()];
            (root, graph, Some(reference.pose()?))
        } else {
            (root, &graph, None)
        };
        Ok::<_, String>(Target {
            root,
            body: ray.body(graph)?,
            reference,
        })
    };
    let from =
        target(&request.from, &request.from_reference).map_err(|error| format!("from: {error}"))?;
    let to = target(&request.to, &request.to_reference).map_err(|error| format!("to: {error}"))?;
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
            let request = available.get(key).ok_or_else(|| {
                format!(
                    "{}: Geometry is outside its admitted source package",
                    key.diagnostic_path().display()
                )
            })?;
            selected
                .entry(key.clone())
                .or_insert_with(|| request.clone());
        }
    }
    let (assets, errors) = prepare(selected, cancel)?;
    if !errors.is_empty() {
        return Err(errors.join("\n"));
    }
    Ok((assets, keys))
}

impl SurfaceRay {
    pub(crate) fn body<'a>(&self, graph: &'a Graph) -> Result<&'a Body, String> {
        let address = self.solid.parse::<Address>()?;
        clearance::body(graph, &address)
    }

    fn hit(
        &self,
        Target {
            root,
            body,
            reference,
        }: Target<'_>,
        key: Option<&Key>,
        prepared: &Prepared,
        cancel: &AtomicBool,
    ) -> Result<Witness, String> {
        let asset = key.and_then(|key| prepared.get(key)).map(AsRef::as_ref);
        let local_point_m = self.point(body, asset, cancel)?;
        let mut root_point_m = mechanics::point(body.pose, local_point_m);
        let reference = reference.map(|pose| {
            root_point_m = mechanics::point(pose, root_point_m);
            Box::new(ReferenceFrame {
                root: Revision::capture(root, &root.entry),
                position_m: pose.position,
                rotation_xyzw: pose.rotation,
            })
        });
        Ok(Witness {
            solid: body.address.to_string(),
            owner: Revision::capture(root, &body.source),
            local_point_m,
            root_point_m,
            reference,
            asset_input_sha256: key
                .and_then(Key::input_path)
                .zip(asset)
                .map(|(_, asset)| hex(&asset.input_digest())),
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
        pick_planar_face(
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
