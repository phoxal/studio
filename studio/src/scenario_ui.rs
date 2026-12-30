//! Standalone Scenario authoring and independent test-session presentation.
#[cfg(test)]
mod qualification;
mod results;

use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use bevy_egui::egui;
use phoxal::model::identity::{DefinitionUid, InstanceId, ObjectId, SourceDigest};

use crate::app::Editor;
use crate::scenario::task::{Phase, Snapshot, Target, Task};
use crate::source::{Definition, Edit, Kind, SceneReference, SourceLink, TestProgram};
use crate::ui::icons::Icon;
use crate::ui::{theme, widgets};

#[cfg(test)]
use results::results_showing;
pub(crate) use results::{
    Drawer, collapse_results, dismiss_results, results_expanded, results_visible, set_tray_drawer,
    tray_body, tray_drawer, tray_export, tray_summary,
};
use results::{open_results, test_outcome};

pub(crate) const TEST_RUNNER_ROUTE: &str = "scenario-session";
pub(crate) const TEST_CONFIGURATION_ROUTE: &str = "scenario-editor";

#[derive(Default)]
pub struct State {
    form: Option<Form>,
    selected: Option<(PathBuf, ObjectId)>,
    open: bool,
    reviewing_setup: bool,
    results: results::State,
    return_results: Option<results::Visit>,
    seed: String,
    error: Option<String>,
    task: Option<Task>,
    replacement: Option<Task>,
    related: Option<crate::preparation::Job<RelatedEntries>>,
    related_entries: Option<Result<RelatedEntries, String>>,
    related_project: bool,
    pub snapshot: Option<Snapshot>,
    folder_snapshot: Option<Snapshot>,
    freshness: Option<CaptureFreshness>,
    speed: crate::run::PlaybackSpeed,
    pub visual: bool,
    view: Option<crate::camera::View>,
    parked_view: Option<ParkedView>,
    automatic_view: Option<crate::camera::View>,
    frame_next_capture: bool,
    pub(crate) inspector: crate::run_ui::Inspection,
}
struct ParkedView {
    owner: PathBuf,
    camera: crate::camera::View,
}
struct CaptureFreshness {
    program: Arc<crate::scenario::ProgramInputs>,
    capture: Arc<crate::run::Prepared>,
    job: Option<crate::preparation::Job<bool>>,
    changed: Option<bool>,
    checked_at: Instant,
}
struct Form {
    source: PathBuf,
    revision: SourceDigest,
    id: String,
    manifest: String,
    deadline: String,
    baseline: Option<String>,
    create: bool,
    existing: bool,
    error: Option<String>,
}
pub(crate) fn completed_capture(
    editor: &Editor,
) -> Option<(
    Arc<crate::scenario::ExecutedCapture>,
    Arc<crate::scenario::BatchReport>,
)> {
    editor.scenarios.task.as_ref()?.completed_capture()
}

fn owned_snapshot(editor: &Editor) -> Option<&Snapshot> {
    let snapshot = editor.scenarios.snapshot.as_ref()?;
    (editor.active.as_ref() == Some(&snapshot.owner)
        && editor.session.as_ref()?.entry == snapshot.owner)
        .then_some(snapshot)
}

pub fn visual_active(editor: &Editor) -> bool {
    editor.scenarios.visual && owned_snapshot(editor).is_some()
}

pub(crate) fn visual_preparation(editor: &Editor) -> Option<&Task> {
    let snapshot = owned_snapshot(editor).filter(|_| editor.scenarios.visual)?;
    editor.scenarios.replacement.as_ref().or_else(|| {
        editor
            .scenarios
            .task
            .as_ref()
            .filter(|_| snapshot.phase == Phase::Preparing)
    })
}

pub(crate) fn park_for_workspace(editor: &mut Editor) -> bool {
    if !visual_active(editor) {
        return false;
    }
    let owner = editor.scenarios.snapshot.as_ref().unwrap().owner.clone();
    let camera = if let Some(authoring) = editor.scenarios.view.take() {
        std::mem::replace(&mut editor.view, authoring)
    } else {
        editor.view.clone()
    };
    editor.scenarios.parked_view = Some(ParkedView { owner, camera });
    editor.scenarios.visual = false;
    editor.revision = editor.revision.wrapping_add(1);
    true
}

pub(crate) fn resume_for_workspace(editor: &mut Editor) -> bool {
    let Some(parked) = &editor.scenarios.parked_view else {
        return false;
    };
    if owned_snapshot(editor).is_none_or(|snapshot| snapshot.owner != parked.owner)
        || editing(editor)
        || editor.edit_in_progress_except_occurrence_inspection()
    {
        return false;
    }
    let parked = editor.scenarios.parked_view.take().unwrap();
    editor.scenarios.view = Some(std::mem::replace(&mut editor.view, parked.camera));
    editor.scenarios.visual = true;
    editor.revision = editor.revision.wrapping_add(1);
    frame_new_capture(editor);
    editor.scenarios.freshness = None;
    poll_capture_freshness(editor);
    true
}

fn frame_new_capture(editor: &mut Editor) {
    if editor.scenarios.frame_next_capture
        && owned_snapshot(editor).is_some_and(|snapshot| snapshot.state.prepared.is_some())
    {
        editor.scenarios.frame_next_capture = false;
        crate::viewport::fit_all(editor);
        editor.scenarios.automatic_view = Some(editor.view.clone());
    }
}

fn frame_completed_capture(editor: &mut Editor) {
    let automatic = editor.scenarios.automatic_view.take();
    if automatic.as_ref() == Some(&editor.view)
        && editor.system_follow.is_none()
        && editor.canvas.is_positive()
        && crate::viewport::bodies(editor).iter().any(|body| {
            crate::viewport::projected_bounds(editor, body)
                .is_none_or(|bounds| !editor.canvas.contains_rect(bounds))
        })
    {
        crate::viewport::fit_all(editor);
    }
}

pub(crate) fn visual_executing(editor: &Editor) -> bool {
    editor.scenarios.replacement.is_some()
        || editor
            .scenarios
            .snapshot
            .as_ref()
            .is_some_and(|snapshot| snapshot.phase != Phase::Finished)
}

pub fn has_draft(editor: &Editor) -> bool {
    editor
        .scenarios
        .form
        .as_ref()
        .is_some_and(|form| changed(editor, form))
}
pub fn draft_status(editor: &Editor) -> Option<&'static str> {
    editor
        .scenarios
        .form
        .as_ref()
        .filter(|form| changed(editor, form))
        .map(|form| {
            if parameters(form).is_err() || form.error.is_some() {
                "Test draft invalid · source unchanged"
            } else {
                "Test configuration draft · not applied"
            }
        })
}
pub fn editing(editor: &Editor) -> bool {
    editor.scenarios.form.is_some()
}
pub fn reserves_keyboard(editor: &Editor) -> bool {
    editing(editor) || visual_active(editor)
}
pub fn escape(editor: &mut Editor) {
    if editor.scenarios.form.take().is_some() {
        // Discard this source draft before considering the independent test view.
    } else if crate::workbench::collapse_auxiliary(editor) {
    } else if results_expanded(editor) {
        collapse_results(editor);
    } else if editor.scenarios.inspector.open {
        editor.scenarios.inspector.open = false;
    } else if results_visible(editor) {
        dismiss_results(editor);
    } else {
        return_from_test_view(editor);
    }
}
pub fn return_to_scene(editor: &mut Editor) {
    if let Some(folder) = editor.scenarios.folder_snapshot.take() {
        editor.scenarios.snapshot = Some(folder);
    }
    editor.scenarios.visual = false;
    editor.scenarios.parked_view = None;
    editor.scenarios.return_results = None;
    editor.scenarios.automatic_view = None;
    editor.scenarios.frame_next_capture = false;
    if let Some(view) = editor.scenarios.view.take() {
        editor.view = view;
    }
    editor.revision = editor.revision.wrapping_add(1);
}

fn return_from_test_view(editor: &mut Editor) {
    let visit = editor.scenarios.return_results.take();
    return_to_scene(editor);
    if let Some(visit) = visit {
        results::resume_visit(editor, visit);
    }
}

fn view_final_state(editor: &mut Editor, case: &crate::scenario::Report) -> Result<(), String> {
    let visit = results::visit(editor).ok_or("No test result to return to")?;
    if let Some(snapshot) = owned_snapshot(editor).filter(|snapshot| !snapshot.matches_case(case)) {
        let review = snapshot
            .review_case(case)
            .ok_or("No viewport capture for this result")?;
        editor.scenarios.folder_snapshot = editor.scenarios.snapshot.replace(review);
    }
    if let Err(error) = view_test(editor) {
        if let Some(folder) = editor.scenarios.folder_snapshot.take() {
            editor.scenarios.snapshot = Some(folder);
        }
        return Err(error);
    }
    editor.scenarios.return_results = Some(visit);
    dismiss_results(editor);
    Ok(())
}

fn view_test(editor: &mut Editor) -> Result<(), String> {
    if editing(editor) || editor.edit_in_progress_except_occurrence_inspection() {
        return Err(
            "Apply or cancel the current source draft before viewing a test capture".into(),
        );
    }
    let snapshot = editor
        .scenarios
        .snapshot
        .as_ref()
        .ok_or("No retained test capture")?;
    if snapshot.state.prepared.is_none() {
        return Err("The test has no prepared physical capture yet".into());
    }
    let (source, _) = owner(editor)?;
    if source != snapshot.owner {
        return Err(format!(
            "Open {} to view its retained test capture",
            snapshot.owner.display()
        ));
    }
    if resume_for_workspace(editor) {
        editor.scenarios.open = false;
        return Ok(());
    }
    if !visual_active(editor) {
        editor.scenarios.view = Some(editor.view.clone());
        editor.scenarios.visual = true;
    }
    editor.scenarios.open = false;
    crate::viewport::fit_all(editor);
    editor.revision = editor.revision.wrapping_add(1);
    Ok(())
}
pub fn poll(editor: &mut Editor) {
    if let Some(next) = editor.scenarios.replacement.as_ref().map(Task::snapshot) {
        if editor
            .scenarios
            .replacement
            .as_ref()
            .is_some_and(Task::cancelling)
        {
            if next.phase == Phase::Finished {
                editor.scenarios.replacement = None;
            }
        } else if let Some(prepared) = &next.state.prepared {
            let previous = editor
                .scenarios
                .snapshot
                .as_ref()
                .and_then(|snapshot| snapshot.state.prepared.as_ref());
            if previous.is_none_or(|capture| capture.configuration != prepared.configuration) {
                editor.scenarios.inspector.selection = None;
            }
            editor.scenarios.task = editor.scenarios.replacement.take();
            editor.scenarios.snapshot = None;
            editor.scenarios.folder_snapshot = None;
            editor.scenarios.results.replace_current_run();
        } else if let Some(report) = &next.results {
            editor.scenarios.error = report
                .preparation_error
                .clone()
                .or_else(|| report.results.first().map(|result| result.detail.clone()));
            editor.scenarios.replacement = None;
            results::expand_current_results(editor);
        }
    }
    if let Some(task) = &editor.scenarios.task {
        let next = task.snapshot();
        if editor
            .scenarios
            .snapshot
            .as_ref()
            .is_none_or(|old| old.revision != next.revision)
        {
            let finished = next.phase == Phase::Finished;
            let new_report = finished
                && next.results.as_ref().is_some_and(|report| {
                    editor
                        .scenarios
                        .snapshot
                        .as_ref()
                        .and_then(|old| old.results.as_ref())
                        .is_none_or(|old| !Arc::ptr_eq(old, report))
                });
            let stopped_before_capture = next.state.observation.is_none()
                && next.results.as_ref().is_some_and(|report| {
                    report.cancelled
                        || report.outcome() == Some(crate::scenario::Status::PreparationFailed)
                });
            editor.scenarios.speed.update(&next.state);
            editor.scenarios.snapshot = Some(next);
            editor.revision = editor.revision.wrapping_add(1);
            if finished && stopped_before_capture {
                if visual_active(editor) {
                    return_to_scene(editor);
                } else if editor.scenarios.parked_view.is_some() {
                    editor.scenarios.parked_view = None;
                    editor.scenarios.frame_next_capture = false;
                }
            }
            if new_report {
                results::present_latest_results(editor);
            }
            if visual_active(editor) {
                frame_new_capture(editor);
                if finished {
                    frame_completed_capture(editor);
                }
            }
        }
    }
    poll_capture_freshness(editor);
    results::poll_export(editor);
}

const CAPTURE_CHECK_INTERVAL: Duration = Duration::from_secs(1);

fn captured_code_changed(
    program: &crate::scenario::ProgramInputs,
    capture: &crate::run::Prepared,
) -> bool {
    program.sources_changed() || capture.powered.sources_changed()
}

fn poll_capture_freshness(editor: &mut Editor) {
    let Some((program, capture)) = owned_snapshot(editor).and_then(|snapshot| {
        let current = editor.resolved.as_ref()?;
        let capture = snapshot.state.prepared.as_ref()?;
        (current.entry == capture.root.entry)
            .then_some((snapshot.program_inputs.as_ref()?, capture))
    }) else {
        editor.scenarios.freshness = None;
        return;
    };
    if editor.scenarios.freshness.as_ref().is_none_or(|check| {
        !Arc::ptr_eq(&check.program, program) || !Arc::ptr_eq(&check.capture, capture)
    }) {
        editor.scenarios.freshness = Some(CaptureFreshness {
            program: program.clone(),
            capture: capture.clone(),
            job: None,
            changed: None,
            checked_at: Instant::now(),
        });
    }
    let check = editor.scenarios.freshness.as_mut().unwrap();
    if let Some(result) = check.job.as_mut().and_then(crate::preparation::Job::poll) {
        check.changed = Some(result.unwrap_or(true));
        check.job = None;
    }
    if check.job.is_none()
        && (check.changed.is_none() || check.checked_at.elapsed() >= CAPTURE_CHECK_INTERVAL)
    {
        let (program, capture) = (check.program.clone(), check.capture.clone());
        check.checked_at = Instant::now();
        check.job = Some(crate::preparation::Job::spawn(move |_| {
            Ok(captured_code_changed(&program, &capture))
        }));
    }
}
fn owner(
    editor: &Editor,
) -> Result<(PathBuf, std::sync::Arc<crate::source::SourceDocument>), String> {
    let source = editor.active.clone().ok_or("Open a Scenario first")?;
    let document = editor.document().ok_or("No source document")?;
    if document.kind() != Kind::Scenario
        || editor
            .session
            .as_ref()
            .is_none_or(|session| session.entry != source)
    {
        return Err("Open the standalone Scenario root to edit or run its test".into());
    }
    Ok((source, document))
}
pub(super) fn open_program(editor: &mut Editor, id: ObjectId) {
    if crate::scene_ui::has_draft(editor) {
        editor.fail("Resolve the current source draft before opening a test".into());
        return;
    }
    match owner(editor) {
        Ok((path, _)) => {
            editor.select(id.clone());
            editor.run.inspector.selection = None;
            editor.scenarios.selected = Some((path, id));
            editor.scenarios.open = true;
            editor.scenarios.reviewing_setup = false;
            editor.scenarios.error = None;
        }
        Err(error) => editor.fail(error),
    }
}

pub(crate) fn setup_program(editor: &Editor) -> Option<ObjectId> {
    let (_, document) = owner(editor).ok()?;
    let Definition::Scenario(setup) = document.definition() else {
        return None;
    };
    Some(setup.program.as_ref()?.id.clone())
}

fn ready_for_test(editor: &Editor) -> bool {
    can_run(editor) && !editor.edit_in_progress_except_occurrence_inspection()
}

pub(crate) fn available_test(editor: &Editor) -> Option<ObjectId> {
    setup_program(editor).filter(|_| ready_for_test(editor))
}

pub(crate) fn task_status(state: &State) -> Option<&'static str> {
    let task = state.replacement.as_ref().or(state.task.as_ref())?;
    match task.phase() {
        Phase::Finished => None,
        _ if task.cancelling() => Some("Cancelling test"),
        Phase::Preparing => Some("Preparing test"),
        Phase::Running => Some("Running test"),
        Phase::Paused => Some("Test paused"),
    }
}

pub(crate) fn setup_runner_action(ui: &mut egui::Ui, editor: &mut Editor) {
    if owned_snapshot(editor).is_some()
        && !visual_active(editor)
        && let Some(task) = editor.scenarios.task.as_ref()
        && let Some(status) = task_status(&editor.scenarios)
    {
        ui.spinner();
        let label = ui.label(status);
        if task.phase() == Phase::Preparing && !task.cancelling() {
            label.on_hover_text(task.preparation_status().as_ref());
        }
        if widgets::action(
            ui,
            "Cancel test",
            widgets::Action::Ordinary,
            !task.cancelling(),
        )
        .on_hover_text("Stop this test and keep the results collected so far.")
        .clicked()
        {
            task.cancel();
        }
        return;
    }
    let Some(program) = setup_program(editor) else {
        return;
    };
    let ready = ready_for_test(editor);
    if widgets::action(ui, "Run Test…", widgets::Action::Ordinary, ready)
        .on_hover_text("Run this room’s test in the viewport or in the background.")
        .on_disabled_hover_text("Finish the active test or edit first.")
        .clicked()
    {
        open_program(editor, program);
    }
}

pub(crate) fn new_form(editor: &mut Editor, create: bool) {
    if crate::scene_ui::has_draft(editor) || !editor.editable() {
        editor.fail("Finish the current source task before adding a test".into());
        return;
    }
    let Ok((source, document)) = owner(editor) else {
        return;
    };
    if editor.untitled() {
        editor.begin_first_save(Some(crate::app::FirstSaveAction::AddTest { create }));
        return;
    }
    let mut id = "test".to_owned();
    let mut number = 1;
    while document.object_element(&id).is_some() {
        id = format!("test_{number}");
        number += 1;
    }
    editor.scenarios.form = Some(Form {
        source,
        revision: document.digest(),
        id,
        manifest: String::new(),
        deadline: (phoxal_project::ScenarioProgramPackage::DEFAULT_DEADLINE_NS / 1_000_000_000)
            .to_string(),
        baseline: None,
        create,
        existing: false,
        error: None,
    });
}
fn add_menu(ui: &mut egui::Ui, editor: &mut Editor) {
    let ready = !has_draft(editor);
    if widgets::submenu::command(
        ui,
        Icon::Plus,
        "Create Test…",
        "",
        ready,
        "Create a Rust test in this Scenario",
    ) {
        new_form(editor, true);
    }
    if widgets::submenu::command(
        ui,
        Icon::FileCode,
        "Use existing Test…",
        "",
        ready,
        "Attach an existing Rust test in this Scenario",
    ) {
        new_form(editor, false);
    }
}
pub fn structure(ui: &mut egui::Ui, editor: &mut Editor) {
    let Ok((source, document)) = owner(editor) else {
        return;
    };
    let Definition::Scenario(scenario) = document.definition() else {
        return;
    };
    let ready = !crate::scene_ui::has_draft(editor);
    if !scenario.spawn_templates.is_empty() {
        let mut open = None;
        ui.collapsing("Spawn templates", |ui| {
            for template in &scenario.spawn_templates {
                let resolved = editor.resolved.as_ref().and_then(|root| {
                    let source = &root.spawn_templates.get(&template.id)?.first()?.source;
                    Some(&root.definitions[source])
                });
                let label = resolved.map_or(template.id.as_str(), |source| {
                    source.document.header().name.as_str()
                });
                let detail =
                    resolved.map_or("Unavailable", |source| source.document.kind().label());
                let button = widgets::tree::TreeRow {
                    label,
                    icon: Icon::Box,
                    icon_color: theme::SECONDARY.color(),
                    selected: false,
                    muted: !ready || resolved.is_none(),
                };
                if ui
                    .add_enabled_ui(ready && resolved.is_some(), |ui| {
                        button.action(ui, detail, false)
                    })
                    .inner
                    .on_hover_text(format!("Template ID {} · {}", template.id, template.path))
                    .clicked()
                    && let Some(source) = resolved
                {
                    open = Some(source.path.clone());
                }
            }
        });
        if let Some(source) = open {
            editor.request(crate::app::Intent::Open(source));
        }
    }
    if let Some(program) = &scenario.program {
        let setup = crate::workbench::scene_authoring_setup(editor);
        let run = widgets::tree::TreeRow {
            label: "Test program",
            icon: if setup { Icon::FileCode } else { Icon::Play },
            icon_color: theme::SECONDARY.color(),
            selected: false,
            muted: !ready,
        };
        if ui
            .add_enabled_ui(ready, |ui| run.action(ui, "", false))
            .inner
            .on_hover_text(if setup {
                "Edit the Scenario’s Rust test program."
            } else {
                "Review and run this test."
            })
            .clicked()
        {
            if setup {
                let manifest = source.with_file_name(&program.manifest);
                if let Err(error) = crate::code_editor::open(editor, &source, &manifest) {
                    editor.fail(error);
                }
            } else {
                open_program(editor, program.id.clone());
            }
        }
        if setup && !crate::workbench::activity::setup_active(editor) {
            setup_runner_action(ui, editor);
        }
    } else if crate::workbench::scene_authoring_setup(editor) && editor.editable() {
        let enabled = ready;
        let add = widgets::tree::TreeRow {
            label: "Add Test…",
            icon: Icon::Plus,
            icon_color: theme::SECONDARY.color(),
            selected: false,
            muted: !enabled,
        };
        let trigger = ui
            .add_enabled_ui(enabled, |ui| add.action(ui, "", true))
            .inner;
        widgets::submenu::popup(&trigger, |ui| add_menu(ui, editor));
    }
    results::sidebar_result(ui, editor);
}
pub(crate) fn open_suite(editor: &mut Editor) -> Result<(), String> {
    owner(editor)?;
    editor.scenarios.selected = None;
    editor.scenarios.open = true;
    editor.scenarios.error = None;
    Ok(())
}

pub(crate) fn can_run(editor: &Editor) -> bool {
    !visual_executing(editor) && !crate::scene_ui::has_draft(editor) && !editor.run.preparing
}

pub(crate) fn test_row(ui: &mut egui::Ui, editor: &mut Editor, id: &ObjectId) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.;
        let row = widgets::tree::TreeRow {
            label: id.as_str(),
            icon: Icon::FileCode,
            icon_color: theme::SECONDARY.color(),
            selected: editor
                .scenarios
                .selected
                .as_ref()
                .is_some_and(|(source, selected)| {
                    editor.active.as_ref() == Some(source) && selected == id
                }),
            muted: false,
        };
        let width = (ui.available_width() - 32.).max(0.);
        let open_row = ui
            .allocate_ui(egui::vec2(width, 30.), |ui| row.show(ui))
            .inner
            .clicked();
        let open_icon = widgets::button::toolbar_icon(
            ui,
            Icon::PopOut,
            &format!("Open test runner for {id}"),
            "Choose how to run this test",
            None,
            !crate::scene_ui::has_draft(editor),
        )
        .clicked();
        if open_row || open_icon {
            open_program(editor, id.clone());
        }
    });
}
fn parameters(form: &Form) -> Result<TestProgram, String> {
    let seconds = crate::ui::quantity::parse(&form.deadline, "s")?;
    if !(1e-9..=3600.).contains(&seconds) {
        return Err("The logical deadline must be positive and at most 3600 s".into());
    }
    let id = ObjectId::new(form.id.clone()).map_err(|e| e.to_string())?;
    let manifest = if form.create {
        phoxal_project::ScenarioProgramPackage::manifest_path(&id)
    } else {
        form.manifest.clone()
    };
    if manifest.trim().is_empty() {
        return Err("Choose the test’s Cargo manifest".into());
    }
    Ok(TestProgram {
        id,
        manifest,
        timeout_ns: (seconds * 1e9).round() as u64,
    })
}
fn changed(editor: &Editor, form: &Form) -> bool {
    if !form.existing {
        return true;
    }
    let Ok(candidate) = parameters(form) else {
        return true;
    };
    !owner(editor).is_ok_and(|(_, doc)| {
        matches!(doc.definition(), Definition::Scenario(scenario) if scenario.program.as_ref() == Some(&candidate))
    })
}
fn create_package(source: &Path, case: &TestProgram) -> Result<(), String> {
    let uid = DefinitionUid::from_bytes(*uuid::Uuid::new_v4().as_bytes())
        .map_err(|error| error.to_string())?;
    let starter =
        phoxal_project::ScenarioProgramPackage::new(case.id.clone(), case.timeout_ns, &uid);
    let package = source.parent().ok_or("Scenario has no package directory")?;
    let target = package.join(starter.directory());
    let parent = target.parent().expect("The test package has a parent.");
    match std::fs::symlink_metadata(parent) {
        Ok(meta) if meta.file_type().is_symlink() || !meta.is_dir() => {
            return Err(
                "Use an ordinary owned scenarios directory inside this Scenario package".into(),
            );
        }
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            std::fs::create_dir(parent).map_err(|e| e.to_string())?
        }
        Err(error) => return Err(error.to_string()),
    }
    let stage = tempfile::tempdir_in(parent).map_err(|e| e.to_string())?;
    std::fs::create_dir(stage.path().join("src")).map_err(|e| e.to_string())?;
    let files = starter.files();
    for (file, contents) in &files {
        std::fs::write(stage.path().join(file), contents).map_err(|e| e.to_string())?;
    }
    std::fs::create_dir(&target).map_err(|e|format!("Cannot create {}: {e}. Existing Rust code is retained; choose Use existing Test or a different ID.",target.display()))?;
    std::fs::create_dir(target.join("src")).map_err(|e| e.to_string())?;
    for (file, _) in files {
        std::fs::hard_link(stage.path().join(file), target.join(file))
            .map_err(|e| format!("Test package publication refused to overwrite a file: {e}"))?;
    }
    Ok(())
}
fn apply_form(editor: &mut Editor, form: &Form) -> Result<ObjectId, String> {
    let (source, document) = owner(editor)?;
    if source != form.source || document.digest() != form.revision {
        return Err("Scenario source changed; reopen this test before applying".into());
    }
    let case = parameters(form)?;
    if !form.existing && document.object_element(case.id.as_str()).is_some() {
        return Err("This test ID is already in use; choose an unused ID".into());
    }
    let preview = document
        .apply(&Edit::SetProgram(case.clone()))
        .map_err(|e| e.to_string())?;
    if preview
        .issues()
        .iter()
        .any(|issue| issue.object.as_deref() == Some(case.id.as_str()))
    {
        return Err("Resolve the invalid test fields before applying".into());
    }
    let mut overlay = editor
        .session
        .as_ref()
        .unwrap()
        .files()
        .iter()
        .map(|(path, state)| (path.clone(), state.document.clone()))
        .collect::<std::collections::BTreeMap<_, _>>();
    overlay.insert(source.clone(), std::sync::Arc::new(preview));
    let checked = crate::resolution::resolve_with(&source, &overlay)?;
    if let Some(issue) = checked.diagnostics.iter().find(|issue| {
        issue.path == source && issue.issue.object.as_deref() == Some(case.id.as_str())
    }) {
        return Err(issue.to_string());
    }
    if form.create {
        create_package(&source, &case)?;
    }
    editor.apply(&[Edit::SetProgram(case.clone())])?;
    Ok(case.id)
}
fn parse_seeds(text: &str) -> Result<Vec<u64>, &'static str> {
    if text.trim().is_empty() {
        return Ok(Vec::new());
    }
    text.split(',')
        .map(|value| {
            value.trim().parse::<u64>().map_err(|error| {
                if *error.kind() == std::num::IntErrorKind::PosOverflow {
                    "A seed is too large. Use a smaller whole number."
                } else {
                    "Use whole numbers starting at 0, separated by commas. For example, 4, 7."
                }
            })
        })
        .collect()
}

fn start(editor: &mut Editor, selected: Option<String>, visual: bool) -> Result<(), String> {
    if !can_run(editor) {
        return Err("Finish or cancel the current task before running a test".into());
    }
    let seeds = parse_seeds(&editor.scenarios.seed)?;
    let (source, document) = owner(editor)?;
    if let Some(selected) = &selected
        && !matches!(document.definition(), Definition::Scenario(scenario)
                if scenario.program.as_ref().is_some_and(|program| program.id.as_str() == selected))
    {
        return Err(
            "The test program changed. Open Run Test again to review the current program.".into(),
        );
    }
    editor.save()?;
    let target = if selected.is_some() {
        Target::Scenario { seeds }
    } else {
        let paths = crate::scenario::discover_tests(
            source.parent().ok_or("Scenario package has no directory")?,
        )?;
        Target::Folder { paths, seeds }
    };
    let task = Task::spawn(source.clone(), target, visual);
    editor.scenarios.snapshot = Some(task.snapshot());
    editor.scenarios.task = Some(task);
    editor.scenarios.error = None;
    editor.scenarios.parked_view = None;
    editor.scenarios.return_results = None;
    editor.scenarios.automatic_view = None;
    editor.scenarios.frame_next_capture = visual;
    editor.scenarios.results.reset();
    editor.scenarios.inspector = Default::default();
    if visual {
        if crate::workbench::activity::setup_active(editor) {
            editor.scenarios.view = Some(editor.view.clone());
            editor.scenarios.visual = true;
        } else {
            editor.scenarios.parked_view = Some(ParkedView {
                owner: source,
                camera: editor.view.clone(),
            });
        }
    }
    editor.scenarios.open = false;
    editor.revision = editor.revision.wrapping_add(1);
    Ok(())
}
pub fn show(ctx: &egui::Context, editor: &mut Editor) {
    show_related(ctx, editor);
    if let Some(mut form) = editor.scenarios.form.take() {
        let deadline = egui::Id::new("scenario-deadline");
        let field_owns_escape = ctx
            .memory(|memory| memory.has_focus(deadline) || memory.had_focus_last_frame(deadline))
            || ctx.text_edit_focused()
            || egui::Popup::is_any_open(ctx);
        if !field_owns_escape
            && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            // The runner stays open when closing only its test configuration.
            return;
        }
        let mut open = true;
        let mut apply = false;
        let mut cancel = false;
        let mut remove = false;
        let title = if form.create {
            "New Test"
        } else {
            "Test configuration"
        };
        let window = widgets::dialog::task_window(ctx, title).route(TEST_CONFIGURATION_ROUTE);
        let window = if editor.scenarios.open {
            window.parent(TEST_RUNNER_ROUTE)
        } else {
            window
        };
        window.open(&mut open).show(ctx, |ui| {
            let scene = editor
                .document()
                .map(|doc| doc.header().name.clone())
                .unwrap_or_default();
            widgets::dialog::header(
                ui,
                Icon::FileCode,
                if form.create { "Rust test" } else { &form.id },
                &scene,
            );
            widgets::dialog::body(ui, "scenario-reference-fields", |ui| {
                if !form.create {
                    widgets::dialog::section(ui, "Source");
                }
                if !form.existing {
                    widgets::text_field::labeled(ui, "Test ID", &mut form.id);
                }
                if !form.create {
                    widgets::text_field::labeled(
                        ui,
                        "Owned Cargo manifest (relative to the Scenario)",
                        &mut form.manifest,
                    );
                }
                ui.add_space(theme::GAP);
                ui.label("Logical deadline (simulation seconds)");
                let spec = widgets::numeric::Spec {
                    hard_range: Some(1e-9..=3600.),
                    ..widgets::numeric::Spec::new("s", 0.1)
                };
                let before = form.deadline.clone();
                let edit = widgets::numeric::show(
                    ui,
                    egui::Id::new("scenario-deadline"),
                    "Test deadline",
                    None,
                    &mut form.deadline,
                    &spec,
                    ui.available_width(),
                );
                if edit.started {
                    form.baseline = Some(before.clone());
                }
                if edit.cancel {
                    form.deadline = form.baseline.take().unwrap_or(before);
                } else if edit.apply {
                    form.baseline = None;
                }
                if form.create {
                    ui.weak("The starter reports Unfinished. Use the included run guide to replace that result with checks.");
                }
                if let Err(error) = parameters(&form) {
                    ui.colored_label(theme::WARNING.color(), error);
                }
                if let Some(error) = &form.error {
                    ui.colored_label(theme::ERROR.color(), error);
                }
            });
            let label = if form.create {
                "Create Test"
            } else {
                "Apply configuration"
            };
            let actions = widgets::dialog::Footer {
                accept: label,
                enabled: changed(editor, &form) && parameters(&form).is_ok(),
                dismiss: "Cancel",
                remove: (form.existing && editor.editable()).then_some(widgets::dialog::Removal {
                    label: "Remove Test Program",
                    enabled: !changed(editor, &form),
                    help: "Remove the program from this Scenario. Undo restores it. Rust files and results stay available.",
                }),
            }
            .show(ui);
            apply = actions.accept;
            cancel = actions.dismiss;
            remove = actions.remove;
        });
        if remove {
            match ObjectId::new(&form.id)
                .map_err(|error| error.to_string())
                .and_then(|id| editor.apply(&[Edit::Remove(id)]))
            {
                Ok(()) => {
                    editor.scenarios.selected = None;
                    editor.scenarios.open = false;
                }
                Err(error) => {
                    form.error = Some(error);
                    editor.scenarios.form = Some(form);
                }
            }
        } else if apply {
            match apply_form(editor, &form) {
                Ok(id) => {
                    editor.select(id.clone());
                    editor.run.inspector.selection = None;
                    editor.scenarios.selected = Some((form.source.clone(), id));
                    editor.scenarios.open = true;
                }
                Err(error) => {
                    form.error = Some(error);
                    editor.scenarios.form = Some(form);
                }
            }
        } else if open && !cancel {
            editor.scenarios.form = Some(form);
        }
    }
    if editing(editor) {
        return;
    }
    if visual_active(editor) {
        crate::run_ui::motion_speed(ctx, editor);
        return;
    }
    if !editor.scenarios.open {
        return;
    }
    let Ok((source, document)) = owner(editor) else {
        return;
    };
    let mut open = true;
    let mut dismissed = false;
    let title = if editor.scenarios.selected.is_some() {
        "Run Test"
    } else {
        "Run Folder Tests"
    };
    widgets::dialog::task_window(ctx, title)
        .route(TEST_RUNNER_ROUTE)
        .open(&mut open)
        .show(ctx, |ui| {
            dismissed = run_dialog(ui, editor, &source, &document)
        });
    if !visual_active(editor) {
        editor.scenarios.open &= open && !dismissed;
    }
}

fn run_dialog(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    source: &Path,
    document: &crate::source::SourceDocument,
) -> bool {
    let Definition::Scenario(room) = document.definition() else {
        return true;
    };
    let name = &document.header().name;
    let case = if let Some((path, id)) = &editor.scenarios.selected {
        widgets::dialog::header(ui, Icon::FileCode, name, &format!("Test program · {id}"));
        let Some(case) = room
            .program
            .as_ref()
            .filter(|case| path == source && &case.id == id)
        else {
            ui.colored_label(
                theme::WARNING.color(),
                "The test program changed. Open Run Test again to review the current program.",
            );
            return ui.button("Close").clicked();
        };
        Some(case)
    } else {
        let folder = source
            .parent()
            .and_then(Path::file_name)
            .and_then(|part| part.to_str())
            .unwrap_or(name);
        widgets::dialog::header(ui, Icon::Folder, folder, "This folder and its subfolders");
        None
    };
    let setup = case.and_then(|_| crate::run_ui::readiness::inspect_test(ui.ctx(), editor));
    let can_configure = editor.editable() && !crate::scene_ui::has_draft(editor);
    let source_error = setup
        .as_ref()
        .and_then(crate::run_ui::readiness::Setup::test_source_error);
    if widgets::dialog::is_native(ui.ctx()) {
        let key = ui.id().with("scenario-source-unavailable");
        let unavailable = source_error.is_some();
        let changed = ui.data_mut(|data| {
            let previous = data.get_temp::<bool>(key);
            data.insert_temp(key, unavailable);
            previous.is_some_and(|previous| previous != unavailable)
        });
        if changed {
            widgets::dialog::refit(ui.ctx());
        }
    }
    if let (Some(error), Some(case)) = (source_error, case) {
        widgets::dialog::body(ui, "scenario-source-problem", |ui| {
            session_details(ui, editor);
            widgets::dialog::notice(
                ui,
                widgets::dialog::Tone::Warning,
                "Test source unavailable",
                error,
            );
        });
        let actions = widgets::dialog::Footer {
            accept: "Configure test…",
            enabled: can_configure,
            dismiss: "Close",
            remove: None,
        }
        .show(ui);
        if actions.accept {
            configure_test(editor, case);
        }
        return actions.dismiss;
    }

    let reserve = if ui.available_width() < 420. {
        104.
    } else {
        48.
    };
    let (seeds_valid, anchor) =
        widgets::dialog::body_with_footer(ui, "scenario-session-content", reserve, |ui| {
            session_details(ui, editor);
            let anchor = setup
                .as_ref()
                .filter(|_| {
                    owned_snapshot(editor).is_none_or(|snapshot| snapshot.phase == Phase::Finished)
                })
                .and_then(|setup| setup.status(ui));
            if editor.source_dirty() {
                ui.label("Running a test saves the changes in this room.");
            }
            if let Some(case) = case {
                let deadline = crate::ui::quantity::compact(case.timeout_ns as f64 / 1e9, 3);
                ui.weak(format!("Time limit · {deadline} s of simulation time"));
            }
            let valid = seed_field(ui, &mut editor.scenarios.seed);
            if let Some(case) = case {
                widgets::dialog::section(ui, "Test source");
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Open Code…").clicked() {
                        let path = source.with_file_name(&case.manifest);
                        if let Err(error) = crate::code_editor::open(editor, source, &path) {
                            editor.scenarios.error = Some(error);
                        }
                    }
                    if widgets::button::action(
                        ui,
                        "Configure test…",
                        widgets::Action::Ordinary,
                        can_configure,
                    )
                    .clicked()
                    {
                        configure_test(editor, case);
                    }
                });
            }
            if let Some(error) = &editor.scenarios.error {
                widgets::dialog::notice(
                    ui,
                    widgets::dialog::Tone::Error,
                    "Test task could not continue",
                    error,
                );
            }
            (valid, anchor)
        });
    let enabled = seeds_valid && can_run(editor);
    let actions = widgets::dialog::Footer {
        accept: if case.is_some() {
            "Run in Viewport"
        } else {
            "Run Folder Tests"
        },
        enabled,
        dismiss: "Close",
        remove: None,
    }
    .show_with_secondary(
        ui,
        case.map(|_| widgets::dialog::Secondary {
            label: "Run in Background",
            enabled,
        }),
    );
    let review = actions
        .trigger
        .filter(|_| anchor.is_some() && setup.as_ref().is_some_and(|setup| setup.blocked()));
    if let (Some(setup), Some(anchor)) = (setup, anchor) {
        setup.repair_menu(&anchor, editor, review);
    }
    if review.is_none()
        && (actions.accept || actions.secondary)
        && let Err(error) = start(
            editor,
            case.map(|case| case.id.to_string()),
            actions.accept && case.is_some(),
        )
    {
        editor.scenarios.error = Some(error);
    }
    actions.dismiss
}

fn configure_test(editor: &mut Editor, case: &crate::source::TestProgram) {
    if let Ok((source, document)) = owner(editor) {
        editor.scenarios.form = Some(Form {
            source,
            revision: document.digest(),
            id: case.id.to_string(),
            manifest: case.manifest.clone(),
            deadline: (case.timeout_ns as f64 / 1e9).to_string(),
            baseline: None,
            create: false,
            existing: true,
            error: None,
        });
    }
}

fn seed_field(ui: &mut egui::Ui, seed: &mut String) -> bool {
    widgets::text_field::labeled(ui, "Random seeds (optional)", seed);
    match parse_seeds(seed) {
        Ok(seeds) => {
            let summary = match seeds.as_slice() {
                [] => "Use the saved seed for each test, or enter a list such as 4, 7.".into(),
                [seed] => format!("1 run per test · Seed {seed}"),
                seeds => format!("{} runs per test · One per seed", seeds.len()),
            };
            ui.label(summary);
            true
        }
        Err(error) => {
            ui.colored_label(theme::ERROR.color(), error);
            false
        }
    }
}

fn session_details(ui: &mut egui::Ui, editor: &mut Editor) {
    let Some(snapshot) = owned_snapshot(editor).cloned() else {
        return;
    };
    let folder = matches!(snapshot.target.as_ref(), Target::Folder { .. });
    if editor.scenarios.selected.is_some()
        && folder
        && let Some(report) = &snapshot.results
    {
        ui.horizontal_wrapped(|ui| {
            if widgets::button::icon_action(
                ui,
                Icon::Folder,
                "Last folder result",
                widgets::Action::Ordinary,
                true,
            )
            .clicked()
            {
                open_results(editor);
                editor.scenarios.open = false;
            }
            ui.weak(test_outcome(report).0);
        });
        return;
    }
    use widgets::dialog::Tone;
    if let Some(report) = &snapshot.results {
        let (outcome, tone) = test_outcome(report);
        if editor.scenarios.selected.is_none() != folder
            || matches!(snapshot.target.as_ref(), Target::Case { source, .. } if source != &snapshot.owner)
        {
            return;
        }
        let title = if folder {
            format!("Previous folder run · {outcome}")
        } else {
            format!("Previous test · {outcome}")
        };
        let detail = if report.preparation_error.is_some() {
            "Open Results to review what blocked the test run.".into()
        } else if let [case] = report.results.as_slice() {
            if case.status == crate::scenario::Status::PreparationFailed {
                format!(
                    "{} · seed {} · Simulation did not start",
                    case.scenario, case.seed
                )
            } else {
                let count = case.assertions.len();
                let label = if count == 1 {
                    "assertion"
                } else {
                    "assertions"
                };
                format!(
                    "{} · seed {} · {:.3} s · {count} {label}",
                    case.scenario,
                    case.seed,
                    case.logical_duration_ns as f64 / 1e9,
                )
            }
        } else {
            results::case_summary(report)
        };
        widgets::dialog::notice(ui, tone, &title, &detail);
    } else if snapshot.phase == Phase::Preparing
        && let Some(task) = &editor.scenarios.task
    {
        let detail = task.preparation_status();
        let (heading, detail) = if task.cancelling() {
            ("Cancelling test…", "Waiting for preparation to stop.")
        } else {
            ("Preparing test", detail.as_ref())
        };
        widgets::progress::status(ui, heading, None, detail, 14.);
    } else {
        widgets::dialog::notice(
            ui,
            Tone::Info,
            &format!("Test run · {:?}", snapshot.phase),
            "",
        );
    }
    ui.horizontal_wrapped(|ui| {
        if snapshot.state.prepared.is_some()
            && !visual_active(editor)
            && ui.button("View test state").clicked()
            && let Err(error) = view_test(editor)
        {
            editor.scenarios.error = Some(error);
        }
        if snapshot.phase != Phase::Finished
            && ui.button("Cancel test").clicked()
            && let Some(task) = &editor.scenarios.task
        {
            task.cancel();
        }
        if snapshot.results.is_some() && ui.button("View test results").clicked() {
            open_results(editor);
            editor.scenarios.open = false;
        }
    });
}

pub fn header(ui: &mut egui::Ui, editor: &mut Editor) {
    let Some(snapshot) = owned_snapshot(editor).cloned() else {
        return;
    };
    let source = snapshot
        .captured_source()
        .unwrap_or_else(|| match snapshot.target.as_ref() {
            Target::Case { source, .. } => source,
            _ => &snapshot.owner,
        });
    let name = snapshot
        .state
        .prepared
        .as_ref()
        .map(|prepared| prepared.root.root().header().name.as_str())
        .or_else(|| {
            snapshot
                .results
                .as_ref()?
                .results
                .iter()
                .filter(|result| source == Path::new(&result.scenario_source))
                .find_map(|result| result.scenario_name.as_deref())
        })
        .or_else(|| {
            let document = &editor.session.as_ref()?.files().get(source)?.document;
            Some(document.header().name.as_str())
        })
        .unwrap_or_else(|| {
            if matches!(snapshot.target.as_ref(), Target::Folder { .. }) {
                "Scenario tests"
            } else {
                "Scenario test"
            }
        })
        .to_owned();
    let (rect, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 56.), egui::Sense::hover());
    let mut actions = ui.new_child(
        egui::UiBuilder::new()
            .id_salt("test-context-actions")
            .max_rect(rect)
            .layout(egui::Layout::right_to_left(egui::Align::Center)),
    );
    if snapshot.state.observation.is_some() {
        capture_details(&mut actions, &snapshot, source);
        actions.weak("Read-only capture");
        show_capture_freshness(&mut actions, editor);
    }
    let right = (actions.min_rect().left() - ui.spacing().item_spacing.x).max(rect.left());
    let identity_rect = rect.with_max_x(right);
    ui.scope_builder(
        egui::UiBuilder::new()
            .id_salt("test-context-identity")
            .max_rect(identity_rect)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
        |ui| {
            ui.set_clip_rect(ui.clip_rect().intersect(identity_rect));
            let back = editor
                .scenarios
                .return_results
                .as_ref()
                .map_or("Return to setup", results::Visit::label);
            if widgets::button::icon_action(ui, Icon::Back, back, widgets::Action::Ordinary, true)
                .clicked()
            {
                return_from_test_view(editor);
                return;
            }
            let work_name = crate::workbench::work_name(editor);
            let title = if crate::workbench::work_name_matches(editor, &name) {
                "Scenario test".to_owned()
            } else {
                format!("Scenario test · {name}")
            };
            let context = snapshot
                .state
                .prepared
                .as_ref()
                .map(|world| &world.root)
                .or_else(|| {
                    editor
                        .resolved
                        .as_ref()
                        .filter(|root| snapshot.phase == Phase::Preparing && root.entry == source)
                });
            ui.scope_builder(egui::UiBuilder::new(), |ui| {
                if context.is_some() {
                    let available = ui.available_width();
                    let context_width = (available * 0.4).min(200.);
                    ui.set_max_width(available - context_width);
                }
                ui.add(egui::Label::new(egui::RichText::new(title).strong()).truncate())
                    .on_hover_text(&name);
            });
            crate::workbench::simulation_context(ui, context, work_name, &name);
        },
    );
}

enum CaptureStatus {
    Current,
    Outdated(String),
}

fn show_capture_freshness(ui: &mut egui::Ui, editor: &Editor) {
    ui.ctx().request_repaint_after(CAPTURE_CHECK_INTERVAL);
    let Some(status) = capture_status(editor) else {
        return;
    };
    let (rect, _) = ui.allocate_exact_size(egui::vec2(10., 10.), egui::Sense::hover());
    ui.painter().circle_filled(
        rect.center(),
        1.25,
        theme::SECONDARY.color().gamma_multiply(0.7),
    );
    match status {
        CaptureStatus::Outdated(detail) => {
            ui.colored_label(theme::WARNING.color(), "Outdated")
                .on_hover_text(detail);
        }
        CaptureStatus::Current => {
            ui.colored_label(theme::SECONDARY.color(), "Current")
                .on_hover_text(
                    "The captured definitions, geometry and Rust inputs match the open Scenario.",
                );
        }
    }
}

fn capture_status(editor: &Editor) -> Option<CaptureStatus> {
    let check = editor.scenarios.freshness.as_ref()?;
    if editor
        .resolved
        .as_ref()
        .is_none_or(|current| current.entry != check.capture.root.entry)
        || editor.scenarios.snapshot.as_ref().is_none_or(|snapshot| {
            snapshot
                .state
                .prepared
                .as_ref()
                .is_none_or(|capture| !Arc::ptr_eq(capture, &check.capture))
                || snapshot
                    .program_inputs
                    .as_ref()
                    .is_none_or(|program| !Arc::ptr_eq(program, &check.program))
        })
    {
        return None;
    }
    let changed = crate::run_ui::changed_dependencies(editor, &check.capture);
    if !changed.is_empty() {
        let sources = changed
            .iter()
            .map(|path| path.display().to_string())
            .collect::<Vec<_>>()
            .join("\n");
        Some(CaptureStatus::Outdated(format!(
            "Changed authored inputs\n{sources}"
        )))
    } else if check.changed == Some(true) {
        Some(CaptureStatus::Outdated(
            "Captured Rust inputs have changed.".into(),
        ))
    } else if check.changed == Some(false) && !editor.assets.is_loading() {
        Some(CaptureStatus::Current)
    } else {
        None
    }
}

fn capture_details(ui: &mut egui::Ui, snapshot: &Snapshot, source: &Path) {
    widgets::button::toolbar_menu(
        ui,
        Icon::Info,
        "Test capture details",
        "Inspect the exact Scenario source and captured test identity.",
        true,
        |ui| {
            ui.set_max_width(360.);
            ui.strong(if snapshot.captured_source().is_some() {
                "Captured Scenario source"
            } else {
                "Scenario source"
            });
            ui.add(
                egui::Label::new(egui::RichText::new(source.display().to_string()).monospace())
                    .selectable(true)
                    .wrap(),
            );
            if let (Some(case), Some(seed)) = (&snapshot.case, snapshot.seed) {
                ui.label(format!("{case} · seed {seed}"));
            }
        },
    );
}

pub(crate) fn visual_canvas(editor: &mut Editor, response: &egui::Response) {
    if response.clicked()
        && let Some(at) = response.interact_pointer_pos()
    {
        let selection = crate::viewport::surface(editor, at)
            .map(|hit| crate::run_ui::Selection::Solid(hit.body));
        if selection.is_some()
            && (!crate::workbench::work_area_maximized(editor)
                || crate::ui::click_modifiers(&response.ctx, response).alt)
        {
            crate::run_ui::open_inspection(editor);
        }
        if crate::run_ui::inspector(editor).selection != selection {
            crate::run_ui::inspector_mut(editor).selection = selection;
            editor.revision = editor.revision.wrapping_add(1);
        }
    }
}
pub(crate) fn visual_transport(root: &mut egui::Ui, editor: &mut Editor) {
    let Some(snapshot) = owned_snapshot(editor).cloned() else {
        return;
    };
    widgets::transport::panel(root, "scenario-transport", |ui| {
        let preparing =
            editor.scenarios.replacement.is_some() || snapshot.phase == Phase::Preparing;
        let (label, color) = if preparing {
            ("Preparing test…", theme::TEXT.color())
        } else if snapshot.phase == Phase::Finished {
            ("Completed", theme::TEXT.color())
        } else if snapshot.phase == Phase::Paused {
            ("Paused", theme::TEXT.color())
        } else {
            ("Running test", theme::TEXT.color())
        };
        let elapsed = snapshot
            .state
            .observation
            .as_ref()
            .filter(|_| !preparing)
            .map(|observation| observation.time_ns);
        let speed = if !preparing && snapshot.phase == Phase::Finished {
            widgets::transport::Speed::Hidden
        } else {
            widgets::transport::Speed::Visible(
                editor
                    .scenarios
                    .speed
                    .ratio
                    .filter(|_| !preparing && snapshot.phase == Phase::Running),
            )
        };
        widgets::transport::status(
            ui,
            label,
            elapsed,
            speed,
            color,
            &["Preparing test…", "Running test", "Paused", "Completed"],
        );
        ui.separator();

        if snapshot.phase == Phase::Finished {
            let origin = editor.scenarios.return_results.as_ref();
            let report_action = if origin.is_some() {
                "View current result"
            } else {
                "View results"
            };
            let showing_current = results_visible(editor)
                && results::selected_report(editor)
                    .zip(snapshot.results.as_ref())
                    .is_some_and(|(shown, current)| Arc::ptr_eq(shown, current));
            if snapshot.results.is_some()
                && !showing_current
                && (!origin.is_some_and(|visit| visit.is_current(editor))
                    || results_visible(editor))
                && widgets::action(ui, report_action, widgets::Action::Primary, true).clicked()
            {
                open_results(editor);
            }
            if !preparing && snapshot.captured_source().is_some() && snapshot.seed.is_some() {
                let save = editor.source_dirty();
                let (label, help) = if save {
                    (
                        "Save and run updated test",
                        "Save applied Project source, then run the test with the captured seed selection.",
                    )
                } else if matches!(capture_status(editor), Some(CaptureStatus::Outdated(_))) {
                    (
                        "Run updated test",
                        "Run the latest saved test with the captured seed selection.",
                    )
                } else if matches!(
                    snapshot.target.as_ref(),
                    Target::Folder { .. } | Target::Case { .. }
                ) {
                    (
                        "Run this case again",
                        "Run the visible Scenario from its latest saved source with this case's seed.",
                    )
                } else {
                    (
                        "Run again",
                        "Run the latest saved test with the same seeds.",
                    )
                };
                if widgets::action(ui, label, widgets::Action::Ordinary, true)
                    .on_hover_text(help)
                    .clicked()
                    && let Some(target) = snapshot.repeat_target()
                {
                    let saved = if save {
                        editor.save_for_scenario_rerun(&snapshot.owner)
                    } else {
                        Ok(())
                    };
                    editor.scenarios.error = saved.err();
                    if editor.scenarios.error.is_none() {
                        editor.scenarios.replacement =
                            Some(Task::spawn(snapshot.owner.clone(), target, true));
                    }
                }
            }
        } else if let Some(task) = editor.scenarios.task.as_ref() {
            if !preparing {
                let paused = snapshot.phase == Phase::Paused;
                if widgets::action(
                    ui,
                    if paused { "Resume" } else { "Pause" },
                    widgets::Action::Ordinary,
                    true,
                )
                .clicked()
                {
                    task.pause(!paused);
                }
                if paused
                    && widgets::action(ui, "Step", widgets::Action::Ordinary, true)
                        .on_hover_text("Advance by one simulation step.")
                        .clicked()
                    && let Err(error) = task.step()
                {
                    editor.scenarios.error = Some(error);
                }
            }
            if !preparing
                && widgets::action(ui, "Cancel test", widgets::Action::Ordinary, true)
                    .on_hover_text("Stop this test and keep its partial results.")
                    .clicked()
            {
                task.cancel();
            }
            if !preparing
                && let Some(pace) = widgets::transport::pace(ui, snapshot.state.pacing, true)
            {
                task.pacing(pace);
            }
        }
        if !preparing
            && (snapshot.phase != Phase::Finished || !results_visible(editor))
            && let Some(seed) = snapshot.seed
        {
            ui.weak(format!("Seed {seed}"));
        }
        if let Some(error) = &editor.scenarios.error {
            ui.menu_button(
                egui::RichText::new("Test issue").color(theme::ERROR.color()),
                |ui| {
                    ui.set_max_width(360.);
                    egui::ScrollArea::vertical()
                        .max_height(220.)
                        .show(ui, |ui| {
                            ui.add(egui::Label::new(error).selectable(true).wrap());
                        });
                },
            );
        }
    });
}

pub(crate) fn capture_progress(ui: &mut egui::Ui, editor: &Editor) {
    let Some(snapshot) = owned_snapshot(editor) else {
        return;
    };
    let Some(case) = &snapshot.case else {
        return;
    };
    ui.separator();
    ui.weak("Test case");
    ui.label(case.replace('_', " ")).on_hover_text(case);
    if snapshot.phase != Phase::Finished {
        match snapshot.assertions {
            0 => {}
            1 => {
                ui.weak("1 check recorded");
            }
            count => {
                ui.weak(format!("{count} checks recorded"));
            }
        }
    }
}

pub(crate) fn cancel_native_task(editor: &mut Editor, form: bool) {
    if form {
        editor.scenarios.form = None;
    } else {
        editor.scenarios.open = false;
    }
}

pub(crate) fn review_setup(editor: &mut Editor) {
    editor.scenarios.reviewing_setup =
        editor.scenarios.open && editor.scenarios.selected.is_some() && owner(editor).is_ok();
    cancel_native_task(editor, false);
}

pub(crate) fn setup_review_origin(state: &State) -> Option<&Path> {
    if !state.reviewing_setup {
        return None;
    }
    state.selected.as_ref().map(|(path, _)| path.as_path())
}

pub(crate) fn resume_test_after_review(editor: &mut Editor) -> Result<(), String> {
    editor.scenarios.reviewing_setup = false;
    let (path, document) = owner(editor)?;
    let Some((source, id)) = &editor.scenarios.selected else {
        return Err("Open Run Test to choose the current program.".into());
    };
    if &path != source
        || !matches!(document.definition(), Definition::Scenario(scenario)
            if scenario.program.as_ref().is_some_and(|program| &program.id == id))
    {
        return Err(
            "The test program changed. Open Run Test again to review the current program.".into(),
        );
    }
    editor.select(id.clone());
    editor.scenarios.open = true;
    Ok(())
}

pub(crate) fn link_template(editor: &mut Editor, path: &Path) -> Result<(), String> {
    let (source, authored) = owner(editor)?;
    let path = crate::resolution::entry(path)?;
    if crate::documents::catalog_source(&path)
        && phoxal_tooling::project::directory(&source).is_some()
    {
        return Err("Link a Library Scene through the saved Project's Library dependency.".into());
    }
    let document = crate::resolution::read_source(&path)?;
    if document.kind() != Kind::Scene {
        return Err("Choose a standalone Scene template".into());
    }
    let uid = document
        .header()
        .uid
        .clone()
        .ok_or("The template has no definition UID")?;
    let template = crate::resolution::resolve(&path)?;
    template.require_valid()?;
    require_distinct_subject(&authored, &template)?;
    let relative = crate::assembly_ui::local_reference(source.parent().unwrap(), &path)?;
    set_template(editor, SceneReference::Local(relative), uid)
}

pub(crate) fn library_template_destination(
    editor: &Editor,
) -> Result<(PathBuf, SourceDigest), String> {
    let (path, document) = owner(editor)?;
    if !editor.editable() {
        return Err("Open an editable Scenario to link a Library Scene.".into());
    }
    if editor.has_editor_draft()
        || editor.run.state.mode != crate::run::Mode::Stopped
        || editor.run.preparing
        || visual_active(editor)
    {
        return Err("Return to the room and apply or cancel the current edit first.".into());
    }
    Ok((path, document.digest()))
}

pub(crate) fn review_library_template(
    editor: &Editor,
    destination: &(PathBuf, SourceDigest),
    path: &Path,
    uid: &DefinitionUid,
) -> Result<(), String> {
    if &library_template_destination(editor)? != destination {
        return Err("The Scenario changed. Reopen the Library and select the Scene again.".into());
    }
    let template = crate::resolution::resolve(path)?;
    template.require_valid()?;
    if template.root().kind() != Kind::Scene || template.root().header().uid.as_ref() != Some(uid) {
        return Err("The selected Library Scene changed. Reopen the Library and try again.".into());
    }
    let authored = editor.document().ok_or("Open a Scenario first")?;
    require_distinct_subject(&authored, &template)
}

fn require_distinct_subject(
    document: &crate::source::SourceDocument,
    template: &crate::resolution::ResolvedRoot,
) -> Result<(), String> {
    let Definition::Scenario(scenario) = document.definition() else {
        return Err("Open a Scenario first.".into());
    };
    for subject in &scenario.participants {
        if template.occurrences.iter().any(|occurrence| {
            occurrence.path.instances.as_slice() == std::slice::from_ref(&subject.id)
        }) {
            return Err(format!(
                "The selected Scene already uses occurrence ID {}.",
                subject.id
            ));
        }
    }
    Ok(())
}

pub(crate) fn link_library_template(
    editor: &mut Editor,
    alias: InstanceId,
    uid: DefinitionUid,
) -> Result<(), String> {
    set_template(editor, SceneReference::Library(alias), uid)
}

fn set_template(
    editor: &mut Editor,
    reference: SceneReference,
    uid: DefinitionUid,
) -> Result<(), String> {
    let (_, authored) = owner(editor)?;
    let Definition::Scenario(scenario) = authored.definition() else {
        unreachable!()
    };
    let step_ns = scenario.template.as_ref().and_then(|link| link.step_ns);
    editor.apply(&[Edit::SetTemplate(SourceLink {
        reference,
        uid,
        step_ns,
    })])
}

pub(crate) fn scaffold_scene(
    scenario: &mut crate::documents::DocumentSession,
    primary: crate::source::Include,
    step_ns: u64,
) -> Result<(PathBuf, String), String> {
    use crate::source::{Environment, SourceDocument};

    let filename = "world.scene.xml";
    let path = scenario.package.join(filename);
    if path.symlink_metadata().is_ok() {
        return Err(format!("A Scene already exists at {}", path.display()));
    }
    let uid = DefinitionUid::from_bytes(*uuid::Uuid::new_v4().as_bytes())
        .map_err(|error| error.to_string())?;
    let name = phoxal_tooling::format::xml::escape(&scenario.root().header().name);
    let source = format!(
        "<scene schema=\"{}\" uid=\"{uid}\" version=\"{}\" name=\"{name} world\"/>\n",
        crate::source::SCHEMA_VERSION,
        crate::source::INITIAL_VERSION,
    );
    let scene = SourceDocument::parse(&source)
        .and_then(|doc| {
            doc.apply(&Edit::SetEnvironment(Environment {
                step_ns,
                ..Environment::default()
            }))
        })
        .map_err(|error| error.to_string())?;
    scenario.apply(
        &scenario.entry.clone(),
        &[
            Edit::SetTemplate(SourceLink {
                reference: SceneReference::Local(filename.into()),
                uid,
                step_ns: None,
            }),
            Edit::AddInclude(primary),
        ],
    )?;
    Ok((path, scene.write()))
}

type RelatedEntries = Vec<(PathBuf, String)>;

pub(crate) fn related(editor: &mut Editor) {
    let Some(document) = editor
        .document()
        .filter(|document| document.kind().is_assembly())
    else {
        return;
    };
    let Some(uid) = document.header().uid.clone() else {
        return;
    };
    let Some(source) = editor.active.clone() else {
        return;
    };
    use phoxal_tooling::project::{self, Project};
    let (location, related_project) = if document.kind() == Kind::System
        && let Some(directory) = project::directory(&source)
    {
        (directory.join(project::MANIFEST), true)
    } else if let Some(folder) = editor
        .session
        .as_ref()
        .and_then(|session| session.package.parent())
    {
        (folder.to_path_buf(), false)
    } else {
        return;
    };
    editor.scenarios.related = Some(crate::preparation::Job::spawn(move |cancel| {
        let paths = if related_project {
            let project = Project::open(&location)?;
            if project.require_system()? != source {
                return Err("Open the System declared by this Project.".into());
            }
            project.definitions
        } else {
            crate::scenario::discover(&location)?
        };
        Ok(paths
            .into_iter()
            .take_while(|_| !cancel.load(std::sync::atomic::Ordering::Acquire))
            .filter_map(|path| {
                let document = crate::resolution::read_source(&path).ok()?;
                let Definition::Scenario(scenario) = document.definition() else {
                    return None;
                };
                let subject = scenario
                    .participants
                    .iter()
                    .find(|subject| subject.expected_uid.as_ref() == Some(&uid))?;
                let resolved = crate::resolution::resolve(&path).ok()?;
                resolved.require_valid().ok()?;
                if resolved.root().digest() != document.digest()
                    || !resolved.occurrences.iter().any(|occurrence| {
                        occurrence.path.instances.as_slice() == std::slice::from_ref(&subject.id)
                            && occurrence.source == source
                    })
                {
                    return None;
                }
                Some((path, document.header().name.clone()))
            })
            .collect())
    }));
    editor.scenarios.related_entries = None;
    editor.scenarios.related_project = related_project;
}

fn show_related(ctx: &egui::Context, editor: &mut Editor) {
    if let Some(result) = editor.scenarios.related.as_mut().and_then(|job| job.poll()) {
        editor.scenarios.related = None;
        editor.scenarios.related_entries = Some(result);
    }
    if editor.scenarios.related.is_none() && editor.scenarios.related_entries.is_none() {
        return;
    }
    let mut open = true;
    let mut selected = None;
    let mut close = false;
    widgets::dialog::task_window(ctx, "Related Scenarios")
        .route("related-scenarios")
        .open(&mut open)
        .show(ctx, |ui| {
            widgets::dialog::header(
                ui,
                Icon::FileCode,
                "Related Scenarios",
                if editor.scenarios.related_project {
                    "Scenarios declared by this System's Project"
                } else {
                    "Scenarios in the nearby workspace that reference this definition"
                },
            );
            widgets::dialog::body(ui, "related-scenario-list", |ui| {
                match &editor.scenarios.related_entries {
                    None => {
                        ui.spinner();
                    }
                    Some(Err(error)) => {
                        ui.colored_label(theme::WARNING.color(), error);
                    }
                    Some(Ok(entries)) => {
                        if entries.is_empty() {
                            ui.weak(if editor.scenarios.related_project {
                                "No declared Project Scenarios resolve to this System."
                            } else {
                                "No nearby Scenarios reference this definition."
                            });
                        }
                        for (path, name) in entries {
                            if widgets::button::icon_action(
                                ui,
                                Icon::FileCode,
                                name,
                                widgets::Action::Ordinary,
                                true,
                            )
                            .on_hover_text(path.display().to_string())
                            .clicked()
                            {
                                selected = Some(path.clone());
                            }
                        }
                    }
                }
            });
            close = crate::ui::modal::actions(ui, "", false).cancel;
        });
    if !open || close || selected.is_some() {
        close_related(editor);
    }
    if let Some(path) = selected {
        editor.request(crate::app::Intent::Open(path));
    }
}

pub(crate) fn close_related(editor: &mut Editor) {
    editor.scenarios.related = None;
    editor.scenarios.related_entries = None;
}
