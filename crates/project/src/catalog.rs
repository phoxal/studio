//! Select an installed Library snapshot or the catalog bundled with Studio.
use phoxal_tooling::library::{self, Release};
use std::path::{Path, PathBuf};

pub struct LibraryCatalog {
    pub source: PathBuf,
    pub release: Option<Release>,
}

pub fn library_catalog() -> Result<LibraryCatalog, String> {
    if let Some((release, source)) = library::latest_cached()? {
        return Ok(LibraryCatalog {
            source,
            release: Some(release),
        });
    }
    builtin_library_catalog()
}

pub fn builtin_library_catalog() -> Result<LibraryCatalog, String> {
    if let Some((release, source)) = library::bundled_catalog()? {
        return Ok(LibraryCatalog {
            source,
            release: Some(release),
        });
    }
    Err("This Studio executable has no bundled Library. Run phoxal-studio library fetch to install a release.".into())
}

pub fn library_directory() -> Option<PathBuf> {
    library_catalog()
        .map(|catalog| catalog.source)
        .ok()
        .or_else(builtin_library_directory)
}

pub fn builtin_library_directory() -> Option<PathBuf> {
    builtin_library_catalog().ok().map(|catalog| catalog.source)
}

pub fn catalog_source(path: &Path) -> bool {
    use phoxal_tooling::library::{bundled_snapshot, cache_directory, containing};
    let cached = cache_directory()
        .canonicalize()
        .ok()
        .and_then(|cache| containing(&cache, path))
        .is_some();
    cached || bundled_snapshot(path).is_some()
}

#[cfg(test)]
mod tests {
    use super::catalog_source;
    use phoxal_tooling::library::{BUNDLED_CACHE, Release};

    #[test]
    fn bundled_catalog_owns_its_sources_and_keeps_the_project_editable() {
        let project = tempfile::tempdir().unwrap();
        let root = project.path().canonicalize().unwrap();
        let release = Release::new("v1.0.0", &"01".repeat(20)).unwrap();
        let snapshot = release.directory(&root.join(BUNDLED_CACHE)).join("source");
        let component = snapshot.join("components/egg/component.xml");
        std::fs::create_dir_all(component.parent().unwrap()).unwrap();
        std::fs::write(&component, "<component schema=\"1\"/>").unwrap();
        assert!(catalog_source(&component));
        assert!(!catalog_source(&root.join("project.xml")));
    }
}
