//! Prepare Cargo packages in the build cache while retaining their authored Rust paths.
use super::{Path, PathBuf, build};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, fs, io::Write as _};
use toml_edit::{Item, TableLike, value};

pub(super) struct Packages<'a> {
    manifests: BTreeMap<PathBuf, toml_edit::DocumentMut>,
    visited: BTreeMap<PathBuf, Option<PathBuf>>,
    remaining: usize,
    editor: Option<PathBuf>,
    bindings: &'a super::build::ProgramBindings<'a>,
    library: crate::library_cargo::Packages,
}

impl<'a> Packages<'a> {
    pub(super) fn new(
        manifests: BTreeMap<PathBuf, toml_edit::DocumentMut>,
        bindings: &'a super::build::ProgramBindings<'a>,
    ) -> Self {
        Self {
            manifests,
            visited: BTreeMap::new(),
            remaining: 0,
            editor: None,
            bindings,
            library: Default::default(),
        }
    }

    pub(super) fn for_editor(&mut self, manifest: &Path) {
        self.editor = Some(manifest.to_owned());
    }

    pub(super) fn relocate(&mut self, path: &Path) -> Result<PathBuf, String> {
        self.remaining = 512;
        package(path, self)
    }
}

fn package(path: &Path, packages: &mut Packages<'_>) -> Result<PathBuf, String> {
    let path = path
        .canonicalize()
        .map_err(|error| format!("{}: {error}", path.display()))?;
    if let Some(result) = packages.visited.get(&path) {
        // Cargo still owns cycle diagnostics.
        return Ok(result.clone().unwrap_or(path));
    }
    if packages.remaining == 0 {
        return Err("Program exceeds 512 local Cargo packages".into());
    }
    packages.remaining -= 1;
    packages.visited.insert(path.clone(), None);
    let directory = path.parent().ok_or("Missing Cargo package directory")?;
    let mut manifest = match packages.manifests.remove(&path) {
        Some(manifest) => manifest,
        None => build::read_manifest(&path)?,
    };
    if build::workspace::declared(&manifest)
        && matches!(
            packages.bindings.sources.get(&path),
            Some(build::BindingSource::Driver(_))
        )
    {
        // A standalone Driver can also depend on the workspace's original shared API.
        packages.visited.insert(path.clone(), Some(path.clone()));
        return Ok(path);
    }
    let mut relocate = false;
    for name in ["dependencies", "build-dependencies", "dev-dependencies"] {
        if let Some(table) = manifest.get_mut(name).and_then(Item::as_table_like_mut) {
            relocate |= dependencies(table, &path, directory, packages)?;
        }
    }
    if let Some(targets) = manifest.get_mut("target").and_then(Item::as_table_like_mut) {
        for (_, target) in targets.iter_mut() {
            for name in ["dependencies", "build-dependencies", "dev-dependencies"] {
                if let Some(table) = target.get_mut(name).and_then(Item::as_table_like_mut) {
                    relocate |= dependencies(table, &path, directory, packages)?;
                }
            }
        }
    }
    let bindings = packages
        .bindings
        .sources
        .get(&path)
        .map(|source| source.render())
        .transpose()?;
    let result = if relocate || bindings.is_some() {
        stage(
            &path,
            directory,
            manifest,
            bindings.as_deref(),
            packages.editor.as_ref() == Some(&path),
        )?
    } else {
        path.clone()
    };
    packages.visited.insert(path, Some(result.clone()));
    Ok(result)
}

fn dependencies(
    table: &mut dyn TableLike,
    manifest: &Path,
    directory: &Path,
    packages: &mut Packages<'_>,
) -> Result<bool, String> {
    let mut relocate = false;
    for (name, item) in table.iter_mut() {
        if crate::library_cargo::requested(item) {
            let pinned = packages.library.resolve(manifest, name.get(), item)?;
            let prepared = package(&pinned, packages)?;
            let source = prepared
                .parent()
                .ok_or("Missing Library Cargo package directory")?;
            let dependency = item
                .as_table_like_mut()
                .ok_or("Expected a Library dependency table")?;
            dependency.remove("git");
            dependency.remove("rev");
            dependency.insert(
                "path",
                value(
                    source
                        .to_str()
                        .ok_or("Library Cargo dependency path must be UTF-8")?,
                ),
            );
            relocate = true;
            continue;
        }
        let Some(path) = item.get("path").and_then(Item::as_str) else {
            continue;
        };
        let source = directory.join(path);
        let manifest = source.join("Cargo.toml");
        let actual = if manifest.is_file()
            && !build::is_sdk_package(build::dependency_package(name.get(), item))
        {
            let prepared = package(&manifest, packages)?;
            relocate |= prepared != manifest.canonicalize().map_err(|error| error.to_string())?;
            prepared
                .parent()
                .ok_or("Missing dependency directory")?
                .to_path_buf()
        } else {
            source
        };
        item["path"] = value(
            actual
                .to_str()
                .ok_or("Cargo dependency path must be UTF-8")?,
        );
    }
    Ok(relocate)
}

fn stage(
    path: &Path,
    directory: &Path,
    mut manifest: toml_edit::DocumentMut,
    bindings: Option<&str>,
    editor: bool,
) -> Result<PathBuf, String> {
    let library = manifest
        .get("lib")
        .and_then(|lib| lib.get("path"))
        .and_then(Item::as_str)
        .unwrap_or("src/lib.rs");
    let library = directory.join(library);
    // Keep the editor's crate root inside its project while saving through to the authored directory.
    let entry = library.strip_prefix(directory).ok().filter(|relative| {
        editor
            && cfg!(unix)
            && relative
                .components()
                .all(|component| matches!(component, std::path::Component::Normal(_)))
    });
    let staged_library = entry.map_or_else(
        || library.clone(),
        |relative| Path::new("source").join(relative),
    );
    manifest["lib"]["path"] = value(
        staged_library
            .to_str()
            .ok_or("Rust source path must be UTF-8")?,
    );
    manifest["package"]["metadata"]["phoxal-program-source"] =
        value(directory.to_str().ok_or("Source directory must be UTF-8")?);
    let build = manifest["package"].get("build");
    if build.and_then(Item::as_bool) != Some(false) {
        let script = directory.join(build.and_then(Item::as_str).unwrap_or("build.rs"));
        if script.is_file() || build.is_some_and(Item::is_str) {
            manifest["package"]["build"] = value(
                script
                    .to_str()
                    .ok_or("Cargo build script path must be UTF-8")?,
            );
        }
    }
    let manifest = manifest.to_string();
    let mut key = Sha256::new().chain_update(path.as_os_str().as_encoded_bytes());
    let kind = if editor {
        // Refresh this same IDE project when its System or any part of its world changes.
        "editor"
    } else {
        key = key
            .chain_update(manifest.as_bytes())
            .chain_update([0])
            .chain_update(bindings.unwrap_or_default().as_bytes());
        "program"
    };
    let stage = crate::bindings::artifact_directory()?
        .join("packages")
        .join(format!("{kind}-{:x}", key.finalize()));
    fs::create_dir_all(&stage).map_err(|error| error.to_string())?;
    #[cfg(unix)]
    if entry.is_some() {
        let source = stage.join("source");
        match fs::read_link(&source) {
            Ok(link) if link == directory => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                std::os::unix::fs::symlink(directory, &source)
                    .map_err(|error| error.to_string())?;
            }
            _ => {
                return Err(format!(
                    "Unexpected editor source link {}",
                    source.display()
                ));
            }
        }
    }
    if let Some(bindings) = bindings {
        let directory = stage.join("target/phoxal");
        fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
        write_if_changed(&directory.join("bindings.rs"), bindings)?;
    }
    if editor {
        // A Cargo clean in the editor keeps the inputs provided by Phoxal.
        let config = stage.join(".cargo");
        fs::create_dir_all(&config).map_err(|error| error.to_string())?;
        write_if_changed(
            &config.join("config.toml"),
            "[build]\ntarget-dir = \"target/cargo\"\n",
        )?;
    }
    let target = stage.join("Cargo.toml");
    write_if_changed(&target, &manifest)?;
    target.canonicalize().map_err(|error| error.to_string())
}

fn write_if_changed(path: &Path, text: &str) -> Result<(), String> {
    if fs::read(path).ok().as_deref() != Some(text.as_bytes()) {
        let directory = path.parent().ok_or("Prepared file has no directory")?;
        let mut staged =
            tempfile::NamedTempFile::new_in(directory).map_err(|error| error.to_string())?;
        staged
            .write_all(text.as_bytes())
            .map_err(|error| error.to_string())?;
        staged.persist(path).map_err(|error| error.to_string())?;
    }
    Ok(())
}

/// Recheck the content-addressed inputs emitted by `stage` without packaging them.
pub(super) fn release_input<'a>(
    path: &Path,
    frozen: impl Fn(&Path) -> Option<&'a [u8]>,
    limit: usize,
) -> Result<Option<Vec<u8>>, String> {
    let cache = crate::bindings::artifact_directory()?
        .canonicalize()
        .map_err(|error| error.to_string())?
        .join("packages");
    let Ok(relative) = path.strip_prefix(&cache) else {
        return Ok(None);
    };
    let mut parts = relative.components();
    let Some(std::path::Component::Normal(stage)) = parts.next() else {
        return Ok(None);
    };
    let Some(stage_name) = stage.to_str().filter(|name| name.starts_with("program-")) else {
        return Ok(None);
    };
    let rel = parts.as_path();
    let binding_path = Path::new("target/phoxal/bindings.rs");
    if rel != Path::new("Cargo.toml") && rel != binding_path {
        return Ok(None);
    }
    let directory = cache.join(stage);
    let read = |relative: &Path, maximum| {
        let file = directory.join(relative);
        if file.canonicalize().ok().as_deref() != Some(&file) {
            return Err(format!(
                "Generated input {} changed location.",
                file.display()
            ));
        }
        crate::file_io::read(&file, maximum).map_err(|error| format!("{}: {error}", file.display()))
    };
    let manifest = read(Path::new("Cargo.toml"), phoxal_tooling::format::MAX_BYTES)?;
    let text = std::str::from_utf8(&manifest).map_err(|error| error.to_string())?;
    let edited: toml_edit::DocumentMut = text
        .parse()
        .map_err(|error: toml_edit::TomlError| error.to_string())?;
    let original = edited
        .get("package")
        .and_then(|part| part.get("metadata"))
        .and_then(|part| part.get("phoxal-program-source"))
        .and_then(Item::as_str)
        .map(|source| Path::new(source).join("Cargo.toml"));
    let Some(original) = original.filter(|path| frozen(path).is_some()) else {
        return Ok(None);
    };
    let bindings = match directory.join(binding_path).symlink_metadata() {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(error) => return Err(error.to_string()),
        Ok(_) => read(binding_path, crate::imported::MAX_SOURCE_BYTES)?,
    };
    let digest = Sha256::new()
        .chain_update(original.as_os_str().as_encoded_bytes())
        .chain_update(&manifest)
        .chain_update([0])
        .chain_update(&bindings)
        .finalize();
    if stage_name != format!("program-{digest:x}") {
        return Err(
            "Studio's generated Cargo inputs changed. Build the saved source again.".into(),
        );
    }
    let bytes = if rel == binding_path {
        bindings
    } else {
        manifest
    };
    if bytes.len() > limit {
        return Err("Generated Cargo inputs exceed the release source budget.".into());
    }
    Ok(Some(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::SourceDocument;

    #[test]
    fn library_git_dependency_uses_the_project_snapshot_offline() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path().canonicalize().unwrap();
        let release = phoxal_tooling::library::Release::new("v1.0.0", &"ab".repeat(20)).unwrap();
        let library = release
            .directory(&root.join(phoxal_tooling::library::BUNDLED_CACHE))
            .join("source/api");
        fs::create_dir_all(&library).unwrap();
        fs::write(
            library.join("Cargo.toml"),
            "[package]\nname = 'shared-api'\nversion = '0.1.0'\n",
        )
        .unwrap();
        fs::write(
            root.join("scene.xml"),
            r#"<scene schema="1" uid="uid://lpev5dagkvkz3jubb3f6cpbkge"/>"#,
        )
        .unwrap();
        fs::write(
            root.join("project.xml"),
            format!(
                r#"<project schema="1" uid="uid://i5duor2hi5duor2hi5duor2hi4" name="Library test" entry="scene.xml">
  <definition path="scene.xml"/>
  <library release="{}" commit="{}"/>
</project>"#,
                release.tag(),
                release.commit()
            ),
        )
        .unwrap();
        let manifest = root.join("Cargo.toml");
        let authored = format!(
            "[package]\nname = 'consumer'\nversion = '0.0.0'\n[dependencies]\napi = {{ package = 'shared-api', git = '{}', default-features = false }}\n",
            crate::library_cargo::REPOSITORY
        );
        fs::write(&manifest, &authored).unwrap();
        let bindings = build::ProgramBindings::for_source(&manifest);
        let relocated = Packages::new(BTreeMap::new(), &bindings)
            .relocate(&manifest)
            .unwrap();
        let staged = build::read_manifest(&relocated).unwrap();
        let dependency = &staged["dependencies"]["api"];
        assert_eq!(dependency["path"].as_str(), library.to_str());
        assert_eq!(dependency["package"].as_str(), Some("shared-api"));
        assert_eq!(dependency["default-features"].as_bool(), Some(false));
        assert!(dependency.get("git").is_none());
        assert!(dependency.get("rev").is_none());
        assert_eq!(fs::read_to_string(&manifest).unwrap(), authored);

        fs::write(
            &manifest,
            authored.replace(
                "default-features",
                &format!("rev = '{}', default-features", "cd".repeat(20)),
            ),
        )
        .unwrap();
        let error = Packages::new(BTreeMap::new(), &bindings)
            .relocate(&manifest)
            .unwrap_err();
        assert!(error.contains(release.commit()), "{error}");
    }

    #[test]
    fn standalone_dependency_uses_original_workspace_api() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path().canonicalize().unwrap();
        let workspace = root.join("driver/Cargo.toml");
        let standalone = root.join("standalone/Cargo.toml");
        for path in [&workspace, &standalone] {
            fs::create_dir(path.parent().unwrap()).unwrap();
        }
        fs::write(
            &workspace,
            "[package]\nname = \"shared-driver-api\"\nversion = \"0.0.0\"\n[workspace]\n",
        )
        .unwrap();
        fs::write(
            &standalone,
            "[package]\nname = \"consumer\"\nversion = \"0.0.0\"\n[dependencies]\nshared-driver-api = { path = \"../driver\" }\n",
        )
        .unwrap();
        let source = SourceDocument::parse(
            &std::fs::read_to_string(crate::test_data::path(
                "examples/getting-started/light-strip/emitter/component.xml",
            ))
            .unwrap(),
        )
        .unwrap();
        let mut bindings = build::ProgramBindings::for_source(&standalone);
        bindings
            .sources
            .insert(workspace, build::BindingSource::Driver(&source));
        let relocated = Packages::new(BTreeMap::new(), &bindings)
            .relocate(&standalone)
            .unwrap();
        assert_eq!(relocated, standalone);
    }
}
