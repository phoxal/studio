//! Debounced local-source checks. This never captures, admits or replaces a Scene Run.
use crate::{app::Editor, powered::build, preparation::Job};
use phoxal::model::identity::SourceDigest;
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

struct ResultRecord {
    inputs: build::CheckedInputs,
    source: SourceDigest,
    error: Option<String>,
    changed: bool,
    output: String,
    finished: Instant,
}
struct FailedCheck {
    snapshot: Option<Snapshot>,
    message: String,
    source: SourceDigest,
    finished: Instant,
}
struct PendingCheck {
    path: PathBuf,
    source: SourceDigest,
    job: Job<ResultRecord>,
    setup_stage: Arc<Mutex<Option<crate::linux_setup::Stage>>>,
}
#[derive(Clone, PartialEq, Eq)]
struct Snapshot {
    source: SourceDigest,
    files: Result<[u8; 32], String>,
}
struct Observation {
    snapshot: Snapshot,
    changed_at: Instant,
    attempted: Option<Snapshot>,
}
#[derive(Default)]
pub struct State {
    records: BTreeMap<PathBuf, ResultRecord>,
    job: Option<PendingCheck>,
    watch: Option<(PathBuf, Job<Snapshot>)>,
    observations: BTreeMap<PathBuf, Observation>,
    last_watch: Option<Instant>,
    errors: BTreeMap<PathBuf, FailedCheck>,
}
pub(crate) fn building(editor: &Editor) -> bool {
    editor.driver_checks.job.is_some()
}
pub fn checking(editor: &Editor) -> bool {
    editor
        .driver_checks
        .job
        .as_ref()
        .is_some_and(|job| Some(&job.path) == editor.active.as_ref())
}
pub(crate) fn setup_stage(editor: &Editor) -> Option<crate::linux_setup::Stage> {
    let check = editor.driver_checks.job.as_ref()?;
    if Some(&check.path) != editor.active.as_ref() {
        return None;
    }
    *check
        .setup_stage
        .lock()
        .unwrap_or_else(|error| error.into_inner())
}

pub(crate) fn needs_setup() -> bool {
    matches!(
        build::managed_check_readiness(),
        Ok(build::LinuxReadiness::Setup(_))
    )
}
pub fn status(editor: &Editor) -> &'static str {
    if checking(editor) {
        return if setup_stage(editor).is_some() {
            "Preparing build environment"
        } else {
            "Checking"
        };
    }
    if editor.run.code_out_of_date
        && editor.run.state.prepared.as_ref().is_some_and(|p| {
            p.powered.hosts.values().any(|h| {
                h.slots
                    .iter()
                    .any(|s| Some(&s.driver.source) == editor.active.as_ref())
            })
        })
    {
        return "Run using older code";
    }
    let Some(path) = &editor.active else {
        return "Not checked";
    };
    if let Some(failure) = editor.driver_checks.errors.get(path) {
        return if failure_stale(editor, failure) {
            "Changes detected"
        } else {
            "Check failed"
        };
    }
    let Some(record) = editor.driver_checks.records.get(path) else {
        return "Not checked";
    };
    if record.changed
        || editor
            .document()
            .is_none_or(|d| d.digest() != record.source)
    {
        "Changes detected"
    } else if record.error.is_some() {
        "Check failed"
    } else {
        "Last check passed"
    }
}
pub fn error(editor: &Editor) -> Option<&str> {
    let path = editor.active.as_ref()?;
    editor
        .driver_checks
        .errors
        .get(path)
        .map(|failure| failure.message.as_str())
        .or_else(|| editor.driver_checks.records.get(path)?.error.as_deref())
}
fn failure_stale(editor: &Editor, failure: &FailedCheck) -> bool {
    editor
        .document()
        .is_none_or(|d| d.digest() != failure.source)
        || editor
            .active
            .as_ref()
            .and_then(|path| editor.driver_checks.observations.get(path))
            .zip(failure.snapshot.as_ref())
            .is_some_and(|(observed, checked)| &observed.snapshot != checked)
}
/// The latest result survives edits, cancellation and in-progress checks. It is never Run authority.
pub(crate) struct Report<'a> {
    pub output: &'a str,
    pub passed: bool,
    pub stale: bool,
    pub age: Duration,
}
pub(crate) fn report(editor: &Editor) -> Option<Report<'_>> {
    let path = editor.active.as_ref()?;
    let current = editor.document()?.digest();
    let observed_change = editor
        .driver_checks
        .observations
        .get(path)
        .is_some_and(|o| o.attempted.as_ref() != Some(&o.snapshot));
    if let Some(failure) = editor.driver_checks.errors.get(path) {
        return Some(Report {
            output: &failure.message,
            passed: false,
            stale: failure_stale(editor, failure),
            age: failure.finished.elapsed(),
        });
    }
    let record = editor.driver_checks.records.get(path)?;
    Some(Report {
        output: record.error.as_deref().unwrap_or(&record.output),
        passed: record.error.is_none(),
        stale: record.changed || record.source != current || observed_change,
        age: record.finished.elapsed(),
    })
}

pub fn start(editor: &mut Editor) -> Result<(), String> {
    start_check(editor, true)
}

fn start_check(editor: &mut Editor, explicit: bool) -> Result<(), String> {
    if !editor.editable() {
        return Err(
            "Checks are available for local Driver source. Open the owning definition to check it."
                .into(),
        );
    }
    if editor.dirty() || crate::integration_ui::has_draft(editor) {
        return Err(
            "Apply Driver drafts and save the definition before checking its Rust source.".into(),
        );
    }
    if editor.driver_checks.job.is_some() {
        return Err(
            "A Driver check is already running. Wait or cancel it before starting another.".into(),
        );
    }
    let path = editor.active.clone().ok_or("Open a local System first")?;
    let source = editor.document().ok_or("Open a definition first")?.digest();
    let manifest = match crate::integration_ui::driver_manifest(editor) {
        Ok(manifest) => manifest,
        Err(error) => {
            let snapshot = editor
                .driver_checks
                .observations
                .get_mut(&path)
                .map(|observation| {
                    observation.attempted = Some(observation.snapshot.clone());
                    observation.snapshot.clone()
                });
            editor.driver_checks.errors.insert(
                path,
                FailedCheck {
                    snapshot,
                    message: error.clone(),
                    source,
                    finished: Instant::now(),
                },
            );
            return Err(error);
        }
    };
    let setup = match build::managed_check_readiness() {
        Ok(build::LinuxReadiness::Ready) => None,
        Ok(build::LinuxReadiness::Setup(plan)) if explicit => Some(plan),
        Err(error) if explicit => return Err(error),
        _ => return Ok(()),
    };
    // Keep an unchanged failure from triggering another automatic check.
    if let Some(observation) = editor.driver_checks.observations.get_mut(&path) {
        observation.attempted = Some(observation.snapshot.clone());
    }
    let stage = Arc::new(Mutex::new(setup.map(|_| crate::linux_setup::Stage::Tools)));
    editor.driver_checks.watch = None;
    let owner = path.clone();
    editor.driver_checks.job = Some(PendingCheck {
        path,
        source,
        setup_stage: Arc::clone(&stage),
        job: Job::spawn(move |cancel| {
            let (output, inputs) =
                build::check_driver_source(&owner, &manifest, &cancel, |progress| {
                    *stage.lock().unwrap_or_else(|error| error.into_inner()) = progress;
                    crate::preparation::wake();
                })?;
            let changed = inputs.changed();
            let text = output.diagnostics();
            let error = (!output.success).then(|| format!("Rust compilation failed. Open Code, fix the compiler errors and Check again.\n{text}"));
            Ok(ResultRecord {
                inputs,
                source,
                changed,
                error,
                output: if output.success { text } else { String::new() },
                finished: Instant::now(),
            })
        }),
    });
    Ok(())
}
pub fn cancel(editor: &mut Editor) {
    editor.driver_checks.job = None;
}
pub fn poll(editor: &mut Editor) {
    let maintenance = crate::cache_ui::busy(editor);
    let state = &mut editor.driver_checks;
    if let Some((path, source, result)) = state.job.as_mut().and_then(|pending| {
        pending
            .job
            .poll()
            .map(|r| (pending.path.clone(), pending.source, r))
    }) {
        state.job = None;
        match result {
            Ok(result) => {
                state.errors.remove(&path);
                if !result.changed {
                    let snapshot = Snapshot {
                        source: result.source,
                        files: Ok(result.inputs.revision()),
                    };
                    state.observations.insert(
                        path.clone(),
                        Observation {
                            snapshot: snapshot.clone(),
                            changed_at: Instant::now(),
                            attempted: Some(snapshot),
                        },
                    );
                }
                state.records.insert(path, result);
            }
            Err(error) => {
                let snapshot = state
                    .observations
                    .get(&path)
                    .and_then(|o| o.attempted.clone());
                state.errors.insert(
                    path,
                    FailedCheck {
                        snapshot,
                        message: error,
                        source,
                        finished: Instant::now(),
                    },
                );
            }
        }
        while state.records.len() > 128 {
            state.records.pop_first();
        }
        while state.errors.len() > 128 {
            state.errors.pop_first();
        }
    }
    if maintenance {
        return;
    }
    if let Some((path, result)) = state
        .watch
        .as_mut()
        .and_then(|(p, j)| j.poll().map(|r| (p.clone(), r)))
    {
        state.watch = None;
        if let Ok(snapshot) = result {
            if let Some(previous) = state.observations.get_mut(&path) {
                if previous.snapshot != snapshot {
                    previous.snapshot = snapshot;
                    previous.changed_at = Instant::now();
                    if let Some(record) = state.records.get_mut(&path) {
                        record.changed = true;
                    }
                }
            } else {
                state.observations.insert(
                    path,
                    Observation {
                        snapshot,
                        changed_at: Instant::now(),
                        attempted: None,
                    },
                );
            }
        }
    }
    // Only the actively authored, editable root is watched. Never traverse linked child Drivers.
    let Some((path, source, directory)) = local_package(editor) else {
        return;
    };
    let state = &mut editor.driver_checks;
    if state.watch.is_none()
        && state
            .last_watch
            .is_none_or(|t| t.elapsed() >= Duration::from_secs(1))
    {
        state.last_watch = Some(Instant::now());
        let inputs = state.records.get(&path).map(|record| record.inputs.clone());
        state.watch = Some((
            path.clone(),
            Job::spawn(move |_| {
                Ok(Snapshot {
                    source,
                    files: match inputs {
                        Some(inputs) => inputs.current_revision(),
                        None => build::fingerprint(&[("active-driver".into(), directory)]),
                    },
                })
            }),
        ));
    }
    let ready = state.job.is_none()
        && state.observations.get(&path).is_some_and(|o| {
            o.snapshot.source == source
                && o.changed_at.elapsed() >= Duration::from_millis(600)
                && o.attempted.as_ref() != Some(&o.snapshot)
        });
    if ready && !editor.dirty() && !crate::integration_ui::has_draft(editor) {
        // start records both package failures and completed Cargo diagnostics.
        let _ = start_check(editor, false);
    }
    while editor.driver_checks.observations.len() > 128 {
        editor.driver_checks.observations.pop_first();
    }
}

fn local_package(editor: &Editor) -> Option<(PathBuf, SourceDigest, PathBuf)> {
    if !editor.editable() {
        return None;
    }
    let path = editor.active.as_ref()?;
    let document = editor.document()?;
    let driver = document.definition().integration()?.driver.as_ref()?;
    let directory = path
        .parent()?
        .join(&driver.manifest)
        .parent()?
        .to_path_buf();
    let directory = directory.canonicalize().unwrap_or(directory);
    Some((path.clone(), document.digest(), directory))
}
/// Shared concise presentation for Structure and configuration. Details stay deliberate.
pub(crate) fn label(ui: &mut bevy_egui::egui::Ui, editor: &Editor) {
    use crate::ui::theme;
    let status = if !editor.editable() {
        "Linked Driver · not checked here"
    } else {
        status(editor)
    };
    let color = match status {
        "Last check passed" => theme::SUCCESS.color(),
        "Check failed" => theme::ERROR.color(),
        "Changes detected" | "Run using older code" => theme::WARNING.color(),
        _ => theme::SECONDARY.color(),
    };
    ui.colored_label(color, status).on_hover_text(error(editor).unwrap_or(
        "Studio watches saved Driver files and checks them in the managed build environment. Scene capture validates resources and execution separately."
    ));
}

#[cfg(test)]
mod tests {
    use super::*;
    use phoxal::model::identity::InstanceId;
    fn await_status(editor: &mut Editor, wanted: &str) {
        let deadline = Instant::now() + Duration::from_secs(120);
        loop {
            poll(editor);
            if status(editor) == wanted {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "Expected {wanted}, got {}: {:?}",
                status(editor),
                error(editor)
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    #[test]
    #[ignore = "requires the managed Linux builder"]
    fn automatic_local_check_detects_edits_failure_and_recovery_without_starting_a_run() {
        let temp = tempfile::tempdir().unwrap();
        let rover = crate::run::testing::copy_rover(temp.path());
        let mut editor = Editor::testing(
            crate::documents::DocumentSession::open(rover.join("robot/system.xml")).unwrap(),
        );
        editor.enter(&InstanceId::new("left").unwrap()).unwrap();
        let source = editor.document().unwrap().source().to_owned();
        let manifest = crate::integration_ui::driver_manifest(&editor).unwrap();
        let code = manifest.parent().unwrap().join("src/lib.rs");
        let rust = std::fs::read_to_string(&code).unwrap();
        await_status(&mut editor, "Last check passed");
        let passed_output = report(&editor).unwrap().output.to_owned();
        assert!(!passed_output.is_empty());
        assert!(report(&editor).unwrap().passed);
        start(&mut editor).unwrap();
        assert_eq!(report(&editor).unwrap().output, passed_output);
        cancel(&mut editor);
        assert_eq!(report(&editor).unwrap().output, passed_output);
        std::fs::write(
            &code,
            format!("{rust}\ncompile_error!(\"automatic failure proof\");\n"),
        )
        .unwrap();
        await_status(&mut editor, "Check failed");
        assert!(error(&editor).unwrap().contains("automatic failure proof"));
        let failed_output = report(&editor).unwrap().output.to_owned();
        assert!(!report(&editor).unwrap().passed);
        assert!(!report(&editor).unwrap().stale);
        start(&mut editor).unwrap();
        assert_eq!(report(&editor).unwrap().output, failed_output);
        cancel(&mut editor);
        // An unchanged compiler error is reported once, not retried on every poll.
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            poll(&mut editor);
            assert!(editor.driver_checks.job.is_none());
            std::thread::sleep(Duration::from_millis(20));
        }
        std::fs::write(&code, rust).unwrap();
        await_status(&mut editor, "Changes detected");
        assert!(report(&editor).unwrap().stale);
        assert_eq!(report(&editor).unwrap().output, failed_output);
        await_status(&mut editor, "Last check passed");
        assert!(report(&editor).unwrap().passed);
        assert!(!report(&editor).unwrap().stale);
        assert_eq!(editor.document().unwrap().source(), source);
        assert!(!editor.dirty());
        assert!(editor.run.state.prepared.is_none());
        assert_eq!(editor.run.state.mode, crate::run::Mode::Stopped);
        start(&mut editor).unwrap();
        cancel(&mut editor);
        assert!(!checking(&editor));
    }
    #[test]
    #[ignore = "requires the managed Linux builder"]
    fn missing_package_repair_retries_automatically_and_unsaved_source_defers_checks() {
        let temp = tempfile::tempdir().unwrap();
        let rover = crate::run::testing::copy_rover(temp.path());
        let mut editor = Editor::testing(
            crate::documents::DocumentSession::open(rover.join("robot/system.xml")).unwrap(),
        );
        editor.enter(&InstanceId::new("left").unwrap()).unwrap();
        let manifest = crate::integration_ui::driver_manifest(&editor).unwrap();
        let cargo = std::fs::read_to_string(&manifest).unwrap();
        std::fs::remove_file(&manifest).unwrap();
        await_status(&mut editor, "Check failed");
        assert!(error(&editor).unwrap().contains("Restore Cargo.toml"));
        std::fs::write(&manifest, cargo).unwrap();
        crate::integration_ui::open_driver_task(&mut editor);
        // Unsaved source cannot be saved or bypassed by the automatic checker.
        editor
            .apply(&[crate::source::Edit::RenameRoot(
                "Unapplied check fixture".into(),
            )])
            .unwrap();
        for _ in 0..120 {
            poll(&mut editor);
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(!checking(&editor));
        crate::integration_ui::cancel(&mut editor);
        editor.save().unwrap();
        await_status(&mut editor, "Last check passed");
    }
    #[test]
    fn linked_drivers_cannot_be_checked_and_missing_source_has_actionable_error() {
        let (temp, editor) = Editor::testing_rover();
        let entry = editor.active.clone().unwrap();
        drop(editor);
        let source = std::fs::read_to_string(&entry)
            .unwrap()
            .replace("ownership=\"owned\"", "ownership=\"external\"");
        std::fs::write(&entry, source).unwrap();
        let mut editor = Editor::testing(crate::documents::DocumentSession::open(&entry).unwrap());
        editor.enter(&InstanceId::new("left").unwrap()).unwrap();
        assert!(!editor.editable());
        assert!(
            start(&mut editor)
                .unwrap_err()
                .contains("local Driver source")
        );
        assert!(editor.driver_checks.job.is_none());
        let path = editor.active.clone().unwrap();
        drop(editor);
        let mut local = Editor::testing(crate::documents::DocumentSession::open(path).unwrap());
        let manifest = crate::integration_ui::driver_manifest(&local).unwrap();
        std::fs::remove_file(manifest).unwrap();
        let message = start(&mut local).unwrap_err();
        assert!(
            message.contains("Cargo package is missing") && message.contains("Restore Cargo.toml")
        );
        assert!(!message.contains("RustRover"));
        assert!(temp.path().is_dir());
    }
}
