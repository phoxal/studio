//! Geometry files published for an isolated Component design and its local Undo.
use std::{
    collections::BTreeMap,
    fs,
    io::ErrorKind,
    os::unix::fs::MetadataExt as _,
    path::{Component, Path, PathBuf},
};

use crate::{
    assets::publish_immutable,
    file_io::FileStamp,
    source::{Definition, SourceDocument},
};

struct Asset {
    stamp: FileStamp,
    created: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Directory {
    device: u64,
    inode: u64,
}

impl Directory {
    fn current(path: &Path) -> Option<Self> {
        let entry = path.symlink_metadata().ok()?;
        if !entry.is_dir() || path.canonicalize().ok().as_deref() != Some(path) {
            return None;
        }
        Some(Self {
            device: entry.dev(),
            inode: entry.ino(),
        })
    }
}

#[derive(Default)]
pub(crate) struct Staged {
    files: BTreeMap<PathBuf, Asset>,
    directories: Vec<(PathBuf, Directory)>,
}

impl Staged {
    pub(crate) fn publish(
        &mut self,
        owner: &Path,
        package: &Path,
        path: &Path,
        bytes: &[u8],
    ) -> Result<FileStamp, String> {
        let owner_directory = owner.parent().ok_or("The Component has no directory.")?;
        let directory = owner_directory.join("assets");
        if path.parent() != Some(directory.as_path()) || path.file_name().is_none() {
            return Err("Design geometry must use its own Component's assets directory.".into());
        }
        self.ensure_directories(package, &directory)?;
        if let Some(asset) = self.files.get(path)
            && FileStamp::read(path).as_ref() != Some(&asset.stamp)
        {
            return Err(changed(path));
        }
        let published = publish_immutable(path, bytes)?;
        let created = published.is_some();
        let stamp = match published {
            Some(file) => FileStamp::from_file(&file),
            None => FileStamp::read(path),
        }
        .ok_or_else(|| changed(path))?;
        if FileStamp::read(path).as_ref() != Some(&stamp) {
            return Err(changed(path));
        }
        self.files.entry(path.to_owned()).or_insert_with(|| Asset {
            stamp: stamp.clone(),
            created,
        });
        Ok(stamp)
    }

    fn ensure_directories(&mut self, package: &Path, directory: &Path) -> Result<(), String> {
        let relative = directory
            .strip_prefix(package)
            .map_err(|_| "The geometry destination is outside the owning package.")?;
        if Directory::current(package).is_none() {
            return Err("The owning package directory changed.".into());
        }
        let mut path = package.to_owned();
        for part in relative.components() {
            let Component::Normal(part) = part else {
                return Err("Use an ordinary package-relative geometry destination.".into());
            };
            path.push(part);
            let created = match fs::create_dir(&path) {
                Ok(()) => true,
                Err(error) if error.kind() == ErrorKind::AlreadyExists => false,
                Err(error) => return Err(format!("Cannot create {}: {error}", path.display())),
            };
            let stamp = Directory::current(&path).ok_or_else(|| changed(&path))?;
            if let Some((_, before)) = self
                .directories
                .iter()
                .find(|(existing, _)| *existing == path)
            {
                if *before != stamp {
                    return Err(changed(&path));
                }
            } else if created {
                self.directories.push((path.clone(), stamp));
            }
        }
        Ok(())
    }

    pub(crate) fn require_finished(
        &self,
        document: &SourceDocument,
        owner: &Path,
    ) -> Result<(), String> {
        for (path, asset) in &self.files {
            if is_referenced(document, owner, path)
                && FileStamp::read(path).as_ref() != Some(&asset.stamp)
            {
                return Err(changed(path));
            }
        }
        Ok(())
    }

    pub(crate) fn finish(&mut self, document: &SourceDocument, owner: &Path) {
        // The parent history retains only the completed definition. Draft Undo files can go.
        self.files
            .retain(|path, _| !is_referenced(document, owner, path));
        self.clean();
    }

    fn clean(&mut self) {
        for (path, asset) in std::mem::take(&mut self.files) {
            if asset.created && FileStamp::read(&path).as_ref() == Some(&asset.stamp) {
                let _ = fs::remove_file(path);
            }
        }
        for (path, stamp) in self.directories.drain(..).rev() {
            if Directory::current(&path) == Some(stamp) {
                let _ = fs::remove_dir(path);
            }
        }
    }
}

impl Drop for Staged {
    fn drop(&mut self) {
        self.clean();
    }
}

fn is_referenced(document: &SourceDocument, owner: &Path, path: &Path) -> bool {
    let Some(relative) = owner
        .parent()
        .and_then(|directory| path.strip_prefix(directory).ok())
    else {
        return false;
    };
    matches!(document.definition(), Definition::Assembly(assembly) if assembly.solids.iter().any(|solid| {
        solid.geometry.external_asset().is_some_and(|asset| Path::new(asset) == relative)
    }))
}

fn changed(path: &Path) -> String {
    format!(
        "Geometry file or directory changed at {}. Review the Component geometry before continuing.",
        path.display()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancel_removes_only_unchanged_files_and_empty_folders_created_by_the_design() {
        let temp = tempfile::tempdir().unwrap();
        let package = temp.path().canonicalize().unwrap();
        let owner = package.join("components/part/component.xml");
        let directory = owner.parent().unwrap().join("assets");
        let abandoned = directory.join("abandoned.glb");
        let modified = directory.join("modified.glb");
        let replaced = directory.join("replaced.glb");
        let unrelated = directory.join("other.glb");
        let mut staged = Staged::default();
        for path in [&abandoned, &modified, &replaced] {
            staged.publish(&owner, &package, path, b"staged").unwrap();
        }
        fs::write(&modified, b"modified externally").unwrap();
        fs::rename(&replaced, directory.join("retained externally.glb")).unwrap();
        fs::write(&replaced, b"staged").unwrap();
        fs::write(&unrelated, b"already present").unwrap();
        staged
            .publish(&owner, &package, &unrelated, b"already present")
            .unwrap();
        drop(staged);

        assert!(!abandoned.exists());
        assert_eq!(fs::read(&modified).unwrap(), b"modified externally");
        assert_eq!(fs::read(&replaced).unwrap(), b"staged");
        assert_eq!(fs::read(&unrelated).unwrap(), b"already present");
        assert!(directory.is_dir());

        let another = package.join("components/other/component.xml");
        let another_folder = another.parent().unwrap();
        let mut staged = Staged::default();
        staged
            .publish(
                &another,
                &package,
                &another_folder.join("assets/pending.glb"),
                b"part",
            )
            .unwrap();
        drop(staged);
        assert!(!another_folder.exists());
        assert!(directory.is_dir());
    }

    #[test]
    fn finish_retains_only_current_geometry_and_rejects_an_externally_changed_input() {
        let temp = tempfile::tempdir().unwrap();
        let package = temp.path().canonicalize().unwrap();
        let owner = package.join("components/part/component.xml");
        let directory = owner.parent().unwrap().join("assets");
        let keep = directory.join("housing.glb");
        let obsolete = directory.join("old.glb");
        let document = SourceDocument::parse(
            r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae" name="Part">
              <solid id="housing" geometry="glb" asset="assets/housing.glb" scale="1" collider="convex"/>
              <primary body="housing"/>
            </component>"#,
        ).unwrap();
        assert!(document.issues().is_empty());
        let mut staged = Staged::default();
        staged.publish(&owner, &package, &keep, b"housing").unwrap();
        staged
            .publish(&owner, &package, &obsolete, b"undo geometry")
            .unwrap();
        staged.require_finished(&document, &owner).unwrap();
        staged.finish(&document, &owner);
        drop(staged);
        assert!(!obsolete.exists());
        assert_eq!(fs::read(&keep).unwrap(), b"housing");

        let mut staged = Staged::default();
        staged.publish(&owner, &package, &keep, b"housing").unwrap();
        fs::write(&keep, b"external edit").unwrap();
        assert!(
            staged
                .require_finished(&document, &owner)
                .unwrap_err()
                .contains("housing.glb")
        );
        drop(staged);
        assert_eq!(fs::read(&keep).unwrap(), b"external edit");
    }
}
