//! Save display settings in the Project manifest through the ordinary source journal.
use crate::{catalog::catalog_source, save};
use phoxal_tooling::{
    format::MAX_BYTES,
    project::{LengthDisplayUnit, MANIFEST, Project},
    resolution::read_text,
};
use std::path::Path;

/// Write only the Project manifest and advance the caller to its saved revision.
pub fn save_project_general(
    project: &mut Project,
    name: &str,
    length_unit: Option<LengthDisplayUnit>,
) -> Result<(), String> {
    let manifest = &project.manifest;
    let owner = manifest.parent().ok_or("The Project has no directory.")?;
    require_editable(manifest)?;
    if save::pending(owner) {
        return Err("Recover the unfinished Project save before editing Project Settings.".into());
    }
    let before = read_text(manifest, MAX_BYTES)?;
    let (updated, after) = project.with_general(&before, name, length_unit)?;
    if before != after {
        save::transaction_checked(
            owner,
            &[save::FileChange {
                path: manifest.clone(),
                before: Some(before),
                after: after.into_bytes(),
            }],
            || require_editable(manifest),
        )?;
    }
    *project = updated;
    Ok(())
}

fn require_editable(manifest: &Path) -> Result<(), String> {
    if manifest.file_name().is_none_or(|name| name != MANIFEST)
        || !manifest.symlink_metadata().is_ok_and(|file| file.is_file())
        || manifest.canonicalize().ok().as_deref() != Some(manifest)
    {
        return Err("Choose a Project with an ordinary local project.xml file.".into());
    }
    if catalog_source(manifest) {
        return Err("Library Projects are read-only.".into());
    }
    Ok(())
}
