//! Exact two-surface measurement from one resolved authoring capture.

use super::{
    Key, Prepared, clearance, key, pick_planar_face, pick_surface_point, prepare, requests,
};
use crate::imported::Asset;
use bevy::math::DVec3;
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
    sync::atomic::AtomicBool,
};

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct DistanceRequest {
    from: SurfaceRay,
    to: SurfaceRay,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(untagged)]
pub(crate) enum Request {
    Distance(DistanceRequest),
    Clearance(clearance::Request),
}

impl Request {
    pub(crate) fn evaluate(
        self,
        root: &ResolvedRoot,
        cancel: &AtomicBool,
    ) -> Result<Report, String> {
        match self {
            Self::Distance(request) => distance(root, request, cancel).map(Report::Distance),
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
    asset_input_sha256: Option<String>,
}

/// Measure between the nearest exact hit of each Solid-local ray in the common root frame.
fn distance(
    root: &ResolvedRoot,
    request: DistanceRequest,
    cancel: &AtomicBool,
) -> Result<DistanceReport, String> {
    if !root.root().kind().is_assembly() {
        return Err("CAD distance requires a Component or System definition".into());
    }
    root.require_valid()?;
    let graph = super::mount_frames::exchange_graph(root, cancel)?;
    graph.require_valid()?;
    let [from_body, to_body] = [
        request
            .from
            .body(&graph)
            .map_err(|error| format!("from: {error}"))?,
        request
            .to
            .body(&graph)
            .map_err(|error| format!("to: {error}"))?,
    ];
    let (prepared, [from_key, to_key]) = prepare_pair(root, [from_body, to_body], cancel)?;
    let from = request
        .from
        .hit(root, from_body, from_key.as_ref(), &prepared, cancel)?;
    let to = request
        .to
        .hit(root, to_body, to_key.as_ref(), &prepared, cancel)?;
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
    let keys = [asset_key(a)?, asset_key(b)?];
    if keys.iter().all(Option::is_none) {
        return Ok((Prepared::new(), keys));
    }
    let mut available = requests(root);
    let mut selected = BTreeMap::new();
    for key in keys.iter().flatten() {
        if let Some(request) = available.remove(key) {
            selected.insert(key.clone(), request);
        } else if !selected.contains_key(key) {
            return Err(format!(
                "{}: Geometry is outside its admitted source package",
                key.diagnostic_path().display()
            ));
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
        root: &ResolvedRoot,
        body: &Body,
        key: Option<&Key>,
        prepared: &Prepared,
        cancel: &AtomicBool,
    ) -> Result<Witness, String> {
        let asset = key.and_then(|key| prepared.get(key)).map(AsRef::as_ref);
        let local_point_m = self.point(body, asset, cancel)?;
        Ok(Witness {
            solid: body.address.to_string(),
            owner: Revision::capture(root, &body.source),
            local_point_m,
            root_point_m: mechanics::point(body.pose, local_point_m),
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
