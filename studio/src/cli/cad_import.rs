//! Preview and save an immutable STEP base through the package save transaction.
use std::{
    path::PathBuf,
    sync::atomic::{AtomicBool, Ordering},
};

use clap::Args;
use phoxal::model::identity::ObjectId;
use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::{
    assets::{self, replacement},
    construction,
    documents::DocumentSession,
    mechanics,
    model::GeometryFormat,
    source::{Collider, Definition, Geometry, Kind, Pose},
};

#[derive(Args)]
#[command(
    after_help = "Run without --accept to inspect the STEP dimensions, placement, mass and review token. Repeat with the token to save the Component and its package-owned STEP together. Use Import in Studio while the Project is open."
)]
pub(super) struct Import {
    /// Integrated Component XML or its package directory.
    source: PathBuf,
    /// Local ID for the new Solid.
    #[arg(long)]
    solid: String,
    /// External .step or .stp containing one closed Solid.
    #[arg(long = "with")]
    step: PathBuf,
    /// Display name. Defaults to the STEP file stem.
    #[arg(long)]
    name: Option<String>,
    /// Component-local X Y Z translation in metres. Defaults to the Component origin.
    #[arg(long, num_args = 3, allow_negative_numbers = true)]
    position_m: Option<Vec<f64>>,
    /// Component-local unit quaternion in X Y Z W order.
    #[arg(long, num_args = 4, allow_negative_numbers = true)]
    rotation_xyzw: Option<Vec<f64>>,
    /// Save the reviewed STEP, Solid settings and source revision.
    #[arg(long)]
    accept: Option<String>,
}

#[derive(Serialize)]
pub(super) struct Report {
    applied: bool,
    definition: PathBuf,
    solid: String,
    name: String,
    asset: String,
    bounds: replacement::Bounds,
    derived_mass_kg: f64,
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

impl Import {
    pub(super) fn execute(self, cancel: &AtomicBool) -> Result<Report, String> {
        let source = crate::resolution::entry(&self.source)?;
        let id = ObjectId::new(self.solid).map_err(|error| error.to_string())?;
        if GeometryFormat::from_path(&self.step) != Some(GeometryFormat::Step) {
            return Err("Choose a .step or .stp file.".into());
        }
        let pose = Pose {
            position: coordinates(self.position_m, [0.; 3])?,
            rotation: coordinates(self.rotation_xyzw, [0., 0., 0., 1.])?,
        };
        let lease = self
            .accept
            .as_ref()
            .map(|_| crate::studio_session::acquire_saved_entry_write(&source))
            .transpose()?;
        let mut session = DocumentSession::open(&source)?;
        let document = session.root();
        let Definition::Assembly(component) = document.definition() else {
            return Err("STEP import requires an integrated Component.".into());
        };
        if document.kind() != Kind::Component || document.is_composite_component() {
            return Err("STEP import requires an integrated Component.".into());
        }
        if !session.files()[&source].editable {
            return Err("Open an editable Component to import a STEP Solid.".into());
        }
        if document.object_element(id.as_str()).is_some() {
            return Err(format!("The local object ID {id} is already in use."));
        }
        if let Some(lease) = &lease {
            if lease.owner() != session.journal_owner() {
                return Err("The Component changed write owner. Review the import again.".into());
            }
            replacement::require_closed(&session)?;
        }
        let name = self
            .name
            .unwrap_or_else(|| construction::imported_solid_label(&self.step));
        if name.trim().is_empty() || name.chars().any(char::is_control) {
            return Err("Enter a Solid name without control characters.".into());
        }
        let current = document.digest();
        let (cad, input, prepared) = assets::import_step_base(&self.step, cancel)?;
        let mut solid = construction::new_solid(Geometry::Cad(Box::new(cad)));
        solid.id = id;
        solid.pose = pose;
        solid.collider = Collider::Convex;
        let asset = solid
            .geometry
            .external_asset()
            .expect("STEP base asset path")
            .to_owned();
        let materials = mechanics::SolidMaterials::capture(&solid, document.materials())?;
        let (mass, _) = mechanics::mass(&solid, &materials, Some(&prepared))?;
        mechanics::collision_parts(&solid, Some(&prepared))?;
        let solid_id = solid.id.to_string();
        let edits = construction::solid_placement_edits(component, solid, Some(name.clone()));
        session.apply_checked(&source, &edits, replacement::validate_document)?;
        let candidate = session.root().digest();
        let mut token = Sha256::new();
        token.update(b"phoxal.step-import-review.v1\0");
        token.update(source.as_os_str().as_encoded_bytes());
        token.update([0]);
        token.update(current.as_bytes());
        token.update(candidate.as_bytes());
        let review_token = format!("{:x}", token.finalize());
        if let Some(accept) = self.accept {
            if accept != review_token {
                return Err("STEP import review is stale. Review the current source, STEP and placement again.".into());
            }
            let check = || {
                if cancel.load(Ordering::Acquire) {
                    return Err("STEP import cancelled".into());
                }
                lease
                    .as_ref()
                    .expect("an accepted import holds its write owner")
                    .verify_current()
            };
            check()?;
            replacement::require_closed(&session)?;
            let new_files =
                replacement::asset_destination(&source, &session.package, &asset, &input)?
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
            asset,
            bounds: replacement::Bounds::new(prepared.bounds),
            derived_mass_kg: mass.mass(),
            position_m: pose.position,
            rotation_xyzw: pose.rotation,
            current_revision: revision(current.as_bytes()),
            candidate_revision: revision(candidate.as_bytes()),
            review_token,
        })
    }
}
