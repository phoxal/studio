//! Resolve official Library Cargo dependencies from the Project's immutable snapshot.
use crate::powered::build::dependency_package;
use phoxal_tooling::{library::Release, project};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};
use toml_edit::Item;

pub(crate) const REPOSITORY: &str = "https://github.com/phoxal/library.git";

pub(crate) fn requested(dependency: &Item) -> bool {
    dependency
        .get("git")
        .and_then(Item::as_str)
        .is_some_and(|git| git == REPOSITORY || git == "https://github.com/phoxal/library")
}

#[derive(Default)]
pub(crate) struct Packages {
    snapshots: BTreeMap<PathBuf, BTreeMap<String, Vec<PathBuf>>>,
}

impl Packages {
    pub(crate) fn resolve(
        &mut self,
        manifest: &Path,
        alias: &str,
        dependency: &Item,
    ) -> Result<PathBuf, String> {
        let owner = project::directory(manifest).ok_or_else(|| {
            format!(
                "{} requires a Project Library pin to use {alias}.",
                manifest.display()
            )
        })?;
        let project = project::Project::open(owner)?;
        let pin = project.library.ok_or_else(|| {
            format!(
                "{} requires a Project Library pin to use {alias}.",
                manifest.display()
            )
        })?;
        self.resolve_in_snapshot(
            &pin.release,
            &pin.release.project_source(owner)?,
            alias,
            dependency,
        )
    }

    pub(crate) fn resolve_in_snapshot(
        &mut self,
        release: &Release,
        snapshot: &Path,
        alias: &str,
        dependency: &Item,
    ) -> Result<PathBuf, String> {
        if dependency
            .get("rev")
            .is_some_and(|revision| revision.as_str() != Some(release.commit()))
            || ["branch", "tag", "path", "registry"]
                .iter()
                .any(|field| dependency.get(field).is_some())
        {
            return Err(format!(
                "Library dependency {alias} must use the Project's pinned commit {}. Remove its source selector or set rev to this commit.",
                release.commit()
            ));
        }
        if !self.snapshots.contains_key(snapshot) {
            self.snapshots
                .insert(snapshot.to_owned(), cargo_manifests(snapshot)?);
        }
        let package = dependency_package(alias, dependency);
        match self.snapshots[snapshot].get(package).map(Vec::as_slice) {
            Some([manifest]) => Ok(manifest.clone()),
            Some(_) => Err(format!(
                "Library {} contains multiple Cargo packages named {package}.",
                release.tag()
            )),
            None => Err(format!(
                "Library {} has no Cargo package named {package}.",
                release.tag()
            )),
        }
    }
}

fn cargo_manifests(snapshot: &Path) -> Result<BTreeMap<String, Vec<PathBuf>>, String> {
    let mut manifests = BTreeMap::<String, Vec<PathBuf>>::new();
    let mut pending = vec![snapshot.to_owned()];
    let mut count = 0;
    while let Some(directory) = pending.pop() {
        if directory.canonicalize().ok().as_deref() != Some(directory.as_path()) {
            return Err(format!(
                "Library package directory changed: {}",
                directory.display()
            ));
        }
        for entry in fs::read_dir(&directory).map_err(|error| error.to_string())? {
            let entry = entry.map_err(|error| error.to_string())?;
            count += 1;
            if count > 32_768 {
                return Err("Library snapshot exceeds its entry limit.".into());
            }
            let kind = entry.file_type().map_err(|error| error.to_string())?;
            if kind.is_symlink() {
                return Err("Library snapshots may not contain symbolic links.".into());
            }
            if kind.is_dir() {
                pending.push(entry.path());
            } else if kind.is_file() && entry.file_name() == "Cargo.toml" {
                let path = entry.path();
                let bytes = crate::file_io::read(&path, phoxal_tooling::format::MAX_BYTES)
                    .map_err(|error| format!("{}: {error}", path.display()))?;
                let document = std::str::from_utf8(&bytes)
                    .map_err(|error| format!("{}: {error}", path.display()))?
                    .parse::<toml_edit::DocumentMut>()
                    .map_err(|error| format!("{}: {error}", path.display()))?;
                if let Some(name) = document
                    .get("package")
                    .and_then(|package| package.get("name"))
                    .and_then(Item::as_str)
                {
                    manifests.entry(name.to_owned()).or_default().push(path);
                }
            }
        }
    }
    Ok(manifests)
}
