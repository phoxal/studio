//! Preserve unsaved Rust and Cargo drafts from recovery journals until the owner saves them.
use super::*;

pub const MAX_SOURCE_BYTES: usize = 1024 * 1024;

/// Manifest shared by the standalone Behavior and System Controller starters.
pub fn starter_rust_manifest(name: &str) -> String {
    format!(
        "[package]\nname = {name:?}\nversion = \"0.0.0\"\nedition = \"2024\"\npublish = false\n\n[workspace]\n\n[dependencies]\nphoxal = {{ version = \"={}\", default-features = false }}\n",
        phoxal::VERSION
    )
}

#[derive(Clone, Debug)]
pub struct RecoveredSource {
    pub owner: PathBuf,
    pub baseline: String,
    pub text: String,
}

impl RecoveredSource {
    pub fn dirty(&self) -> bool {
        self.text != self.baseline
    }
}

/// A definition owns one Rust package. Controller entry names identify Rust types.
pub fn rust_manifest(owner: &Path, doc: &SourceDocument) -> Option<PathBuf> {
    let relative = match doc.definition() {
        Definition::Behavior { .. } => "Cargo.toml",
        Definition::Scenario(setup) => &setup.program.as_ref()?.manifest,
        Definition::Assembly(assembly) if doc.kind() == Kind::Component => {
            &assembly.integration.driver.as_ref()?.manifest
        }
        Definition::Assembly(assembly)
            if matches!(
                assembly.integration.controller,
                Some(Controller::Program(_))
            ) =>
        {
            "controller/Cargo.toml"
        }
        _ => return None,
    };
    let relative = Path::new(relative);
    if relative.file_name()? != "Cargo.toml"
        || relative
            .components()
            .any(|part| !matches!(part, std::path::Component::Normal(_)))
    {
        return None;
    }
    Some(owner.parent()?.join(relative))
}

/// The explicit Cargo library target may live outside src (for example, lib.rs).
pub fn rust_library_file(manifest: &Path) -> PathBuf {
    let relative = resolution::read_text(manifest, MAX_SOURCE_BYTES)
        .ok()
        .and_then(|text| text.parse::<toml_edit::DocumentMut>().ok())
        .and_then(|doc| Some(doc.get("lib")?.get("path")?.as_str()?.to_owned()))
        .unwrap_or_else(|| "src/lib.rs".into());
    manifest.with_file_name(relative)
}

fn source_path(root: &Path, path: &Path, driver: bool) -> bool {
    let Ok(relative) = path.strip_prefix(root) else {
        return false;
    };
    if relative.components().any(|part| !matches!(part,std::path::Component::Normal(name) if !name.to_string_lossy().starts_with('.') && name != "target")) {
        return false;
    }
    let member = if driver && relative.starts_with("hardware") {
        root.join("hardware")
    } else if driver && relative.starts_with("simulation") {
        root.join("simulation")
    } else {
        root.to_owned()
    };
    let relative = path.strip_prefix(&member).expect("matched package prefix");
    relative == Path::new("Cargo.toml")
        || relative == Path::new("build.rs")
        || relative.extension().is_some_and(|ext| ext == "rs")
            && (relative.starts_with("src")
                || path == rust_library_file(&member.join("Cargo.toml")))
}

impl DocumentSession {
    pub fn recovered_sources(&self) -> &BTreeMap<PathBuf, RecoveredSource> {
        &self.recovered_sources
    }

    pub(super) fn validate_rust_path(&self, owner: &Path, path: &Path) -> Result<(), String> {
        let document = &self
            .files
            .get(owner)
            .ok_or("The source document is no longer open.")?
            .document;
        let manifest =
            rust_manifest(owner, document).ok_or("This definition has no Rust package.")?;
        let root = manifest.parent().ok_or("Missing package folder.")?;
        if !root.starts_with(owner.parent().ok_or("Missing document folder")?)
            || !source_path(root, path, document.kind() == Kind::Component)
            || path.canonicalize().ok().as_deref() != Some(path)
            || !path.is_file()
        {
            return Err(format!(
                "Choose an ordinary source file inside this definition's Rust package: {}",
                path.display()
            ));
        }
        Ok(())
    }

    pub fn restore_rust_file(
        &mut self,
        owner: &Path,
        path: &Path,
        baseline: &str,
        text: &str,
    ) -> Result<(), String> {
        if owner != self.entry && !self.project_roots().any(|root| root == owner) {
            return Err("The recovered source has no editable document owner.".into());
        }
        self.writable(owner)?;
        self.validate_rust_path(owner, path)?;
        if baseline.len().max(text.len()) > MAX_SOURCE_BYTES {
            return Err("Recovered source exceeds 1 MiB.".into());
        }
        let saved = resolution::read_text(path, MAX_SOURCE_BYTES)?;
        if saved == text {
            return Ok(());
        }
        if saved != baseline {
            return Err(format!(
                "{} changed on disk. Copy the recovered draft before discarding it or restoring the original file.",
                path.display()
            ));
        }
        self.recovered_sources.insert(
            path.into(),
            RecoveredSource {
                owner: owner.to_owned(),
                baseline: baseline.into(),
                text: text.into(),
            },
        );
        Ok(())
    }
}
