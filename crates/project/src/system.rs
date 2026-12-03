//! Create the sole owned System without modifying other Project sources.
use crate::{DocumentSession, catalog, save};
use phoxal_tooling::{
    format::MAX_BYTES,
    model::identity::{DefinitionUid, SourceDigest},
    project::{MANIFEST, Project},
    resolution::{read_source, read_text},
    source::Kind,
};
use std::path::PathBuf;

pub fn create_owned_system(
    project: &mut Project,
    uid: DefinitionUid,
    name: &str,
) -> Result<PathBuf, String> {
    let manifest = &project.manifest;
    let owner = manifest.parent().ok_or("The Project has no directory.")?;
    if manifest.file_name().is_none_or(|name| name != MANIFEST)
        || !manifest.symlink_metadata().is_ok_and(|file| file.is_file())
        || manifest.canonicalize().ok().as_ref() != Some(manifest)
    {
        return Err("Choose a Project with an ordinary local project.xml file.".into());
    }
    if catalog::catalog_source(manifest) {
        return Err("Library Projects are read-only.".into());
    }
    if save::pending(owner) {
        return Err("Recover the unfinished Project save before creating a System.".into());
    }
    let before = read_text(manifest, MAX_BYTES)?;
    if SourceDigest::capture(before.as_bytes()) != project.revision {
        return Err("The Project manifest changed. Reopen Project Settings and try again.".into());
    }
    if project.system.is_some() {
        return Err("This Project already owns a System.".into());
    }
    let name = name.trim();
    if name.is_empty() {
        return Err("Enter a System name.".into());
    }
    if uid == project.uid {
        return Err("The System UID already belongs to the Project.".into());
    }
    for path in &project.definitions {
        if read_source(path)?.header().uid.as_ref() == Some(&uid) {
            return Err("The System UID already belongs to a Project definition.".into());
        }
    }
    let draft = DocumentSession::create(owner, Kind::System, uid, name)?;
    let entry = draft.entry.clone();
    let (updated, after) = project.with_system(&before, draft.root())?;
    save::transaction(
        owner,
        &[
            save::FileChange {
                path: entry.clone(),
                before: None,
                after: draft.root().write().into_bytes(),
            },
            save::FileChange {
                path: manifest.clone(),
                before: Some(before),
                after: after.into_bytes(),
            },
        ],
    )?;
    *project = updated;
    Ok(entry)
}
