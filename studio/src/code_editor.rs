//! Shared external-tool selection for Cargo packages and imported Solid geometry.
use crate::{
    app::Editor,
    preparation::Job,
    ui::{icons::Icon, theme, widgets},
};
mod application;
use bevy_egui::egui;
use serde::{Deserialize, Serialize};
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    process::Command,
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Configuration {
    Application(PathBuf),
    Custom {
        executable: PathBuf,
        arguments: String,
    },
}
impl Configuration {
    fn path(&self) -> &Path {
        match self {
            Self::Application(path) => path,
            Self::Custom { executable, .. } => executable,
        }
    }
    pub fn label(&self) -> String {
        match self {
            Self::Application(p) => p
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            Self::Custom { executable, .. } => format!(
                "Custom · {}",
                executable.file_name().unwrap_or_default().to_string_lossy()
            ),
        }
    }
    pub fn validate(&self) -> Result<(), String> {
        match self {
            Self::Application(path) => {
                if !path.is_dir() || path.extension().is_none_or(|e| e != "app") {
                    return Err("This application is unavailable. Choose an installed application or locate it with Browse.".into());
                }
                Ok(())
            }
            Self::Custom {
                executable,
                arguments,
            } => {
                validate_executable(executable)?;
                argument_tokens(arguments)?;
                Ok(())
            }
        }
    }
}
fn validate_executable(path: &Path) -> Result<(), String> {
    if !path.is_absolute() || !path.is_file() {
        return Err("Choose an existing executable using its full path.".into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if std::fs::metadata(path)
            .map_err(|_| "Cannot read the executable. Check its permissions or locate it again.")?
            .permissions()
            .mode()
            & 0o111
            == 0
        {
            return Err(
                "The selected file is not executable. Choose the application's command-line executable."
                    .into(),
            );
        }
    }
    Ok(())
}
/// Quotes group command arguments. No shell expansion or evaluation.
fn argument_tokens(template: &str) -> Result<Vec<String>, String> {
    let mut tokens = Vec::new();
    let mut token = String::new();
    let mut quote = None;
    let mut escaped = false;
    let mut started = false;
    for c in template.chars() {
        if c == '\0' {
            return Err("Arguments cannot contain a null character.".into());
        }
        if escaped {
            token.push(c);
            escaped = false;
            started = true;
            continue;
        }
        if c == '\\' && quote != Some('\'') {
            escaped = true;
            started = true;
            continue;
        }
        if let Some(q) = quote {
            if c == q {
                quote = None;
            } else {
                token.push(c);
            }
        } else if c == '\'' || c == '"' {
            quote = Some(c);
            started = true;
        } else if c.is_whitespace() {
            if started {
                tokens.push(std::mem::take(&mut token));
                started = false;
            }
        } else {
            token.push(c);
            started = true;
        }
    }
    if escaped || quote.is_some() {
        return Err("Finish the quoted argument or trailing escape before saving.".into());
    }
    if started {
        tokens.push(token);
    }
    Ok(tokens)
}
fn arguments(template: &str, input: Option<&Path>) -> Result<Vec<OsString>, String> {
    Ok(argument_tokens(template)?
        .into_iter()
        .map(OsString::from)
        .chain(input.map(|path| path.as_os_str().to_owned()))
        .collect())
}
fn quote_argument(argument: &str) -> String {
    format!("'{}'", argument.replace('\'', "'\\''"))
}
fn configuration_from_fields(path: &str, arguments: &str) -> Result<Configuration, String> {
    configuration_from_parts(PathBuf::from(path.trim()), argument_tokens(arguments)?)
}
fn configuration_from_parts(
    executable: PathBuf,
    extra: Vec<String>,
) -> Result<Configuration, String> {
    let config = if executable.extension().is_some_and(|e| e == "app") {
        if !extra.is_empty() {
            return Err(
                "For additional arguments, choose the application’s command-line executable."
                    .into(),
            );
        }
        Configuration::Application(executable)
    } else {
        Configuration::Custom {
            executable,
            arguments: extra
                .iter()
                .map(|a| quote_argument(a))
                .collect::<Vec<_>>()
                .join(" "),
        }
    };
    config.validate()?;
    Ok(config)
}
/// Validate Cargo source before considering editor availability, so errors name the right task.
pub fn package(path: &Path) -> Result<PathBuf, String> {
    let manifest = if path.is_dir() {
        path.join("Cargo.toml")
    } else {
        path.to_path_buf()
    };
    if !manifest.is_file() {
        return Err(format!(
            "Cargo package is missing: {}. Restore Cargo.toml and its source files, or change the Driver/Scenario package reference. No editor was launched.",
            manifest.display()
        ));
    }
    if manifest.file_name().is_none_or(|n| n != "Cargo.toml") {
        return Err("Choose the Cargo.toml belonging to this Driver or Scenario package.".into());
    }
    crate::file_io::read(&manifest, 1024 * 1024).map_err(|_| "Cannot read Cargo.toml. Check file permissions or restore the package before opening code.")?;
    // Invalid Rust/TOML is precisely what users need their editor to repair.
    manifest.parent().unwrap().canonicalize().map_err(|_| {
        "The Cargo package folder is unavailable. Restore it or update the package reference."
            .into()
    })
}
fn launch(config: &Configuration, project: &Path, pass_path: bool) -> Result<(), String> {
    launch_paths(config, project, pass_path, None)
}

fn launch_paths(
    config: &Configuration,
    project: &Path,
    pass_path: bool,
    source: Option<&Path>,
) -> Result<(), String> {
    config.validate()?;
    let input = pass_path.then_some(project);
    match config {
        Configuration::Application(app) => {
            let rustrover = app.join("Contents/MacOS/rustrover");
            if let Some(source) = source
                && rustrover.is_file()
            {
                return launch_process(
                    Command::new(rustrover)
                        .current_dir(project)
                        .args([project, source]),
                    config,
                );
            }
            let output = Command::new("/usr/bin/open")
                .arg("-a")
                .arg(app)
                .args(input)
                .args(source)
                .output()
                .map_err(|_| "The application launcher is unavailable. Choose an executable or try again.")?;
            if !output.status.success() {
                let detail = String::from_utf8_lossy(&output.stderr);
                return Err(format!(
                    "{} could not complete the open request. {}",
                    config.label(),
                    detail.trim()
                ));
            }
        }
        Configuration::Custom {
            executable,
            arguments: template,
        } => {
            let working_dir = if project.is_dir() {
                project
            } else {
                project
                    .parent()
                    .ok_or("The source file has no parent folder")?
            };
            launch_process(
                Command::new(executable)
                    .args(arguments(template, input)?)
                    .current_dir(working_dir),
                config,
            )?;
        }
    }
    Ok(())
}

fn launch_process(command: &mut Command, config: &Configuration) -> Result<(), String> {
    let mut child = command
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|error| {
            format!(
                "Cannot launch {} ({error}). Check the executable and arguments in Settings.",
                config.label()
            )
        })?;
    for _ in 0..5 {
        match child
            .try_wait()
            .map_err(|_| "Could not observe the editor launch. Retry or choose another editor.")?
        {
            Some(status) if status.success() => return Ok(()),
            Some(_) => {
                return Err(format!(
                    "{} exited with an error. Check its configuration in Settings.",
                    config.label()
                ));
            }
            None => std::thread::sleep(std::time::Duration::from_millis(30)),
        }
    }
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Purpose {
    Code,
    Solid,
}
type Tool = (
    &'static str,
    &'static [&'static str],
    &'static [&'static str],
);

impl Purpose {
    fn path_hint(self) -> &'static str {
        match self {
            Self::Code => "/path/to/editor",
            Self::Solid => "/path/to/CAD application",
        }
    }

    fn launch_help(self) -> &'static str {
        match self {
            Self::Code => "Studio opens the owning Driver or test package folder in your editor.",
            Self::Solid => {
                "Open File passes the Solid’s original geometry to this application. Choose manual import if the application uses its File menu."
            }
        }
    }

    fn installed(self) -> &'static [Tool] {
        match self {
            Self::Code => &[
                ("RustRover", &["com.jetbrains.rustrover"], &["rustrover"]),
                ("Visual Studio Code", &["com.microsoft.VSCode"], &["code"]),
                ("Zed", &["dev.zed.Zed"], &["zed"]),
            ],
            Self::Solid => &[
                ("Blender", &["org.blenderfoundation.blender"], &["blender"]),
                (
                    "FreeCAD",
                    &["org.freecad.FreeCAD", "org.freecadweb.FreeCAD"],
                    &["freecad", "FreeCAD"],
                ),
            ],
        }
    }
    pub fn preference(self, preferences: &crate::state::Preferences) -> Option<&Configuration> {
        match self {
            Self::Code => preferences.code_editor.as_ref(),
            Self::Solid => preferences.solid_editor.as_ref(),
        }
    }
}
struct SolidTarget {
    source: PathBuf,
    revision: phoxal::model::identity::SourceDigest,
    asset: PathBuf,
    name: String,
    manual_import: bool,
}
impl SolidTarget {
    fn label(&self) -> &'static str {
        crate::model::GeometryFormat::from_path(&self.asset)
            .map_or("geometry", crate::model::GeometryFormat::label)
    }

    fn validate(&self, editor: &Editor) -> Result<(), String> {
        if editor.active.as_ref() != Some(&self.source)
            || !editor.editable()
            || editor
                .document()
                .is_none_or(|d| d.digest() != self.revision)
        {
            return Err(
                "The source changed while choosing a CAD tool. Reopen the Solid and try again."
                    .into(),
            );
        }
        if !editor
            .resolved
            .as_ref()
            .is_some_and(|r| r.assets.contains(&self.asset))
        {
            return Err("The Solid's source geometry is unavailable. Restore its original file before opening CAD.".into());
        }
        if self.manual_import && self.asset.to_str().is_none() {
            return Err("This file path cannot be copied as text. Choose Open File to pass it directly to the application.".into());
        }
        validate_solid_asset(&self.asset)
    }
}

fn validate_solid_asset(path: &Path) -> Result<(), String> {
    if crate::model::GeometryFormat::from_path(path).is_none()
        || !std::fs::symlink_metadata(path).is_ok_and(|metadata| metadata.is_file())
        || !path.canonicalize().is_ok_and(|canonical| canonical == path)
    {
        return Err(format!(
            "Open in CAD requires the Solid's original geometry. Restore the file and reopen the Solid.\n{}",
            path.display()
        ));
    }
    Ok(())
}

pub(crate) fn selected_application(
    ui: &mut egui::Ui,
    selected: Option<&Configuration>,
    purpose: Purpose,
) -> egui::Response {
    application::summary(
        ui,
        selected,
        if purpose == Purpose::Code {
            Icon::FileCode
        } else {
            Icon::Solid
        },
    )
}

struct Installed {
    name: &'static str,
    path: Option<PathBuf>,
}
fn discover(purpose: Purpose) -> Result<Vec<Installed>, String> {
    #[cfg(target_os = "macos")]
    {
        // NSWorkspace asks Launch Services, including apps outside /Applications.
        let ids = serde_json::to_string(
            &purpose
                .installed()
                .iter()
                .map(|(_, ids, _)| *ids)
                .collect::<Vec<_>>(),
        )
        .map_err(|e| e.to_string())?;
        let script = format!(
            "ObjC.import('AppKit'); JSON.stringify({ids}.map(function(ids) {{ for (var id of ids) {{ var u = $.NSWorkspace.sharedWorkspace.URLForApplicationWithBundleIdentifier(id); if (!u.isNil()) return ObjC.unwrap(u.path); }} return null; }}))"
        );
        let output = Command::new("/usr/bin/osascript")
            .args(["-l", "JavaScript", "-e", &script])
            .output()
            .map_err(|_| "Application discovery could not start. Browse for the tool instead.")?;
        if !output.status.success() {
            return Err(
                "Application discovery is unavailable. Browse for the tool or reopen this window."
                    .into(),
            );
        }
        let paths: Vec<Option<PathBuf>> = serde_json::from_slice(&output.stdout).map_err(
            |_| "Application discovery returned an incomplete list. Browse for the tool or reopen this window.",
        )?;
        Ok(purpose
            .installed()
            .iter()
            .map(|(name, _, _)| *name)
            .zip(paths)
            .map(|(name, path)| Installed {
                name,
                path: path.filter(|p| Configuration::Application(p.clone()).validate().is_ok()),
            })
            .collect())
    }
    #[cfg(not(target_os = "macos"))]
    {
        Ok(purpose
            .installed()
            .iter()
            .map(|&(name, _, commands)| Installed {
                name,
                path: std::env::var_os("PATH")
                    .into_iter()
                    .flat_map(|p| std::env::split_paths(&p).collect::<Vec<_>>())
                    .flat_map(|path| {
                        commands.iter().map(move |command| {
                            let executable = path.join(command);
                            #[cfg(windows)]
                            let executable = executable.with_extension("exe");
                            executable
                        })
                    })
                    .find(|p| validate_executable(p).is_ok()),
            })
            .collect())
    }
}
fn manual_cad_import(config: &Configuration) -> bool {
    config
        .path()
        .file_stem()
        .is_some_and(|name| name.eq_ignore_ascii_case("blender"))
}

fn installed_configuration(installed: &Installed) -> Option<Configuration> {
    installed.path.as_ref().map(|path| {
        #[cfg(target_os = "macos")]
        {
            Configuration::Application(path.clone())
        }
        #[cfg(not(target_os = "macos"))]
        {
            Configuration::Custom {
                executable: path.clone(),
                arguments: String::new(),
            }
        }
    })
}
fn editor_artwork(name: &str) -> widgets::choice_card::Artwork {
    use widgets::choice_card::Artwork;
    match name {
        "RustRover" => Artwork::Svg(
            "RustRover",
            include_bytes!("../assets/editors/rustrover.svg"),
        ),
        "Visual Studio Code" => Artwork::Svg(
            "Visual Studio Code",
            include_bytes!("../assets/editors/vscode.svg"),
        ),
        "Zed" => Artwork::Svg("Zed", include_bytes!("../assets/editors/zed.svg")),
        _ => Artwork::Icon(Icon::FileCode),
    }
}
#[derive(Clone)]
struct CodeTarget {
    owner: PathBuf,
    manifest: PathBuf,
}

impl CodeTarget {
    fn launch(
        self,
        config: &Configuration,
        cancel: &std::sync::atomic::AtomicBool,
    ) -> Result<(), String> {
        let original = package(&self.manifest)?;
        use crate::powered::build;
        let (prepared, _lease) =
            match build::program_project(&self.owner, Some(&self.manifest), cancel) {
                Ok(build::ProgramProject::DriverWorkspace(manifest)) => {
                    return launch(config, &package(&manifest)?, true);
                }
                Ok(build::ProgramProject::Staged { manifest, lease }) => (manifest, lease),
                Err(error) if cancel.load(std::sync::atomic::Ordering::Acquire) => {
                    return Err(error);
                }
                Err(error) => {
                    tracing::warn!("Could not prepare Phoxal editor bindings: {error}");
                    return launch(config, &original, true);
                }
            };
        let project = package(&prepared)?;
        let manifest = build::read_manifest(&prepared)?;
        let source = manifest
            .get("lib")
            .and_then(|lib| lib.get("path"))
            .and_then(toml_edit::Item::as_str)
            .map(Path::new);
        let source = source.map(|path| project.join(path));
        if let Configuration::Application(app) = config
            && app.join("Contents/MacOS/rustrover").is_file()
            && let Some(name) = manifest
                .get("package")
                .and_then(|package| package.get("name"))
                .and_then(toml_edit::Item::as_str)
        {
            let directory = project.join(".idea");
            if std::fs::create_dir_all(&directory).is_ok() {
                use std::io::Write as _;
                if let Ok(mut file) = std::fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(directory.join(".name"))
                {
                    let _ = writeln!(file, "{name}");
                }
            }
        }
        launch_paths(config, &project, true, source.as_deref())
    }
}

struct Chooser {
    purpose: Purpose,
    solid: Option<SolidTarget>,
    project: Option<CodeTarget>,
    parent: Option<String>,
    selected: Option<Configuration>,
    custom: bool,
    command: String,
    arguments: String,
    identity_path: Option<PathBuf>,
    identity: Option<application::Identity>,
    identity_job: Option<Job<application::Identity>>,
    installed: Vec<Installed>,
    scan: Option<Job<Vec<Installed>>>,
    picker: Option<Job<Option<PathBuf>>>,
    error: Option<String>,
}
impl Chooser {
    fn custom_configuration(&self) -> Result<Configuration, String> {
        configuration_from_fields(&self.command, &self.arguments)
    }

    fn configuration(&self) -> Option<Configuration> {
        if self.custom {
            self.custom_configuration().ok()
        } else {
            self.selected.clone()
        }
    }
}
#[derive(Default)]
pub struct State {
    source_request: Option<CodeTarget>,
    chooser: Option<Chooser>,
    launch: Option<Job<()>>,
    pub(crate) settings_choice: Option<(Purpose, Configuration)>,
}
pub(crate) fn launching(editor: &Editor) -> bool {
    editor.code_editor.launch.is_some()
}
pub fn busy(editor: &Editor) -> bool {
    editor.code_editor.chooser.is_some()
}
pub fn cancel(editor: &mut Editor) {
    editor.code_editor.chooser = None;
}
pub fn choose(editor: &mut Editor, current: Option<Configuration>) {
    begin(editor, None, current);
}
pub(crate) fn choose_solid(editor: &mut Editor, current: Option<Configuration>) {
    begin_for(editor, Purpose::Solid, None, current);
}
fn begin(editor: &mut Editor, project: Option<CodeTarget>, current: Option<Configuration>) {
    begin_for(editor, Purpose::Code, project, current);
}
fn begin_for(
    editor: &mut Editor,
    purpose: Purpose,
    project: Option<CodeTarget>,
    current: Option<Configuration>,
) {
    if busy(editor) {
        return;
    }
    let custom = current
        .as_ref()
        .is_some_and(|c| matches!(c, Configuration::Custom { .. }));
    let command = current
        .as_ref()
        .map(|config| config.path().to_string_lossy().into_owned())
        .unwrap_or_default();
    let arguments = match &current {
        Some(Configuration::Custom { arguments, .. }) => arguments.clone(),
        _ => String::new(),
    };
    editor.code_editor.chooser = Some(Chooser {
        purpose,
        solid: None,
        project,
        // Capture the invoker once. While the chooser is active native_modal
        // names the child itself; recomputing here would lose its parent.
        parent: editor
            .native_modal
            .clone()
            .filter(|id| id != "code-editor")
            .or_else(|| editor.native_utility_focus.clone())
            .or_else(|| {
                if editor.settings {
                    Some("settings".into())
                } else if crate::integration_ui::driver_task_open(editor) {
                    Some("driver-editor".into())
                } else {
                    None
                }
            }),
        selected: current.filter(|c| !matches!(c, Configuration::Custom { .. })),
        custom,
        command,
        arguments,
        identity_path: None,
        identity: None,
        identity_job: None,
        installed: purpose
            .installed()
            .iter()
            .map(|(name, _, _)| *name)
            .map(|name| Installed { name, path: None })
            .collect(),
        scan: Some(Job::spawn(move |_| discover(purpose))),
        picker: None,
        error: None,
    });
}
pub fn open(editor: &mut Editor, owner: &Path, manifest: &Path) -> Result<(), String> {
    package(manifest)?;
    if editor.untitled() {
        let owner = crate::resolution::entry(owner)?;
        let manifest = manifest.canonicalize().map_err(|error| {
            format!(
                "Cannot resolve the Rust package {}: {error}",
                manifest.display()
            )
        })?;
        editor.begin_first_save(Some(crate::app::FirstSaveAction::OpenCode {
            owner,
            manifest,
        }));
        return Ok(());
    }
    editor.code_editor.source_request = Some(CodeTarget {
        owner: owner.to_owned(),
        manifest: manifest.to_owned(),
    });
    Ok(())
}

pub(crate) fn external(editor: &mut Editor, owner: &Path, manifest: &Path) -> Result<(), String> {
    package(manifest)?;
    let project = CodeTarget {
        owner: owner.to_owned(),
        manifest: manifest.to_owned(),
    };
    if busy(editor) || editor.code_editor.launch.is_some() {
        return Err(
            "Finish the current editor selection or launch before opening another package.".into(),
        );
    }
    if let Some(config) = Purpose::Code.preference(&editor.preferences).cloned() {
        if let Err(error) = config.validate() {
            begin(editor, Some(project), Some(config));
            editor.code_editor.chooser.as_mut().unwrap().error = Some(error);
        } else {
            editor.code_editor.launch =
                Some(Job::spawn(move |cancel| project.launch(&config, &cancel)));
        }
    } else {
        begin(editor, Some(project), None);
    }
    Ok(())
}
pub fn poll(editor: &mut Editor) {
    if let Some(target) = editor.code_editor.source_request.take()
        && let Err(error) =
            crate::workbench::source_editor::open(editor, &target.owner, &target.manifest)
    {
        editor.fail(error);
    }
    if let Some(result) = editor.code_editor.launch.as_mut().and_then(Job::poll) {
        editor.code_editor.launch = None;
        if let Err(error) = result {
            editor.fail(error);
        }
    }
}
fn save_for(
    editor: &mut Editor,
    purpose: Purpose,
    config: Option<&Configuration>,
) -> Result<(), String> {
    if let Some(config) = config {
        config.validate()?;
    }
    let mut preferences = editor.preferences.clone();
    match purpose {
        Purpose::Code => preferences.code_editor = config.cloned(),
        Purpose::Solid => preferences.solid_editor = config.cloned(),
    }
    preferences.save().map_err(|_| {
        "Could not save your tool preference. Check Studio preferences permissions and retry."
            .to_owned()
    })?;
    editor.preferences = preferences;
    Ok(())
}
pub(crate) fn open_solid(editor: &mut Editor, source: &Path, asset: &Path) -> Result<(), String> {
    if busy(editor) || launching(editor) {
        return Err("Finish the current tool selection or launch first.".into());
    }
    let document = editor.document().ok_or("No source is open")?;
    let name = editor.selected().map_or_else(
        || document.header().name.clone(),
        |id| document.object_name(id),
    );
    let config = Purpose::Solid.preference(&editor.preferences).cloned();
    let target = SolidTarget {
        source: source.to_path_buf(),
        revision: document.digest(),
        asset: asset.to_path_buf(),
        name,
        manual_import: config.as_ref().is_some_and(manual_cad_import),
    };
    target.validate(editor)?;
    begin_for(editor, Purpose::Solid, None, config);
    editor.code_editor.chooser.as_mut().unwrap().solid = Some(target);
    Ok(())
}

pub fn show(ctx: &egui::Context, editor: &mut Editor) {
    let Some(mut form) = editor.code_editor.chooser.take() else {
        return;
    };
    if let Some(result) = form.scan.as_mut().and_then(Job::poll) {
        form.scan = None;
        match result {
            Ok(list) => {
                if form.selected.is_none() && !form.custom {
                    form.selected = list.iter().find_map(installed_configuration);
                    if let Some(target) = &mut form.solid {
                        target.manual_import =
                            form.selected.as_ref().is_some_and(manual_cad_import);
                    }
                }
                if !form.custom
                    && form.selected.as_ref().is_some_and(|selected| {
                        !list
                            .iter()
                            .any(|item| installed_configuration(item).as_ref() == Some(selected))
                    })
                {
                    form.custom = true;
                }
                form.installed = list;
            }
            Err(e) => form.error = Some(e),
        }
    }
    if let Some(result) = form.picker.as_mut().and_then(Job::poll) {
        form.picker = None;
        match result {
            Ok(Some(path)) => {
                form.custom = true;
                if let Some(target) = &mut form.solid {
                    target.manual_import = path
                        .file_stem()
                        .is_some_and(|name| name.eq_ignore_ascii_case("blender"));
                }
                form.command = path.to_string_lossy().into_owned();
                form.error = None;
            }
            Ok(None) => (),
            Err(e) => form.error = Some(e),
        }
    }
    let identity_path = {
        let path = Path::new(form.command.trim());
        (path.is_absolute() && path.exists()).then(|| path.to_path_buf())
    };
    if identity_path != form.identity_path {
        form.identity_path = identity_path.clone();
        form.identity = None;
        form.identity_job = identity_path.map(|path| Job::spawn(move |_| application::read(&path)));
    }
    if let Some(result) = form.identity_job.as_mut().and_then(Job::poll) {
        form.identity_job = None;
        if let Ok(identity) = result {
            form.identity = Some(identity);
        }
    }
    let mut cancel = false;
    let mut save = false;
    let parent = form.parent.clone();
    let opening_cad = form.solid.is_some();
    widgets::dialog::with_parent(
        ctx,
        "code-editor",
        if opening_cad {
            "Open in CAD"
        } else if form.purpose == Purpose::Code {
            "Choose your code editor"
        } else {
            "Choose your Solid CAD tool"
        },
        parent.as_deref(),
        |ui| {
            let (icon, title, context) = if form.purpose == Purpose::Code {
                (
                    Icon::FileCode,
                    "Rust editor",
                    if form.project.is_some() {
                        "Choose an editor for this Rust package"
                    } else {
                        "Choose your default Rust editor"
                    },
                )
            } else if opening_cad {
                (
                    Icon::Solid,
                    "Open in CAD",
                    "Choose an application for the original geometry",
                )
            } else {
                (
                    Icon::Solid,
                    "Solid CAD tool",
                    "Choose your default application",
                )
            };
            widgets::dialog::header(ui, icon, title, context);
            widgets::dialog::body(ui, "code-editor-options", |ui| {
                if let Some(target) = &mut form.solid {
                    ui.strong(&target.name);
                    let label = target.label();
                    widgets::text_field::read_only(
                        ui,
                        &format!("Solid {label}"),
                        &target.asset.display().to_string(),
                    );
                    ui.checkbox(
                        &mut target.manual_import,
                        format!("Copy {label} path for manual import"),
                    )
                    .on_hover_text(
                        "Use this for applications that import the file from their File menu.",
                    );
                    ui.add_space(12.);
                }
                if let Some(project) = &form.project
                    && let Some(folder) = project.manifest.parent()
                {
                    widgets::text_field::read_only(
                        ui,
                        "Package folder",
                        &folder.display().to_string(),
                    );
                    ui.add_space(12.);
                }
                for installed in &form.installed {
                    let value = installed_configuration(installed);
                    let selected = !form.custom && value.is_some() && value == form.selected;
                    let subtitle = if form.scan.is_some() {
                        "Checking installation…"
                    } else if value.is_some() {
                        "Installed"
                    } else {
                        "Not detected on this computer"
                    };
                    let response = widgets::choice_card::ChoiceCard {
                        title: installed.name,
                        subtitle,
                        artwork: installed
                            .path
                            .as_deref()
                            .and_then(|p| application::cached(ui.ctx(), p))
                            .map(|identity| identity.artwork(ui.ctx()))
                            .unwrap_or_else(|| editor_artwork(installed.name)),
                        selected,
                        enabled: value.is_some(),
                    }
                    .show(ui);
                    let help = installed.path.as_ref().map_or_else(
                        || "Use Browse to choose an application installed elsewhere.".into(),
                        |path| format!("{}\n{}", installed.name, path.display()),
                    );
                    if response
                        .on_hover_text(&help)
                        .on_disabled_hover_text(&help)
                        .clicked()
                    {
                        if let Some(target) = &mut form.solid {
                            target.manual_import = value.as_ref().is_some_and(manual_cad_import);
                        }
                        form.selected = value;
                        form.custom = false;
                        form.error = None;
                    }
                    ui.add_space(4.);
                }
                let validation = form.custom_configuration().err();
                let mut help = form.purpose.launch_help().to_owned();
                if form.custom
                    && !form.command.trim().is_empty()
                    && let Some(error) = &validation
                {
                    help.push_str("\n\n");
                    help.push_str(error);
                }
                let other_title = if form.purpose == Purpose::Code {
                    "Other editor"
                } else {
                    "Other CAD tool"
                };
                let other_subtitle = form
                    .identity
                    .as_ref()
                    .filter(|_| form.custom)
                    .map(|identity| format!("Custom application: {}", identity.name))
                    .unwrap_or_else(|| "Choose an application or enter an executable".into());
                let artwork = form
                    .identity
                    .as_ref()
                    .filter(|_| form.custom)
                    .map(|identity| identity.artwork(ui.ctx()))
                    .unwrap_or(widgets::choice_card::Artwork::Icon(Icon::Folder));
                let card = widgets::choice_card::ChoiceCard {
                    title: other_title,
                    subtitle: &other_subtitle,
                    artwork,
                    selected: form.custom,
                    enabled: true,
                };
                let other = if form.custom {
                    card.show_with_content(ui, |ui| {
                    let heading =
                        widgets::form::help_heading(ui, "Executable or application path", &help);
                    ui.horizontal(|ui| {
                        let browse = widgets::button::icon_action_size(ui, "Browse…").x;
                        let field = ui
                            .add_sized(
                                [
                                    (ui.available_width() - browse - 8.).max(100.),
                                    theme::CONTROL_HEIGHT,
                                ],
                                widgets::text_field::singleline(&mut form.command)
                                    .configure(|edit| edit.hint_text(form.purpose.path_hint())),
                            )
                            .labelled_by(heading.id);
                        if field.changed() || field.gained_focus() {
                            form.custom = true;
                        }
                        if widgets::button::icon_action(
                            ui,
                            Icon::Folder,
                            "Browse…",
                            widgets::Action::Ordinary,
                            form.picker.is_none(),
                        )
                        .on_hover_text(
                            "Choose an application or executable. Its full path will appear here.",
                        )
                        .clicked()
                        {
                            form.custom = true;
                            form.picker = Some(crate::dialogs::pick_external_tool(
                                if form.purpose == Purpose::Code {
                                    "Choose code editor"
                                } else {
                                    "Choose Solid CAD tool"
                                },
                            ));
                        }
                    });
                    ui.collapsing("Advanced launch options", |ui| {
                        let app_bundle = Path::new(form.command.trim()).extension().is_some_and(|ext| ext == "app");
                        ui.add_enabled_ui(!app_bundle || !form.arguments.is_empty(), |ui| {
                            let response = widgets::text_field::labeled(ui, "Executable arguments", &mut form.arguments);
                            if response.changed() {
                                form.custom = true;
                                form.error = None;
                            }
                        });
                        ui.weak("Arguments apply to command-line executables. Quote individual arguments that contain spaces.");
                    });
                    }).0
                } else {
                    card.show(ui)
                };
                if other.clicked() {
                    form.custom = true;
                    form.error = None;
                    widgets::dialog::refit(ui.ctx());
                }
                ui.add_space(12.);
                ui.weak("Studio remembers your application. You can change it in Settings.");
                if let Some(error) = &form.error {
                    ui.colored_label(theme::ERROR.color(), error);
                }
            });
            let copy_label = form
                .solid
                .as_ref()
                .map(|target| format!("Copy {} Path & Launch", target.label()));
            let actions = crate::ui::modal::actions(
                ui,
                if let Some(target) = &form.solid {
                    if target.manual_import {
                        copy_label.as_deref().unwrap_or_default()
                    } else {
                        "Open File"
                    }
                } else if form.project.is_some() {
                    "Save & Open Code"
                } else if form.purpose == Purpose::Code {
                    "Save editor"
                } else {
                    "Save CAD tool"
                },
                form.picker.is_none()
                    && form
                        .configuration()
                        .as_ref()
                        .is_some_and(|c| c.validate().is_ok()),
            );
            save = actions.apply;
            cancel = actions.cancel;
        },
    );
    if save && let Some(config) = form.configuration() {
        let valid = form
            .solid
            .as_ref()
            .map_or(Ok(()), |target| target.validate(editor));
        let persist = form.purpose.preference(&editor.preferences) != Some(&config);
        match valid.and_then(|_| {
            if persist {
                save_for(editor, form.purpose, Some(&config))
            } else {
                Ok(())
            }
        }) {
            Ok(()) => {
                if let Some(target) = &form.solid {
                    let file = target.asset.clone();
                    let manual_import = target.manual_import;
                    if manual_import {
                        ctx.copy_text(file.to_string_lossy().into_owned());
                    }
                    editor.code_editor.launch = Some(Job::spawn(move |_| {
                        validate_solid_asset(&file)?;
                        launch(&config, &file, !manual_import).map_err(|error| {
                            if manual_import {
                                error
                            } else {
                                format!("{error}\nChoose manual import if the application has a separate import command.")
                            }
                        })
                    }));
                } else if let Some(project) = form.project.clone() {
                    editor.code_editor.launch =
                        Some(Job::spawn(move |cancel| project.launch(&config, &cancel)));
                } else {
                    editor.code_editor.settings_choice = Some((form.purpose, config));
                }
                return;
            }
            Err(error) => form.error = Some(error),
        }
    }
    if !cancel {
        editor.code_editor.chooser = Some(form);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{documents::DocumentSession, source::Kind};
    use phoxal::model::identity::DefinitionUid;
    /// Launch admission is asynchronous; external output has its own completion deadline.
    fn await_editor_output(path: &Path, expected: &str) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        loop {
            let actual = std::fs::read_to_string(path);
            if actual.as_deref().ok() == Some(expected) {
                return;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "External editor output at {} did not match {:?}: {:?}",
                path.display(),
                expected,
                actual
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }
    #[test]
    fn chooser_retains_any_native_invoker_after_the_child_becomes_active() {
        let (_directory, mut editor) = Editor::testing_rover();
        for parent in [
            "settings",
            "driver-editor",
            "scenario-session",
            "build-result",
        ] {
            editor.native_modal = Some(parent.into());
            choose(&mut editor, None);
            assert_eq!(
                editor
                    .code_editor
                    .chooser
                    .as_ref()
                    .unwrap()
                    .parent
                    .as_deref(),
                Some(parent)
            );
            editor.native_modal = Some("code-editor".into());
            let ctx = egui::Context::default();
            crate::ui::install(&ctx);
            ctx.run_ui(egui::RawInput::default(), |_| show(&ctx, &mut editor))
                .drop_without_applying_deltas();
            assert_eq!(
                editor
                    .code_editor
                    .chooser
                    .as_ref()
                    .unwrap()
                    .parent
                    .as_deref(),
                Some(parent)
            );
            cancel(&mut editor);
        }
    }

    #[cfg(unix)]
    #[test]
    fn system_and_scenario_open_code_actions_use_the_saved_editor_and_exact_package() {
        use crate::ui_qualification::{click, context};
        use std::os::unix::fs::PermissionsExt;
        let directory = tempfile::tempdir().unwrap();
        let executable = directory.path().join("Review editor's executable");
        std::fs::write(
            &executable,
            "#!/bin/sh\nprintf '%s\\n' \"$@\" > editor-launch.txt\n",
        )
        .unwrap();
        std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o700)).unwrap();
        let preference = directory.path().join("workbench.json");
        let config = Configuration::Custom {
            executable,
            arguments: "--new-window".into(),
        };
        std::fs::write(
            &preference,
            serde_json::to_vec(&crate::state::Preferences {
                code_editor: Some(config.clone()),
                ..Default::default()
            })
            .unwrap(),
        )
        .unwrap();
        for (index, kind) in [Kind::Component, Kind::Scenario].into_iter().enumerate() {
            let folder = directory.path().join(format!("owner {index}"));
            std::fs::create_dir(&folder).unwrap();
            let mut session = DocumentSession::create(
                &folder,
                kind,
                DefinitionUid::from_bytes([index as u8 + 80; 16]).unwrap(),
                "Editor action review",
            )
            .unwrap();
            let definition = session.entry.clone();
            let mut source = session.files()[&definition].document.source().to_owned();
            let (xml, package) = if kind == Kind::Scenario {
                (
                    "<program id=\"review\" manifest=\"tests/review/Cargo.toml\" timeout_ns=\"1000000000\"/>",
                    folder.join("tests/review"),
                )
            } else {
                (
                    "<driver manifest=\"driver/Cargo.toml\" tick_ns=\"10000000\" memory_bytes=\"65536\" fuel_per_callback=\"2000000\"/>",
                    folder.join("driver"),
                )
            };
            if source.trim_end().ends_with("/>") {
                source = format!(
                    "{}></{}>",
                    source.trim_end().trim_end_matches("/>"),
                    kind.name()
                );
            }
            let closing = source.rfind("</").unwrap();
            source.insert_str(closing, xml);
            session.save().unwrap();
            std::fs::write(&definition, &source).unwrap();
            std::fs::create_dir_all(&package).unwrap();
            std::fs::write(
                package.join("Cargo.toml"),
                "[package]\nname='editor-action'\nversion='0.0.0'\n",
            )
            .unwrap();
            let mut editor = Editor::testing(DocumentSession::open(&definition).unwrap());
            // Load a persisted choice into each fresh workspace, rather than
            // injecting a configuration into the launch function under test.
            editor.preferences =
                serde_json::from_slice(&std::fs::read(&preference).unwrap()).unwrap();
            let ctx = context();
            if kind == Kind::Scenario {
                click(&ctx, &mut editor, "Run Test…");
                click(&ctx, &mut editor, "Open Code…");
            } else {
                click(&ctx, &mut editor, "Develop");
                click(&ctx, &mut editor, "Open Code");
            }
            poll(&mut editor);
            assert!(editor.error.is_none(), "{:?}", editor.error);
            click(&ctx, &mut editor, "External editor");
            assert!(
                !busy(&editor),
                "a saved editor must bypass the chooser for {kind:?}"
            );
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            while launching(&editor) {
                poll(&mut editor);
                assert!(std::time::Instant::now() < deadline);
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            assert!(editor.error.is_none(), "{:?}", editor.error);
            let marker = package.join("editor-launch.txt");
            let expected = format!(
                "--new-window\n{}\n",
                package.canonicalize().unwrap().display()
            );
            await_editor_output(&marker, &expected);
            assert_eq!(std::fs::read_to_string(&definition).unwrap(), source);
            assert!(!editor.dirty());
        }
    }
    #[test]
    fn browsed_paths_display_verbatim_and_round_trip_without_quotes() {
        let directory = tempfile::tempdir().unwrap();
        let app = directory.path().join("Review IDE's App.app");
        std::fs::create_dir(&app).unwrap();
        let configuration = Configuration::Application(app.clone());
        assert_eq!(
            configuration_from_fields(&app.to_string_lossy(), "").unwrap(),
            configuration
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let executable = directory.path().join("my editor's binary");
            std::fs::write(&executable, "#!/bin/sh\nexit 0\n").unwrap();
            std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o700)).unwrap();
            let configuration = configuration_from_fields(
                &executable.to_string_lossy(),
                "--new-window 'two words'",
            )
            .unwrap();
            assert_eq!(configuration.path(), executable);
            let Configuration::Custom {
                arguments: saved, ..
            } = configuration
            else {
                panic!("expected command-line executable");
            };
            assert_eq!(
                argument_tokens(&saved).unwrap(),
                ["--new-window", "two words"]
            );
        }
    }
    #[test]
    fn first_save_resumes_open_code_at_the_promoted_package() {
        let storage = crate::state::state_directory().join("untitled");
        std::fs::create_dir_all(&storage).unwrap();
        let draft = tempfile::tempdir_in(&storage).unwrap();
        let entry = draft.path().join("component.xml");
        let id = phoxal::model::identity::DefinitionUid::from_bytes([64; 16]).unwrap();
        std::fs::write(
            &entry,
            format!(
                r#"<component schema="1" uid="{id}" name="Untitled">
            <driver manifest="driver/Cargo.toml" tick_ns="10000000" memory_bytes="65536" fuel_per_callback="2000000"/>
            </component>"#
            ),
        )
        .unwrap();
        let manifest = draft.path().join("driver/Cargo.toml");
        std::fs::create_dir(manifest.parent().unwrap()).unwrap();
        std::fs::write(
            &manifest,
            "[package]\nname=\"promoted-test\"\nversion=\"0.1.0\"\n[lib]\npath=\"lib.rs\"\n",
        )
        .unwrap();
        std::fs::write(manifest.with_file_name("lib.rs"), "").unwrap();
        let mut editor = Editor::testing(crate::documents::DocumentSession::open(&entry).unwrap());
        editor.preferences.code_editor = None;
        open(&mut editor, &entry, &manifest).unwrap();
        assert!(editor.new_root.as_ref().unwrap().first_save);
        editor.new_root = None;
        editor.begin_create(crate::source::Kind::Scenario);
        assert!(matches!(
            editor.new_root.as_ref().unwrap().after_save,
            Some(crate::app::FirstSaveAction::CreateScenario)
        ));
        editor.new_root = None;
        open(&mut editor, &entry, &manifest).unwrap();
        assert!(!busy(&editor));
        let temp = tempfile::tempdir().unwrap();
        let destination = temp.path().join("saved");
        editor
            .first_save(&destination, "Saved".into(), true, false)
            .unwrap();
        let destination = destination.canonicalize().unwrap();
        let target = editor.code_editor.source_request.as_ref().unwrap();
        assert_eq!(target.owner, destination.join("component.xml"));
        assert_eq!(target.manifest, destination.join("driver/Cargo.toml"));
        assert!(target.manifest.is_file());
        assert_eq!(editor.document().unwrap().header().uid, Some(id));
        assert!(!editor.untitled());
    }

    #[test]
    fn command_arguments_are_literal_and_package_is_always_last() {
        let project = Path::new("/tmp/Robot's `touch nope` $(touch nope); model");
        assert_eq!(
            arguments("--new-window '--label=two words'", Some(project)).unwrap(),
            vec![
                OsString::from("--new-window"),
                OsString::from("--label=two words"),
                project.as_os_str().to_owned()
            ]
        );
        assert_eq!(
            arguments("", Some(project)).unwrap(),
            vec![project.as_os_str().to_owned()]
        );
        assert_eq!(
            arguments("'$(touch nope)' '{project}'", Some(project)).unwrap(),
            vec![
                OsString::from("$(touch nope)"),
                OsString::from("{project}"),
                project.as_os_str().to_owned()
            ]
        );
        for bad in ["'unfinished", "trailing\\", "bad\0argument"] {
            assert!(arguments(bad, Some(project)).is_err());
        }
        let config = configuration_from_fields("/bin/echo", "--argument 'two words'").unwrap();
        let Configuration::Custom {
            executable,
            arguments: args,
        } = config
        else {
            panic!()
        };
        assert_eq!(executable, Path::new("/bin/echo"));
        assert_eq!(
            arguments(&args, Some(project)).unwrap()[..2],
            [OsString::from("--argument"), OsString::from("two words")]
        );
        assert!(configuration_from_fields("/missing/editor", "--argument").is_err());
    }
    #[test]
    fn source_missing_and_unavailable_editor_are_separate_and_keep_source_untouched() {
        let temp = tempfile::tempdir().unwrap();
        let mut session = DocumentSession::create(
            temp.path(),
            Kind::System,
            DefinitionUid::from_bytes([65; 16]).unwrap(),
            "Editor recovery",
        )
        .unwrap();
        session.save().unwrap();
        let mut editor = Editor::testing(session);
        editor.preferences.code_editor =
            Some(Configuration::Application("/missing/Editor.app".into()));
        let source = editor.document().unwrap().source().to_owned();
        let missing = temp.path().join("missing/Cargo.toml");
        let error = external(&mut editor, Path::new("missing.xml"), &missing).unwrap_err();
        assert!(error.contains("Cargo package is missing") && !error.contains("RustRover"));
        assert!(!busy(&editor));
        std::fs::write(
            temp.path().join("Cargo.toml"),
            "[package]\nname='recovery'\nversion='0.0.0'\n",
        )
        .unwrap();
        external(&mut editor, Path::new("missing.xml"), temp.path()).unwrap();
        assert!(busy(&editor));
        assert!(
            editor
                .code_editor
                .chooser
                .as_ref()
                .unwrap()
                .error
                .as_ref()
                .unwrap()
                .contains("application is unavailable")
        );
        cancel(&mut editor);
        assert_eq!(editor.document().unwrap().source(), source);
        assert!(!editor.dirty());
    }
    #[cfg(unix)]
    #[test]
    fn custom_executable_gets_the_actual_package_as_one_argument_from_all_root_kinds() {
        use std::os::unix::fs::PermissionsExt;
        let temp = tempfile::tempdir().unwrap();
        let project = temp.path().join("Cargo package's $(literal) path");
        std::fs::create_dir(&project).unwrap();
        std::fs::write(
            project.join("Cargo.toml"),
            "[package]\nname='editor-proof'\nversion='0.0.0'\n",
        )
        .unwrap();
        let executable = temp.path().join("record editor's command");
        std::fs::write(
            &executable,
            "#!/bin/sh\nprintf '%s' \"$1\" > editor-argument.txt\n",
        )
        .unwrap();
        std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o700)).unwrap();
        let config = Configuration::Custom {
            executable,
            arguments: String::new(),
        };
        for (i, kind) in [Kind::System, Kind::Scene].into_iter().enumerate() {
            let owner = temp.path().join(format!("owner-{i}"));
            std::fs::create_dir(&owner).unwrap();
            let mut session = DocumentSession::create(
                &owner,
                kind,
                DefinitionUid::from_bytes([i as u8 + 1; 16]).unwrap(),
                "Code owner",
            )
            .unwrap();
            session.save().unwrap();
            let mut editor = Editor::testing(session);
            editor.preferences.code_editor = Some(config.clone());
            let marker = project.join("editor-argument.txt");
            if marker.exists() {
                std::fs::remove_file(&marker).unwrap();
            }
            external(&mut editor, Path::new("missing.xml"), &project).unwrap();
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            while editor.code_editor.launch.is_some() {
                poll(&mut editor);
                assert!(std::time::Instant::now() < deadline);
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            assert!(editor.error.is_none(), "{:?}", editor.error);
            // Launch acceptance does not mean an asynchronous editor has finished opening.
            let expected = project
                .canonicalize()
                .unwrap()
                .to_string_lossy()
                .into_owned();
            await_editor_output(&marker, &expected);
            assert!(!editor.dirty());
        }
        // The executable has spaces and an apostrophe. Extra arguments
        // precede the literal package path supplied by Studio.
        let Configuration::Custom { executable, .. } = &config else {
            panic!()
        };
        std::fs::write(
            executable,
            "#!/bin/sh\nprintf '%s\\n' \"$@\" > editor-arguments.txt\n",
        )
        .unwrap();
        let parsed =
            configuration_from_fields(&executable.to_string_lossy(), "--argument 'two words'")
                .unwrap();
        launch(&parsed, &project, true).unwrap();
        await_editor_output(
            &project.join("editor-arguments.txt"),
            &format!("--argument\ntwo words\n{}\n", project.display()),
        );
        let error = launch(
            &Configuration::Custom {
                executable: "/usr/bin/false".into(),
                arguments: String::new(),
            },
            &project,
            true,
        )
        .unwrap_err();
        assert!(error.contains("exited with an error"));
        assert!(validate_executable(&project.join("Cargo.toml")).is_err());
    }
    #[test]
    fn first_open_and_settings_share_one_chooser_and_cancel_preserves_default() {
        let temp = tempfile::tempdir().unwrap();
        let mut session = DocumentSession::create(
            temp.path(),
            Kind::System,
            DefinitionUid::from_bytes([66; 16]).unwrap(),
            "Chooser",
        )
        .unwrap();
        session.save().unwrap();
        let mut editor = Editor::testing(session);
        std::fs::write(
            temp.path().join("Cargo.toml"),
            "[package]\nname='chooser'\nversion='0.0.0'\n",
        )
        .unwrap();
        external(&mut editor, Path::new("missing.xml"), temp.path()).unwrap();
        assert!(
            editor
                .code_editor
                .chooser
                .as_ref()
                .unwrap()
                .project
                .is_some()
        );
        cancel(&mut editor);
        assert_eq!(editor.preferences.code_editor, None);
        choose(&mut editor, None);
        assert!(
            editor
                .code_editor
                .chooser
                .as_ref()
                .unwrap()
                .project
                .is_none()
        );
        crate::workbench::cancel_native_dialog(&mut editor, "code-editor");
        assert!(!busy(&editor));
        assert_eq!(editor.preferences.code_editor, None);
    }
    #[test]
    fn custom_fields_do_not_replace_the_application_selection() {
        let temp = tempfile::tempdir().unwrap();
        let mut session = DocumentSession::create(
            temp.path(),
            Kind::System,
            DefinitionUid::from_bytes([68; 16]).unwrap(),
            "Choice draft",
        )
        .unwrap();
        session.save().unwrap();
        let mut editor = Editor::testing(session);
        let config = Configuration::Application(temp.path().join("Editor.app"));
        choose(&mut editor, Some(config.clone()));
        let form = editor.code_editor.chooser.as_mut().unwrap();
        assert!(
            form.scan.is_some(),
            "Every opening discovers installed applications"
        );
        form.custom = true;
        form.command = "/bin/echo".into();
        assert!(matches!(
            form.configuration(),
            Some(Configuration::Custom { .. })
        ));
        form.custom = false;
        assert_eq!(form.configuration(), Some(config));
        cancel(&mut editor);
        choose(&mut editor, None);
        assert!(editor.code_editor.chooser.as_ref().unwrap().scan.is_some());
        assert!(editor.preferences.code_editor.is_none());
    }
    #[test]
    fn compact_native_chooser_keeps_its_actions_visible_and_custom_drafts_on_resize() {
        let temp = tempfile::tempdir().unwrap();
        let mut session = DocumentSession::create(
            temp.path(),
            Kind::System,
            DefinitionUid::from_bytes([67; 16]).unwrap(),
            "Chooser layout",
        )
        .unwrap();
        session.save().unwrap();
        let mut editor = Editor::testing(session);
        choose(
            &mut editor,
            Some(Configuration::Custom {
                executable: "/bin/echo".into(),
                arguments: "--new-window".into(),
            }),
        );
        let form = editor.code_editor.chooser.as_mut().unwrap();
        form.scan = None;
        form.installed = vec![
            Installed {
                name: "RustRover",
                path: None,
            },
            Installed {
                name: "Visual Studio Code",
                path: None,
            },
            Installed {
                name: "Zed",
                path: None,
            },
        ];
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        ctx.data_mut(|d| {
            d.insert_temp(egui::Id::new("native-tool-window"), true);
            d.insert_temp(egui::Id::new("native-modal-id"), "code-editor".to_owned());
        });
        for size in [
            egui::vec2(560., 600.),
            egui::vec2(420., 360.),
            egui::vec2(560., 600.),
        ] {
            for pass in 0..3 {
                let custom = pass % 2 == 0;
                editor.code_editor.chooser.as_mut().unwrap().custom = custom;
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                        ..Default::default()
                    },
                    |_| show(&ctx, &mut editor),
                );
                fn collect(shape: &egui::Shape, labels: &mut Vec<(String, egui::Rect)>) {
                    match shape {
                        egui::Shape::Text(t) => labels.push((
                            t.galley.job.text.clone(),
                            egui::Rect::from_min_size(t.pos, t.galley.size()),
                        )),
                        egui::Shape::Vec(shapes) => {
                            for s in shapes {
                                collect(s, labels);
                            }
                        }
                        _ => (),
                    }
                }
                let mut labels = Vec::new();
                for clipped in &output.shapes {
                    collect(&clipped.shape, &mut labels);
                }
                output.textures_delta.clear();
                assert!(!labels.iter().any(|(label, _)| label == "Rescan"));
                assert!(labels.iter().any(|(label, _)| label == "Other editor"));
                if size.y >= 600. {
                    for secondary in ["Executable or application path", "Browse…"] {
                        assert_eq!(
                            labels.iter().any(|(label, _)| label == secondary),
                            custom,
                            "{secondary} for the current selection at {size:?}",
                        );
                    }
                }
                for action in ["Save editor", "Cancel"] {
                    let rect = labels.iter().find(|(label, _)| label == action).unwrap().1;
                    assert!(
                        egui::Rect::from_min_size(egui::Pos2::ZERO, size).contains_rect(rect),
                        "{action}: {rect:?} at {size:?}"
                    );
                }
                output.drop_without_applying_deltas();
                assert!(
                    !ctx.data(|d| d.get_temp::<bool>(egui::Id::new("native-modal-refit")))
                        .unwrap_or(false)
                );
                let form = editor.code_editor.chooser.as_ref().unwrap();
                assert_eq!(form.command, "/bin/echo");
                assert_eq!(form.arguments, "--new-window");
            }
        }
    }
}

#[cfg(test)]
mod solid_qualification {
    use super::*;
    fn fixture() -> (tempfile::TempDir, Editor, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        crate::run::testing::copy(
            &PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../tests/fixtures/workbench/imported"),
            dir.path(),
            &crate::bindings::sdk_directory().unwrap(),
        );
        let xml = dir.path().join("component.xml");
        let contents = std::fs::read_to_string(&xml).unwrap();
        std::fs::rename(
            dir.path().join("assets/cube.glb"),
            dir.path().join("assets/cube source.glb"),
        )
        .unwrap();
        std::fs::write(
            &xml,
            contents.replace("assets/cube.glb", "assets/cube source.glb"),
        )
        .unwrap();
        let editor = Editor::testing(crate::documents::DocumentSession::open(dir.path()).unwrap());
        let asset = editor
            .resolved
            .as_ref()
            .unwrap()
            .assets
            .iter()
            .next()
            .unwrap()
            .clone();
        (dir, editor, asset)
    }
    fn save(ctx: &egui::Context, editor: &mut Editor, label: &str) -> Vec<egui::OutputCommand> {
        let draw = |editor: &mut Editor, events| {
            ctx.run_ui(
                egui::RawInput {
                    focused: true,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(700., 800.),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| show(ui.ctx(), editor),
            )
        };
        draw(editor, vec![]).drop_without_applying_deltas();
        let output = draw(editor, vec![]);
        let target = output
            .platform_output
            .accesskit_update
            .as_ref()
            .unwrap()
            .nodes
            .iter()
            .find(|(_, n)| n.label() == Some(label))
            .unwrap()
            .0;
        output.drop_without_applying_deltas();
        let output = draw(
            editor,
            vec![egui::Event::AccessKitActionRequest(
                egui::accesskit::ActionRequest {
                    action: egui::accesskit::Action::Click,
                    target_tree: egui::accesskit::TreeId::ROOT,
                    target_node: target,
                    data: None,
                },
            )],
        );
        let commands = output.platform_output.commands.clone();
        output.drop_without_applying_deltas();
        commands
    }
    #[cfg(unix)]
    #[test]
    fn saved_cad_tool_hands_off_only_the_glb_in_both_launch_modes() {
        use std::os::unix::fs::PermissionsExt;
        let (dir, mut editor, asset) = fixture();
        let code = Configuration::Application("/Applications/RustRover.app".into());
        editor.preferences.code_editor = Some(code.clone());
        let marker = dir.path().join("opened.txt");
        let executable = dir.path().join("CAD tool");
        std::fs::write(
            &executable,
            format!(
                "#!/bin/sh\nprintf '%s\\n' \"$@\" > '{}'\n",
                marker.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o755)).unwrap();
        editor.preferences.solid_editor = Some(Configuration::Custom {
            executable,
            arguments: "--model".into(),
        });
        let original = editor.document().unwrap().digest();
        let source = editor.active.clone().unwrap();
        let step = asset.with_extension("STEP");
        std::fs::write(&step, "CAD source").unwrap();
        assert!(open_solid(&mut editor, &source, &step).is_err());

        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        ctx.enable_accesskit();
        for manual in [false, true] {
            open_solid(&mut editor, &source, &asset).unwrap();
            let form = editor.code_editor.chooser.as_mut().unwrap();
            form.scan = None;
            let target = form.solid.as_mut().unwrap();
            assert_eq!(target.asset, asset);
            target.manual_import = manual;

            let label = if manual {
                "Copy GLB Path & Launch"
            } else {
                "Open File"
            };
            let commands = save(&ctx, &mut editor, label);
            if manual {
                assert!(
                    commands.contains(&egui::OutputCommand::CopyText(asset.display().to_string(),))
                );
            }
            assert!(launching(&editor));
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
            while launching(&editor) {
                poll(&mut editor);
                assert!(std::time::Instant::now() < deadline);
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            assert!(editor.error.is_none(), "{:?}", editor.error);
            let expected = if manual {
                "--model\n".to_owned()
            } else {
                format!("--model\n{}\n", asset.display())
            };
            loop {
                if std::fs::read_to_string(&marker).is_ok_and(|text| text == expected) {
                    break;
                }
                assert!(
                    std::time::Instant::now() < deadline,
                    "CAD did not receive {expected:?}"
                );
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            std::fs::remove_file(&marker).unwrap();
        }
        assert_eq!(editor.preferences.code_editor, Some(code));
        assert_eq!(editor.document().unwrap().digest(), original);
        assert!(!busy(&editor));
    }
    #[test]
    fn cad_chooser_refuses_a_changed_source_before_saving_preference_or_launching() {
        let (dir, mut editor, asset) = fixture();
        let source = editor.active.clone().unwrap();
        open_solid(&mut editor, &source, &asset).unwrap();
        let app = dir.path().join("CAD.app");
        std::fs::create_dir(&app).unwrap();
        let form = editor.code_editor.chooser.as_mut().unwrap();
        form.scan = None;
        form.custom = true;
        form.command = app.display().to_string();
        editor.active = None;
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        ctx.enable_accesskit();
        save(&ctx, &mut editor, "Open File");
        assert!(!launching(&editor));
        assert!(editor.preferences.solid_editor.is_none());
        assert!(
            editor
                .code_editor
                .chooser
                .as_ref()
                .unwrap()
                .error
                .as_ref()
                .unwrap()
                .contains("source changed")
        );
    }
}
