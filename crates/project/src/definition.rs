//! Register a new definition in an existing Project.

use crate::{DocumentSession, catalog, save};
use phoxal_tooling::{
    format::MAX_BYTES,
    model::identity::{DefinitionUid, SourceDigest},
    project::{MANIFEST, Project},
    resolution::{read_source, read_text},
    source::Kind,
};
use std::{
    fs,
    io::ErrorKind,
    path::{Component, Path, PathBuf},
};

/// Save a new Component and its Project declaration without placing an occurrence.
pub fn create_owned_component(
    project: &mut Project,
    folder: &str,
    uid: DefinitionUid,
    name: &str,
) -> Result<PathBuf, String> {
    create_owned_definition(project, folder, uid, name, Kind::Component)
}

/// Save a new Scene and its Project declaration.
pub fn create_owned_scene(
    project: &mut Project,
    folder: &str,
    uid: DefinitionUid,
    name: &str,
) -> Result<PathBuf, String> {
    create_owned_definition(project, folder, uid, name, Kind::Scene)
}

/// Save a reusable Rust Behavior without attaching it to a System.
pub fn create_owned_behavior(
    project: &mut Project,
    folder: &str,
    uid: DefinitionUid,
    name: &str,
) -> Result<PathBuf, String> {
    create_owned_definition(project, folder, uid, name, Kind::Behavior)
}

fn create_owned_definition(
    project: &mut Project,
    folder: &str,
    uid: DefinitionUid,
    name: &str,
    kind: Kind,
) -> Result<PathBuf, String> {
    let label = kind.label();
    let collection = match kind {
        Kind::Scene => "scenes",
        Kind::Behavior => "behaviors",
        _ => "components",
    };
    if !matches!(Path::new(folder).components().next(), Some(Component::Normal(part)) if part == folder)
        || folder.chars().any(|ch| ch.is_control() || ch == '\\')
    {
        return Err(format!("Use one ordinary {label} folder name."));
    }
    let name = name.trim();
    if name.is_empty() || name.chars().any(char::is_control) {
        return Err(format!("Enter a {label} name without control characters."));
    }
    let manifest = &project.manifest;
    let owner = manifest.parent().ok_or("The Project has no directory.")?;
    if manifest.file_name().is_none_or(|file| file != MANIFEST) || !ordinary_file(manifest) {
        return Err("Choose a Project with an ordinary local project.xml file.".into());
    }
    if catalog::catalog_source(manifest) {
        return Err("Library Projects are read-only.".into());
    }
    if save::pending(owner) {
        return Err(format!(
            "Recover the unfinished Project save before creating a {label}."
        ));
    }
    let before = read_text(manifest, MAX_BYTES)?;
    if SourceDigest::capture(before.as_bytes()) != project.revision {
        return Err("The Project manifest changed. Reopen Project Settings and try again.".into());
    }
    if uid == project.uid
        || project
            .library
            .as_ref()
            .is_some_and(|library| library.definitions.values().any(|pinned| pinned == &uid))
    {
        return Err(format!("The {label} needs a fresh definition UID."));
    }
    for entry in &project.definitions {
        if read_source(entry)?.header().uid.as_ref() == Some(&uid) {
            return Err(format!(
                "The {label} UID already belongs to a Project definition."
            ));
        }
    }

    let collection_directory = owner.join(collection);
    let directory = collection_directory.join(folder);
    let mut created = Vec::new();
    let mut acquired_journal = false;
    let saved: Result<_, String> = (|| {
        match collection_directory.symlink_metadata() {
            Ok(metadata) if metadata.is_dir() && canonical(&collection_directory) => {}
            Err(error) if error.kind() == ErrorKind::NotFound => {
                save::reserve_directory(&collection_directory, &mut created)?;
            }
            _ => {
                return Err(format!(
                    "Use an ordinary {collection} directory in the Project."
                ));
            }
        }
        save::reserve_directory(&directory, &mut created)?;
        let mut draft = DocumentSession::create(&directory, kind, uid.clone(), name)?;
        let mut changes = Vec::new();
        if kind == Kind::Behavior {
            draft.replace_source(
                &draft.entry.clone(),
                &crate::starter_behavior_definition(&uid, name)?.write(),
            )?;
            save::reserve_directory(&directory.join("src"), &mut created)?;
            changes.extend(crate::starter_behavior_rust_files(&directory, &uid).map(
                |(path, after)| save::FileChange {
                    path,
                    before: None,
                    after,
                },
            ));
        }
        let entry = &draft.entry;
        let (updated, after) = match kind {
            Kind::Behavior => project.with_behavior(&before, entry, draft.root())?,
            Kind::Scene => project.with_scene(&before, entry, draft.root())?,
            _ => project.with_component(&before, entry, draft.root())?,
        };
        changes.extend([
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
        ]);
        save::transaction_checked(owner, &changes, || {
            acquired_journal = true;
            if !ordinary_file(manifest)
                || !canonical(&directory)
                || (kind == Kind::Behavior && !canonical(&directory.join("src")))
            {
                return Err(
                    "The Project paths changed. Reopen Project Settings and try again.".into(),
                );
            }
            match entry.symlink_metadata() {
                Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
                Err(error) => Err(format!("{}: {error}", entry.display())),
                Ok(_) => Err(format!("A source already exists at {}.", entry.display())),
            }
        })?;
        Ok((updated, draft.entry))
    })();
    if saved.is_err() && (!acquired_journal || !save::pending(owner)) {
        for path in created.iter().rev().filter(|path| canonical(path)) {
            let _ = fs::remove_dir(path);
        }
    }
    let (updated, entry) = saved?;
    *project = updated;
    Ok(entry)
}

fn canonical(path: &Path) -> bool {
    path.canonicalize().ok().as_deref() == Some(path)
}

fn ordinary_file(path: &Path) -> bool {
    path.symlink_metadata()
        .is_ok_and(|metadata| metadata.is_file())
        && canonical(path)
}
