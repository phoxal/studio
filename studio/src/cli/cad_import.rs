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
    assets::{self, replacement},
    construction,
    documents::DocumentSession,
    mechanics,
    model::{Axis, GeometryFormat},
    source::{Definition, Geometry, Kind, MassProperties, Pose},
};

#[derive(Args)]
#[command(
    after_help = "Run without --accept to inspect dimensions, placement, mass and the review token. Repeat with the token to save the Component and its package-owned asset together. STEP imports create an editable CAD base. GLB defaults to metres, +Y up and +Z forward. Use Import in Studio while the Project is open."
)]
pub(super) struct Import {
    /// Integrated Component XML or its package directory.
    source: PathBuf,
    /// Local ID for the new Solid.
    #[arg(long)]
    solid: String,
    /// External .glb mesh, or .step or .stp containing one closed Solid.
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
    /// Component-local X Y Z translation in metres. Defaults to the Component origin.
    #[arg(long, num_args = 3, allow_negative_numbers = true)]
    position_m: Option<Vec<f64>>,
    /// Component-local unit quaternion in X Y Z W order.
    #[arg(long, num_args = 4, allow_negative_numbers = true)]
    rotation_xyzw: Option<Vec<f64>>,
    /// Manual Solid mass in kilograms. Requires --inertia-kg-m2.
    #[arg(long, requires = "inertia_kg_m2")]
    mass_kg: Option<f64>,
    /// Manual centre of mass in Solid-local metres. Defaults to the Solid origin.
    #[arg(
        long,
        num_args = 3,
        allow_negative_numbers = true,
        requires = "mass_kg"
    )]
    center_m: Option<Vec<f64>>,
    /// Manual inertia tensor about the centre, in order XX YY ZZ XY XZ YZ.
    #[arg(
        long,
        num_args = 6,
        allow_negative_numbers = true,
        requires = "mass_kg"
    )]
    inertia_kg_m2: Option<Vec<f64>>,
    /// Save the geometry and Solid from this exact review.
    #[arg(long)]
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
    bounds: replacement::Bounds,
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
        let format = GeometryFormat::from_path(&self.geometry_file)
            .ok_or("Choose a GLB, STEP or STP file.")?;
        let format_name = format.label();
        if format == GeometryFormat::Step
            && (self.scale.is_some() || self.up.is_some() || self.forward.is_some())
        {
            return Err("Scale, up and forward options apply to GLB imports.".into());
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
            return Err(format!(
                "{format_name} import requires an integrated Component."
            ));
        };
        if document.kind() != Kind::Component || document.is_composite_component() {
            return Err(format!(
                "{format_name} import requires an integrated Component."
            ));
        }
        if !session.files()[&source].editable {
            return Err(format!(
                "Open an editable Component to import a {format_name} Solid."
            ));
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
        let name = self.name.unwrap_or_else(|| {
            let name = construction::imported_solid_label(&self.geometry_file);
            if name.is_empty() {
                construction::next_solid_name(document, component)
            } else {
                name
            }
        });
        if name.trim().is_empty() || name.chars().any(char::is_control) {
            return Err("Enter a Solid name without control characters.".into());
        }
        let current = document.digest();
        let (geometry, input, prepared) = match format {
            GeometryFormat::Step => {
                let (cad, input, asset) = assets::import_step_base(&self.geometry_file, cancel)?;
                (Geometry::Cad(Box::new(cad)), input, asset)
            }
            GeometryFormat::Glb => {
                let mut settings = format.settings();
                settings.unit_scale = self.scale.unwrap_or(settings.unit_scale);
                settings.source_up = self.up.unwrap_or(settings.source_up);
                settings.source_forward = self.forward.unwrap_or(settings.source_forward);
                settings.basis()?;
                let asset = assets::decode_file(&self.geometry_file, format, settings, cancel)?;
                (
                    assets::imported_geometry(&asset),
                    asset.source.clone(),
                    asset,
                )
            }
        };
        let mut solid = construction::new_solid(geometry);
        solid.id = id;
        solid.pose = pose;
        solid.collider = construction::imported_collider(&solid.geometry, &prepared);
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
        session.apply_checked(&source, &edits, replacement::validate_document)?;
        let candidate = session.root().digest();
        let mut token = Sha256::new();
        token.update(b"phoxal.cad-import-review.v1\0");
        token.update(format.name().as_bytes());
        token.update([0]);
        token.update(source.as_os_str().as_encoded_bytes());
        token.update([0]);
        token.update(current.as_bytes());
        token.update(candidate.as_bytes());
        let review_token = format!("{:x}", token.finalize());
        if let Some(accept) = self.accept {
            if accept != review_token {
                return Err(format!(
                    "{format_name} import review is stale. Review the current source, geometry and placement again."
                ));
            }
            let check = || {
                if cancel.load(Ordering::Acquire) {
                    return Err(format!("{format_name} import cancelled."));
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
            format: format.name(),
            asset,
            bounds: replacement::Bounds::new(prepared.bounds),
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
