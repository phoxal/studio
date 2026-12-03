//! Add an exact installed Library definition through the Project save journal.
use crate::{catalog::catalog_source, save};
use phoxal_tooling::{
    format::MAX_BYTES,
    model::identity::{InstanceId, MAX_ID_BYTES, SourceDigest},
    project::{LibraryPin, MANIFEST, Project},
    resolution::{read_source, read_text},
};
use std::path::Path;

/// Return an existing alias or journal a new pin without publishing other open source edits.
pub fn ensure_library_pin(
    project: &mut Project,
    pin: &LibraryPin,
    selected: &Path,
) -> Result<InstanceId, String> {
    let manifest = &project.manifest;
    let owner = manifest.parent().ok_or("The Project has no directory.")?;
    if manifest.file_name().is_none_or(|name| name != MANIFEST)
        || !manifest.symlink_metadata().is_ok_and(|file| file.is_file())
        || manifest.canonicalize().ok().as_ref() != Some(manifest)
    {
        return Err("Choose a Project with an ordinary local project.xml file.".into());
    }
    if catalog_source(manifest) {
        return Err("Library Projects are read-only.".into());
    }
    if save::pending(owner) {
        return Err("Recover the unfinished Project save before adding a Library pin.".into());
    }
    if let Some(library) = &project.library
        && library.release != pin.release
    {
        return Err(format!(
            "This Project pins Library {} at {}.",
            library.release.tag(),
            library.release.commit(),
        ));
    }

    let source = pin.source()?;
    if source != selected || source.canonicalize().ok().as_deref() != Some(selected) {
        return Err("The Library pin does not resolve to the selected definition.".into());
    }
    let document = read_source(&source)?;
    if document.header().uid.as_ref() != Some(&pin.uid)
        || document.syntax().root().attribute("version").is_none()
    {
        return Err(
            "The selected Library definition changed. Reopen the Library and try again.".into(),
        );
    }
    if let Some(issue) = document.issues().first() {
        return Err(format!("{}:{}", source.display(), issue.diagnostic));
    }

    let before = read_text(manifest, MAX_BYTES)?;
    if SourceDigest::capture(before.as_bytes()) != project.revision {
        return Err("The Project manifest changed. Reopen the Library and try again.".into());
    }
    if let Some((alias, _)) = project
        .library
        .as_ref()
        .and_then(|library| library.definitions.iter().find(|(_, uid)| *uid == &pin.uid))
    {
        return Ok(alias.clone());
    }

    let alias = next_alias(project, selected)?;
    let (updated, after) = project.with_library_pin(&before, &alias, pin)?;
    save::transaction(
        owner,
        &[save::FileChange {
            path: manifest.clone(),
            before: Some(before),
            after: after.into_bytes(),
        }],
    )?;
    *project = updated;
    Ok(alias)
}

pub(super) fn next_alias(project: &Project, selected: &Path) -> Result<InstanceId, String> {
    let package = selected
        .parent()
        .and_then(Path::file_name)
        .and_then(|name| name.to_str())
        .unwrap_or("library");
    let stem: String = package
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_') {
                ch.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .take(MAX_ID_BYTES)
        .collect();
    let stem = stem.trim_matches(['-', '_']);
    let stem = if stem.is_empty() { "library" } else { stem };
    let definitions = project.library.as_ref().map(|library| &library.definitions);
    for ordinal in 1..=definitions.map_or(0, |definitions| definitions.len()) + 1 {
        let suffix = if ordinal == 1 {
            String::new()
        } else {
            format!("-{ordinal}")
        };
        let shortened = &stem[..stem.len().min(MAX_ID_BYTES - suffix.len())];
        let alias =
            InstanceId::new(format!("{shortened}{suffix}")).map_err(|error| error.to_string())?;
        if definitions.is_none_or(|definitions| !definitions.contains_key(&alias)) {
            return Ok(alias);
        }
    }
    Err("No available Library dependency alias.".into())
}
