//! Frozen static assets prepared from the authoritative resolved source, outside the UI schedule.
pub(crate) mod attachment_fit;
pub(crate) mod clearance;
mod storage;
mod surface;
pub(crate) use storage::{asset_destination, publish_immutable};
pub(crate) use surface::{PlanarFace, pick_planar_face, pick_surface_point, planar_face};
pub(crate) mod measurement;
use crate::imported;

use crate::file_io::FileStamp;
use crate::preparation::Job;
use crate::{
    model::GltfSettings,
    resolution::ResolvedRoot,
    source::{Definition, Geometry},
};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct Key {
    pub path: PathBuf,
    scale: u64,
    up: &'static str,
    forward: &'static str,
}
impl Key {
    pub(crate) fn new(path: PathBuf, settings: GltfSettings) -> Self {
        Self {
            path,
            scale: settings.unit_scale.to_bits(),
            up: settings.source_up.name(),
            forward: settings.source_forward.name(),
        }
    }
}

pub type Prepared = BTreeMap<Key, Arc<imported::Asset>>;

pub(crate) fn imported_geometry(asset: &imported::Asset) -> Geometry {
    let digest: String = asset
        .source_digest
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    Geometry::Imported {
        asset: format!("assets/{digest}.glb"),
        scale: asset.settings.unit_scale,
        up: asset.settings.source_up,
        forward: asset.settings.source_forward,
    }
}

pub(crate) fn decode_file(
    source: &Path,
    settings: GltfSettings,
    cancel: &AtomicBool,
) -> Result<imported::Asset, String> {
    let bytes: Arc<[u8]> = crate::file_io::read(source, imported::MAX_SOURCE_BYTES)
        .map_err(|error| error.to_string())?
        .into();
    imported::decode(bytes, settings, cancel)
}

struct Published {
    key: Key,
    stamp: FileStamp,
    asset: std::sync::Weak<imported::Asset>,
}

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
    pub(crate) errors: Vec<LoadFailure>,
    stamps: BTreeMap<Key, Option<FileStamp>>,
    published: Vec<Published>,
    job: Option<Job<(Prepared, Vec<LoadFailure>)>>,
}
pub fn key(source: &Path, g: &Geometry) -> Option<Key> {
    let mut key = source_key(source, g)?;
    key.path = key.path.canonicalize().ok()?;
    Some(key)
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
    Some(Key::new(
        source.parent()?.join(asset),
        GltfSettings {
            unit_scale: *scale,
            source_up: *up,
            source_forward: *forward,
        },
    ))
}
pub fn requests(root: &ResolvedRoot) -> BTreeMap<Key, GltfSettings> {
    let mut result = BTreeMap::new();
    for source in root.definitions.values() {
        if let Definition::Assembly(c) = source.document.definition() {
            for s in &c.solids {
                if let Geometry::Imported {
                    scale, up, forward, ..
                } = s.geometry
                    && let Some(key) = key(&source.path, &s.geometry)
                    && root.assets.contains(&key.path)
                {
                    result.insert(
                        key,
                        GltfSettings {
                            unit_scale: scale,
                            source_up: up,
                            source_forward: forward,
                        },
                    );
                }
            }
        }
    }
    result
}
pub(crate) const MAX_PREPARED_BYTES: usize = 256 * 1024 * 1024;

pub fn prepare(
    requests: BTreeMap<Key, GltfSettings>,
    cancel: &AtomicBool,
) -> Result<(Prepared, Vec<String>), String> {
    let (ready, errors) = prepare_missing(requests, Prepared::new(), cancel)?;
    Ok((
        ready,
        errors.into_iter().map(|error| error.to_string()).collect(),
    ))
}

fn prepare_missing(
    requests: BTreeMap<Key, GltfSettings>,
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
            let asset = decode_file(&key.path, request, cancel)?;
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
                location: Some(key.path.clone()),
                message,
            }),
        }
    }
    Ok((ready, errors))
}

impl Preview {
    pub fn is_loading(&self) -> bool {
        self.job.is_some()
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
    /// The authoring worker already decoded these bytes with these import settings.
    /// Only the next resolution can reuse them, and only for the same file.
    pub(crate) fn reuse_verified<'a>(
        &mut self,
        verified: impl IntoIterator<Item = (&'a Key, &'a FileStamp, &'a Arc<imported::Asset>)>,
    ) {
        self.published.clear();
        for (key, stamp, asset) in verified {
            if self
                .ready
                .get(key)
                .is_some_and(|ready| Arc::ptr_eq(ready, asset))
                && self.stamps.get(key).and_then(Option::as_ref) == Some(stamp)
            {
                continue;
            }
            self.published.push(Published {
                key: key.clone(),
                stamp: stamp.clone(),
                asset: Arc::downgrade(asset),
            });
        }
    }

    pub fn refresh(&mut self, root: &ResolvedRoot) -> bool {
        let requests = requests(root);
        let stamps = requests
            .keys()
            .map(|key| (key.clone(), FileStamp::of_canonical_path(&key.path)))
            .collect::<BTreeMap<_, _>>();
        let published = std::mem::take(&mut self.published);
        if self.stamps == stamps {
            return false;
        }
        self.ready.retain(|key, _| {
            stamps
                .get(key)
                .is_some_and(|stamp| stamp.is_some() && self.stamps.get(key) == Some(stamp))
        });
        for publication in published {
            if stamps.get(&publication.key).and_then(Option::as_ref) == Some(&publication.stamp)
                && let Some(asset) = publication.asset.upgrade()
            {
                self.ready.insert(publication.key, asset);
            }
        }
        if self
            .ready
            .values()
            .map(|asset| asset.retained_bytes())
            .sum::<usize>()
            > MAX_PREPARED_BYTES
        {
            self.ready.clear();
        }
        self.stamps = stamps;
        self.errors.clear();
        self.job = (self.ready.len() != requests.len()).then(|| {
            let ready = self.ready.clone();
            Job::spawn(move |cancel| prepare_missing(requests, ready, &cancel))
        });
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
    hash.update(b"phoxal.attachment.glb.geometry.v1\0");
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
                    "{}. The attachment remains active. Check the fit, then choose Apply in the assembly.",
                    endpoints.join(". "),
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
        graph
            .bodies
            .values()
            .filter(|body| body.solid.manual_mass_review)
            .map(|body| {
                format!(
                    "{}: Review manual mass and inertia for the changed shape in Solid properties.",
                    body.address
                )
            }),
    )
}

#[cfg(test)]
mod qualification {
    use super::*;
    use phoxal::model::identity::DefinitionUid;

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
        assert_eq!(key.path, target.canonicalize().unwrap());
        assert_eq!(&*asset.source, std::fs::read(&target).unwrap());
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
        let message = &prepared.setup_warnings[0];
        let mesh = &prepared.graph.constraints[0].b;
        let name = &prepared.graph.names[mesh];
        assert_eq!(message.matches(name.as_str()).count(), 1, "{message}");
        assert!(message.contains("active") && message.contains("Apply"));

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
