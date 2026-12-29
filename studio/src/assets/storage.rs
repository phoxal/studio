//! Publish immutable GLB assets next to their owning definition.
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};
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
