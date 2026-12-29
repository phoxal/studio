//! Open editable compiler spans in the original package, never in the build cache.
use super::*;
use crate::powered::{BuildFailure, CompilerDiagnostic, build::DiagnosticOrigin};

#[derive(Clone)]
pub(super) struct SourceLocation {
    file: PathBuf,
    line: u64,
    column: u64,
}

impl SourceLocation {
    fn new(root: &Path, file: &Path, line: u64, column: u64) -> Option<Self> {
        let file = root.join(file);
        let location = Self {
            file,
            line,
            column: column.max(1),
        };
        location.valid(root).then_some(location)
    }

    fn valid(&self, root: &Path) -> bool {
        let manifest = root.join("Cargo.toml");
        // Cargo can explicitly place the library elsewhere in its owning Project.
        // Never follow arbitrary sibling files mentioned by compiler or test output.
        let base = if self.file.starts_with(root) {
            root
        } else if let Some(project) = phoxal_tooling::project::directory(&manifest)
            && self.file.starts_with(project)
            && phoxal_tooling::project::directory(&self.file) == Some(project)
            && phoxal_project::rust_library_file(&manifest)
                .canonicalize()
                .ok()
                .as_ref()
                == Some(&self.file)
        {
            project
        } else {
            return false;
        };
        self.line > 0
            && self.file.strip_prefix(base).is_ok_and(|relative| {
                relative.components().all(|part| {
                    let std::path::Component::Normal(name) = part else {
                        return false;
                    };
                    !name.to_string_lossy().starts_with('.') && name != "target"
                })
            })
            && self.file.extension().is_some_and(|ext| ext == "rs")
            && self.file.is_file()
            && self.file.canonicalize().is_ok_and(|file| file == self.file)
    }

    fn label(&self, root: &Path) -> String {
        format!(
            "{}:{}:{}",
            self.file.strip_prefix(root).unwrap_or(&self.file).display(),
            self.line,
            self.column
        )
    }

    pub(super) fn launch(&self, config: &Configuration, root: &Path) -> Result<(), String> {
        // The user may have changed the file or the editor while the chooser was open.
        if !self.valid(root) {
            return Err(
                "The reported file moved or changed. Rebuild to refresh the error location.".into(),
            );
        }
        config.validate()?;
        let (tool, arguments) = match config {
            Configuration::Application(app) => {
                let Some(tool) = [
                    "Contents/MacOS/rustrover",
                    "Contents/Resources/app/bin/code",
                    "Contents/MacOS/cli",
                ]
                .into_iter()
                .map(|path| app.join(path))
                .find(|path| {
                    path.is_file()
                        && (!path.ends_with("cli")
                            || app.file_stem().is_some_and(|name| name == "Zed"))
                }) else {
                    return launch(config, &self.file, true);
                };
                (tool, Vec::new())
            }
            Configuration::Custom {
                executable,
                arguments,
            } => (executable.clone(), argument_tokens(arguments)?),
        };
        let mut command = Command::new(&tool);
        command.current_dir(root).args(arguments);
        let line = self.line.to_string();
        let column = self.column.to_string();
        match tool.file_name().and_then(|name| name.to_str()) {
            Some("rustrover") => {
                command
                    .args(["--line", &line, "--column", &column])
                    .arg(&self.file);
            }
            Some(name @ ("code" | "zed" | "cli")) => {
                if name == "code" {
                    command.arg("--goto");
                }
                let mut span = self.file.as_os_str().to_owned();
                span.push(format!(":{line}:{column}"));
                command.arg(span);
            }
            _ => {
                command
                    .arg(&self.file)
                    .env("PHOXAL_SOURCE_LINE", line)
                    .env("PHOXAL_SOURCE_COLUMN", column);
            }
        }
        launch_process(&mut command, config)
    }
}

impl CodeTarget {
    fn for_diagnostic(diagnostic: &CompilerDiagnostic) -> Option<Self> {
        let code = diagnostic.editable_source()?;
        Some(Self {
            owner: code.source.clone(),
            manifest: code.manifest.clone(),
            location: diagnostic.file.as_deref().and_then(|file| {
                SourceLocation::new(
                    code.manifest.parent()?,
                    file,
                    diagnostic.line,
                    diagnostic.column,
                )
            }),
        })
    }

    pub(crate) fn first(failure: &BuildFailure) -> Option<Self> {
        failure.diagnostics.iter().find_map(Self::for_diagnostic)
    }

    pub(crate) fn link(ui: &mut egui::Ui, diagnostic: &CompilerDiagnostic) -> Option<Self> {
        ui.colored_label(theme::ERROR.color(), &diagnostic.message);
        let file = diagnostic.file.as_deref()?;
        let path = match &diagnostic.origin {
            DiagnosticOrigin::Authored(code) => {
                if code.editable {
                    ui.weak(&code.label);
                } else {
                    ui.weak(format!("{} · Read-only", code.label));
                }
                code.manifest
                    .parent()
                    .and_then(|root| file.strip_prefix(root).ok())
                    .unwrap_or(file)
            }
            DiagnosticOrigin::Generated => {
                ui.weak("Generated build source");
                file
            }
            DiagnosticOrigin::Unattributed => {
                ui.weak("No registered authored package for this diagnostic.");
                file
            }
        };
        let label = if diagnostic.line == 0 {
            path.display().to_string()
        } else {
            format!(
                "{}:{}:{}",
                path.display(),
                diagnostic.line,
                diagnostic.column.max(1)
            )
        };
        if let Some(target) =
            Self::for_diagnostic(diagnostic).filter(|target| target.location.is_some())
        {
            return ui
                .link(egui::RichText::new(label).monospace())
                .on_hover_text(format!("Open in your editor\n{}", file.display()))
                .clicked()
                .then_some(target);
        }
        ui.monospace(label)
            .on_hover_text(file.display().to_string());
        None
    }

    // Test reports retain rustc's rendered output. Accept only real files in this test's
    // package. A dependency, log message or generated harness cannot open another package.
    pub(crate) fn test_error(
        ui: &mut egui::Ui,
        editor: &mut Editor,
        owner: PathBuf,
        manifest: PathBuf,
        detail: &str,
    ) -> Result<(), String> {
        let root = manifest.parent().ok_or("Missing test package")?;
        let location = detail.lines().find_map(|line| {
            let mut parts = line.trim().strip_prefix("--> ")?.rsplitn(3, ':');
            let column = parts.next()?.parse().ok()?;
            let line = parts.next()?.parse().ok()?;
            SourceLocation::new(root, Path::new(parts.next()?), line, column)
        });
        if let Some(location) = location {
            if ui
                .link(location.label(root))
                .on_hover_text("Open test code in your editor")
                .clicked()
            {
                Self {
                    owner,
                    manifest,
                    location: Some(location),
                }
                .open(editor)?;
            }
        } else if ui.button("Open test code…").clicked() {
            open(editor, &owner, &manifest)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        os::unix::fs::{PermissionsExt, symlink},
    };

    #[test]
    fn only_a_current_source_inside_the_original_package_opens() {
        let temp = tempfile::tempdir().unwrap();
        let package = temp.path().canonicalize().unwrap().join("package");
        fs::create_dir_all(package.join("src")).unwrap();
        let external = temp.path().join("outside.rs");
        fs::write(&external, "// private").unwrap();
        let path = package.join("src/lib.rs");
        fs::write(&path, "// driver").unwrap();
        let span = SourceLocation::new(&package, &path, 7, 3).unwrap();
        assert_eq!(span.label(&package), "src/lib.rs:7:3");
        assert!(SourceLocation::new(&package, &path, 0, 3).is_none());
        for hidden in ["target", ".phoxal"] {
            fs::create_dir(package.join(hidden)).unwrap();
            let generated = package.join(hidden).join("bindings.rs");
            fs::write(&generated, "// generated").unwrap();
            assert!(SourceLocation::new(&package, &generated, 7, 3).is_none());
        }
        fs::remove_file(&path).unwrap();
        symlink(&external, &path).unwrap();
        assert!(SourceLocation::new(&package, &external, 7, 3).is_none());
        assert!(SourceLocation::new(&package, &path, 7, 3).is_none());
        assert!(!span.valid(&package));
    }

    #[test]
    fn an_explicit_cargo_library_inside_the_same_project_is_editable() {
        let temp = tempfile::tempdir().unwrap();
        let project = temp.path().canonicalize().unwrap();
        fs::write(project.join("project.xml"), "").unwrap();
        let root = project.join("behavior");
        fs::create_dir(&root).unwrap();
        let file = project.join("authored.rs");
        fs::write(&file, "// authored").unwrap();
        let manifest = root.join("Cargo.toml");
        fs::write(&manifest, "[lib]\npath='../authored.rs'").unwrap();
        let location = SourceLocation::new(&root, &file, 4, 1).unwrap();
        fs::write(&manifest, "[lib]\npath='src/lib.rs'").unwrap();
        assert!(!location.valid(&root));
    }

    #[test]
    fn known_editor_commands_receive_one_literal_location_at_the_reported_line() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let source = root.join("a file $(ignored).rs");
        fs::write(&source, "// source").unwrap();
        let location = SourceLocation::new(&root, &source, 13, 9).unwrap();
        for (name, expected) in [
            ("code", format!("--goto\n{}:13:9\n", source.display())),
            (
                "rustrover",
                format!("--line\n13\n--column\n9\n{}\n", source.display()),
            ),
            ("zed", format!("{}:13:9\n", source.display())),
        ] {
            let executable = root.join(name);
            fs::write(&executable, "#!/bin/sh\nprintf '%s\\n' \"$@\" > args\n").unwrap();
            fs::set_permissions(&executable, fs::Permissions::from_mode(0o700)).unwrap();
            location
                .launch(
                    &Configuration::Custom {
                        executable,
                        arguments: String::new(),
                    },
                    &root,
                )
                .unwrap();
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            while fs::read_to_string(root.join("args")).as_deref().ok() != Some(&expected) {
                assert!(std::time::Instant::now() < deadline, "{name}");
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        }
    }
}
