//! Build the active System's simulation application from applied authored source.
#[cfg(test)]
mod qualification;

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::Ordering,
        mpsc::{self, Receiver},
    },
    time::Duration,
};

use super::{CheckInputs, Job, RustFreshness, RustStatus, SourceDigest, Target};
use crate::{
    app::Editor,
    linux_setup,
    powered::{
        BuildFailure, PREPARATION_REPORT_CAPACITY, PreparationUpdate,
        build::{
            DiagnosticOrigin, LinuxReadiness,
            standalone::{self, SimulationTarget},
        },
    },
    resolution::{self, Overlay, ResolvedRoot},
    source::Environment,
    ui::{icons::Icon, theme, widgets},
};
use bevy_egui::egui;

mod output;
pub(crate) use output::{close_output, open_output, show_output};

pub(crate) const OUTPUT_ROUTE: &str = "simulation-build-output";

#[derive(Default)]
pub(super) struct State {
    owner: Option<PathBuf>,
    pending: Option<Pending>,
    results: BTreeMap<Selection, Attempts>,
    output: Option<Selection>,
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
struct BuildScope {
    owner: PathBuf,
    system: PathBuf,
}

impl BuildScope {
    fn current(editor: &Editor) -> Option<(Self, SourceDigest)> {
        let (target, source) = Target::current(editor)?;
        let owner = editor.session.as_ref()?.workspace_owner().to_path_buf();
        Some((
            Self {
                owner,
                system: target.system,
            },
            source,
        ))
    }
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Selection {
    system: BuildScope,
    target: SimulationTarget,
}

impl Selection {
    fn current(editor: &Editor, system: BuildScope) -> Self {
        let state = &editor.software_check.build;
        if let Some(pending) = state
            .pending
            .as_ref()
            .filter(|pending| pending.selection.system == system)
        {
            return pending.selection.clone();
        }
        let target = managed_target(editor).unwrap_or_default();
        Self { system, target }
    }
}

impl State {
    fn reconcile_owner(&mut self, owner: Option<&Path>) {
        if self.owner.as_deref() == owner {
            return;
        }
        if let Some(pending) = &self.pending {
            pending.request_cancel();
        }
        self.owner = owner.map(Path::to_path_buf);
        self.results.clear();
        self.output = None;
    }

    fn owns(&self, scope: &BuildScope) -> bool {
        self.owner.as_deref() == Some(scope.owner.as_path())
    }

    fn result(&self, selection: &Selection) -> Option<&Attempts> {
        self.results.get(selection)
    }

    fn result_mut(&mut self, selection: &Selection) -> Option<&mut Attempts> {
        self.results.get_mut(selection)
    }

    fn attempt(&self, selection: &Selection) -> AttemptStatus {
        if let Some(pending) = self
            .pending
            .as_ref()
            .filter(|pending| &pending.selection == selection)
        {
            if pending.cancel_requested() {
                return AttemptStatus::Canceling;
            }
            return AttemptStatus::Building(pending.stage());
        }
        match self
            .result(selection)
            .and_then(|attempts| attempts.latest.as_ref())
        {
            Some(Completed::Succeeded) => AttemptStatus::Succeeded,
            Some(Completed::Failed(_)) => AttemptStatus::Failed,
            Some(Completed::Canceled) => AttemptStatus::Canceled,
            None => AttemptStatus::Idle,
        }
    }
}

#[derive(Default)]
struct Attempts {
    last_success: Option<Successful>,
    latest: Option<Completed>,
}

impl Attempts {
    fn failure(&self) -> Option<&Failure> {
        match &self.latest {
            Some(Completed::Failed(failure)) => Some(failure),
            _ => None,
        }
    }
}

enum Completed {
    Succeeded,
    Failed(Failure),
    Canceled,
}

#[derive(Clone, Copy)]
enum AttemptStatus {
    Idle,
    Building(BuildStage),
    Canceling,
    Canceled,
    Failed,
    Succeeded,
}

struct Pending {
    selection: Selection,
    job: Job<standalone::Capture>,
    updates: Mutex<Receiver<PreparationUpdate>>,
    stage: Arc<Mutex<BuildStage>>,
}

#[derive(Clone, Copy)]
enum BuildStage {
    Source,
    Environment(linux_setup::Stage),
    Application(standalone::BuildStage),
}

impl BuildStage {
    fn status(self) -> &'static str {
        match self {
            Self::Source => "Checking inputs…",
            Self::Environment(linux_setup::Stage::Download { .. }) => "Downloading environment…",
            Self::Environment(linux_setup::Stage::DownloadPi { .. }) => "Downloading Pi files…",
            Self::Environment(linux_setup::Stage::DownloadPiRuntime { .. }) => {
                "Downloading Pi runtime…"
            }
            Self::Environment(linux_setup::Stage::PiToolchain) => "Installing build tools…",
            Self::Environment(linux_setup::Stage::PiRuntime) => "Preparing Pi runtime…",
            Self::Environment(_) => "Preparing environment…",
            Self::Application(standalone::BuildStage::CaptureInputs) => "Capturing inputs…",
            Self::Application(standalone::BuildStage::BuildApplication) => "Building…",
            Self::Application(standalone::BuildStage::VerifyInputs) => "Verifying inputs…",
        }
    }

    fn label(self) -> std::borrow::Cow<'static, str> {
        match self {
            Self::Source => "Checking build inputs…",
            Self::Environment(stage) => return stage.label(),
            Self::Application(stage) => stage.label(),
        }
        .into()
    }
}

impl Pending {
    fn request_cancel(&self) {
        self.job.cancelled.store(true, Ordering::Release);
    }

    fn cancel_requested(&self) -> bool {
        self.job.cancelled.load(Ordering::Acquire)
    }

    fn stage(&self) -> BuildStage {
        *self.stage.lock().unwrap_or_else(|error| error.into_inner())
    }
}

struct Successful {
    source: SourceDigest,
    capture: Arc<standalone::Capture>,
    inputs: CheckInputs,
    rust: RustFreshness,
    checked_revision: Option<(u64, bool)>,
}

struct Failure {
    message: String,
    compiler: Option<BuildFailure>,
}

impl Successful {
    fn source_matches(
        &mut self,
        source: SourceDigest,
        root: Option<&ResolvedRoot>,
        revision: u64,
    ) -> bool {
        if self.source != source {
            return false;
        }
        if let Some((checked, matches)) = self.checked_revision
            && checked == revision
        {
            return matches;
        }
        let matches = root.is_some_and(|root| {
            if root.entry == self.capture.root.entry {
                self.capture.source_matches(root)
            } else {
                self.inputs.current(root)
            }
        });
        self.checked_revision = Some((revision, matches));
        matches
    }
}

pub(crate) fn building(editor: &Editor) -> bool {
    editor.software_check.build.pending.is_some()
}

fn managed_target(editor: &Editor) -> Option<SimulationTarget> {
    SimulationTarget::managed(editor.resolved.as_ref()?, &editor.occurrence)
}

pub(super) fn poll(editor: &mut Editor) {
    let scope = BuildScope::current(editor)
        .map(|(system, source)| (Selection::current(editor, system), source));
    let owner = editor
        .session
        .as_ref()
        .map(|session| session.workspace_owner());
    let root = editor.resolved.as_ref();
    let state = &mut editor.software_check.build;
    state.reconcile_owner(owner);
    if let Some((selection, source)) = &scope
        && let Some(success) = state
            .result_mut(selection)
            .and_then(|attempts| attempts.last_success.as_mut())
        && success.source_matches(*source, root, editor.revision)
    {
        success.rust.poll();
    }
    let Some(result) = state
        .pending
        .as_mut()
        .and_then(|pending| pending.job.poll())
    else {
        return;
    };
    let pending = state.pending.take().expect("polling the pending build");
    if !state.owns(&pending.selection.system) {
        return;
    }
    let canceled = pending.cancel_requested();
    let Pending {
        selection, updates, ..
    } = pending;
    let attempts = state.results.entry(selection).or_default();
    if canceled {
        attempts.latest = Some(Completed::Canceled);
        return;
    }
    match result {
        Ok(capture) => {
            let source = capture.root.root().digest();
            let inputs = CheckInputs::capture(&capture.root);
            let rust = RustFreshness::new(capture.artifact.rust_inputs());
            attempts.latest = Some(Completed::Succeeded);
            attempts.last_success = Some(Successful {
                source,
                capture: Arc::new(capture),
                inputs,
                rust,
                checked_revision: None,
            });
        }
        Err(message) => {
            let compiler = updates
                .into_inner()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .try_iter()
                .find_map(|update| match update {
                    PreparationUpdate::BuildFailed(failure) => Some(failure),
                    PreparationUpdate::Metadata(_) => None,
                });
            attempts.latest = Some(Completed::Failed(Failure { message, compiler }));
        }
    }
}

fn start(editor: &mut Editor, selection: Selection, setup: Option<linux_setup::SetupPlan>) {
    if building(editor) {
        return;
    }
    super::compatibility::cancel(editor);
    super::semantic::cancel(editor);
    let Some(session) = &editor.session else {
        return;
    };
    let overlay: Overlay = session
        .files()
        .iter()
        .map(|(path, file)| (path.clone(), file.document.clone()))
        .collect();
    let system = selection.system.system.clone();
    let target = selection.target;
    let (report, updates) = mpsc::sync_channel(PREPARATION_REPORT_CAPACITY);
    let stage = Arc::new(Mutex::new(BuildStage::Source));
    let progress = Arc::clone(&stage);
    let job = Job::spawn(move |cancel| {
        let root = resolution::resolve_with(system, &overlay)?;
        let build = standalone::Build::for_target(
            root,
            Environment::DEFAULT_SCENE_STEP_NS,
            target,
            &cancel,
        )?;
        let update = |stage| {
            *progress.lock().unwrap_or_else(|error| error.into_inner()) = stage;
            crate::preparation::wake();
        };
        if let Some(setup) = setup {
            setup.install(&cancel, |stage| update(BuildStage::Environment(stage)))?;
        }
        build.prepare(&cancel, Some(&report), |stage| {
            update(BuildStage::Application(stage))
        })
    });
    let state = &mut editor.software_check.build;
    state.reconcile_owner(Some(&selection.system.owner));
    if editor.preferences.build_output_on_start {
        state.output = Some(selection.clone());
    }
    state.pending = Some(Pending {
        selection,
        job,
        updates: Mutex::new(updates),
        stage,
    });
}

fn cancel(editor: &mut Editor, selection: &Selection) {
    if let Some(pending) = editor.software_check.build.pending.as_ref()
        && &pending.selection == selection
    {
        pending.request_cancel();
    }
}

/// Both the menu and Build Output start the same target under the same conditions.
struct BuildCommand {
    blocked: Option<String>,
    setup: Option<linux_setup::SetupPlan>,
}

impl BuildCommand {
    fn for_target(editor: &Editor, target: SimulationTarget) -> Self {
        let blocked = if !linux_setup::supported() {
            Some("This target requires an Apple silicon Mac.")
        } else if !editor.editable() || crate::try_system::active(editor) {
            Some("Open the editable System to build its application.")
        } else if editor.edit_in_progress() {
            Some("Apply or cancel the current edit before building.")
        } else if crate::cache_ui::busy(editor) {
            Some("Wait for cache maintenance to finish.")
        } else if editor.software_check.pending.is_some()
            || super::hardware::running(editor)
            || building(editor)
        {
            Some("Wait for the active build or check to finish.")
        } else {
            None
        };
        if let Some(blocked) = blocked {
            return Self {
                blocked: Some(blocked.into()),
                setup: None,
            };
        }
        match target.readiness() {
            Ok(LinuxReadiness::Ready) => Self {
                blocked: None,
                setup: None,
            },
            Ok(LinuxReadiness::Setup(setup)) => Self {
                blocked: None,
                setup: Some(setup),
            },
            Err(error) => Self {
                blocked: Some(error),
                setup: None,
            },
        }
    }

    fn notice(&self) -> Option<&str> {
        self.blocked
            .as_deref()
            .or_else(|| self.setup.map(linux_setup::SetupPlan::download_notice))
    }

    fn label(&self, attempt: AttemptStatus) -> &'static str {
        if self.setup.is_some() {
            return "Prepare and Build";
        }
        match attempt {
            AttemptStatus::Failed | AttemptStatus::Canceled => "Retry Build",
            _ => "Build Simulation",
        }
    }

    fn launch(&self, editor: &mut Editor, selection: Selection) {
        if self.blocked.is_none() {
            start(editor, selection, self.setup);
        }
    }
}

pub(crate) fn show(ui: &mut egui::Ui, editor: &mut Editor) {
    let Some((system, _)) = BuildScope::current(editor) else {
        return;
    };
    let selection = editor.software_check.build.pending.as_ref().map_or_else(
        || Selection::current(editor, system),
        |pending| pending.selection.clone(),
    );
    widgets::submenu::section(ui, "Simulation target");
    egui::Frame::NONE
        .inner_margin(egui::Margin {
            left: 10,
            right: 10,
            ..egui::Margin::ZERO
        })
        .show(ui, |ui| ui.label(selection.target.label()));
    widgets::submenu::separator(ui);
    let attempt = editor.software_check.build.attempt(&selection);
    match attempt {
        AttemptStatus::Building(_) | AttemptStatus::Canceling => progress(ui, attempt),
        _ => {
            let command = BuildCommand::for_target(editor, selection.target);
            if let Some(note) = command.notice() {
                egui::Frame::NONE
                    .inner_margin(egui::Margin::symmetric(10, 4))
                    .show(ui, |ui| {
                        ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                            ui.weak(note);
                        });
                    });
            }
            if widgets::submenu::command(
                ui,
                Icon::Hardware,
                command.label(attempt),
                "",
                command.blocked.is_none(),
                "Build this System’s simulation application with a 2 ms step.",
            ) {
                command.launch(editor, selection.clone());
            }
        }
    }
    widgets::submenu::separator(ui);
    if widgets::submenu::command(
        ui,
        Icon::FileCode,
        "Build Output…",
        "",
        true,
        "Inspect progress, diagnostics and the last successful application.",
    ) {
        editor.software_check.build.output = Some(selection.clone());
    }
    if matches!(attempt, AttemptStatus::Building(_))
        && widgets::submenu::command(
            ui,
            Icon::Stop,
            "Cancel Build",
            "",
            true,
            "Cancel this simulation build.",
        )
    {
        cancel(editor, &selection);
    }
}

fn progress(ui: &mut egui::Ui, attempt: AttemptStatus) {
    let (heading, detail) = match attempt {
        AttemptStatus::Building(stage) => ("Build in progress", stage.label()),
        AttemptStatus::Canceling => ("Canceling build…", "Waiting for the build to stop.".into()),
        _ => return,
    };
    widgets::progress::status(ui, heading, None, &detail, 14.);
}

fn artifact_status(
    ctx: &egui::Context,
    editor: &mut Editor,
    selection: &Selection,
    source: SourceDigest,
) -> Option<RustStatus> {
    let success = editor
        .software_check
        .build
        .result_mut(selection)?
        .last_success
        .as_mut()?;
    if !success.source_matches(source, editor.resolved.as_ref(), editor.revision) {
        return Some(RustStatus::Outdated);
    }
    ctx.request_repaint_after(Duration::from_secs(1));
    Some(success.rust.status())
}

impl RustStatus {
    fn artifact_label(self) -> &'static str {
        match self {
            Self::Verified => "Current",
            Self::Checking => "Checking…",
            Self::Outdated => "Outdated",
        }
    }
}

pub(crate) fn status(ctx: &egui::Context, editor: &mut Editor, show_idle: bool) -> Option<String> {
    let (system, source) = BuildScope::current(editor)?;
    let selection = Selection::current(editor, system);
    let status = match editor.software_check.build.attempt(&selection) {
        AttemptStatus::Idle if show_idle => "Not built",
        AttemptStatus::Idle => return None,
        AttemptStatus::Building(stage) => stage.status(),
        AttemptStatus::Canceling => "Canceling…",
        AttemptStatus::Canceled => "Canceled",
        AttemptStatus::Failed => "Build failed",
        AttemptStatus::Succeeded => {
            artifact_status(ctx, editor, &selection, source)?.artifact_label()
        }
    };
    Some(format!("{} · {status}", selection.target.label()))
}

fn show_failure(ui: &mut egui::Ui, failure: &Failure) {
    let Some(compiler) = &failure.compiler else {
        widgets::dialog::notice(
            ui,
            widgets::dialog::Tone::Error,
            "Simulation build failed",
            &failure.message,
        );
        return;
    };
    let output = compiler
        .output
        .trim_start_matches("Run build failed:\n")
        .trim();
    let show_in_notice = failure.message == compiler.output
        && compiler.diagnostics.is_empty()
        && !compiler.truncated
        && !output.is_empty()
        && output.len() <= 320
        && !output.contains('\n');
    let detail = if show_in_notice {
        output
    } else if failure.message == compiler.output {
        "Review the compiler diagnostics and build again."
    } else {
        &failure.message
    };
    widgets::dialog::notice(
        ui,
        widgets::dialog::Tone::Error,
        "Simulation build failed",
        detail,
    );
    for diagnostic in compiler.diagnostics.iter().take(4) {
        ui.colored_label(theme::ERROR.color(), &diagnostic.message);
        if let Some(file) = &diagnostic.file {
            let path = match &diagnostic.origin {
                DiagnosticOrigin::Authored(code) => {
                    if code.editable {
                        ui.weak(&code.label);
                    } else {
                        ui.weak(format!("{} · Read-only", code.label));
                    }
                    code.manifest
                        .parent()
                        .and_then(|package| file.strip_prefix(package).ok())
                        .unwrap_or(file)
                }
                DiagnosticOrigin::Generated => {
                    ui.weak("Generated build source");
                    file.as_path()
                }
                DiagnosticOrigin::Unattributed => {
                    ui.weak("No registered authored package for this diagnostic.");
                    file.as_path()
                }
            };
            let location = if diagnostic.line == 0 {
                path.display().to_string()
            } else {
                format!(
                    "{}:{}:{}",
                    path.display(),
                    diagnostic.line,
                    diagnostic.column
                )
            };
            ui.monospace(location)
                .on_hover_text(file.display().to_string());
        }
    }
    widgets::diagnostics::disclosure(
        ui,
        if show_in_notice {
            "Build details"
        } else {
            "Compiler output"
        },
        output,
    );
}

pub(crate) fn retained(
    editor: &Editor,
    system: &Path,
) -> Vec<(SimulationTarget, Arc<standalone::Capture>)> {
    let Some(session) = &editor.session else {
        return Vec::new();
    };
    editor
        .software_check
        .build
        .results
        .iter()
        .filter_map(|(selection, attempts)| {
            let success = attempts.last_success.as_ref()?;
            (selection.system.owner == session.workspace_owner()
                && selection.system.system == system
                && success.capture.root.entry == system)
                .then(|| (selection.target, Arc::clone(&success.capture)))
        })
        .collect()
}

#[cfg(test)]
mod diagnostic_qualification {
    use super::*;
    use std::{fs, time::Instant};

    fn build_failure(editor: &mut Editor) -> &BuildFailure {
        let selection = Selection::current(editor, BuildScope::current(editor).unwrap().0);
        start(editor, selection.clone(), None);
        let deadline = Instant::now() + Duration::from_secs(240);
        while building(editor) {
            assert!(
                Instant::now() < deadline,
                "the managed simulation build did not finish"
            );
            poll(editor);
            std::thread::sleep(Duration::from_millis(5));
        }
        let failure = editor
            .software_check
            .build
            .result(&selection)
            .unwrap()
            .failure()
            .unwrap();
        failure.compiler.as_ref().expect(&failure.message)
    }

    #[test]
    #[ignore = "requires the managed Linux builder"]
    fn behavior_error_opens_its_registered_package_with_an_external_rust_target() {
        const EXAMPLE: &str = "examples/getting-started/button-indicator";
        let scratch = tempfile::tempdir().unwrap();
        let folder = scratch.path().canonicalize().unwrap();
        crate::run::testing::copy_repository_paths(&folder, &[EXAMPLE]);
        let project = folder.join(EXAMPLE);
        let behavior = project.join("behaviors/indicator/behavior.xml");
        let manifest = behavior.with_file_name("Cargo.toml");
        let source = project.join("authored_rust.rs");
        let ordinary = behavior.with_file_name("src/lib.rs");
        let working = fs::read_to_string(&ordinary).unwrap();
        let marker = "deliberate indicator Behavior compiler error";
        fs::write(&source, format!("{working}\ncompile_error!({marker:?});\n")).unwrap();
        let original_manifest = fs::read_to_string(&manifest).unwrap();
        fs::write(
            &manifest,
            format!("{original_manifest}\n[lib]\npath = {source:?}\n"),
        )
        .unwrap();

        let spare = project.join("behaviors/spare/behavior.xml");
        fs::create_dir_all(spare.with_file_name("src")).unwrap();
        let spare_uid = phoxal::model::identity::DefinitionUid::from_bytes([243; 16]).unwrap();
        fs::write(
            &spare,
            format!(r#"<behavior schema="1" uid="{spare_uid}" name="Spare" entry="Indicator"/>"#),
        )
        .unwrap();
        fs::write(spare.with_file_name("src/lib.rs"), working).unwrap();
        fs::write(
            spare.with_file_name("Cargo.toml"),
            original_manifest.replace(
                "phoxal-button-indicator-behavior",
                "phoxal-build-diagnostic-spare",
            ),
        )
        .unwrap();
        let system_file = project.join("system.xml");
        let system = fs::read_to_string(&system_file).unwrap().replace(
            "</system>",
            "  <behavior id=\"spare\" path=\"behaviors/spare/behavior.xml\"/>\n</system>",
        );
        fs::write(&system_file, system).unwrap();
        let project_file = project.join("project.xml");
        let project_manifest = fs::read_to_string(&project_file).unwrap().replace(
            "</project>",
            "  <definition path=\"behaviors/spare/behavior.xml\"/>\n</project>",
        );
        fs::write(&project_file, project_manifest).unwrap();

        let mut editor =
            Editor::testing(crate::documents::DocumentSession::open(&system_file).unwrap());
        let compiler = build_failure(&mut editor);
        assert!(
            compiler
                .diagnostics
                .iter()
                .any(|error| error.message == marker && error.file.as_ref() == Some(&source))
        );
        let code = compiler
            .editable_source()
            .expect("the failing authored Behavior offers Open Code");
        assert_eq!(code.manifest, manifest);
        assert_eq!(code.source, behavior);
        assert_eq!(code.label, "Behavior · Indicator");

        let ctx = crate::ui_qualification::context();
        crate::ui_qualification::click(&ctx, &mut editor, "Develop");
        open_output(&mut editor);
        let window = egui::vec2(1024., 640.);
        crate::ui_qualification::frame_size(&ctx, &mut editor, vec![], window);
        let labels = crate::ui_qualification::frame_size(&ctx, &mut editor, vec![], window);
        let open = labels["Open Code…"];
        let retry = labels["Retry Build"];
        assert!(open.x > retry.x && (open.y - retry.y).abs() < 1.);
    }

    #[test]
    #[ignore = "requires the managed Linux builder"]
    fn controller_error_opens_its_rust_package_with_the_system_owner() {
        const EXAMPLE: &str = "examples/getting-started/light-strip";
        let scratch = tempfile::tempdir().unwrap();
        let folder = scratch.path().canonicalize().unwrap();
        crate::run::testing::copy_repository_paths(&folder, &[EXAMPLE]);
        let project = folder.join(EXAMPLE);
        let system = project.join("panel.system.xml");
        let manifest = project.join("controller/Cargo.toml");
        let source = project.join("controller/src/lib.rs");
        let working = fs::read_to_string(&source).unwrap();
        let marker = "deliberate panel Controller compiler error";
        fs::write(&source, format!("{working}\ncompile_error!({marker:?});\n")).unwrap();

        let mut editor = Editor::testing(crate::documents::DocumentSession::open(&system).unwrap());
        let compiler = build_failure(&mut editor);
        assert!(
            compiler
                .diagnostics
                .iter()
                .any(|error| error.message == marker && error.file.as_ref() == Some(&source))
        );
        let code = compiler
            .editable_source()
            .expect("the failing authored Controller offers Open Code");
        assert_eq!(code.manifest, manifest);
        assert_eq!(code.source, system);
        assert_eq!(code.label, "Controller · Light panel");
    }
}
