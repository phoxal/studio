//! Resolve definition identities in immutable tagged Library snapshots.
use crate::{
    model::identity::DefinitionUid,
    resolution::read_source,
    source::{Definition, DefinitionVersion, Kind},
};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

/// Reserved within an extracted Project for the Library files kept by a release.
pub const BUNDLED_CACHE: &str = ".phoxal-release-library";

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Release {
    tag: String,
    commit: String,
}

pub fn tag_version(tag: &str) -> Option<DefinitionVersion> {
    DefinitionVersion::parse(tag.strip_prefix('v')?).ok()
}

impl Release {
    pub fn new(tag: &str, commit: &str) -> Result<Self, String> {
        if tag_version(tag).is_none() {
            return Err("Expected a Library tag such as v1.2.3.".into());
        }
        if commit.len() != 40
            || !commit
                .bytes()
                .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
        {
            return Err("Expected the full lowercase Library Git commit.".into());
        }
        Ok(Self {
            tag: tag.into(),
            commit: commit.into(),
        })
    }

    pub fn tag(&self) -> &str {
        &self.tag
    }
    pub fn commit(&self) -> &str {
        &self.commit
    }

    pub fn directory(&self, cache: &Path) -> PathBuf {
        cache.join(&self.tag).join(&self.commit)
    }
    pub fn cached_source(&self) -> Result<PathBuf, String> {
        snapshot(self, &cache_directory())
    }

    /// Resolve an exact release from the installed cache or from the Studio bundle.
    pub fn available_source(&self) -> Result<PathBuf, String> {
        self.cached_source().or_else(|missing| {
            application_cache()
                .and_then(|cache| snapshot(self, &cache).ok())
                .ok_or(missing)
        })
    }

    /// Resolve the exact pin in an extracted Project before consulting shared sources.
    pub fn project_source(&self, owner: &Path) -> Result<PathBuf, String> {
        let bundled = owner.join(BUNDLED_CACHE);
        let directory = self.directory(&bundled);
        match directory.symlink_metadata() {
            Ok(_) if bundled.canonicalize().ok().as_deref() == Some(bundled.as_path()) => {
                snapshot(self, &bundled)
            }
            Ok(_) => Err("The bundled Library must use ordinary Project-local directories.".into()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => self.available_source(),
            Err(error) => Err(format!("{}: {error}", directory.display())),
        }
    }
}

pub fn cache_directory() -> PathBuf {
    if let Some(path) = std::env::var_os("PHOXAL_LIBRARY_CACHE") {
        return path.into();
    }
    std::env::home_dir()
        .unwrap_or_default()
        .join(".phoxal/cache/library")
}

fn snapshot(release: &Release, cache: &Path) -> Result<PathBuf, String> {
    let cache = cache.canonicalize().ok();
    if let Some(cache) = cache {
        let root = release.directory(&cache).join("source");
        if root.is_dir() && root.canonicalize().is_ok_and(|resolved| resolved == root) {
            return Ok(root);
        }
    }
    Err(format!(
        "Library {} at {} is absent. Run phoxal-studio library fetch --tag {} --commit {}.",
        release.tag, release.commit, release.tag, release.commit
    ))
}

pub fn latest_cached() -> Result<Option<(Release, PathBuf)>, String> {
    latest_in(&cache_directory(), true)
}

/// Select the Studio bundle's offline snapshot, independently of the installed cache.
pub fn bundled_catalog() -> Result<Option<(Release, PathBuf)>, String> {
    let Some(cache) = application_cache() else {
        return Ok(None);
    };
    latest_in(&cache, false)?.map(Some).ok_or_else(|| {
        "The Studio bundle has no offline Library. Run phoxal-studio library fetch to install a release."
            .into()
    })
}

fn application_cache() -> Option<PathBuf> {
    let executable = std::env::current_exe().ok()?;
    let macos = executable.parent()?;
    let contents = macos.parent()?;
    (macos.ends_with("MacOS") && contents.ends_with("Contents"))
        .then(|| contents.join("Resources").join(BUNDLED_CACHE))
}

fn latest_in(directory: &Path, stable_only: bool) -> Result<Option<(Release, PathBuf)>, String> {
    let cache = match directory.canonicalize() {
        Ok(path) => path,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.to_string()),
    };
    let mut releases = fs::read_dir(&cache)
        .map_err(|error| error.to_string())?
        .flatten()
        .filter_map(|entry| {
            if !entry.file_type().ok()?.is_dir() {
                return None;
            }
            let tag = entry.file_name().into_string().ok()?;
            let version = tag_version(&tag)?;
            (!stable_only || version.pre.is_empty()).then_some((version, tag))
        })
        .collect::<Vec<_>>();
    releases.sort_unstable();
    for (_, tag) in releases.into_iter().rev() {
        let mut sources = fs::read_dir(cache.join(&tag))
            .map_err(|error| error.to_string())?
            .flatten()
            .filter_map(|entry| {
                let commit = entry.file_name().into_string().ok()?;
                let release = Release::new(&tag, &commit).ok()?;
                let source = snapshot(&release, &cache).ok()?;
                Some((release, source))
            });
        if let Some(source) = sources.next() {
            if sources.next().is_some() {
                return Err(format!(
                    "Library {tag} has multiple installed commits. Pass --tag {tag} and --commit with the exact commit."
                ));
            }
            return Ok(Some(source));
        }
    }
    Ok(None)
}

/// The snapshot root containing a canonical cached source path, if any.
pub fn containing(cache: &Path, path: &Path) -> Option<PathBuf> {
    let relative = path.strip_prefix(cache).ok()?;
    let mut parts = relative.iter();
    let release = Release::new(parts.next()?.to_str()?, parts.next()?.to_str()?).ok()?;
    if parts.next()? != "source" {
        return None;
    }
    Some(release.directory(cache).join("source"))
}

/// The pinned snapshot containing a path in an extracted release, if any.
pub fn bundled_snapshot(path: &Path) -> Option<PathBuf> {
    let cache = path
        .ancestors()
        .find(|path| path.file_name().is_some_and(|name| name == BUNDLED_CACHE))?;
    containing(cache, path)
}

#[derive(Debug)]
pub struct Entry {
    pub path: PathBuf,
    pub kind: Kind,
    pub name: String,
    pub category: String,
    pub tags: Vec<String>,
}

pub struct Index(BTreeMap<DefinitionUid, (DefinitionVersion, Entry)>);

impl Index {
    pub(crate) fn open(release: &Release) -> Result<Self, String> {
        let root = release.available_source()?;
        Self::scan(&root)
    }

    pub fn scan(root: &Path) -> Result<Self, String> {
        let mut entries = BTreeMap::new();
        let mut pending = vec![root.to_path_buf()];
        let mut count = 0;
        while let Some(directory) = pending.pop() {
            for entry in fs::read_dir(directory).map_err(|error| error.to_string())? {
                let entry = entry.map_err(|error| error.to_string())?;
                count += 1;
                if count > 32_768 {
                    return Err("Library snapshot exceeds its entry limit.".into());
                }
                let kind = entry.file_type().map_err(|error| error.to_string())?;
                if kind.is_symlink() {
                    return Err("Library snapshots may not contain symbolic links.".into());
                }
                let path = entry.path();
                if kind.is_dir() {
                    pending.push(path);
                } else if kind.is_file()
                    && path
                        .file_name()
                        .and_then(|name| name.to_str())
                        .is_some_and(|name| {
                            Kind::ALL
                                .iter()
                                .filter(|kind| **kind != Kind::Scenario)
                                .any(|kind| {
                                    name == kind.entry()
                                        || name
                                            .strip_suffix(kind.entry())
                                            .is_some_and(|prefix| prefix.ends_with('.'))
                                })
                        })
                {
                    let document = read_source(&path)?;
                    if document.kind() == Kind::Scenario {
                        continue;
                    }
                    if let Some(uid) = &document.header().uid
                        && let Some(version) = document
                            .syntax()
                            .root()
                            .attribute("version")
                            .and_then(|attribute| DefinitionVersion::parse(attribute.value()).ok())
                    {
                        let (category, tags) = match document.definition() {
                            Definition::Assembly(assembly) => {
                                (assembly.category.clone(), assembly.tags.clone())
                            }
                            _ => (String::new(), Vec::new()),
                        };
                        let existing = entries.insert(
                            uid.clone(),
                            (
                                version,
                                Entry {
                                    path,
                                    kind: document.kind(),
                                    name: document.header().name.clone(),
                                    category,
                                    tags,
                                },
                            ),
                        );
                        if existing.is_some() {
                            return Err(format!(
                                "Library snapshot contains multiple definitions for {uid}."
                            ));
                        }
                    }
                }
            }
        }
        Ok(Self(entries))
    }

    pub fn entries(&self) -> impl Iterator<Item = (&DefinitionUid, &DefinitionVersion, &Entry)> {
        self.0
            .iter()
            .map(|(uid, (version, entry))| (uid, version, entry))
    }

    pub fn by_uid(&self, uid: &DefinitionUid) -> Result<(&DefinitionVersion, &Entry), String> {
        self.0
            .get(uid)
            .map(|(version, entry)| (version, entry))
            .ok_or_else(|| format!("Library snapshot has no definition {uid}."))
    }

    pub fn definition(
        &self,
        uid: &DefinitionUid,
        version: &DefinitionVersion,
    ) -> Result<&Entry, String> {
        let (published, entry) = self.by_uid(uid)?;
        if published != version {
            return Err(format!(
                "Library snapshot has no definition {uid} version {version}."
            ));
        }
        Ok(entry)
    }
}
