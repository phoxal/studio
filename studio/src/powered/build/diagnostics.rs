//! Identify compiler diagnostics from the authored packages registered in this Host build.

use super::{DriverInstance, Path, PathBuf, Plan, ResolvedRoot};
use crate::source::{ProgramCode, Reference};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AuthoredCode {
    pub(crate) source: PathBuf,
    pub(crate) manifest: PathBuf,
    pub(crate) editable: bool,
    pub(crate) label: String,
}

#[derive(Clone, Debug)]
pub(crate) enum DiagnosticOrigin {
    Authored(AuthoredCode),
    Generated,
    Unattributed,
}

pub(super) struct Sources {
    application: PathBuf,
    packages: BTreeMap<PathBuf, Option<AuthoredCode>>,
    staged: Vec<PathBuf>,
}

impl Sources {
    pub(super) fn new(
        application: &Path,
        compiled_manifests: &[(PathBuf, PathBuf)],
        root: &ResolvedRoot,
        plan: &Plan,
        drivers: &[DriverInstance],
    ) -> Self {
        let mut authored = BTreeMap::new();
        for driver in drivers {
            let Some(code) = authored_package(root, plan, driver) else {
                continue;
            };
            let slot = authored
                .entry(code.manifest.clone())
                .or_insert_with(|| Some(code.clone()));
            if slot.as_ref() != Some(&code) {
                *slot = None;
            }
        }
        let application_directory = application
            .canonicalize()
            .unwrap_or_else(|_| application.to_owned());
        let package_cache = application_directory.parent();
        let mut packages = BTreeMap::new();
        let mut staged = Vec::new();
        for (compiled, original) in compiled_manifests {
            let Ok(compiled) = compiled.canonicalize() else {
                continue;
            };
            if compiled != *original
                && let Some(parent) = compiled.parent()
                && package_cache.is_some_and(|cache| parent.starts_with(cache))
            {
                staged.push(parent.to_owned());
            }
            let code = authored.get(original).cloned().flatten();
            let slot = packages.entry(compiled).or_insert_with(|| code.clone());
            if *slot != code {
                *slot = None;
            }
        }
        Self {
            application: application_directory,
            packages,
            staged,
        }
    }

    pub(super) fn identify(
        &self,
        file: &Path,
        package: Option<&serde_json::Value>,
    ) -> DiagnosticOrigin {
        let canonical = file.canonicalize().ok().filter(|path| path.is_file());
        let path = canonical.as_deref().unwrap_or(file);
        if path.starts_with(&self.application)
            || self.staged.iter().any(|staged| path.starts_with(staged))
        {
            return DiagnosticOrigin::Generated;
        }
        let Some((file, package)) = canonical.as_deref().zip(package) else {
            return DiagnosticOrigin::Unattributed;
        };
        let Some(manifest) = package["manifest_path"]
            .as_str()
            .and_then(|path| Path::new(path).canonicalize().ok())
        else {
            return DiagnosticOrigin::Unattributed;
        };
        let Some(Some(code)) = self.packages.get(&manifest) else {
            return DiagnosticOrigin::Unattributed;
        };
        if let Some(relative) = code
            .manifest
            .parent()
            .and_then(|owner| file.strip_prefix(owner).ok())
        {
            if relative.starts_with("target") || relative.starts_with(".phoxal") {
                return DiagnosticOrigin::Generated;
            }
            return DiagnosticOrigin::Authored(code.clone());
        }
        // Cargo can register a Rust target outside its manifest directory. Use that
        // exact file path to exclude unrelated dependency and macro implementation files.
        let explicit_target = package["targets"].as_array().is_some_and(|targets| {
            targets.iter().any(|target| {
                target["src_path"].as_str().is_some_and(|path| {
                    Path::new(path)
                        .canonicalize()
                        .is_ok_and(|path| path == file)
                })
            })
        });
        if explicit_target {
            DiagnosticOrigin::Authored(code.clone())
        } else {
            DiagnosticOrigin::Unattributed
        }
    }
}

/// Resolve an execution slot without touching the filesystem or recomputing a manifest.
pub(crate) fn authored_source<'a>(
    root: &'a ResolvedRoot,
    plan: &Plan,
    driver: &'a DriverInstance,
) -> Option<&'a PathBuf> {
    if let Some(program) = plan.programs.get(&driver.scope)
        && matches!(program.code, ProgramCode::Behavior(_))
    {
        return root
            .behavior_sources
            .get(&(driver.source.clone(), program.id.clone()));
    }
    Some(&driver.source)
}

fn authored_package(
    root: &ResolvedRoot,
    plan: &Plan,
    driver: &DriverInstance,
) -> Option<AuthoredCode> {
    let source = authored_source(root, plan, driver)?;
    let (manifest, editable, role) = match plan.programs.get(&driver.scope) {
        Some(program) => {
            let (manifest, _) = root.program_code(&driver.source, program).ok()?;
            match &program.code {
                ProgramCode::Behavior(reference) => (
                    manifest,
                    !matches!(reference, Reference::Library(_)),
                    "Behavior",
                ),
                ProgramCode::Controller(_) => (
                    manifest,
                    root.definitions.get(&driver.source)?.editable,
                    "Controller",
                ),
            }
        }
        None => (
            driver
                .source
                .parent()?
                .join(&driver.configuration.manifest)
                .canonicalize()
                .ok()?,
            root.definitions.get(&driver.source)?.editable,
            "Driver",
        ),
    };
    let name = &root.definitions.get(source)?.document.header().name;
    (manifest.starts_with(source.parent()?) && manifest.is_file()).then(|| AuthoredCode {
        source: source.clone(),
        manifest,
        editable: editable && !crate::documents::catalog_source(source),
        label: format!("{role} · {name}"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn generated_and_other_rust_files_do_not_claim_an_authored_package() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        let make_file = |relative| {
            let path = root.join(relative);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, "").unwrap();
            path
        };
        let manifest = make_file("authored/Cargo.toml");
        let source = make_file("authored/src/lib.rs");
        let generated = make_file("host/src/lib.rs");
        let generated_binding = make_file("staged/target/phoxal/bindings.rs");
        let unrelated = make_file("another/src/lib.rs");
        let staged_manifest = make_file("staged/Cargo.toml");
        let owner = make_file("authored/behavior.xml");
        let code = AuthoredCode {
            source: owner,
            manifest,
            editable: true,
            label: "Behavior · Review".into(),
        };
        let sources = Sources {
            application: root.join("host"),
            packages: BTreeMap::from([(staged_manifest.clone(), Some(code.clone()))]),
            staged: vec![root.join("staged")],
        };
        let package = serde_json::json!({"manifest_path": staged_manifest, "targets": [{"src_path": source}]});
        assert!(
            matches!(sources.identify(&source, Some(&package)), DiagnosticOrigin::Authored(actual) if actual == code)
        );
        for file in [generated, generated_binding] {
            assert!(matches!(
                sources.identify(&file, Some(&package)),
                DiagnosticOrigin::Generated
            ));
        }
        for (file, metadata) in [(&unrelated, Some(&package)), (&source, None)] {
            assert!(matches!(
                sources.identify(file, metadata),
                DiagnosticOrigin::Unattributed
            ));
        }
    }
}
