//! Document-owned Rust editing. Cargo and compiler execution stay in the managed builder.
mod dependencies;
mod insight;
mod outline;
mod panels;
use super::{activity::Activity, workspace};
use crate::{
    app::{Editor, Intent},
    preparation::Job,
    source::Kind,
    ui::{
        icons::Icon,
        theme,
        widgets::{self, surface::Surface},
    },
};
use bevy_egui::egui;
use egui_extras::syntax_highlighting::{CodeTheme, highlight};
use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

#[derive(Default)]
pub(super) struct State {
    insight: insight::Insight,
    owner: Option<PathBuf>,
    files: Vec<PathBuf>,
    selected: Option<PathBuf>,
    next_refresh: Option<Instant>,
    outline: outline::Outline,
    outline_changed: bool,
    jump: Option<(usize, usize)>,
    cursor: Option<(usize, usize)>,
    history: [bool; 2],
    history_request: Option<bool>,
    find: Option<String>,
    find_focus: bool,
    replacement: Option<String>,
    find_offset: usize,
    match_range: Option<egui::text::CCursorRange>,
    new_file: Option<String>,
    file_group: Option<(&'static str, &'static str)>,
    focus_new_file: bool,
    dependency: dependencies::Draft,
    conflict: Option<String>,
    progress: crate::software_check::CheckProgress,
    check: Option<Job<Report>>,
    output: Option<Result<Report, String>>,
    check_outdated: bool,
}

struct Report {
    passed: bool,
    diagnostics: String,
    locations: Vec<Diagnostic>,
}

struct Diagnostic {
    file: PathBuf,
    line: usize,
    column: usize,
    end: usize,
    warning: bool,
    description: String,
}

fn editable_history(state: &State, editor: &Editor, redo: bool) -> bool {
    editor.editable() && state.history[usize::from(redo)]
}

/// Park text and cursors with the document, releasing its disposable builder VM.
pub(crate) fn suspend(editor: &mut Editor) {
    editor.activity.source.insight.suspend();
}

pub(super) fn history_available(editor: &Editor, redo: bool) -> bool {
    editable_history(&editor.activity.source, editor, redo)
}

pub(super) fn history(editor: &mut Editor, redo: bool) {
    editor.activity.source.history_request = Some(redo);
}

pub(super) fn cursor(editor: &Editor) -> Option<(usize, usize)> {
    editor.activity.source.cursor
}

pub(super) fn return_to_workspace(editor: &mut Editor) {
    super::clear_inspection(editor);
    editor.activity.source_shown = false;
}

/// The Driver configuration and its source share the same side panels.
pub(super) fn owns_workspace(editor: &Editor, activity: Activity) -> bool {
    visible(editor, activity)
        || (activity == Activity::Develop
            && editor.session.as_ref().is_some_and(|session| {
                session.root().kind() == Kind::Component
                    && editor.active.as_ref() == Some(&session.entry)
                    && phoxal_project::rust_manifest(&session.entry, session.root()).is_some()
            }))
}

pub(super) fn visible(editor: &Editor, activity: Activity) -> bool {
    let Some(session) = editor.session.as_ref() else {
        return false;
    };
    if crate::scenario_ui::visual_active(editor) || editor.active.as_ref() != Some(&session.entry) {
        return false;
    }
    let kind = session.root().kind();
    if kind == Kind::Behavior {
        return activity == Activity::Develop;
    }
    let workspace = match kind {
        Kind::Scenario => Activity::Design,
        Kind::System | Kind::Component => Activity::Develop,
        _ => return false,
    };
    activity == workspace
        && editor.activity.source_shown
        && phoxal_project::rust_manifest(&session.entry, session.root()).is_some()
}

pub(crate) fn open(editor: &mut Editor, owner: &Path, manifest: &Path) -> Result<(), String> {
    let owner = crate::resolution::entry(owner)?;
    let fresh = !editor.has_document_tab(&owner);
    if editor.session.as_ref().is_none_or(|s| s.entry != owner)
        || editor.active.as_ref() != Some(&owner)
    {
        editor.open_in_tab(Intent::Open(owner.clone()))?;
    }
    if editor.simulation_parent() == Some(&owner) {
        editor.leave_tab_simulation()?;
    }
    let session = editor
        .session
        .as_ref()
        .ok_or("Open the source's document.")?;
    if editor.active.as_ref() != Some(&owner)
        || session.entry != owner
        || phoxal_project::rust_manifest(&owner, session.root()).as_deref() != Some(manifest)
    {
        return Err(
            "The package reference has changed. Open code from its owning document.".into(),
        );
    }
    if session.root().kind() == Kind::Scenario {
        crate::scenario_ui::park_for_workspace(editor);
        crate::workbench::activity::show_design(editor);
        crate::scenario_ui::show_program_source(editor);
    } else if fresh {
        Activity::Develop.select(editor);
    } else {
        super::activity::switch_here(editor, Activity::Develop)?;
    }
    super::clear_inspection(editor);
    editor.activity.source_shown = true;
    Ok(())
}

fn inventory(manifest: &Path, driver: bool) -> Result<Vec<PathBuf>, String> {
    let root = manifest.parent().ok_or("Missing Rust package directory.")?;
    if manifest.canonicalize().ok().as_deref() != Some(manifest) || !manifest.is_file() {
        return Err(format!(
            "Restore the package manifest at {}.",
            manifest.display()
        ));
    }
    let mut files = Vec::new();
    let mut remaining = 4096;
    for member in ["", "hardware", "simulation"] {
        if !driver && !member.is_empty() {
            break;
        }
        let dir = root.join(member);
        let cargo = dir.join("Cargo.toml");
        if cargo.canonicalize().ok().as_deref() != Some(&cargo) || !cargo.is_file() {
            continue;
        }
        let library = phoxal_project::rust_library_file(&cargo);
        if library.starts_with(&dir)
            && library.canonicalize().ok().as_ref() == Some(&library)
            && library.is_file()
        {
            files.push(library);
        }
        files.push(cargo);
        let build = dir.join("build.rs");
        if build.symlink_metadata().is_ok_and(|m| m.is_file()) {
            files.push(build);
        }
        let mut dirs = vec![dir.join("src")];
        while let Some(dir) = dirs.pop() {
            if !dir.symlink_metadata().is_ok_and(|m| m.is_dir()) {
                continue;
            }
            for entry in fs::read_dir(dir).map_err(|e| e.to_string())? {
                if remaining == 0 {
                    return Err("Source browser exceeds 4096 package entries.".into());
                }
                remaining -= 1;
                let entry = entry.map_err(|e| e.to_string())?;
                if entry.file_name().to_string_lossy().starts_with('.') {
                    continue;
                }
                let kind = entry.file_type().map_err(|e| e.to_string())?;
                let path = entry.path();
                if kind.is_dir() {
                    dirs.push(path);
                } else if kind.is_file() && path.extension().is_some_and(|ext| ext == "rs") {
                    files.push(path);
                }
            }
        }
    }
    files.sort();
    files.dedup();
    Ok(files)
}

impl State {
    fn select(&mut self, editor: &mut Editor, file: &Path) -> Result<(), String> {
        editor
            .session
            .as_mut()
            .ok_or("Document closed.")?
            .open_rust_file(file)?;
        self.insight.result_reset();
        self.dependency = Default::default();
        self.file_group = None;
        self.selected = Some(file.into());
        self.find_offset = 0;
        self.match_range = None;
        self.outline_changed = true;
        self.cursor = None;
        self.history = [false; 2];
        self.conflict = None;
        self.next_refresh = None;
        Ok(())
    }

    fn invalidate_check(&mut self) {
        self.check = None;
        if self
            .output
            .as_ref()
            .is_some_and(|r| r.as_ref().is_ok_and(|report| report.passed))
        {
            self.output = None;
        } else {
            self.check_outdated = self.output.is_some();
        }
    }

    fn check(&mut self, owner: PathBuf) {
        self.check_outdated = false;
        self.output = None;
        self.progress = Default::default();
        let progress = self.progress.clone();
        let files = self.files.clone();
        self.check = Some(Job::spawn(move |cancel| {
            let outputs = crate::powered::build::check_definition(&owner, &cancel, |stage| {
                progress.update(stage)
            })?;
            let diagnostics = outputs
                .iter()
                .map(|output| output.diagnostics())
                .collect::<Vec<_>>()
                .join("\n");
            let mut locations = Vec::new();
            for record in outputs.iter().flat_map(|output| output.compiler_messages()) {
                let message = &record["message"];
                let Some(span) = message["spans"]
                    .as_array()
                    .and_then(|spans| spans.iter().find(|s| s["is_primary"] == true))
                else {
                    continue;
                };
                let Some(file) = span["file_name"].as_str().map(Path::new) else {
                    continue;
                };
                let path = if file.is_absolute() {
                    Some(file.to_owned())
                } else {
                    // Relative spans belong to the compiler target's package, including dependencies.
                    record["manifest_path"]
                        .as_str()
                        .map(Path::new)
                        .and_then(Path::parent)
                        .map(|p| p.join(file))
                };
                if let Some(path) = path
                    .and_then(|path| path.canonicalize().ok())
                    .filter(|p| files.contains(p))
                {
                    let line = span["line_start"].as_u64().unwrap_or(1) as usize;
                    let column = span["column_start"].as_u64().unwrap_or(1) as usize;
                    let end = if span["line_start"] == span["line_end"] {
                        span["column_end"].as_u64().unwrap_or(1) as usize
                    } else {
                        column + 1
                    };
                    locations.push(Diagnostic {
                        file: path,
                        line,
                        column,
                        end,
                        warning: message["level"] == "warning",
                        description: message["message"]
                            .as_str()
                            .unwrap_or("Compiler diagnostic")
                            .to_owned(),
                    });
                    if locations.len() == 64 {
                        break;
                    }
                }
            }
            Ok(Report {
                passed: outputs
                    .iter()
                    .all(|output| output.success && !output.truncated),
                diagnostics,
                locations,
            })
        }));
    }

    fn refresh(&mut self, editor: &mut Editor, path: &Path) -> Result<(), String> {
        let session = editor.session.as_mut().ok_or("Document closed.")?;
        session.open_rust_file(path)?;
        let file = &session.rust_buffers()[path];
        if path.canonicalize().ok().as_deref() != Some(path) {
            return Err("Source moved or was replaced. Your open text is retained.".into());
        }
        let current = crate::resolution::read_text(path, 1024 * 1024)?;
        if current != file.baseline {
            if file.dirty() {
                return Err(
                    "This file also changed on disk. Copy any edits you need before reloading."
                        .into(),
                );
            }
            session.reload_rust_file(path)?;
            self.outline_changed = true;
            self.invalidate_check();
        }
        Ok(())
    }
}

pub(super) fn scenario_views(ui: &mut egui::Ui, editor: &mut Editor, source: bool) {
    if !source
        && !editor.session.as_ref().is_some_and(|session| {
            session.root().kind() == Kind::Scenario
                && editor.active.as_ref() == Some(&session.entry)
                && phoxal_project::rust_manifest(&session.entry, session.root()).is_some()
        })
    {
        return;
    }
    match workspace::views(ui, &["Scene setup", "Test code"], usize::from(source)) {
        Some(0) => return_to_workspace(editor),
        Some(1) => {
            if let Some(owner) = editor.active.clone() {
                workspace::open_source(editor, &owner);
            }
        }
        _ => {}
    }
}

pub(super) fn show(ui: &mut egui::Ui, editor: &mut Editor) {
    let Some(doc) = editor.document() else { return };
    let Some(owner) = editor.active.clone() else {
        return;
    };
    let Some(manifest) = phoxal_project::rust_manifest(&owner, &doc) else {
        return;
    };
    ui.push_id(&owner, |ui| {
        let mut state = std::mem::take(&mut editor.activity.source);
        if state.owner.as_ref() != Some(&owner) {
            state = State {
                owner: Some(owner.clone()),
                ..Default::default()
            };
            match inventory(&manifest, doc.kind() == Kind::Component) {
                Ok(files) => {
                    let first = phoxal_project::rust_library_file(&manifest);
                    let selected = editor
                        .session
                        .as_ref()
                        .and_then(|s| {
                            s.rust_buffers()
                                .iter()
                                .find(|(_, f)| f.owner == owner && f.dirty())
                                .map(|(path, _)| path.clone())
                        })
                        .unwrap_or_else(|| {
                            if files.contains(&first) {
                                first
                            } else {
                                manifest.clone()
                            }
                        });
                    state.files = files;
                    if let Err(error) = state.select(editor, &selected) {
                        state.conflict = Some(error);
                    }
                }
                Err(error) => state.conflict = Some(error),
            }
        }
        if let Some(result) = state.check.as_mut().and_then(Job::poll) {
            state.output = Some(result);
            state.check = None;
        }
        if let Some(path) = state.selected.clone()
            && state.next_refresh.is_none_or(|next| Instant::now() >= next)
        {
            state.conflict = state.refresh(editor, &path).err();
            state.next_refresh = Some(Instant::now() + Duration::from_secs(1));
        }
        ui.ctx().request_repaint_after(Duration::from_secs(1));
        if state.outline_changed {
            state.outline = state
                .selected
                .as_ref()
                .and_then(|path| {
                    let file = editor.session.as_ref()?.rust_buffers().get(path)?;
                    Some(if path.extension().is_some_and(|ext| ext == "rs") {
                        outline::Outline::read(&file.text)
                    } else {
                        outline::Outline::manifest(&file.text)
                    })
                })
                .unwrap_or_default();
            state.outline_changed = false;
        }
        insight::poll(editor, &mut state);
        let root = manifest.parent().unwrap();
        let kind = doc.kind();
        let system = kind == Kind::System;
        if system {
            super::develop::controller_panels(ui, editor, &doc, |ui, editor, query| {
                panels::browser(ui, editor, &mut state, root, kind, query)
            });
        } else {
            workspace::browser(ui, editor, |ui, editor, query| {
                egui::ScrollArea::vertical()
                    .id_salt("source-files")
                    .show(ui, |ui| {
                        panels::browser(ui, editor, &mut state, root, kind, query)
                    })
                    .inner
            });
            workspace::inspector(ui, editor, |ui, editor| {
                panels::context(ui, editor, &mut state, &doc, root);
            });
        }
        let editing = visible(editor, Activity::current(editor));
        let separate_tabs = workspace::toolbar(ui, editor, |ui, editor| {
            match kind {
                Kind::Component => {
                    if let Some(view) =
                        workspace::views(ui, &["Driver", "Source"], usize::from(editing))
                    {
                        super::clear_inspection(editor);
                        state.file_group = None;
                        editor.activity.source_shown = view == 1;
                    }
                }
                Kind::System => super::develop::controller_views(ui, editor),
                Kind::Scenario => scenario_views(ui, editor, true),
                _ => {}
            }
            editing && panels::tools(ui, editor, &mut state, &owner, &manifest)
        });
        if editing {
            panels::canvas(ui, editor, &mut state, root, separate_tabs);
        } else {
            egui::CentralPanel::default()
                .frame(Surface::Canvas.frame().inner_margin(16.))
                .show(ui, |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("driver-setup")
                        .show(ui, |ui| {
                            ui.set_max_width(620.);
                            super::system::component_development(ui, editor, &doc);
                        });
                });
        }
        editor.activity.source = state;
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{documents::DocumentSession, state::Recovery};
    use phoxal::model::identity::DefinitionUid;

    #[test]
    fn overlays_leave_the_source_rectangle_fixed_and_failed_checks_dismissible() {
        let directory = tempfile::tempdir().unwrap();
        let uid = DefinitionUid::from_bytes([93; 16]).unwrap();
        let mut session =
            DocumentSession::create(directory.path(), Kind::Behavior, uid.clone(), "Blink")
                .unwrap();
        crate::behavior_package::seed(&mut session, &uid, "Blink", Vec::new()).unwrap();
        let file = session.entry.with_file_name("src/lib.rs");
        let mut editor = Editor::testing(session);
        let ctx = crate::ui_qualification::context();
        let id = egui::Id::new(("rust-source-buffer", &file));
        for size in [egui::vec2(1280., 720.), egui::vec2(1440., 900.)] {
            let frame = |editor: &mut Editor| {
                crate::ui_qualification::frame_size(&ctx, editor, Vec::new(), size)
            };
            frame(&mut editor);
            frame(&mut editor);
            let before = ctx.read_response(id).unwrap().rect;
            editor.activity.source.check_outdated = false;
            let marker = id.with(("diagnostic", 2usize));
            editor.activity.source.output = Some(Ok(Report {
                passed: false,
                diagnostics: String::new(),
                locations: vec![Diagnostic {
                    file: file.clone(),
                    line: 3,
                    column: 5,
                    end: 11,
                    warning: false,
                    description: "Unknown import".into(),
                }],
            }));
            frame(&mut editor);
            frame(&mut editor);
            assert!(ctx.read_response(marker).is_some());
            editor.activity.source.invalidate_check();
            frame(&mut editor);
            frame(&mut editor);
            assert!(ctx.read_response(marker).is_none());
            editor.activity.source.output = Some(Err("Rust check failed during review".into()));
            editor.activity.source.find = Some("Blink".into());
            frame(&mut editor);
            frame(&mut editor);
            assert_eq!(ctx.read_response(id).unwrap().rect, before);
            editor.activity.source.invalidate_check();
            assert!(editor.activity.source.output.as_ref().unwrap().is_err());
            crate::ui_qualification::click(&ctx, &mut editor, "Dismiss");
            assert!(editor.activity.source.output.is_none());
            editor.activity.source.find = None;
        }
    }

    #[test]
    fn new_behavior_keeps_rust_edits_through_recovery_conflict_and_first_save() {
        let directory = tempfile::tempdir().unwrap();
        let uid = DefinitionUid::from_bytes([82; 16]).unwrap();
        let mut session =
            DocumentSession::create(directory.path(), Kind::Behavior, uid.clone(), "Blink")
                .unwrap();
        crate::behavior_package::seed(&mut session, &uid, "Blink", Vec::new()).unwrap();
        let entry = session.entry.clone();
        let rust = entry.with_file_name("src").join("lib.rs");
        let manifest = entry.with_file_name("Cargo.toml");
        let source = fs::read_to_string(&rust).unwrap();
        let mut editor = Editor::testing(session);
        let ctx = crate::ui_qualification::context();
        crate::ui_qualification::frame(&ctx, &mut editor, Vec::new());
        crate::ui_qualification::focus_text_input(&ctx, &mut editor, &source);
        crate::ui_qualification::frame(
            &ctx,
            &mut editor,
            vec![egui::Event::Text("// edit".into())],
        );
        assert!(editor.dirty());
        assert_eq!(fs::read_to_string(&rust).unwrap(), source);
        let fresh = DocumentSession::open_independent(&entry).unwrap();
        let mut restored = Recovery::load(&entry)
            .unwrap()
            .unwrap()
            .restore(&fresh)
            .unwrap();
        restored.open_rust_file(&manifest).unwrap();
        let original_manifest = fs::read_to_string(&manifest).unwrap();
        restored
            .edit_rust_file(&manifest, format!("{original_manifest}\n# change\n"))
            .unwrap();
        fs::write(&rust, "// another editor").unwrap();
        assert!(restored.save().is_err());
        assert_eq!(fs::read_to_string(&rust).unwrap(), "// another editor");
        assert_eq!(fs::read_to_string(&manifest).unwrap(), original_manifest);
        restored.reload_rust_file(&rust).unwrap();
        restored.save().unwrap();
        assert!(
            fs::read_to_string(&manifest)
                .unwrap()
                .ends_with("# change\n")
        );
        restored
            .edit_rust_file(&rust, "// first save draft".into())
            .unwrap();
        let target = tempfile::tempdir().unwrap();
        let plan = restored
            .plan_first_save(&target.path().join("saved"), "Saved".into(), false, false)
            .unwrap();
        let saved = plan.commit(&mut restored).unwrap();
        assert_eq!(
            fs::read_to_string(saved.with_file_name("src/lib.rs")).unwrap(),
            "// first save draft"
        );
        assert!(!saved.with_file_name(".phoxal").exists());
    }
}
