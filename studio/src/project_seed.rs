//! Publish a Project manifest and its first authored definition as one save.

use crate::{documents::DocumentSession, source::Kind};
use phoxal::model::identity::DefinitionUid;
use phoxal_tooling::project::{self, MANIFEST, Project};
use std::{
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};

fn require_new_path(path: &Path) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Ok(_) => Err(format!(
            "Project creation requires a new path at {}.",
            path.display()
        )),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!("Cannot inspect {}: {error}", path.display())),
    }
}

pub(crate) fn save(session: &mut DocumentSession, kind: Kind, name: &str) -> Result<(), String> {
    publish(session, kind, name, None, Vec::new())
}

/// A fresh room always has a local owner for new parts, even when it starts
/// with a link to a saved design. Only a staged copy can bring its own pins.
pub(crate) fn save_room(
    session: &mut DocumentSession,
    staged: Option<&Path>,
    files: Vec<(PathBuf, Vec<u8>)>,
) -> Result<(), String> {
    let name = session.root().header().name.clone();
    publish(session, Kind::Scenario, &name, staged, files)
}

fn publish(
    session: &mut DocumentSession,
    kind: Kind,
    name: &str,
    staged: Option<&Path>,
    mut files: Vec<(PathBuf, Vec<u8>)>,
) -> Result<(), String> {
    let entry = kind.entry();
    if session.root().kind() != kind
        || session.entry != session.package.join(entry)
        || session.files()[&session.entry].baseline_source().is_some()
    {
        return Err("Create a Project from its new root definition.".into());
    }
    let package = &session.package;
    if package.canonicalize().ok().as_ref() != Some(package) {
        return Err("The Project directory changed. Choose an ordinary local directory.".into());
    }
    require_new_path(&session.entry)?;
    let manifest = package.join(MANIFEST);
    let mut definitions = vec![session.entry.clone()];
    let mut settings = None;
    if let Some(design) = staged {
        if design.parent() != Some(package.as_path()) {
            return Err("The copied design must belong to this new room.".into());
        }
        let root = crate::resolution::resolve(design)?;
        root.require_valid()?;
        definitions.extend(
            root.definitions
                .into_values()
                .filter(|source| source.editable)
                .map(|d| d.path),
        );
        if manifest.try_exists().map_err(|error| error.to_string())? {
            let staged = Project::open(&manifest)?;
            if staged.manifest != manifest || staged.entry != design {
                return Err("The staged design changed before the room was created.".into());
            }
            settings = Some(staged);
        }
    }
    if settings.is_none() {
        require_new_path(&manifest)?;
    }
    definitions.extend(files.iter().map(|(path, _)| path.clone()));
    let root = session.root().header();
    let uid = root
        .uid
        .as_ref()
        .ok_or("The Project definition needs a UID.")?;
    let project_uid = loop {
        let candidate = DefinitionUid::from_bytes(*uuid::Uuid::new_v4().as_bytes())
            .map_err(|error| error.to_string())?;
        if &candidate != uid {
            break candidate;
        }
    };
    let text = project::manifest_source(
        &project_uid,
        name,
        &session.entry,
        definitions.iter(),
        settings.as_ref(),
    )?;
    if let Some(staged) = settings {
        // Only the private staging directory contains a manifest at this point.
        // Never replace a file in the originating Project.
        session.save_with_new_files(files)?;
        if project::revision(&manifest)? != staged.revision {
            return Err("The staged Project changed before the room was created.".into());
        }
        fs::write(manifest, text).map_err(|e| e.to_string())
    } else {
        files.push((manifest, text.into_bytes()));
        session.save_with_new_files(files)
    }
}
