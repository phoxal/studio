//! Review and apply an exact installed Library snapshot replacement.

use crate::{catalog::catalog_source, save};
use phoxal_tooling::{
    format::MAX_BYTES,
    library::{BUNDLED_CACHE, Index, Release},
    model::identity::{DefinitionUid, InstanceId, SourceDigest},
    project::{MANIFEST, Project},
    resolution::{self, ResolvedRoot},
    source::DefinitionVersion,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::ErrorKind,
    path::{Path, PathBuf},
};

#[derive(Debug)]
pub struct LibraryUpdate {
    pub previous: Release,
    pub next: Release,
    pub dependencies: Vec<LibraryUpdateDependency>,
    manifest: PathBuf,
    revision: SourceDigest,
    candidate_revision: SourceDigest,
    inputs: Inputs,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LibraryUpdateDependency {
    pub alias: InstanceId,
    pub uid: DefinitionUid,
    pub name: String,
    pub previous_version: Option<DefinitionVersion>,
    pub next_version: DefinitionVersion,
}

#[derive(Debug, PartialEq, Eq)]
struct Inputs {
    snapshot: PathBuf,
    sources: BTreeMap<PathBuf, SourceDigest>,
    assets: BTreeSet<PathBuf>,
}

/// Review a saved Project against an installed candidate without editing any source.
pub fn plan_library_update(
    project: &Project,
    release: &Release,
    validate: impl Fn(&ResolvedRoot) -> Result<(), String>,
) -> Result<LibraryUpdate, String> {
    let before = manifest_source(project)?;
    let (candidate, _) = project.with_library_release(&before, release)?;
    let previous = &project
        .library
        .as_ref()
        .ok_or("This Project has no pinned Library snapshot.")?
        .release;
    let owner = project
        .manifest
        .parent()
        .ok_or("Project has no directory.")?;
    require_unbundled_pin(owner, previous)?;
    let previous_index = previous
        .project_source(owner)
        .ok()
        .map(|path| Index::scan(&path))
        .transpose()?;
    let (dependencies, inputs) = review_candidate(&candidate, previous_index.as_ref(), &validate)?;
    Ok(LibraryUpdate {
        previous: previous.clone(),
        next: release.clone(),
        dependencies,
        manifest: project.manifest.clone(),
        revision: project.revision,
        candidate_revision: candidate.revision,
        inputs,
    })
}

impl LibraryUpdate {
    /// Revalidate the reviewed candidate and replace only the saved Project manifest.
    pub fn apply(
        self,
        project: &mut Project,
        validate: impl Fn(&ResolvedRoot) -> Result<(), String>,
    ) -> Result<(), String> {
        if project.manifest != self.manifest
            || project.revision != self.revision
            || project
                .library
                .as_ref()
                .is_none_or(|library| library.release != self.previous)
        {
            return Err("The Project changed. Review the Library update again.".into());
        }
        let before = manifest_source(project)?;
        let owner = self
            .manifest
            .parent()
            .ok_or("The Project has no directory.")?;
        require_unbundled_pin(owner, &self.previous)?;
        let (candidate, after) = project.with_library_release(&before, &self.next)?;
        let (_, inputs) = review_candidate(&candidate, None, &validate)?;
        if candidate.revision != self.candidate_revision || inputs != self.inputs {
            return Err("The reviewed Library update is out of date. Review it again.".into());
        }
        let changes = [save::FileChange {
            path: self.manifest.clone(),
            before: Some(before),
            after: after.into_bytes(),
        }];
        save::transaction_checked(owner, &changes, || {
            require_unbundled_pin(owner, &self.previous)?;
            if !ordinary_file(&self.manifest) || self.next.cached_source()? != inputs.snapshot {
                return Err(
                    "The Project or installed snapshot changed. Review the update again.".into(),
                );
            }
            inputs.require_current()
        })?;
        *project = candidate;
        Ok(())
    }
}

fn require_unbundled_pin(owner: &Path, release: &Release) -> Result<(), String> {
    let bundle = release.directory(&owner.join(BUNDLED_CACHE));
    match bundle.symlink_metadata() {
        Ok(_) => Err("This Project uses a bundled Library snapshot. Its Library pin and bundled sources must be updated together.".into()),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!("Could not inspect the Project's bundled Library at {}: {error}", bundle.display())),
    }
}

fn manifest_source(project: &Project) -> Result<String, String> {
    let manifest = &project.manifest;
    let owner = manifest.parent().ok_or("The Project has no directory.")?;
    if manifest.file_name().is_none_or(|name| name != MANIFEST) || !ordinary_file(manifest) {
        return Err("Choose a Project with an ordinary local project.xml file.".into());
    }
    if catalog_source(manifest) {
        return Err("Library Projects are read-only.".into());
    }
    if save::pending(owner) {
        return Err("Recover the unfinished Project save before updating its Library.".into());
    }
    let before = resolution::read_text(manifest, MAX_BYTES)?;
    if SourceDigest::capture(before.as_bytes()) != project.revision {
        return Err("The Project manifest changed. Review the Library update again.".into());
    }
    Ok(before)
}

fn review_candidate(
    candidate: &Project,
    previous: Option<&Index>,
    validate: &impl Fn(&ResolvedRoot) -> Result<(), String>,
) -> Result<(Vec<LibraryUpdateDependency>, Inputs), String> {
    let library = candidate
        .library
        .as_ref()
        .ok_or("This Project has no pinned Library snapshot.")?;
    let snapshot = library.release.cached_source()?;
    let index = Index::scan(&snapshot)?;
    let mut dependencies = Vec::with_capacity(library.definitions.len());
    let mut alias_sources = BTreeMap::new();
    for (alias, uid) in &library.definitions {
        let (version, entry) = index
            .by_uid(uid)
            .map_err(|error| format!("{alias}: {error}"))?;
        let old = previous.and_then(|index| index.by_uid(uid).ok());
        if let Some((_, previous)) = old
            && previous.kind != entry.kind
        {
            return Err(format!(
                "Library dependency {alias} ({uid}) changed from {} to {}.",
                previous.kind.label(),
                entry.kind.label(),
            ));
        }
        let document = resolution::read_source(&entry.path)?;
        if document.header().uid.as_ref() != Some(uid)
            || &document.header().version != version
            || document.kind() != entry.kind
            || document.header().name != entry.name
        {
            return Err(format!("Library dependency {alias} changed during review."));
        }
        alias_sources.insert(entry.path.clone(), document.digest());
        dependencies.push(LibraryUpdateDependency {
            alias: alias.clone(),
            uid: uid.clone(),
            name: entry.name.clone(),
            previous_version: old.map(|(version, _)| version.clone()),
            next_version: version.clone(),
        });
    }
    let mut inputs = Inputs {
        snapshot,
        sources: BTreeMap::new(),
        assets: BTreeSet::new(),
    };
    resolution::resolve_project_sources(candidate, |root| {
        inputs.record(root, &candidate.manifest, validate)
    })?;
    for (path, revision) in alias_sources {
        if !inputs.sources.contains_key(&path) {
            inputs.record(resolution::resolve(&path)?, &candidate.manifest, validate)?;
        }
        inputs.record_source(path, revision)?;
    }
    Ok((dependencies, inputs))
}

impl Inputs {
    fn record(
        &mut self,
        root: ResolvedRoot,
        manifest: &Path,
        validate: &impl Fn(&ResolvedRoot) -> Result<(), String>,
    ) -> Result<(), String> {
        root.require_valid()?;
        validate(&root).map_err(|error| format!("{}: {error}", root.entry.display()))?;
        for (path, source) in root.definitions {
            self.record_source(path, source.document.digest())?;
        }
        for (path, revision) in root.project_manifests {
            if path != manifest {
                self.record_source(path, revision)?;
            }
        }
        self.assets.extend(root.assets);
        Ok(())
    }

    fn record_source(&mut self, path: PathBuf, revision: SourceDigest) -> Result<(), String> {
        if let Some(previous) = self.sources.get(&path)
            && *previous != revision
        {
            return Err(format!(
                "{} changed during Library update review.",
                path.display()
            ));
        }
        self.sources.insert(path, revision);
        Ok(())
    }

    fn require_current(&self) -> Result<(), String> {
        for (path, revision) in &self.sources {
            if !ordinary_file(path)
                || SourceDigest::capture(resolution::read_text(path, MAX_BYTES)?.as_bytes())
                    != *revision
            {
                return Err(format!(
                    "{} changed. Review the Library update again.",
                    path.display()
                ));
            }
        }
        for path in &self.assets {
            if !ordinary_file(path) {
                return Err(format!(
                    "{} changed. Review the Library update again.",
                    path.display()
                ));
            }
        }
        Ok(())
    }
}

fn ordinary_file(path: &Path) -> bool {
    path.symlink_metadata()
        .is_ok_and(|metadata| metadata.is_file())
        && path.canonicalize().ok().as_deref() == Some(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn a_bundled_pin_blocks_review_and_apply() {
        let directory = tempfile::tempdir().unwrap();
        let owner = directory.path().canonicalize().unwrap();
        let current = Release::new("v1.0.0", &"01".repeat(20)).unwrap();
        let next = Release::new("v1.1.0", &"02".repeat(20)).unwrap();
        let manifest = owner.join(MANIFEST);
        let source = format!(
            r#"<project schema="1" uid="uid://i5duor2hi5duor2hi5duor2hi4" name="Copied" entry="system.xml">
  <definition path="system.xml"/>
  <library release="{}" commit="{}"/>
</project>"#,
            current.tag(),
            current.commit(),
        );
        fs::write(&manifest, &source).unwrap();
        fs::write(
            owner.join("system.xml"),
            r#"<system schema="1" uid="uid://jrgeytcmjrgeytcmjrgeytcmjq"/>"#,
        )
        .unwrap();
        let mut project = Project::open(&manifest).unwrap();
        let cache = owner.join(BUNDLED_CACHE);
        fs::create_dir_all(next.directory(&cache)).unwrap();
        assert!(require_unbundled_pin(&owner, &current).is_ok());

        let bundle = current.directory(&cache);
        fs::create_dir_all(bundle.parent().unwrap()).unwrap();
        fs::write(&bundle, "damaged bundle").unwrap();
        let error = plan_library_update(&project, &next, |_| Ok(())).unwrap_err();
        assert!(error.contains("Library pin and bundled sources"), "{error}");

        fs::remove_file(&bundle).unwrap();
        fs::create_dir_all(bundle.join("source")).unwrap();
        let error = plan_library_update(&project, &next, |_| Ok(())).unwrap_err();
        assert!(error.contains("Library pin and bundled sources"), "{error}");

        let (candidate, _) = project.with_library_release(&source, &next).unwrap();
        let already_reviewed = LibraryUpdate {
            previous: current,
            next,
            dependencies: Vec::new(),
            manifest: manifest.clone(),
            revision: project.revision,
            candidate_revision: candidate.revision,
            inputs: Inputs {
                snapshot: PathBuf::new(),
                sources: BTreeMap::new(),
                assets: BTreeSet::new(),
            },
        };
        let error = already_reviewed
            .apply(&mut project, |_| Ok(()))
            .unwrap_err();
        assert!(error.contains("Library pin and bundled sources"), "{error}");
        assert_eq!(fs::read_to_string(manifest).unwrap(), source);
    }
}
