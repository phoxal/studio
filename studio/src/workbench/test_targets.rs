//! Open saved Scenarios and choose declared Project test targets.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

use phoxal::model::identity::SourceDigest;

use super::*;
use crate::preparation::Job;

const LANDING_WIDTH: f32 = 520.;
const MAX_UNSCROLLED: usize = 8;
const SCROLLED_HEIGHT: f32 = 288.;

pub(super) struct Targets {
    manifest: PathBuf,
    revision: Option<SourceDigest>,
    job: Option<Job<Vec<Target>>>,
    result: Result<Vec<Target>, String>,
}

struct Target {
    path: PathBuf,
    kind: Kind,
    name: String,
}

pub(super) struct LocalScenarios(LocalScenarioLoad);

struct LocalScenario {
    path: PathBuf,
    name: String,
    problem: Option<String>,
}

enum LocalScenarioLoad {
    Loading(Job<Vec<LocalScenario>>),
    Ready(Result<Vec<LocalScenario>, String>),
}

pub(super) fn scenario_picker(button: &egui::Response, editor: &mut Editor) {
    use crate::app::SimulationTarget;
    let Some(directory) = editor.scenario_directory() else {
        return;
    };
    if button.clicked() {
        editor.activity.local_scenarios = None;
    }
    widgets::submenu::popup(button, |ui| {
        if widgets::submenu::choice(
            ui,
            Icon::Play,
            "Quick simulation",
            editor.quick_simulation(),
            "Use the temporary setup for this document.",
        ) {
            editor.switch_tab_simulation(SimulationTarget::Quick);
            ui.close();
            return;
        }
        let retained = editor.saved_simulation_entries();
        let current = editor.session.as_ref().map(|session| session.entry.clone());
        widgets::submenu::separator(ui);
        let subject = editor
            .simulation_parent()
            .or(editor.active.as_deref())
            .map(Path::to_owned);
        let scenarios = &mut editor
            .activity
            .local_scenarios
            .get_or_insert_with(|| {
                LocalScenarios(LocalScenarioLoad::Loading(Job::spawn(move |cancel| {
                    let mut items = read_local_scenarios(&directory, &cancel)?;
                    if let Some(subject) = subject {
                        add_project_scenarios(&mut items, &subject, &cancel);
                    }
                    Ok(items)
                })))
            })
            .0;
        if let LocalScenarioLoad::Loading(job) = scenarios {
            let Some(result) = job.poll() else {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.weak("Loading Scenarios…");
                });
                ui.ctx().request_repaint_after(Duration::from_millis(50));
                return;
            };
            *scenarios = LocalScenarioLoad::Ready(result);
        }
        let LocalScenarioLoad::Ready(result) = scenarios else {
            return;
        };
        let items = match result {
            Ok(items) => items,
            Err(error) => {
                ui.colored_label(theme::ERROR.color(), error);
                return;
            }
        };
        let mut choices: BTreeMap<_, _> = items
            .iter()
            .map(|target| {
                (
                    target.path.clone(),
                    (target.name.clone(), target.problem.clone()),
                )
            })
            .collect();
        choices.extend(
            retained
                .into_iter()
                .map(|(path, name)| (path, (name, None))),
        );
        if choices.is_empty() {
            ui.weak("No saved Scenarios");
            return;
        }
        let mut choices: Vec<_> = choices.into_iter().collect();
        choices.sort_by(|(a, (name_a, _)), (b, (name_b, _))| (name_a, a).cmp(&(name_b, b)));
        let selected = egui::ScrollArea::vertical()
            .max_height(SCROLLED_HEIGHT)
            .show(ui, |ui| {
                choices.into_iter().find_map(|(path, (name, problem))| {
                    let chosen = ui
                        .push_id(&path, |ui| {
                            if let Some(problem) = &problem {
                                widgets::submenu::command(
                                    ui,
                                    Icon::Folder,
                                    &format!("{name} · Cannot read"),
                                    "",
                                    true,
                                    problem,
                                )
                            } else {
                                widgets::submenu::choice(
                                    ui,
                                    Icon::Experiment,
                                    &name,
                                    current.as_ref() == Some(&path),
                                    &path.display().to_string(),
                                )
                            }
                        })
                        .inner;
                    chosen.then_some((path, problem.is_some()))
                })
            })
            .inner;
        if let Some((path, reveal)) = selected {
            if reveal {
                if let Err(error) = super::header::reveal(&path) {
                    editor.fail(error.to_string());
                }
            } else {
                editor.switch_tab_simulation(SimulationTarget::Saved(path));
            }
            ui.close();
        }
    });
}

fn add_project_scenarios(items: &mut Vec<LocalScenario>, subject: &Path, cancel: &AtomicBool) {
    let Some(directory) = phoxal_tooling::project::directory(subject) else {
        return;
    };
    let manifest = directory.join(phoxal_tooling::project::MANIFEST);
    let targets = match read_targets(&manifest, cancel) {
        Ok(targets) => targets,
        Err(problem) => {
            items.push(LocalScenario {
                path: manifest,
                name: "Project Scenarios".into(),
                problem: Some(problem),
            });
            return;
        }
    };
    for target in targets
        .into_iter()
        .filter(|target| target.kind == Kind::Scenario)
    {
        if cancel.load(Ordering::Acquire) {
            return;
        }
        if items.iter().any(|local| local.path == target.path) {
            continue;
        }
        let problem = match crate::resolution::resolve(&target.path) {
            Ok(root)
                if root
                    .occurrences
                    .iter()
                    .any(|occurrence| occurrence.source == subject) =>
            {
                None
            }
            Ok(_) => continue,
            Err(error) => Some(error),
        };
        items.push(LocalScenario {
            path: target.path,
            name: target.name,
            problem,
        });
    }
}

fn read_local_scenarios(
    directory: &Path,
    cancel: &AtomicBool,
) -> Result<Vec<LocalScenario>, String> {
    let entries = match std::fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(format!("Cannot read {}: {error}", directory.display())),
    };
    let mut targets = Vec::new();
    for entry in entries {
        if cancel.load(Ordering::Acquire) {
            break;
        }
        let entry = entry.map_err(|error| error.to_string())?;
        let mut path = entry.path();
        if path.is_dir() {
            path.push(Kind::Scenario.entry());
        }
        if path.extension().is_none_or(|extension| extension != "xml") || !path.is_file() {
            continue;
        }
        match crate::resolution::read_source(&path) {
            Ok(document) if document.kind() == Kind::Scenario => targets.push(LocalScenario {
                path,
                name: document.header().name.clone(),
                problem: None,
            }),
            Ok(_) => {}
            Err(problem) => {
                let name = path
                    .strip_prefix(directory)
                    .unwrap_or(&path)
                    .display()
                    .to_string();
                targets.push(LocalScenario {
                    path,
                    name,
                    problem: Some(problem),
                });
            }
        }
    }
    targets.sort_by(|a, b| (&a.name, &a.path).cmp(&(&b.name, &b.path)));
    Ok(targets)
}

#[cfg(test)]
mod local_tests {
    use super::*;

    #[test]
    fn project_scenarios_follow_the_subject_and_preserve_local_entries() {
        let directory = crate::scenario::qualification::fixture();
        let root = directory.path().canonicalize().unwrap();
        let cancel = AtomicBool::new(false);
        let mut items = Vec::new();
        add_project_scenarios(&mut items, &root.join("system.xml"), &cancel);
        let scenario = root.join("scenario.xml");
        assert!(
            items
                .iter()
                .any(|item| item.path == scenario && item.problem.is_none())
        );
        add_project_scenarios(&mut items, &root.join("system.xml"), &cancel);
        assert_eq!(items.iter().filter(|item| item.path == scenario).count(), 1);
        let mut other = Vec::new();
        add_project_scenarios(&mut other, &root.join("parcel/component.xml"), &cancel);
        assert!(other.iter().all(|item| item.path != scenario));
    }

    #[test]
    fn scenarios_menu_reads_saved_packages_in_name_order() {
        use crate::documents::DocumentSession;
        use phoxal::model::identity::DefinitionUid;

        let parent = tempfile::tempdir().unwrap();
        let directory = parent.path().join("scenarios");
        let cancel = AtomicBool::new(false);
        assert!(
            read_local_scenarios(&directory, &cancel)
                .unwrap()
                .is_empty()
        );

        for (folder, kind, name) in [
            ("01", Kind::Scenario, "Stop"),
            ("02", Kind::Scenario, "Drive"),
            ("03", Kind::Scene, "Bench"),
        ] {
            let package = directory.join(folder);
            std::fs::create_dir_all(&package).unwrap();
            let uid = DefinitionUid::from_bytes(*uuid::Uuid::new_v4().as_bytes()).unwrap();
            DocumentSession::create(&package, kind, uid, name)
                .unwrap()
                .save()
                .unwrap();
        }
        let targets = read_local_scenarios(&directory, &cancel).unwrap();
        assert_eq!(
            targets
                .iter()
                .map(|target| target.name.as_str())
                .collect::<Vec<_>>(),
            ["Drive", "Stop"]
        );
        assert_eq!(targets[0].path, directory.join("02/scenario.xml"));
    }
}

fn can_choose(editor: &Editor) -> bool {
    editor.design_draft.is_none()
        && !editor.edit_in_progress_except_occurrence_inspection()
        && !crate::scenario_ui::has_draft(editor)
        && editor.recovery.is_none()
}

pub(super) fn landing(ui: &mut egui::Ui, editor: &mut Editor, only_scenarios: bool) {
    let Some(manifest) = super::activity::project_manifest(editor).map(Path::to_owned) else {
        return;
    };
    let enabled = can_choose(editor);
    let chosen = ui.vertical(|ui| {
        ui.set_max_width(LANDING_WIDTH);
        let heading = if only_scenarios {
            "Saved Scenarios"
        } else {
            "Scenes and Scenarios"
        };
        ui.label(egui::RichText::new(heading).font(ui::typography::semibold(20.)));
        ui.weak(if only_scenarios {
            "Open a Scenario to run its automated checks."
        } else {
            "Open a saved Scene or Scenario."
        });
        if !enabled {
            ui.weak("Resolve the current edit or recovery before choosing a test target.");
        }
        ui.add_space(theme::GAP * 2.);
        choices(
            ui,
            editor,
            &manifest,
            enabled,
            false,
            only_scenarios.then_some(Kind::Scenario),
        )
    });
    if let Some(path) = chosen.inner {
        open(editor, &path);
    }
}

pub(super) fn scenes(ui: &mut egui::Ui, editor: &mut Editor) -> Option<PathBuf> {
    let manifest = super::activity::project_manifest(editor)?.to_owned();
    choices(ui, editor, &manifest, true, true, Some(Kind::Scene))
}

fn open(editor: &mut Editor, path: &Path) {
    if let Err(error) = super::activity::open_test_target(editor, path) {
        editor.fail(error);
    }
}

fn choices(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    manifest: &Path,
    enabled: bool,
    menu: bool,
    kind: Option<Kind>,
) -> Option<PathBuf> {
    let revision = editor
        .resolved
        .as_ref()
        .and_then(|root| root.project_manifests.get(manifest).copied());
    let slot = &mut editor.activity.test_targets;
    if slot
        .as_ref()
        .is_none_or(|saved| saved.manifest != manifest || saved.revision != revision)
    {
        *slot = Some(Targets::load(manifest, revision));
    }
    let targets = slot.as_mut().expect("Project Test targets initialized");
    if let Some(job) = &mut targets.job {
        let Some(result) = job.poll() else {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.weak("Loading Scenes and Scenarios…");
            });
            ui.ctx().request_repaint_after(Duration::from_millis(50));
            return None;
        };
        targets.result = result;
        targets.job = None;
    }
    let list = match &targets.result {
        Ok(items) if items.is_empty() => {
            ui.weak(if kind == Some(Kind::Scenario) {
                "This Project has no saved Scenarios."
            } else {
                "This Project has no declared Scenes or Scenarios."
            });
            return None;
        }
        Ok(items) => items,
        Err(error) => {
            ui.colored_label(
                theme::ERROR.color(),
                "Could not read the Project's test targets.",
            );
            widgets::diagnostics::disclosure(ui, "Details", error);
            if ui.button("Retry").clicked() {
                *targets = Targets::load(manifest, revision);
            }
            return None;
        }
    };

    let folder = manifest.parent().expect("Project directory");
    let current = editor.active.as_deref();
    let rows: Vec<_> = list
        .iter()
        .filter(|target| kind.is_none_or(|kind| target.kind == kind))
        .map(|target| {
            let name = editor
                .session
                .as_ref()
                .and_then(|session| session.files().get(&target.path))
                .map_or(target.name.as_str(), |state| {
                    state.document.header().name.as_str()
                });
            (target, name)
        })
        .collect();
    if kind == Some(Kind::Scene) && !rows.is_empty() {
        widgets::submenu::section(ui, "Project Scenes");
    } else if kind == Some(Kind::Scenario) && rows.is_empty() {
        ui.weak("This Project has no saved Scenarios.");
    }
    let mut counts = BTreeMap::new();
    for (target, name) in &rows {
        *counts.entry((target.kind.label(), *name)).or_insert(0) += 1;
    }
    let scrolled = rows.len() > MAX_UNSCROLLED;
    let render = |ui: &mut egui::Ui| {
        for (target, name) in rows {
            let kind = target.kind.label();
            let path = target.path.strip_prefix(folder).unwrap_or(&target.path);
            let duplicate_path = (counts[&(kind, name)] > 1).then(|| path.display().to_string());
            let label = if let Some(path) = &duplicate_path {
                format!("{kind} · {name} · {path}")
            } else {
                format!("{kind} · {name}")
            };
            let response = if menu {
                let selected = current == Some(target.path.as_path());
                let item = egui::Button::new(&label)
                    .frame_when_inactive(false)
                    .min_size(egui::vec2(
                        ui.available_width(),
                        theme::COMPACT_CONTROL_HEIGHT,
                    ))
                    .wrap();
                let item = if selected {
                    item.right_text(egui::RichText::new("Current").color(theme::ACCENT.color()))
                } else {
                    item
                };
                let response = ui.add_enabled(enabled, item);
                response.widget_info(|| {
                    egui::WidgetInfo::selected(
                        egui::WidgetType::RadioButton,
                        enabled,
                        selected,
                        &label,
                    )
                });
                widgets::submenu::register_item(
                    ui,
                    &response,
                    egui::accesskit::Role::MenuItemRadio,
                );
                response.on_hover_text(path.display().to_string())
            } else {
                ui.push_id(&target.path, |ui| {
                    landing_row(
                        ui,
                        target.kind,
                        name,
                        duplicate_path.as_deref(),
                        &label,
                        enabled,
                    )
                })
                .inner
                .on_hover_text(format!("{name}\n{}", path.display()))
            }
            .on_disabled_hover_text(
                "Resolve the current edit or recovery before choosing a test target.",
            );
            if response.clicked() {
                return Some(target.path.clone());
            }
        }
        None
    };
    if scrolled {
        // The popup can have the measured height of its loading label on the first ready frame.
        // Reserve the scroll viewport explicitly so that previous size cannot clip the list.
        let height = SCROLLED_HEIGHT.min(ui.ctx().viewport_rect().height() * 0.45);
        egui::ScrollArea::vertical()
            .max_height(height)
            .min_scrolled_height(height)
            .show(ui, render)
            .inner
    } else {
        render(ui)
    }
}

fn landing_row(
    ui: &mut egui::Ui,
    kind: Kind,
    name: &str,
    duplicate_path: Option<&str>,
    label: &str,
    enabled: bool,
) -> egui::Response {
    let height = if duplicate_path.is_some() { 48. } else { 40. };
    let response = ui.add_enabled(
        enabled,
        egui::Button::new("")
            .min_size(egui::vec2(ui.available_width(), height))
            .fill(egui::Color32::TRANSPARENT)
            .stroke(egui::Stroke::NONE),
    );
    let enabled = response.enabled();
    let hovered = enabled && response.hovered();
    let rect = response.rect;
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    let ink = if enabled {
        theme::TEXT
    } else {
        theme::DISABLED
    }
    .color();
    let detail = if enabled {
        theme::SECONDARY
    } else {
        theme::DISABLED
    }
    .color();
    painter.rect(
        rect,
        theme::BUTTON_RADIUS,
        if hovered {
            theme::HOVER
        } else {
            theme::SURFACE
        }
        .color(),
        egui::Stroke::new(
            1.,
            if hovered {
                theme::BORDER
            } else {
                theme::DIVIDER
            }
            .color(),
        ),
        egui::StrokeKind::Inside,
    );
    ui::icons::paint_sized(
        &painter,
        rect.left_center() + egui::vec2(21., 0.),
        Icon::definition(kind),
        detail,
        18.,
    );
    let arrow = rect.right_center() - egui::vec2(17., 0.);
    painter.line(
        vec![
            arrow + egui::vec2(-2., -4.),
            arrow + egui::vec2(2., 0.),
            arrow + egui::vec2(-2., 4.),
        ],
        egui::Stroke::new(1.5, detail),
    );
    let kind_color = if enabled {
        theme::document(kind).color()
    } else {
        detail
    };
    let kind_galley = painter.layout_no_wrap(
        kind.label().into(),
        egui::FontId::proportional(12.),
        kind_color,
    );
    let kind_left = arrow.x - 14. - kind_galley.size().x;
    let kind_top = rect.center().y - kind_galley.size().y / 2.;
    painter.galley(egui::pos2(kind_left, kind_top), kind_galley, kind_color);

    let left = rect.left() + 38.;
    let width = (kind_left - left - 12.).max(1.);
    let paint_label = |text: &str, font, color, center_y| {
        let mut job = egui::text::LayoutJob::simple(text.into(), font, color, width);
        job.wrap.max_rows = 1;
        job.wrap.overflow_character = Some('…');
        let galley = painter.layout_job(job);
        let top = center_y - galley.size().y / 2.;
        painter.galley(egui::pos2(left, top), galley, color);
    };
    let name_y = rect.center().y - if duplicate_path.is_some() { 8. } else { 0. };
    paint_label(
        name,
        ui::typography::semibold(ui::typography::ITEM_TITLE),
        ink,
        name_y,
    );
    if let Some(path) = duplicate_path {
        paint_label(
            path,
            egui::FontId::proportional(12.),
            detail,
            rect.center().y + 9.,
        );
    }

    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, label));
    theme::focus(ui, &response);
    if enabled {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}

impl Targets {
    fn load(manifest: &Path, revision: Option<SourceDigest>) -> Self {
        let source = manifest.to_owned();
        Self {
            manifest: source.clone(),
            revision,
            job: Some(Job::spawn(move |cancel| read_targets(&source, &cancel))),
            result: Ok(Vec::new()),
        }
    }
}

fn read_targets(manifest: &Path, cancel: &AtomicBool) -> Result<Vec<Target>, String> {
    let project = phoxal_tooling::project::Project::open(manifest)?;
    let mut targets = Vec::new();
    for path in project.definitions {
        if cancel.load(Ordering::Acquire) {
            return Err("Test target loading cancelled.".into());
        }
        let document = crate::resolution::read_source(&path)?;
        if document.kind().is_world() {
            targets.push(Target {
                path,
                kind: document.kind(),
                name: document.header().name.clone(),
            });
        }
    }
    targets.sort_by(|a, b| {
        (a.kind != Kind::Scene, &a.name, &a.path).cmp(&(b.kind != Kind::Scene, &b.name, &b.path))
    });
    Ok(targets)
}

#[cfg(test)]
mod qualification {
    use super::*;
    use crate::ui_qualification::{click, context, frame};

    fn project(reusable_only: bool) -> (tempfile::TempDir, Editor) {
        let folder = crate::scenario::qualification::fixture();
        let manifest = folder.path().join("project.xml");
        let entry = if reusable_only {
            "components/cube/component.xml"
        } else {
            "system.xml"
        };
        let mut source = std::fs::read_to_string(&manifest)
            .unwrap()
            .replace("entry=\"scene.xml\"", &format!("entry=\"{entry}\""));
        if reusable_only {
            source = source
                .lines()
                .filter(|line| {
                    !["scene.xml", "scenario.xml", "system.xml"]
                        .iter()
                        .any(|name| line.contains(name))
                })
                .collect::<Vec<_>>()
                .join("\n");
        }
        std::fs::write(manifest, source).unwrap();
        let session = crate::documents::DocumentSession::open(folder.path().join(entry)).unwrap();
        (folder, Editor::testing(session))
    }

    fn until_label(
        ctx: &egui::Context,
        editor: &mut Editor,
        title: &str,
    ) -> BTreeMap<String, egui::Pos2> {
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            let labels = frame(ctx, editor, vec![]);
            if labels.contains_key(title) {
                return labels;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "Expected {title:?}: {labels:?}"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn project_menu_exposes_the_open_project_commands() {
        let (_folder, mut editor) = project(false);
        let ctx = context();
        click(&ctx, &mut editor, "Show Project");
        let controls = frame(&ctx, &mut editor, vec![]);
        assert!((controls["Project"].y - controls["Project menu"].y).abs() <= 2.);
        assert!(controls["Project"].x < controls["Project menu"].x);
        click(&ctx, &mut editor, "Project menu");
        let commands = frame(&ctx, &mut editor, vec![]);
        for name in [
            "Project Settings…",
            "Create Release…",
            "Show Project Folder",
            "Close Document",
        ] {
            assert!(commands.contains_key(name), "{name}");
        }
        assert!(!commands.contains_key("Open Project or File…"));
        click(&ctx, &mut editor, "Project Settings…");
        assert!(editor.project_settings.is_some());
    }

    #[test]
    fn test_landing_and_explorer_open_declared_targets_in_the_same_project() {
        let (_folder, mut editor) = project(false);
        let ctx = context();
        let owner = editor.session.as_ref().unwrap().recovery_key().to_owned();
        super::super::activity::show_test(&mut editor);
        let scenario = "Scenario · Scenario basics";
        let scene = "Scene · Cube drop world · scene.xml";
        let environment = "Scene · Cube drop world · environment.scene.xml";
        let labels = until_label(&ctx, &mut editor, scenario);
        assert!(!labels.contains_key(scene) && !labels.contains_key(environment));
        assert!(labels.contains_key("Set up simulation") && labels.contains_key("Create Scenario"));
        assert!(labels.contains_key("Default ground"));
        assert!(!labels.contains_key("Open Simulation"));
        let subject = labels["System under test"];
        assert!(subject.y < labels["Free simulation"].y);
        let row_centers =
            ["Scenario · Passive runtime occurrences", scenario].map(|label| labels[label]);
        for center in row_centers {
            assert!(
                (260. ..=320.).contains(&(center.x - editor.canvas.left())),
                "unbounded target row: {center:?}"
            );
        }
        for pair in row_centers.windows(2) {
            assert!(
                (44. ..=56.).contains(&(pair[1].y - pair[0].y)),
                "crowded target rows: {pair:?}"
            );
        }
        assert_eq!(editor.document().unwrap().kind(), Kind::System);
        click(&ctx, &mut editor, scenario);
        assert_eq!(editor.document().unwrap().kind(), Kind::Scenario);
        assert!(editor.scenarios.snapshot.is_none());

        click(&ctx, &mut editor, "Show Project");
        let scene_row = "Cube drop world · scene.xml, Project Scene definition";
        assert!(
            until_label(&ctx, &mut editor, scene_row)
                .contains_key("Cube drop world · environment.scene.xml, Project Scene definition")
        );
        click(&ctx, &mut editor, scene_row);
        assert_eq!(editor.document().unwrap().kind(), Kind::Scenario);
        click(&ctx, &mut editor, "Open in new tab");
        let session = editor.session.as_ref().unwrap();
        assert_eq!(session.entry, owner.with_file_name("scene.xml"));
        assert_eq!(session.project_manifest(), Some(owner.as_path()));
        assert_eq!(session.recovery_key(), session.entry);
        assert_eq!(editor.run.state.mode, crate::run::Mode::Stopped);
    }

    #[test]
    fn test_landing_reports_an_empty_project_without_scanning_unowned_files() {
        let (_folder, mut editor) = project(true);
        let ctx = context();
        super::super::activity::show_test(&mut editor);
        let labels = until_label(&ctx, &mut editor, "This Project has no saved Scenarios.");
        assert!(!labels.contains_key("Scenario · Scenario basics"));
        assert_eq!(editor.document().unwrap().kind(), Kind::Component);
    }

    #[test]
    fn test_scene_chooser_opens_a_temporary_setup_from_the_current_system() {
        let (_folder, mut editor) = project(false);
        let ctx = context();
        let system = editor.active.clone().unwrap();
        super::super::activity::show_test(&mut editor);
        click(&ctx, &mut editor, "Default ground");
        let scene = "Scene · Cube drop world · environment.scene.xml";
        until_label(&ctx, &mut editor, scene);
        click(&ctx, &mut editor, scene);
        assert_eq!(editor.active.as_ref(), Some(&system));
        click(&ctx, &mut editor, "Set up simulation");
        assert!(crate::try_system::free_simulation(&editor));
        assert_eq!(editor.document().unwrap().kind(), Kind::Scene);
        assert!(editor.scenarios.snapshot.is_none());
        let labels = frame(&ctx, &mut editor, vec![]);
        assert!(labels.contains_key("Cube drop world"));
        assert!(labels.contains_key("Save as Scenario…"));
        click(&ctx, &mut editor, "Position System");
        assert!(editor.spatial.transform_enabled);
        editor.execute(Intent::ClosePreview).unwrap();
        assert_eq!(editor.active.as_ref(), Some(&system));
        assert_eq!(
            super::super::activity::Activity::current(&editor),
            super::super::activity::Activity::Test
        );
    }

    #[test]
    fn explorer_targets_fit_the_supported_minimum_window() {
        let (_folder, mut editor) = project(false);
        let ctx = context();
        super::super::activity::show_test(&mut editor);
        let scenario = "Scenario · Scenario basics";
        until_label(&ctx, &mut editor, scenario);
        click(&ctx, &mut editor, scenario);
        click(&ctx, &mut editor, "Show Project");

        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1024., 640.));
        let mut render = |events: Vec<egui::Event>| {
            let output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    focused: true,
                    events,
                    ..Default::default()
                },
                |ui| crate::workbench::show(ui.ctx(), &mut editor, &mut Default::default()),
            );
            let labels: BTreeMap<_, _> = output
                .platform_output
                .accesskit_update
                .as_ref()
                .unwrap()
                .nodes
                .iter()
                .filter_map(|(_, node)| {
                    let bounds = node.bounds()?;
                    Some((
                        node.label()?.to_owned(),
                        egui::Rect::from_min_max(
                            egui::pos2(bounds.x0 as f32, bounds.y0 as f32),
                            egui::pos2(bounds.x1 as f32, bounds.y1 as f32),
                        ),
                    ))
                })
                .collect();
            let visible: BTreeMap<_, _> = output
                .shapes
                .iter()
                .filter_map(|paint| {
                    let egui::Shape::Text(shape) = &paint.shape else {
                        return None;
                    };
                    let bounds = shape.visual_bounding_rect();
                    Some((
                        shape.galley.text().to_owned(),
                        paint.clip_rect.expand(0.5).contains_rect(bounds) && !shape.galley.elided,
                    ))
                })
                .collect();
            output.drop_without_applying_deltas();
            (labels, visible)
        };
        let press = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        render(vec![]);
        let scene = "Cube drop world · scene.xml, Project Scene definition";
        let environment = "Cube drop world · environment.scene.xml, Project Scene definition";
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        let (labels, visible) = loop {
            let (labels, _) = render(vec![]);
            if labels.contains_key(environment) {
                break render(vec![]);
            }
            assert!(
                std::time::Instant::now() < deadline,
                "Menu missing: {labels:?}"
            );
            std::thread::sleep(Duration::from_millis(5));
        };
        for label in [
            scene,
            environment,
            "Scenario basics, Project Scenario definition",
            "Passive runtime occurrences, Project Scenario definition",
        ] {
            assert!(
                screen.contains_rect(labels[label]),
                "{label}: {:?}",
                labels[label]
            );
        }
        assert_eq!(visible.get("Project"), Some(&true));
        let tab = labels["Open Cube drop world · environment.scene.xml in a new tab"];
        assert!(screen.contains_rect(tab));
        let point = tab.center();
        render(vec![egui::Event::PointerMoved(point)]);
        render(vec![press(point, true), press(point, false)]);
        assert!(
            editor
                .session
                .as_ref()
                .unwrap()
                .entry
                .ends_with("environment.scene.xml")
        );
    }
}
