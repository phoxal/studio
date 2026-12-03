//! Discover the authored Project closure and keep its directory relationships.

use std::{
    collections::{BTreeMap, BTreeSet},
    io::ErrorKind,
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};

use phoxal_tooling::{
    library,
    project::{self, Project},
};

use crate::resolution::{self, DefinitionSource};

use super::check_cancel;

pub(super) struct Layout {
    pub(super) base: PathBuf,
    pub(super) projects: BTreeMap<PathBuf, Project>,
    pub(super) definitions: BTreeMap<PathBuf, DefinitionSource>,
    pub(super) assets: BTreeSet<PathBuf>,
    pub(super) loose_packages: BTreeSet<PathBuf>,
}

impl Layout {
    pub(super) fn discover(project: Project, cancel: &AtomicBool) -> Result<Self, String> {
        let owner = owner(&project)?.to_path_buf();
        let mut layout = Self {
            base: owner.clone(),
            projects: BTreeMap::new(),
            definitions: BTreeMap::new(),
            assets: BTreeSet::new(),
            loose_packages: BTreeSet::new(),
        };
        let mut pending = BTreeSet::new();
        let mut resolved = BTreeSet::new();
        let library_cache = library::cache_directory().canonicalize().ok();
        layout.register(project, &mut pending)?;
        while let Some(entry) = pending.pop_first() {
            check_cancel(cancel)?;
            if !resolved.insert(entry.clone()) {
                continue;
            }
            let root = resolution::resolve(&entry)?;
            root.require_valid()?;
            crate::assets::mount_frames::exchange_graph(&root, cancel)?.require_valid()?;
            for (path, revision) in &root.project_manifests {
                let directory = path.parent().ok_or("A linked Project has no directory.")?;
                layout.discover_owner(directory, &mut pending)?;
                if layout.projects[directory].revision != *revision {
                    return Err("A linked Project manifest changed during release review.".into());
                }
            }
            for source in root.definitions.into_values() {
                let path = source.path.clone();
                if let Some(directory) = project::directory(&path) {
                    layout.discover_owner(directory, &mut pending)?;
                } else if library::bundled_snapshot(&path).is_none()
                    && library_cache
                        .as_ref()
                        .and_then(|cache| library::containing(cache, &path))
                        .is_none()
                {
                    layout.admit_loose(&source.package)?;
                }
                if let Some(previous) = layout.definitions.get(&path) {
                    if previous.document.digest() != source.document.digest() {
                        return Err(format!("{} changed during release review.", path.display()));
                    }
                    continue;
                }
                for child in source.document.definition().children() {
                    if let Some(package) = &child.package_entry {
                        let directory = path.parent().ok_or("Source has no directory.")?;
                        let declared = directory.join(package).canonicalize().map_err(|error| {
                            format!("{}: {error}", directory.join(package).display())
                        })?;
                        pending.insert(declared);
                    }
                }
                layout.definitions.insert(path, source);
                if layout.definitions.len() > resolution::MAX_DEFINITIONS {
                    return Err("The release exceeds the source definition limit.".into());
                }
            }
            layout.assets.extend(root.assets);
        }
        Ok(layout)
    }

    fn discover_owner(
        &mut self,
        directory: &Path,
        pending: &mut BTreeSet<PathBuf>,
    ) -> Result<(), String> {
        if !self.projects.contains_key(directory) {
            self.register(Project::open(directory.join(project::MANIFEST))?, pending)?;
        }
        Ok(())
    }

    fn register(
        &mut self,
        project: Project,
        pending: &mut BTreeSet<PathBuf>,
    ) -> Result<(), String> {
        let directory = owner(&project)?.to_path_buf();
        if !directory
            .join(".phoxal-save-journal")
            .symlink_metadata()
            .is_err_and(|error| error.kind() == ErrorKind::NotFound)
        {
            return Err(format!(
                "Finish saving {} before creating a release.",
                project.name
            ));
        }
        self.admit_directory(&directory)?;
        pending.extend(project.definitions.iter().cloned());
        self.projects.insert(directory, project);
        Ok(())
    }

    fn admit_loose(&mut self, directory: &Path) -> Result<(), String> {
        self.admit_directory(directory)?;
        self.loose_packages.insert(directory.to_path_buf());
        Ok(())
    }

    fn admit_directory(&mut self, directory: &Path) -> Result<(), String> {
        if !directory.starts_with(&self.base) {
            self.base = self
                .base
                .ancestors()
                .find(|ancestor| directory.starts_with(ancestor))
                .ok_or("Linked source directories must share a volume.")?
                .to_path_buf();
        }
        Ok(())
    }

    pub(super) fn project_of(&self, path: &Path) -> Option<&Path> {
        self.projects
            .keys()
            .filter(|directory| path.starts_with(directory))
            .max_by_key(|directory| directory.components().count())
            .map(PathBuf::as_path)
    }

    pub(super) fn loose_root(&self, path: &Path) -> Option<&Path> {
        self.loose_packages
            .iter()
            .filter(|directory| path.starts_with(directory))
            .max_by_key(|directory| directory.components().count())
            .map(PathBuf::as_path)
    }

    pub(super) fn admits_external_path(&self, path: &Path) -> bool {
        self.definitions.contains_key(path)
            || self
                .projects
                .values()
                .any(|project| project.manifest == path || project.manifest.parent() == Some(path))
    }
}

pub(super) fn owner(project: &Project) -> Result<&Path, String> {
    project
        .manifest
        .parent()
        .ok_or("Project has no directory.".into())
}
