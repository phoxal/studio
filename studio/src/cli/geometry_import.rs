//! Preview and save immutable imported geometry through the package save transaction.
use std::{
    path::PathBuf,
    sync::atomic::{AtomicBool, Ordering},
};

use clap::Args;
use phoxal::model::identity::ObjectId;
use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::{
    assets, construction,
    documents::DocumentSession,
    mechanics,
    model::{Axis, GltfSettings},
    source::{MassProperties, Pose, SourceDocument},
};

#[derive(Args)]
#[command(
    after_help = "Run without --accept to inspect dimensions, placement, mass and the review token.
Repeat with --accept <TOKEN> to save the Component and its mesh together.

GLB defaults to metres, +Y up and +Z forward.
If the Project is open in Studio, choose Import GLB… there."
)]
pub(super) struct Import {
    /// Integrated Component XML or its package directory.
    source: PathBuf,
    /// Local ID for the new Solid.
    #[arg(long)]
    solid: String,
    /// External .glb mesh.
    #[arg(long = "with", value_name = "FILE")]
    geometry_file: PathBuf,
    /// GLB scale factor to metres.
    #[arg(long)]
    scale: Option<f64>,
    /// GLB source axis that points up, for example +Y.
    #[arg(long, value_parser = axis, allow_hyphen_values = true)]
    up: Option<Axis>,
    /// GLB source axis that points forward, for example -Z.
    #[arg(long, value_parser = axis, allow_hyphen_values = true)]
    forward: Option<Axis>,
    /// Display name. Defaults to the file stem.
    #[arg(long)]
    name: Option<String>,
    /// Position in metres from the Component origin.
    #[arg(long, value_names = ["X", "Y", "Z"], num_args = 3, allow_negative_numbers = true)]
    position_m: Option<Vec<f64>>,
    /// Component-local unit quaternion.
    #[arg(long, value_names = ["X", "Y", "Z", "W"], num_args = 4, allow_negative_numbers = true)]
    rotation_xyzw: Option<Vec<f64>>,
    /// Manual Solid mass in kilograms. Requires --inertia-kg-m2.
    #[arg(long, requires = "inertia_kg_m2")]
    mass_kg: Option<f64>,
    /// Manual centre of mass in Solid-local metres. Defaults to the Solid origin.
    #[arg(
        long,
        value_names = ["X", "Y", "Z"],
        num_args = 3,
        allow_negative_numbers = true,
        requires = "mass_kg"
    )]
    center_m: Option<Vec<f64>>,
    /// Inertia tensor about the centre of mass.
    #[arg(
        long,
        value_names = ["XX", "YY", "ZZ", "XY", "XZ", "YZ"],
        num_args = 6,
        allow_negative_numbers = true,
        requires = "mass_kg"
    )]
    inertia_kg_m2: Option<Vec<f64>>,
    /// Save the geometry and Solid from this exact review.
    #[arg(long, value_name = "TOKEN")]
    accept: Option<String>,
}

#[derive(Serialize)]
pub(super) struct Report {
    applied: bool,
    definition: PathBuf,
    solid: String,
    name: String,
    format: &'static str,
    asset: String,
    bounds: Bounds,
    mass_kg: f64,
    mass_source: &'static str,
    position_m: [f64; 3],
    rotation_xyzw: [f64; 4],
    current_revision: String,
    candidate_revision: String,
    review_token: String,
}

fn coordinates<const N: usize>(
    values: Option<Vec<f64>>,
    default: [f64; N],
) -> Result<[f64; N], String> {
    match values {
        None => Ok(default),
        Some(values) => values
            .try_into()
            .map_err(|_| format!("Expected {N} coordinates.")),
    }
}

fn axis(value: &str) -> Result<Axis, String> {
    Axis::parse(value).ok_or_else(|| "Choose +X, -X, +Y, -Y, +Z or -Z.".into())
}

impl Import {
    pub(super) fn execute(self, cancel: &AtomicBool) -> Result<Report, String> {
        let source = crate::resolution::entry(&self.source)?;
        let id = ObjectId::new(self.solid).map_err(|error| error.to_string())?;
        if !crate::model::is_glb(&self.geometry_file) {
            return Err("Choose a .glb mesh.".into());
        }
        let pose = Pose {
            position: coordinates(self.position_m, [0.; 3])?,
            rotation: coordinates(self.rotation_xyzw, [0., 0., 0., 1.])?,
        };
        let (mut session, lease) = open_component(&source, self.accept.is_some())?;
        let document = session.root();
        let component = crate::prototype::component(document)?;
        if document.object_element(id.as_str()).is_some() {
            return Err(format!("The local object ID {id} is already in use."));
        }
        let name = self
            .name
            .unwrap_or_else(|| construction::imported_solid_label(&self.geometry_file));
        if name.trim().is_empty() || name.chars().any(char::is_control) {
            return Err("Enter a Solid name without control characters.".into());
        }
        let current = document.digest();
        let (geometry, input, prepared) = {
            let mut settings = GltfSettings::default();
            settings.unit_scale = self.scale.unwrap_or(settings.unit_scale);
            settings.source_up = self.up.unwrap_or(settings.source_up);
            settings.source_forward = self.forward.unwrap_or(settings.source_forward);
            settings.basis()?;
            let asset = assets::decode_file(&self.geometry_file, settings, cancel)?;
            (
                assets::imported_geometry(&asset),
                asset.source.clone(),
                asset,
            )
        };
        let mut solid =
            crate::source::Solid::new(id, geometry, construction::imported_collider(&prepared));
        solid.pose = pose;
        if let Some(mass) = self.mass_kg {
            solid.mass = MassProperties::Manual {
                mass,
                center: coordinates(self.center_m, [0.; 3])?,
                inertia: self
                    .inertia_kg_m2
                    .and_then(|values| values.try_into().ok())
                    .ok_or("Enter six inertia tensor values.")?,
            };
            if !solid.mass.is_valid() {
                return Err(
                    "Enter a positive mass, finite centre and valid inertia tensor.".into(),
                );
            }
        }
        let asset = solid
            .geometry
            .external_asset()
            .expect("imported asset path")
            .to_owned();
        let materials = mechanics::SolidMaterials::capture(&solid, document.materials())?;
        let (mass, mass_source) =
            mechanics::mass(&solid, &materials, Some(&prepared)).map_err(|error| {
                format!("{error}. Supply --mass-kg and --inertia-kg-m2 for a manual override.")
            })?;
        mechanics::collision_parts(&solid, Some(&prepared))?;
        let solid_id = solid.id.to_string();
        let edits = construction::solid_placement_edits(component, solid, Some(name.clone()));
        session.apply_checked(&source, &edits, |document| {
            validate_document(&source, document)
        })?;
        let candidate = session.root().digest();
        let mut token = Sha256::new();
        token.update(b"phoxal.glb-import-review.v1\0");
        token.update([0]);
        token.update(source.as_os_str().as_encoded_bytes());
        token.update([0]);
        token.update(current.as_bytes());
        token.update(candidate.as_bytes());
        let review_token = format!("{:x}", token.finalize());
        if let Some(accept) = self.accept {
            if accept != review_token {
                return Err("GLB import review is stale. Review the current source, geometry and placement again.".into());
            }
            let check = || {
                if cancel.load(Ordering::Acquire) {
                    return Err("GLB import cancelled.".into());
                }
                lease
                    .as_ref()
                    .expect("an accepted import holds its write owner")
                    .verify_current()
            };
            check()?;
            require_closed(&session)?;
            let new_files = assets::asset_destination(&source, &session.package, &asset, &input)?
                .into_iter()
                .map(|path| (path, input.to_vec()))
                .collect();
            session.save_with_new_files_checked(new_files, check)?;
        }
        let revision = |bytes: &[u8]| bytes.iter().map(|byte| format!("{byte:02x}")).collect();
        Ok(Report {
            applied: lease.is_some(),
            definition: source,
            solid: solid_id,
            name,
            format: "glb",
            asset,
            bounds: Bounds::new(prepared.bounds),
            mass_kg: mass.mass(),
            mass_source,
            position_m: pose.position,
            rotation_xyzw: pose.rotation,
            current_revision: revision(current.as_bytes()),
            candidate_revision: revision(candidate.as_bytes()),
            review_token,
        })
    }
}

#[derive(Serialize)]
pub(crate) struct Bounds {
    pub(crate) lower_m: [f64; 3],
    pub(crate) size_m: [f64; 3],
}

impl Bounds {
    pub(crate) fn new((lower, upper): ([f64; 3], [f64; 3])) -> Self {
        Self {
            lower_m: lower,
            size_m: std::array::from_fn(|axis| upper[axis] - lower[axis]),
        }
    }
}

fn open_component(
    source: &std::path::Path,
    writing: bool,
) -> Result<
    (
        DocumentSession,
        Option<phoxal_project::ownership::WriteLease>,
    ),
    String,
> {
    let lease = writing
        .then(|| crate::studio_session::acquire_saved_entry_write(source))
        .transpose()?;
    let session = DocumentSession::open(source)?;
    if !session.files()[source].editable {
        return Err("Choose an editable local component.".into());
    }
    if let Some(lock) = &lease {
        if lock.owner() != session.journal_owner() {
            return Err("The component changed write owner. Open it again.".into());
        }
        require_closed(&session)?;
    }
    validate_document(source, session.root())?;
    Ok((session, lease))
}
fn validate_document(source: &std::path::Path, document: &SourceDocument) -> Result<(), String> {
    document.issues().first().map_or(Ok(()), |issue| {
        Err(format!("{}: {}", source.display(), issue.diagnostic))
    })
}

pub(crate) fn require_closed(session: &crate::documents::DocumentSession) -> Result<(), String> {
    if crate::state::Recovery::load(session.recovery_key())?.is_some() || session.has_pending_save()
    {
        return Err(
            "Resolve the pending Studio recovery or package save before saving geometry.".into(),
        );
    }
    #[cfg(unix)]
    return crate::studio_session::require_closed(session.journal_owner());
    #[cfg(not(unix))]
    return Err("Use the open Studio document to replace geometry on this platform.".into());
}

/// Shape a saved component without touching a live draft. Review and application
/// both regenerate the geometry and validate the same complete XML transaction.
pub(super) fn shape(
    entry: &std::path::Path,
    input: &std::path::Path,
    accept: Option<String>,
    cancel: &AtomicBool,
) -> Result<serde_json::Value, String> {
    let bytes = crate::file_io::read(input, 64 * 1024).map_err(|e| e.to_string())?;
    let spec: crate::prototype::Spec =
        serde_json::from_slice(&bytes).map_err(|e| format!("Invalid shape operation. {e}"))?;
    let source = crate::resolution::entry(entry)?;
    let (mut session, lease) = open_component(&source, accept.is_some())?;
    let root = session.resolve()?;
    let document = session.root();
    let component = crate::prototype::component(document)?;
    let mut requests = assets::requests(&root);
    let inputs = spec
        .inputs(component)
        .filter_map(|s| assets::key(&source, &s.geometry))
        .collect::<std::collections::BTreeSet<_>>();
    requests.retain(|key, _| inputs.contains(key));
    let (prepared, errors) = assets::prepare(requests, cancel)?;
    if !errors.is_empty() {
        return Err(errors.join("\n"));
    }
    let product = spec.prepare(&source, document, &prepared, cancel)?;
    let current = product.revision;
    session.apply_checked(&source, &product.edits, |document| {
        validate_document(&source, document)
    })?;
    let candidate = session.root().digest();
    let mut token = Sha256::new();
    token.update(b"phoxal.shape.v1\0");
    token.update(source.as_os_str().as_encoded_bytes());
    token.update([0]);
    token.update(current.as_bytes());
    for input in prepared.values() {
        token.update(input.source_digest);
    }
    token.update(candidate.as_bytes());
    let review = format!("{:x}", token.finalize());
    let path = product.solid.geometry.external_asset();
    if let Some(expected) = accept {
        if review != expected {
            return Err(
                "The shape preview is stale. Review the current component and operands again."
                    .into(),
            );
        }
        let check = || {
            if cancel.load(Ordering::Acquire) {
                return Err("Shape cancelled.".into());
            }
            product.check_inputs()?;
            lease
                .as_ref()
                .expect("accepted preview has a write lease")
                .verify_current()
        };
        check()?;
        require_closed(&session)?;
        let mut files = Vec::new();
        if let Some((_, asset)) = &product.asset
            && let Some(relative) = path
            && let Some(destination) =
                assets::asset_destination(&source, &session.package, relative, &asset.source)?
        {
            files.push((destination, asset.source.to_vec()));
        }
        session.save_with_new_files_checked(files, check)?;
    }
    Ok(serde_json::json!({
        "solid": product.solid.id.to_string(),
        "removed_solid": product.tool.as_ref().map(ToString::to_string),
        "asset": path,
        "applied": lease.is_some(),
        "mass_kg": product.mass_kg,
        "review_manual_mass": product.solid.manual_mass_review,
        "bounds": product.asset.as_ref().map(|(_, asset)| Bounds::new(asset.bounds)),
        "position_m": product.solid.pose.position,
        "rotation_xyzw": product.solid.pose.rotation,
        "review_token": review,
    }))
}
