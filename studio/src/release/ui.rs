//! Create a named local release from retained builds and passing Scenario results.
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

use bevy_egui::egui;
use phoxal_tooling::project::Project;

use super::{
    Candidate, ExportContext, ExportStage, artifact_target, evidence::Evidence, export,
    require_name, source,
};
use crate::{
    app::Editor,
    preparation::Job,
    software_check::build,
    ui::{icons::Icon, widgets},
};

pub(crate) const ROUTE: &str = "create-release";

pub(crate) struct State {
    project: Project,
    name: String,
    choices: Vec<Choice>,
    review: Option<Pending<Review>>,
    source: Option<SourceReview>,
    source_error: Option<String>,
    job: Option<Pending<Option<PathBuf>>>,
    outcome: Option<Result<PathBuf, String>>,
    export_cancelled: bool,
    reveal_error: Option<String>,
}

#[derive(Clone, Copy)]
enum Stage {
    ReadReview,
    CheckReview,
    Destination,
    Export(ExportStage),
}

impl Stage {
    fn labels(self) -> (&'static str, &'static str) {
        match self {
            Self::ReadReview => (
                "Checking release contents",
                "Reading the saved Project and pinned sources…",
            ),
            Self::CheckReview => (
                "Checking release contents",
                "Verifying the available builds and Scenario results…",
            ),
            Self::Destination => ("Choose a destination", "Select where to save the ZIP."),
            Self::Export(stage) => (
                "Creating release ZIP",
                match stage {
                    ExportStage::CaptureSources => "Capturing the saved sources…",
                    ExportStage::CheckArtifacts => "Checking the selected artifacts…",
                    ExportStage::WriteArchive => "Writing sources and artifacts to the ZIP…",
                    ExportStage::VerifyInputs => "Verifying inputs before saving the ZIP…",
                },
            ),
        }
    }
}

struct Pending<T> {
    job: Job<T>,
    stage: Arc<Mutex<Stage>>,
    cancellation: Arc<AtomicBool>,
}

impl<T: Send + 'static> Pending<T> {
    fn start(
        initial: Stage,
        work: impl FnOnce(Arc<AtomicBool>, &dyn Fn(Stage)) -> Result<T, String> + Send + 'static,
    ) -> Self {
        let stage = Arc::new(Mutex::new(initial));
        let worker_stage = Arc::clone(&stage);
        // Keep receiving the export's outcome after requesting cancellation.
        // An archive that was already published must still be reported.
        let cancellation = Arc::new(AtomicBool::new(false));
        let worker_cancellation = Arc::clone(&cancellation);
        let job = Job::spawn(move |_| {
            work(worker_cancellation, &|stage| {
                *worker_stage
                    .lock()
                    .unwrap_or_else(|error| error.into_inner()) = stage;
                crate::preparation::wake();
            })
        });
        Self {
            job,
            stage,
            cancellation,
        }
    }

    fn poll(&mut self) -> Option<Result<T, String>> {
        self.job.poll()
    }

    fn show(&self, ui: &mut egui::Ui) {
        if self.cancellation.load(Ordering::Acquire) {
            widgets::progress::status(
                ui,
                "Cancelling export",
                None,
                "Waiting for the export to stop…",
                14.,
            );
            return;
        }
        let stage = *self.stage.lock().unwrap_or_else(|error| error.into_inner());
        let (heading, detail) = stage.labels();
        widgets::progress::status(ui, heading, None, detail, 14.);
        ui.add_space(crate::ui::theme::GAP);
        ui.separator();
    }
}

impl<T> Drop for Pending<T> {
    fn drop(&mut self) {
        self.cancellation.store(true, Ordering::Release);
    }
}

struct Review {
    choices: Vec<Result<BTreeSet<PathBuf>, String>>,
    source: SourceReview,
}

struct SourceReview {
    seal: super::seal::SourceSeal,
    sdk_version: Option<String>,
    project_manifest: PathBuf,
    linked_sources: Vec<LinkedSource>,
}

struct LinkedSource {
    name: String,
    directory: PathBuf,
    include: bool,
}

struct Choice {
    artifact: Candidate,
    selected: bool,
    error: Option<String>,
    dependencies: BTreeSet<PathBuf>,
}

impl Choice {
    fn is_hardware(&self) -> bool {
        matches!(self.artifact, Candidate::Hardware(..))
    }

    fn excluded_dependency<'a>(&self, linked_sources: &'a [LinkedSource]) -> Option<&'a str> {
        linked_sources
            .iter()
            .find(|source| !source.include && self.dependencies.contains(&source.directory))
            .map(|source| source.name.as_str())
    }

    fn show(&mut self, ui: &mut egui::Ui, reviewed: bool, linked_sources: &[LinkedSource]) {
        let excluded = self.excluded_dependency(linked_sources);
        let mut selected = self.selected && excluded.is_none();
        ui.add_enabled(
            reviewed && self.error.is_none() && excluded.is_none(),
            egui::Checkbox::new(&mut selected, self.artifact.label()),
        );
        if excluded.is_none() {
            self.selected = selected;
        }
        let label_offset = ui.spacing().icon_width + ui.spacing().icon_spacing;
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.;
            ui.add_space(label_offset);
            ui.vertical(|ui| self.show_details(ui, selected, excluded));
        });
    }

    fn show_details(&self, ui: &mut egui::Ui, selected: bool, excluded: Option<&str>) {
        if let Some(error) = &self.error {
            ui.colored_label(crate::ui::theme::WARNING.color(), error);
        } else if let Some(name) = excluded {
            ui.weak(format!("Include “{name}” to select this artifact."));
        } else {
            match &self.artifact {
                Candidate::Build(_, capture) => {
                    let (_, target, _) = artifact_target(&capture.artifact);
                    if let Some(target) = target {
                        ui.weak(format!("{target} · Build without Scenario results"));
                    } else {
                        ui.weak("Build without Scenario results");
                    }
                }
                Candidate::Hardware(candidate, report) => {
                    let manifest = candidate.bundle.manifest();
                    let requirements = manifest.gpio_requirements();
                    let architecture = match manifest.target() {
                        phoxal_host::Target::JetsonOrinNano => "ARM64 Linux",
                        phoxal_host::Target::RaspberryPi2B => "ARM32 Linux",
                    };
                    ui.weak(format!("{architecture} · {}", requirements.host))
                        .on_hover_text(&requirements.target);
                    if let Some(report) = report {
                        use phoxal_host::management::HostEnvironment;
                        ui.label(match report.execution.host.environment {
                            HostEnvironment::Physical => "Physical Host test report included",
                            HostEnvironment::Emulated => "Emulated Host test report included",
                            HostEnvironment::Unspecified => {
                                "Test report included · Host environment unspecified"
                            }
                        });
                        #[cfg(unix)]
                        ui.weak(format!(
                            "{} · {} callbacks",
                            crate::workbench::hardware_stop_reason(report.stop_reason),
                            report.execution.callbacks
                        ));
                    } else {
                        ui.weak("No hardware test report included");
                    }
                }
                _ => {}
            }
            if selected && matches!(self.artifact.raspbian_packages(), Ok(Some(_))) {
                ui.weak("Raspberry Pi OS package lock included");
            }
        }
    }
}

pub(crate) fn open(editor: &mut Editor, path: &Path) {
    let result = (|| {
        editor.require_no_design_draft()?;
        if editor.dirty() || editor.has_active_editor_draft() {
            return Err(
                "Save the Project and finish any open edits before creating a release.".into(),
            );
        }
        let project = Project::open(path)?;
        let system = project.require_system()?;
        let mut choices = build::retained(editor, system)
            .into_iter()
            .map(|(target, capture)| Choice {
                artifact: Candidate::Build(target, capture),
                selected: true,
                error: None,
                dependencies: BTreeSet::new(),
            })
            .collect::<Vec<_>>();
        if let Some((capture, report)) = crate::scenario_ui::completed_capture(editor)
            && project.definitions.contains(&capture.scene.root.entry)
            && capture
                .subject_artifact()
                .is_ok_and(|(subject, _, _)| subject.source == system)
        {
            choices.push(Choice {
                artifact: Candidate::Scenario(Evidence { capture, report }),
                selected: true,
                error: None,
                dependencies: BTreeSet::new(),
            });
        }
        #[cfg(unix)]
        if let Some((candidate, report)) =
            crate::workbench::activity::retained_hardware_candidate(editor, system)
        {
            choices.push(Choice {
                artifact: Candidate::Hardware(candidate, report),
                selected: true,
                error: None,
                dependencies: BTreeSet::new(),
            });
        }
        let review = (!choices.is_empty()).then(|| {
            let project = project.clone();
            let artifacts = choices
                .iter()
                .map(|choice| choice.artifact.clone())
                .collect::<Vec<_>>();
            Pending::start(Stage::ReadReview, move |cancel, progress| {
                let frozen = source::Snapshot::capture(&project, &cancel)?;
                let root = crate::resolution::resolve(project.require_system()?)?;
                root.require_valid()?;
                progress(Stage::CheckReview);
                Ok(Review {
                    choices: artifacts
                        .iter()
                        .map(|artifact| {
                            artifact.validate_source(&project, &root, &frozen, &cancel)?;
                            artifact.source_dependencies(&project, &root, &frozen)
                        })
                        .collect(),
                    source: SourceReview {
                        seal: super::seal::SourceSeal::from_snapshot(&project, None, &frozen)?,
                        sdk_version: frozen.sdk.as_ref().map(|sdk| sdk.version.clone()),
                        project_manifest: Path::new("project").join(&frozen.project_manifest),
                        linked_sources: frozen
                            .reference_groups
                            .iter()
                            .map(|(directory, name)| LinkedSource {
                                name: name.clone(),
                                directory: directory.clone(),
                                include: true,
                            })
                            .collect(),
                    },
                })
            })
        });
        Ok(State {
            project,
            name: String::new(),
            choices,
            review,
            source: None,
            source_error: None,
            job: None,
            outcome: None,
            export_cancelled: false,
            reveal_error: None,
        })
    })();
    match result {
        Ok(state) => editor.release = Some(state),
        Err(error) => editor.fail(error),
    }
}

fn linked_sources(state: &State) -> &[LinkedSource] {
    state
        .source
        .as_ref()
        .map_or(&[], |source| &source.linked_sources)
}

fn selected_choices(state: &State) -> impl Iterator<Item = &Choice> {
    let sources = linked_sources(state);
    state
        .choices
        .iter()
        .filter(move |choice| choice.selected && choice.excluded_dependency(sources).is_none())
}

pub(crate) fn cancel(editor: &mut Editor) {
    editor.release = None;
}

pub(crate) fn show(ctx: &egui::Context, editor: &mut Editor) {
    let Some(state) = editor.release.as_mut() else {
        return;
    };
    if let Some(result) = state.review.as_mut().and_then(Pending::poll) {
        state.review = None;
        match result {
            Ok(review) => {
                state.source = Some(review.source);
                for (choice, result) in state.choices.iter_mut().zip(review.choices) {
                    match result {
                        Ok(dependencies) => choice.dependencies = dependencies,
                        Err(error) => {
                            choice.error = Some(error);
                            choice.selected = false;
                        }
                    }
                }
            }
            Err(error) => state.source_error = Some(error),
        }
    }
    if let Some(result) = state.job.as_mut().and_then(Pending::poll) {
        state.export_cancelled = state
            .job
            .as_ref()
            .is_some_and(|job| job.cancellation.load(Ordering::Acquire))
            && matches!(result, Ok(None));
        state.job = None;
        state.outcome = match result {
            Ok(Some(path)) => Some(Ok(path)),
            Ok(None) => None,
            Err(error) => Some(Err(error)),
        };
    }

    let mut open = true;
    let mut close = false;
    widgets::dialog::task_window(ctx, "Create Release")
        .route(ROUTE)
        .open(&mut open)
        .show(ctx, |ui| {
            widgets::dialog::header(ui, Icon::Save, &state.project.name, "Release ZIP");
            if let Some(review) = &state.review {
                review.show(ui);
            } else if let Some(job) = &state.job {
                job.show(ui);
            }
            let done = state.outcome.as_ref().is_some_and(Result::is_ok);
            crate::ui::modal::body_reserving(ui, "create-release-fields", 72., |ui| {
                if let Some(Ok(path)) = &state.outcome {
                    widgets::dialog::notice(
                        ui,
                        widgets::dialog::Tone::Success,
                        "Release created",
                        &path.file_name().unwrap_or(path.as_os_str()).to_string_lossy(),
                    );
                    if let Some(source) = &state.source {
                        if source.linked_sources.iter().any(|source| !source.include) {
                            ui.label("Extract the ZIP and restore the sources listed as reference only in release.json.");
                            ui.weak(format!("Then open {}.", source.project_manifest.display()));
                        } else if source.project_manifest != Path::new("project/project.xml") {
                            ui.weak(format!("After extracting, open {}.", source.project_manifest.display()));
                        }
                    }
                    if let Some(error) = &state.reveal_error {
                        widgets::dialog::notice(ui, widgets::dialog::Tone::Error, "Couldn’t reveal the ZIP", error);
                    }
                    return;
                }
                if state.job.is_some() {
                    ui.weak("Release name");
                    ui.strong(&state.name);
                    widgets::dialog::section(ui, "Selected artifacts");
                    for choice in selected_choices(state) {
                        ui.label(choice.artifact.label());
                    }
                    return;
                }
                widgets::text_field::labeled(ui, "Release name", &mut state.name);
                if !state.name.is_empty() && let Err(error) = require_name(&state.name) {
                    ui.colored_label(crate::ui::theme::WARNING.color(), error);
                }
                show_sources(ui, state);
                let linked_sources = state.source.as_ref().map_or(&[][..], |source| source.linked_sources.as_slice());
                if state.choices.is_empty() {
                    widgets::dialog::section(ui, "Artifacts");
                    ui.label("Build a simulation application in Develop, run a Scenario, or build a candidate in Test → Hardware.");
                }
                let reviewed = state.review.is_none() && state.source_error.is_none();
                for (title, hardware) in [("Simulation artifacts", false), ("Hardware candidate", true)] {
                    let mut choices = state.choices.iter_mut().filter(|choice| choice.is_hardware() == hardware).peekable();
                    if choices.peek().is_some() {
                        widgets::dialog::section(ui, title);
                        for choice in choices {
                            choice.show(ui, reviewed, linked_sources);
                        }
                    }
                }
                if let Some(error) = &state.source_error {
                    widgets::dialog::notice(ui, widgets::dialog::Tone::Error, "Source could not be included", error);
                }
                if let Some(Err(error)) = &state.outcome {
                    widgets::dialog::notice(
                        ui,
                        widgets::dialog::Tone::Error,
                        "Couldn’t create release",
                        error,
                    );
                }
                if state.export_cancelled {
                    ui.weak("Export cancelled. Save Release again to retry.");
                }
            });
            if done && let Some(Ok(path)) = &state.outcome {
                widgets::dialog::footer(ui, |ui| {
                    close = widgets::button::action(ui, "Close", widgets::Action::Primary, true)
                        .clicked();
                    let label = if cfg!(target_os = "macos") { "Reveal in Finder" } else { "Show in Folder" };
                    if widgets::button::action(ui, label, widgets::Action::Ordinary, true)
                        .on_hover_text(path.display().to_string())
                        .clicked()
                    {
                        state.reveal_error = reveal(path).err().map(|error| error.to_string());
                    }
                });
                return;
            }
            let can_export = state.job.is_none()
                && state.review.is_none()
                && state.source_error.is_none()
                && require_name(&state.name).is_ok()
                && selected_choices(state).next().is_some();
            let actions = widgets::dialog::Footer {
                accept: if state.job.is_some() { "" } else { "Save Release…" },
                enabled: can_export,
                dismiss: match &state.job {
                    Some(job) if job.cancellation.load(Ordering::Acquire) => "",
                    Some(_) => "Cancel export",
                    None => "Cancel",
                },
                remove: None,
            }
            .show(ui);
            if actions.dismiss {
                if let Some(job) = &state.job {
                    job.cancellation.store(true, Ordering::Release);
                } else {
                    close = true;
                }
            }
            if actions.accept {
                choose_output(state);
            }
        });
    if close || !open {
        cancel(editor);
    }
}

fn show_sources(ui: &mut egui::Ui, state: &mut State) {
    let Some(source) = &mut state.source else {
        return;
    };
    let library = state
        .project
        .library
        .as_ref()
        .filter(|pin| !pin.definitions.is_empty());
    if source.sdk_version.is_none() && source.linked_sources.is_empty() && library.is_none() {
        return;
    }
    widgets::dialog::section(ui, "Sources to include");
    if let Some(library) = library {
        let count = library.definitions.len();
        let noun = if count == 1 {
            "dependency"
        } else {
            "dependencies"
        };
        ui.label(format!(
            "Library {} · {count} pinned {noun}",
            library.release.tag()
        ))
        .on_hover_text(library.release.commit());
    }
    if let Some(version) = &source.sdk_version {
        ui.label(format!("Phoxal SDK {version}"));
    }
    for linked in &mut source.linked_sources {
        ui.horizontal(|ui| {
            let include = ui
                .checkbox(&mut linked.include, &linked.name)
                .on_hover_text(format!(
                    "{}\nClear to record this source as reference only.",
                    linked.directory.display()
                ));
            if include.changed() {
                widgets::dialog::refit(ui.ctx());
            }
            if !linked.include {
                ui.weak("· Reference only")
                    .on_hover_text("The ZIP records where to restore these files.");
            }
        });
    }
}

fn reveal(path: &Path) -> std::io::Result<()> {
    use std::{io, process::Command};
    if !path.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "The release ZIP has moved.",
        ));
    }
    #[cfg(target_os = "macos")]
    let command = Command::new("/usr/bin/open").arg("-R").arg(path).spawn();
    #[cfg(target_os = "windows")]
    let command = Command::new("explorer.exe")
        .arg("/select,")
        .arg(path)
        .spawn();
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let command = Command::new("xdg-open")
        .arg(path.parent().unwrap_or(Path::new(".")))
        .spawn();
    command.map(|_| ())
}

fn choose_output(state: &mut State) {
    let Ok(name) = require_name(&state.name) else {
        return;
    };
    let Some(reviewed_source) = state.source.as_ref().map(|source| source.seal.clone()) else {
        return;
    };
    let name = name.to_owned();
    let filename = name.replace(['/', '\\', ':'], "_");
    let project = state.project.clone();
    let sources = linked_sources(state);
    let reference_only = sources
        .iter()
        .filter(|source| !source.include)
        .map(|source| source.directory.clone())
        .collect::<Vec<_>>();
    let artifacts = selected_choices(state)
        .map(|choice| choice.artifact.clone())
        .collect::<Vec<_>>();
    state.outcome = None;
    state.export_cancelled = false;
    #[cfg(target_os = "macos")]
    let lease = crate::native_menu::begin_dialog();
    let picker = rfd::AsyncFileDialog::new()
        .set_title("Save Project release")
        .set_file_name(format!("{filename}.zip"))
        .add_filter("ZIP archive", &["zip"])
        .save_file();
    state.job = Some(Pending::start(
        Stage::Destination,
        move |cancel, progress| {
            let path = {
                #[cfg(target_os = "macos")]
                let _lease = lease;
                bevy::tasks::futures_lite::future::block_on(picker)
                    .map(|file| file.path().to_path_buf())
            };
            if let Some(path) = &path {
                let result = export(
                    &project,
                    &name,
                    &artifacts,
                    &reference_only,
                    path,
                    ExportContext {
                        reviewed_source: Some(&reviewed_source),
                        cancel: &cancel,
                        progress: &|stage| progress(Stage::Export(stage)),
                    },
                );
                if result.is_err() && cancel.load(Ordering::Acquire) {
                    return Ok(None);
                }
                result?;
            }
            Ok(path)
        },
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pending_export_can_report_publication_after_a_cancellation_request() {
        use std::{
            sync::mpsc,
            time::{Duration, Instant},
        };

        let (resume, worker) = mpsc::channel();
        let publication = PathBuf::from("review.zip");
        let expected = publication.clone();
        let mut pending = Pending::start(
            Stage::Export(ExportStage::VerifyInputs),
            move |cancel, _| {
                worker.recv_timeout(Duration::from_secs(2)).unwrap();
                assert!(cancel.load(Ordering::Acquire));
                Ok(Some(publication))
            },
        );
        pending.cancellation.store(true, Ordering::Release);
        resume.send(()).unwrap();

        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            if let Some(result) = pending.poll() {
                assert_eq!(result.unwrap(), Some(expected));
                break;
            }
            assert!(
                Instant::now() < deadline,
                "release worker did not report its outcome"
            );
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}
