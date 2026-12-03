//! Review a frozen external STEP before it becomes a Solid's new CAD base.
use crate::{
    imported, mechanics,
    model::GeometryFormat,
    source::{
        CadBase, CadFeature, CadGeometry, Collider, Definition, Edit, Geometry, Kind,
        MassProperties, Solid, SourceDocument,
    },
};
use phoxal::model::identity::ObjectId;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Write as _},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

pub(crate) struct Replacement {
    solid: Solid,
    asset: imported::Asset,
    pub(crate) review: Review,
}

#[derive(Serialize)]
pub(crate) struct Review {
    pub(crate) token: String,
    pub(crate) original: Option<Bounds>,
    pub(crate) replacement: Bounds,
    pub(crate) removed_features: Vec<String>,
    pub(crate) manual_mass_review: bool,
    pub(crate) collider_changes: bool,
    pub(crate) changed: bool,
    pub(crate) frame: &'static str,
    pub(crate) derived_mass_kg: f64,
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

pub(crate) fn local_solid<'a>(
    document: &'a SourceDocument,
    id: &ObjectId,
) -> Result<&'a Solid, String> {
    let assembly = match document.definition() {
        Definition::Assembly(assembly)
            if assembly.kind() == Kind::Component && !document.is_composite_component() =>
        {
            assembly
        }
        _ => {
            return Err(
                "STEP replacement requires the XML of the integrated Component that owns the Solid."
                    .into(),
            );
        }
    };
    assembly.solids.iter().find(|solid| &solid.id == id).ok_or_else(|| {
        format!("Unknown local Solid '{id}' in this Component. Select the integrated Component that owns it.")
    })
}

pub(crate) fn prepare(
    source: &Path,
    document: &SourceDocument,
    id: &ObjectId,
    step: &Path,
    original: Option<&imported::Asset>,
    cancel: &AtomicBool,
) -> Result<Replacement, String> {
    let old = local_solid(document, id)?;
    if !old.regions.is_empty() {
        return Err("This Solid uses geometry-specific material regions or collision cylinders. Review those assignments before replacing its geometry.".into());
    }
    let format = GeometryFormat::Step;
    if GeometryFormat::from_path(step) != Some(format) {
        return Err("Choose a .step or .stp file for replacement geometry".into());
    }
    let asset = super::decode_file(step, format, format.settings(), cancel)?;
    let asset_path = format!("assets/{:x}.step", Sha256::digest(&asset.source));
    let mut solid = old.clone();
    solid.geometry = Geometry::Cad(Box::new(CadGeometry {
        parameters: Vec::new(),
        base: CadBase::Step {
            id: ObjectId::new("replacement").expect("valid CAD feature ID"),
            asset: asset_path,
        },
        features: Vec::new(),
    }));
    solid.collider = Collider::Convex;
    let changed = solid.geometry != old.geometry
        || solid.collider != old.collider
        || (old.geometry.requires_preparation() && original.is_none());
    let manual = solid.mass != MassProperties::Derived;
    if changed && manual {
        solid.manual_mass_review = true;
    }
    let materials = mechanics::SolidMaterials::capture(&solid, document.materials())?;
    let mut calculated = solid.clone();
    calculated.mass = MassProperties::Derived;
    let (derived, _) = mechanics::mass(&calculated, &materials, Some(&asset))?;
    mechanics::collision_parts(&solid, Some(&asset))?;
    if cancel.load(Ordering::Acquire) {
        return Err("STEP replacement cancelled".into());
    }

    let original_bounds = match (&old.geometry, original) {
        (geometry, _) if !geometry.requires_preparation() => {
            let size = crate::viewport::extent(geometry);
            Some(Bounds {
                lower_m: size.map(|n| -n / 2.),
                size_m: size,
            })
        }
        (_, Some(asset)) => Some(Bounds::new(asset.bounds)),
        _ => None,
    };
    let removed_features = match &old.geometry {
        Geometry::Cad(cad) if changed => std::iter::once(cad.base.id())
            .chain(cad.features.iter().map(CadFeature::id))
            .map(ToString::to_string)
            .collect(),
        _ => Vec::new(),
    };
    let mut token = Sha256::new();
    token.update(b"phoxal.step-replacement-review.v1\0");
    token.update(source.as_os_str().as_encoded_bytes());
    token.update([0]);
    token.update(document.digest().as_bytes());
    token.update(id.as_str());
    token.update(asset.source_digest);
    if let Some(original) = original {
        token.update(original.input_digest());
    }
    let review = Review {
        token: format!("{:x}", token.finalize()),
        original: original_bounds,
        replacement: Bounds::new(asset.bounds),
        removed_features,
        manual_mass_review: solid.manual_mass_review,
        collider_changes: solid.collider != old.collider,
        changed,
        frame: "Solid local, +X forward, +Z up, embedded STEP units",
        derived_mass_kg: derived.mass(),
    };
    Ok(Replacement {
        solid,
        asset,
        review,
    })
}

impl Replacement {
    pub(crate) fn edit(&self) -> Edit {
        Edit::ReplaceSolid(self.solid.clone())
    }

    pub(crate) fn input(&self) -> (&str, &[u8]) {
        (
            self.solid
                .geometry
                .external_asset()
                .expect("replacement STEP base"),
            &self.asset.source,
        )
    }

    fn destination(&self, owner: &Path, package: &Path) -> Result<Option<PathBuf>, String> {
        let (relative, bytes) = self.input();
        asset_destination(owner, package, relative, bytes)
    }

    /// Keep the previous immutable assets available to the live document's Undo and recovery.
    pub(crate) fn publish_for_undo(&self, owner: &Path, package: &Path) -> Result<(), String> {
        let Some(path) = self.destination(owner, package)? else {
            return Ok(());
        };
        publish_immutable(&path, &self.asset.source).map(|_| ())
    }

    fn save_files(&self, owner: &Path, package: &Path) -> Result<Vec<(PathBuf, Vec<u8>)>, String> {
        Ok(self
            .destination(owner, package)?
            .into_iter()
            .map(|path| (path, self.asset.source.to_vec()))
            .collect())
    }
}

/// Admit an ordinary package asset path and reuse an identical frozen input.
pub(crate) fn asset_destination(
    owner: &Path,
    package: &Path,
    relative: &str,
    bytes: &[u8],
) -> Result<Option<PathBuf>, String> {
    let relative = Path::new(relative);
    if relative.parent() != Some(Path::new("assets")) || relative.file_name().is_none() {
        return Err("Invalid package asset path".into());
    }
    let owner_directory = owner
        .parent()
        .ok_or("The Solid owner has no package directory")?;
    let canonical_owner = owner_directory
        .canonicalize()
        .map_err(|error| error.to_string())?;
    if canonical_owner != owner_directory || !canonical_owner.starts_with(package) {
        return Err("Asset destination escapes the owning package".into());
    }
    let path = owner_directory.join(relative);
    let directory = path.parent().expect("package asset directory");
    match fs::create_dir(directory) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
        Err(error) => return Err(error.to_string()),
    }
    if !directory
        .symlink_metadata()
        .is_ok_and(|metadata| metadata.is_dir())
    {
        return Err("Use an ordinary package assets directory.".into());
    }
    match path.symlink_metadata() {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Some(path)),
        Ok(metadata)
            if metadata.is_file()
                && crate::file_io::read(&path, bytes.len()).as_deref().ok() == Some(bytes) =>
        {
            Ok(None)
        }
        _ => Err("Asset destination has conflicting contents".into()),
    }
}

/// Publish frozen asset bytes atomically, returning the actual file for a new publication.
pub(crate) fn publish_immutable(path: &Path, bytes: &[u8]) -> Result<Option<fs::File>, String> {
    let verify_existing = || {
        if crate::file_io::read(path, bytes.len()).as_deref().ok() == Some(bytes) {
            Ok(None)
        } else {
            Err("Asset destination has conflicting contents".into())
        }
    };
    match path.symlink_metadata() {
        Ok(_) => return verify_existing(),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.to_string()),
    }
    let directory = path.parent().ok_or("Invalid asset directory")?;
    let mut staged =
        tempfile::NamedTempFile::new_in(directory).map_err(|error| error.to_string())?;
    staged.write_all(bytes).map_err(|error| error.to_string())?;
    staged
        .as_file()
        .sync_all()
        .map_err(|error| error.to_string())?;
    match staged.persist_noclobber(path) {
        Ok(file) => Ok(Some(file)),
        Err(error) if error.error.kind() == io::ErrorKind::AlreadyExists => verify_existing(),
        Err(error) => Err(error.to_string()),
    }
}

#[derive(Serialize)]
pub(crate) struct SavedReplacement {
    pub(crate) applied: bool,
    pub(crate) review: Review,
    pub(crate) attachment_review: &'static str,
}

pub(crate) fn replace_saved(
    source: &Path,
    id: &str,
    step: &Path,
    acceptance: Option<&str>,
    cancel: &AtomicBool,
) -> Result<SavedReplacement, String> {
    let id = ObjectId::new(id).map_err(|_| {
        "Pass the owning integrated Component's XML and a local Solid ID such as --solid adapter."
    })?;
    let source = crate::resolution::entry(source)?;
    #[cfg(unix)]
    let lease = acceptance
        .map(|_| crate::studio_session::acquire_saved_entry_write(&source))
        .transpose()?;
    let mut session = crate::documents::DocumentSession::open(&source)?;
    #[cfg(unix)]
    if let Some(lease) = &lease
        && lease.owner() != session.journal_owner()
    {
        return Err("The saved definition changed write owner. Review it before retrying.".into());
    }
    let root = session.resolve()?;
    let owner = session.entry.clone();
    if !session.files()[&owner].editable {
        return Err("The Solid's definition is read-only. Make an editable copy before replacing its geometry.".into());
    }
    let old = local_solid(session.root(), &id)?;
    let original = if let Some(key) = super::key(&owner, &old.geometry)
        && let Some(request) = super::requests(&root).remove(&key)
    {
        super::prepare([(key.clone(), request)].into(), cancel)?
            .0
            .remove(&key)
    } else {
        None
    };
    let proposal = prepare(
        &owner,
        session.root(),
        &id,
        step,
        original.as_deref(),
        cancel,
    )?;
    if acceptance.is_some_and(|token| token != proposal.review.token) {
        return Err(
            "STEP replacement review is stale. Review the current source and STEP again.".into(),
        );
    }
    let applied = acceptance.is_some() && proposal.review.changed;
    if applied {
        require_closed(&session)?;
        session.apply_checked(&owner, &[proposal.edit()], validate_document)?;
        let files = proposal.save_files(&owner, &session.package)?;
        require_closed(&session)?;
        if cancel.load(Ordering::Acquire) {
            return Err("STEP replacement cancelled".into());
        }
        session.save_with_new_files_checked(files, || {
            #[cfg(unix)]
            lease
                .as_ref()
                .expect("a saved replacement holds its write owner")
                .verify_current()?;
            Ok(())
        })?;
    }
    Ok(SavedReplacement {
        applied,
        review: proposal.review,
        attachment_review: "Inspect Attachment fit in the containing System for contact and interference.",
    })
}

pub(crate) fn validate_document(document: &SourceDocument) -> Result<(), String> {
    document
        .issues()
        .first()
        .map_or(Ok(()), |issue| Err(issue.diagnostic.to_string()))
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
