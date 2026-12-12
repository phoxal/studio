//! Rust and Cargo buffers use the same save journal as the owning definition.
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
pub struct RustBuffer {
    pub owner: PathBuf,
    pub baseline: String,
    pub text: String,
}

impl RustBuffer {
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
    pub fn rust_buffers(&self) -> &BTreeMap<PathBuf, RustBuffer> {
        &self.rust_buffers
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

    pub fn open_rust_file(&mut self, path: &Path) -> Result<(), String> {
        self.validate_rust_path(&self.entry, path)?;
        if !self.rust_buffers.contains_key(path) {
            let text = resolution::read_text(path, MAX_SOURCE_BYTES)?;
            self.rust_buffers.insert(
                path.into(),
                RustBuffer {
                    owner: self.entry.clone(),
                    baseline: text.clone(),
                    text,
                },
            );
        }
        Ok(())
    }

    pub fn validate_new_rust_file(&self, path: &Path) -> Result<(), String> {
        self.writable(&self.entry)?;
        let manifest = rust_manifest(&self.entry, self.root())
            .ok_or("This definition has no Rust package.")?;
        let root = manifest.parent().ok_or("Missing Rust package directory.")?;
        let parent = path.parent().ok_or("Choose a source folder.")?;
        if !root.starts_with(self.entry.parent().ok_or("Missing owning document")?)
            || !source_path(root, path, self.root().kind() == Kind::Component)
            || path.extension().is_none_or(|ext| ext != "rs")
            || parent.canonicalize().ok().as_deref() != Some(parent)
            || path.symlink_metadata().is_ok()
        {
            return Err(
                "Choose a new .rs file in an existing source directory inside this package.".into(),
            );
        }
        Ok(())
    }

    pub fn create_rust_file(&mut self, path: &Path) -> Result<(), String> {
        self.validate_new_rust_file(path)?;
        save::transaction(
            self.journal_owner(),
            &[save::FileChange {
                path: path.into(),
                before: None,
                after: Vec::new(),
            }],
        )?;
        self.open_rust_file(path)
    }

    pub fn edit_rust_file(&mut self, path: &Path, text: String) -> Result<(), String> {
        self.writable(&self.entry)?;
        self.validate_rust_path(&self.entry, path)?;
        if text.len() > MAX_SOURCE_BYTES {
            return Err("Source exceeds the 1 MiB editor limit.".into());
        }
        self.rust_buffers
            .get_mut(path)
            .ok_or("Open the source file first.")?
            .text = text;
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
        self.rust_buffers.insert(
            path.into(),
            RustBuffer {
                owner: owner.to_owned(),
                baseline: baseline.into(),
                text: text.into(),
            },
        );
        Ok(())
    }

    pub fn reload_rust_file(&mut self, path: &Path) -> Result<(), String> {
        self.validate_rust_path(&self.entry, path)?;
        let text = resolution::read_text(path, MAX_SOURCE_BYTES)?;
        self.rust_buffers.insert(
            path.into(),
            RustBuffer {
                owner: self.entry.clone(),
                baseline: text.clone(),
                text,
            },
        );
        Ok(())
    }

    pub fn close_rust_file(&mut self, path: &Path) {
        if self
            .rust_buffers
            .get(path)
            .is_some_and(|file| !file.dirty())
        {
            self.rust_buffers.remove(path);
        }
    }
}
