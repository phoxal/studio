//! Project entities and the activities that operate on the open definition.

use super::*;
use phoxal::model::identity::InstanceId;
use std::path::Path;

pub(super) const CATEGORIES: [Kind; 4] =
    [Kind::System, Kind::Component, Kind::Scene, Kind::Scenario];

pub(super) fn category(kind: Kind) -> &'static str {
    match kind {
        Kind::System => "System",
        Kind::Component => "Components",
        Kind::Scene => "Scenes",
        Kind::Scenario => "Scenarios",
        Kind::Behavior => "Behaviors",
    }
}

pub(super) fn current_kind(editor: &Editor) -> Option<Kind> {
    if crate::try_system::active(editor) {
        return editor.try_system.as_ref().map(|preview| preview.visit.kind);
    }
    editor.document().map(|document| document.kind())
}

fn active_name(editor: &Editor) -> Option<String> {
    if crate::try_system::active(editor) {
        let subject = &editor.try_system.as_ref()?.subject;
        let world = editor.document()?;
        let root = editor.resolved.as_ref()?;
        let occurrence = root.occurrences.iter().find(|occurrence| {
            occurrence.path.instances.as_slice() == std::slice::from_ref(subject)
        });
        return Some(
            occurrence
                .and_then(|occurrence| root.definitions.get(&occurrence.source))
                .map_or_else(
                    || {
                        world.object_name(
                            &ObjectId::new(subject.as_str()).expect("subject identity"),
                        )
                    },
                    |source| source.document.header().name.clone(),
                ),
        );
    }
    editor
        .document()
        .map(|document| document.header().name.clone())
}

fn navigation_blocker(editor: &Editor) -> Option<&'static str> {
    if super::super::hardware_navigation_allowed(editor).is_err() {
        Some("Stop the hardware test before switching entities.")
    } else if editor.design_draft.is_some() {
        Some(crate::app::DESIGN_DRAFT_FINISH)
    } else if crate::construction::sketch::active(editor) {
        Some("Finish or cancel the current sketch.")
    } else if crate::construction::import_active(editor) {
        Some("Finish or cancel the geometry import.")
    } else if crate::try_system::owns_session(editor) || editor.has_scene_return() {
        Some("Return to the owning definition before opening another entity.")
    } else if editor.edit_in_progress_except_occurrence_inspection()
        || super::super::develop::has_cable_draft(editor)
        || crate::scenario_ui::has_draft(editor)
        || editor.recovery.is_some()
    {
        Some("Apply or cancel the current edit before switching workspaces.")
    } else {
        None
    }
}

pub(in crate::workbench) fn can_browse(editor: &Editor) -> bool {
    navigation_blocker(editor).is_none() && navigation::project_manifest(editor).is_some()
}

pub(in crate::workbench) fn open_menu(editor: &mut Editor, kind: Kind) {
    if can_browse(editor) {
        editor.activity.entity_menu = Some(kind);
    }
}

pub(super) fn rail(root: &mut egui::Ui, editor: &mut Editor) {
    let current = current_kind(editor);
    let enabled = can_browse(editor);
    egui::Panel::left("activity-bar")
        .exact_size(76.)
        .frame(widgets::surface::Surface::Chrome.frame())
        .show(root, |ui| {
            ui.spacing_mut().item_spacing.y = 4.;
            for (index, kind) in CATEGORIES.into_iter().enumerate() {
                let name = category(kind);
                let response = ui
                    .push_id(name, |ui| {
                        rail_item(
                            ui,
                            name,
                            match kind {
                                Kind::Component => Icon::Solid,
                                Kind::Scenario => Icon::Experiment,
                                _ => Icon::definition(kind),
                            },
                            current == Some(kind),
                            enabled,
                        )
                    })
                    .inner
                    .on_hover_text(format!(
                        "Browse {name} · {}{}",
                        if cfg!(target_os = "macos") {
                            "⌘"
                        } else {
                            "Ctrl+"
                        },
                        index + 1
                    ))
                    .on_disabled_hover_text(
                        navigation_blocker(editor)
                            .unwrap_or("Open a Project to browse its entities."),
                    );
                let invoked = enabled && editor.activity.entity_menu == Some(kind);
                if invoked {
                    editor.activity.entity_menu = None;
                }
                widgets::submenu::popup_invoked(
                    &response,
                    invoked.then_some(response.id),
                    egui::RectAlign::BOTTOM_START,
                    |ui| entity_menu(ui, editor, kind),
                );
            }
        });
}

fn entity_menu(ui: &mut egui::Ui, editor: &mut Editor, kind: Kind) {
    let Some(manifest) = navigation::project_manifest(editor).map(Path::to_owned) else {
        return;
    };
    ui.set_width(384_f32.min(ui.ctx().viewport_rect().width() - 40.));
    widgets::submenu::section(ui, category(kind));
    if let super::super::design_targets::Choice::Open(path) =
        super::super::design_targets::entities(ui, editor, &manifest, kind)
    {
        if let Err(error) = navigation::open_entity(editor, &path, kind) {
            editor.fail(error);
        }
        ui.close();
        return;
    }
    if kind != Kind::System {
        widgets::submenu::separator(ui);
        let label = format!("New {}…", kind.label());
        if widgets::submenu::command(ui, Icon::Plus, &label, "", editor.can_save_work(), "") {
            editor.new_document(kind);
            ui.close();
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::workbench) enum Phase {
    Design,
    Develop,
    Test,
    Simulate,
    Configure,
    Run,
    Results,
}

impl Phase {
    fn label(self) -> &'static str {
        match self {
            Self::Design => "Design",
            Self::Develop => "Develop",
            Self::Test => "Test",
            Self::Simulate => "Simulate",
            Self::Configure => "Configure",
            Self::Run => "Run",
            Self::Results => "Results",
        }
    }

    fn activity(self) -> Activity {
        match self {
            Self::Design | Self::Configure => Activity::Design,
            Self::Develop => Activity::Develop,
            Self::Test | Self::Simulate | Self::Run | Self::Results => Activity::Test,
        }
    }

    pub(in crate::workbench) fn available(self, editor: &Editor) -> bool {
        navigation_blocker(editor).is_none()
            && current_kind(editor).is_some_and(|kind| {
                phases(editor, kind).contains(&self) && active_phase(editor, kind) != self
            })
    }

    pub(in crate::workbench) fn select(self, editor: &mut Editor) {
        let current = current_kind(editor).map(|kind| active_phase(editor, kind));
        self.activity().switch_here(editor);
        if Activity::current(editor) != self.activity() {
            return;
        }
        if self == Self::Results {
            crate::scenario_ui::show_navigation_results(editor);
        } else if self == Self::Run && current == Some(Self::Results) {
            crate::scenario_ui::park_for_workspace(editor);
            crate::scenario_ui::collapse_results(editor);
        }
    }
}

fn phases(editor: &Editor, kind: Kind) -> &'static [Phase] {
    use Phase::*;
    if crate::try_system::active(editor) {
        return &[Test];
    }
    match kind {
        Kind::System | Kind::Component => &[Design, Develop, Test],
        Kind::Scene => &[Design, Simulate],
        Kind::Scenario if crate::scenario_ui::navigation_results_available(editor) => {
            &[Configure, Run, Results]
        }
        Kind::Scenario => &[Configure, Run],
        Kind::Behavior => &[Develop],
    }
}

fn active_phase(editor: &Editor, kind: Kind) -> Phase {
    match (kind, Activity::current(editor)) {
        (Kind::Scene, Activity::Test) => Phase::Simulate,
        (Kind::Scenario, Activity::Test)
            if crate::scenario_ui::results_expanded(editor)
                || (crate::scenario_ui::visual_active(editor)
                    && crate::scenario_ui::navigation_results_available(editor)) =>
        {
            Phase::Results
        }
        (Kind::Scenario, Activity::Test) => Phase::Run,
        (Kind::Scenario, Activity::Design) => Phase::Configure,
        (_, Activity::Design) => Phase::Design,
        (_, Activity::Develop) => Phase::Develop,
        (_, Activity::Test) => Phase::Test,
    }
}

pub(in crate::workbench) fn context_bar(ui: &mut egui::Ui, editor: &mut Editor) {
    let Some((kind, name)) = current_kind(editor).zip(active_name(editor)) else {
        return;
    };
    let rect = ui.available_rect_before_wrap();
    let spacing = ui.spacing();
    let tab_width = phases(editor, kind)
        .iter()
        .map(|phase| {
            ui.painter()
                .layout_no_wrap(
                    phase.label().into(),
                    egui::TextStyle::Button.resolve(ui.style()),
                    theme::TEXT.color(),
                )
                .size()
                .x
                + 2. * spacing.button_padding.x
                + spacing.item_spacing.x
        })
        .sum::<f32>()
        + 16.;
    let split = (rect.right() - tab_width).max(rect.left());
    ui.scope_builder(
        egui::UiBuilder::new()
            .id_salt("entity-activities")
            .max_rect(rect.with_min_x(split))
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
        |ui| activity_tabs(ui, editor, kind),
    );
    let identity = rect.with_max_x((split - 10.).max(rect.left()));
    ui.scope_builder(
        egui::UiBuilder::new()
            .id_salt("entity-identity")
            .max_rect(identity)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
        |ui| {
            ui.set_clip_rect(ui.clip_rect().intersect(identity));
            nav_history(ui, editor);
            related_entities(ui, editor);
            let title = format!("{} · {name}", kind.label());
            let width = ui.available_width();
            ui.allocate_ui_with_layout(
                egui::vec2(width, 38.),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.spacing_mut().item_spacing.y = 2.;
                    let heading = egui::RichText::new(&title).strong();
                    ui.add(egui::Label::new(heading).truncate())
                        .on_hover_ui(|ui| {
                            ui.label(&title);
                            if let Some(path) = editor.active.as_ref()
                                && !crate::try_system::active(editor)
                            {
                                ui.weak(path.display().to_string());
                            }
                        });
                    scope_label(ui, editor);
                },
            );
        },
    );
}

fn activity_tabs(ui: &mut egui::Ui, editor: &mut Editor, kind: Kind) {
    let options = phases(editor, kind);
    let current = active_phase(editor, kind);
    let selected = options
        .iter()
        .position(|phase| *phase == current)
        .unwrap_or(0);
    let labels: Vec<_> = options
        .iter()
        .map(|phase| (phase.label(), phase.label()))
        .collect();
    let id = ui.make_persistent_id("contextual-activity-tabs");
    let choice = ui
        .add_enabled_ui(
            options.len() > 1 && navigation_blocker(editor).is_none(),
            |ui| widgets::tabs::inline(ui, id, selected, &labels),
        )
        .inner;
    if let Some(index) = choice {
        options[index].select(editor);
    }
}

fn scope_label(ui: &mut egui::Ui, editor: &Editor) {
    if let Some((label, color)) = super::super::header::execution_status(editor) {
        ui.add(egui::Label::new(egui::RichText::new(label).small().color(color)).truncate())
            .on_hover_text("Playback uses a captured configuration.");
        return;
    }
    let text = if crate::scenario_ui::visual_active(editor) {
        "Read-only test capture".into()
    } else if crate::try_system::active(editor) {
        "Simulation preview · changes affect this setup".into()
    } else if super::hardware_active(editor) {
        "Hardware test".into()
    } else if editor.design_draft.is_some() {
        "In-context Component draft".into()
    } else if Activity::current(editor) == Activity::Test
        && let Some(source) = crate::run_ui::other_simulation(editor)
    {
        format!("Simulation retained · {}", source.header().name)
    } else if let Some(occurrence) = selected_occurrence(editor) {
        let owner = editor.document().expect("selected child has an owner");
        let role = if owner.kind().is_world() {
            "Scene participant"
        } else {
            "Occurrence placement"
        };
        let label = occurrence
            .label
            .as_deref()
            .or_else(|| occurrence.path.instances.last().map(InstanceId::as_str))
            .unwrap_or_default();
        format!("{role} · {label}")
    } else if !editor.editable() {
        "Read-only definition".into()
    } else if !editor.occurrence.is_empty() {
        "Definition · edits affect every reference".into()
    } else {
        "Definition".into()
    };
    ui.add(egui::Label::new(egui::RichText::new(&text).small().weak()).truncate())
        .on_hover_text(text);
}

fn selected_occurrence(editor: &Editor) -> Option<&crate::resolution::Occurrence> {
    let id = InstanceId::new(editor.selected()?.as_str()).ok()?;
    let current = &editor.occurrence;
    editor
        .resolved
        .as_ref()?
        .occurrences
        .iter()
        .find(|occurrence| {
            occurrence.declaration.is_some()
                && occurrence
                    .path
                    .instances
                    .split_last()
                    .is_some_and(|(child, parent)| child == &id && parent == current)
        })
}

fn related_entities(ui: &mut egui::Ui, editor: &mut Editor) {
    if crate::try_system::active(editor) || crate::scenario_ui::visual_active(editor) {
        return;
    }
    let child = selected_occurrence(editor).and_then(|occurrence| {
        let id = occurrence.path.instances.last()?.clone();
        let document = &editor
            .resolved
            .as_ref()?
            .definitions
            .get(&occurrence.source)?
            .document;
        Some((id, document.kind(), document.header().name.clone()))
    });
    let scene = super::super::scene::linked_scene(editor);
    let simulation = crate::run_ui::other_simulation(editor)
        .and_then(|document| {
            Some((
                crate::run_ui::simulation_owner(editor)?.to_owned(),
                document.kind(),
                document.header().name.clone(),
            ))
        })
        .filter(|_| can_browse(editor) && !(super::test_active(editor) && kind_is_world(editor)));
    if child.is_none() && scene.is_none() && simulation.is_none() {
        return;
    }
    let button = widgets::button::toolbar_icon(
        ui,
        Icon::Connect,
        "Related entities",
        "Open the selected occurrence’s definition or a linked Scene.",
        None,
        navigation_blocker(editor).is_none(),
    );
    widgets::submenu::popup(&button, |ui| {
        widgets::submenu::section(ui, "Related entities");
        if let Some((id, kind, name)) = child
            && widgets::submenu::command(
                ui,
                Icon::definition(kind),
                &format!("Open {} · {name}", kind.label()),
                "",
                true,
                "Open the authored definition for the selected occurrence.",
            )
        {
            if let Err(error) = navigation::open_occurrence(editor, &id) {
                editor.fail(error);
            }
            ui.close();
            return;
        }
        if let Some((path, name)) = scene
            && widgets::submenu::command(
                ui,
                Icon::Scene,
                &format!("Open Scene · {name}"),
                "",
                true,
                "Open this Scenario’s authored environment and placements.",
            )
        {
            super::super::scene::open_linked_scene(editor, path);
            ui.close();
            return;
        }
        if let Some((path, kind, name)) = simulation
            && widgets::submenu::command(
                ui,
                Icon::Play,
                &format!("Return to simulation · {name}"),
                "",
                true,
                "Open the retained simulation in its own workspace.",
            )
        {
            match navigation::open_entity(editor, &path, kind) {
                Ok(()) => Activity::Test.switch_here(editor),
                Err(error) => editor.fail(error),
            }
            ui.close();
        }
    });
}

fn kind_is_world(editor: &Editor) -> bool {
    current_kind(editor).is_some_and(Kind::is_world)
}

fn nav_history(ui: &mut egui::Ui, editor: &mut Editor) {
    let enabled = navigation_blocker(editor).is_none();
    let back = ui.ctx().format_shortcut(&history_shortcut(false));
    let forward = ui.ctx().format_shortcut(&history_shortcut(true));
    if widgets::button::toolbar_icon(
        ui,
        Icon::Back,
        "Back in navigation",
        &format!("Return to the containing definition or previous workspace. {back}"),
        None,
        enabled
            && (!editor.history.is_empty() || editor.activity.entity_navigation.can_move(false)),
    )
    .clicked()
    {
        move_history(editor, false);
    }
    if widgets::button::toolbar_icon(
        ui,
        Icon::Forward,
        "Forward in navigation",
        &format!("Reopen the workspace you just left. {forward}"),
        None,
        enabled && editor.activity.entity_navigation.can_move(true),
    )
    .clicked()
    {
        move_history(editor, true);
    }
    let recent: Vec<_> = editor
        .activity
        .entity_navigation
        .recent_roots()
        .filter(|(path, _)| {
            editor.active.as_deref() != Some(*path) || !editor.occurrence.is_empty()
        })
        .map(|(path, kind)| (path.to_owned(), kind))
        .collect();
    let button = widgets::button::toolbar_icon(
        ui,
        Icon::Folder,
        "Recent entities",
        "Reopen a recently visited Project definition.",
        None,
        enabled && !recent.is_empty() && can_browse(editor),
    );
    widgets::submenu::popup(&button, |ui| {
        widgets::submenu::section(ui, "Recent entities");
        for (path, kind) in recent {
            let file = editor
                .session
                .as_ref()
                .and_then(|session| session.files().get(&path));
            let name = file
                .map(|state| state.document.header().name.clone())
                .unwrap_or_else(|| {
                    path.parent()
                        .and_then(Path::file_name)
                        .unwrap_or(path.as_os_str())
                        .to_string_lossy()
                        .into_owned()
                });
            if widgets::submenu::command(
                ui,
                Icon::definition(kind),
                &format!("{} · {name}", kind.label()),
                "",
                true,
                &path.display().to_string(),
            ) {
                if let Err(error) = navigation::open_entity(editor, &path, kind) {
                    editor.fail(error);
                }
                ui.close();
                break;
            }
        }
    });
}

pub(in crate::workbench) fn history_shortcut(forward: bool) -> egui::KeyboardShortcut {
    let key = if forward {
        egui::Key::Num6
    } else {
        egui::Key::Num5
    };
    egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, key)
}

pub(in crate::workbench) fn move_history(editor: &mut Editor, forward: bool) {
    if navigation_blocker(editor).is_some() {
        return;
    }
    let history = &editor.activity.entity_navigation;
    if !forward && !editor.history.is_empty() && !history.has_context_visit(editor) {
        editor.back();
    } else if history.can_move(forward)
        && let Err(error) = navigation::navigate_entity_history(editor, forward)
    {
        editor.fail(error);
    }
}
