//! Project entities and the activities that operate on the open definition.

use super::*;
use phoxal::model::identity::InstanceId;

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

pub(in crate::workbench) fn navigation_blocker(editor: &Editor) -> Option<&'static str> {
    if super::super::hardware_navigation_allowed(editor).is_err() {
        Some("Stop the hardware test before switching entities.")
    } else if editor.design_draft.is_some() {
        Some(crate::app::DESIGN_DRAFT_FINISH)
    } else if crate::construction::import_active(editor) {
        Some("Finish or cancel the geometry import.")
    } else if crate::try_system::owns_session(editor) || editor.has_scene_return() {
        Some("Return to the owning definition before opening another entity.")
    } else if editor.navigation_has_edit()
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

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::workbench) enum Phase {
    Design,
    Develop,
    Test,
    Simulate,
    Configure,
    Hardware,
    Run,
}

impl Phase {
    fn label(self) -> &'static str {
        match self {
            Self::Design => "Design",
            Self::Develop => "Develop",
            Self::Test => "Test",
            Self::Simulate => "Simulate",
            Self::Configure => "Setup",
            Self::Run => "Play",
            Self::Hardware => "Hardware",
        }
    }

    fn icon(self) -> Icon {
        match self {
            Self::Design => Icon::Sketch,
            Self::Develop => Icon::FileCode,
            Self::Test => Icon::Experiment,
            Self::Simulate | Self::Run => Icon::Play,
            Self::Configure => Icon::Settings,
            Self::Hardware => Icon::Hardware,
        }
    }

    fn enabled(self, editor: &Editor) -> bool {
        self != Self::Hardware || cfg!(unix) && editor.session.is_some()
    }

    fn activity(self) -> Activity {
        match self {
            Self::Design | Self::Configure => Activity::Design,
            Self::Develop => Activity::Develop,
            Self::Test | Self::Simulate | Self::Run | Self::Hardware => Activity::Test,
        }
    }

    pub(in crate::workbench) fn available(self, editor: &Editor) -> bool {
        navigation_blocker(editor).is_none()
            && self.enabled(editor)
            && current_kind(editor).is_some_and(|kind| {
                phases(editor, kind).contains(&self) && active_phase(editor, kind) != self
            })
    }

    pub(in crate::workbench) fn select(self, editor: &mut Editor) {
        if navigation_blocker(editor).is_some() {
            return;
        }
        editor.cancel_viewport_command();
        if self == Self::Simulate && current_kind(editor).is_some_and(Kind::is_assembly) {
            editor.new_scenario_from_active();
            return;
        }
        if self == Self::Configure
            && let Err(error) = editor.run.stop()
        {
            editor.fail(error);
            return;
        }
        self.activity().switch_here(editor);
        if Activity::current(editor) != self.activity() {
            return;
        }
        #[cfg(unix)]
        {
            editor.activity.in_hardware = self == Self::Hardware;
        }
        if self == Self::Run
            && editor.run.state.mode == crate::run::Mode::Stopped
            && !editor.run.preparing
            && let Err(error) = crate::run_ui::start_scenario_play(editor)
        {
            editor.fail(error);
        }
    }
}

fn phases(editor: &Editor, kind: Kind) -> &'static [Phase] {
    use Phase::*;
    if crate::try_system::active(editor) {
        return &[Test];
    }
    match kind {
        Kind::System => &[Design, Develop, Simulate, Hardware],
        Kind::Component => &[Design, Develop, Simulate, Hardware],
        Kind::Scene => &[Design, Simulate],
        Kind::Scenario => &[Configure, Run],
        Kind::Behavior => &[Develop],
    }
}

fn active_phase(editor: &Editor, kind: Kind) -> Phase {
    if super::hardware_active(editor) {
        return Phase::Hardware;
    }
    match (kind, Activity::current(editor)) {
        (Kind::Scene, Activity::Test) => Phase::Simulate,
        (Kind::Scenario, Activity::Test) => Phase::Run,
        (Kind::Scenario, Activity::Design) => Phase::Configure,
        (_, Activity::Design) => Phase::Design,
        (_, Activity::Develop) => Phase::Develop,
        (_, Activity::Test) => Phase::Test,
    }
}

pub(in crate::workbench) fn definition_identity(ui: &mut egui::Ui, editor: &mut Editor) {
    let Some((kind, name)) = current_kind(editor).zip(active_name(editor)) else {
        return;
    };
    nav_history(ui, editor);
    related_entities(ui, editor);
    ui.separator();
    let title = format!("{} · {name}", kind.label());
    let icon = match kind {
        Kind::Component => Icon::Solid,
        Kind::Scenario => Icon::Experiment,
        _ => Icon::definition(kind),
    };
    let (rect, _) = ui.allocate_exact_size(egui::vec2(19., 24.), egui::Sense::hover());
    ui::icons::paint(ui.painter(), rect.center(), icon, theme::SECONDARY.color());
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), 33.),
        egui::Layout::top_down(egui::Align::Min),
        |ui| {
            ui.spacing_mut().item_spacing.y = 0.;
            let label = ui.add(
                egui::Label::new(egui::RichText::new(&name).font(ui::typography::semibold(14.)))
                    .truncate(),
            );
            label
                .ctx
                .accesskit_node_builder(label.id, |node| node.set_label(title.as_str()));
            label.on_hover_ui(|ui| {
                ui.label(&title);
                let breadcrumb = super::super::design_context::breadcrumb(editor, &name);
                if breadcrumb != name {
                    ui.weak(breadcrumb);
                }
                if let Some(path) = editor.active.as_ref()
                    && !crate::try_system::active(editor)
                {
                    ui.weak(path.display().to_string());
                }
            });
            scope_label(ui, editor, kind);
        },
    );
}

pub(in crate::workbench) fn activity_tabs_width(editor: &Editor) -> f32 {
    current_kind(editor).map_or(0., |kind| {
        phases(editor, kind).len() as f32 * widgets::tabs::WORKSPACE_WIDTH
    })
}

pub(in crate::workbench) fn activity_tabs(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    header: egui::Rect,
) {
    let Some(kind) = current_kind(editor) else {
        return;
    };
    let options = phases(editor, kind);
    let current = active_phase(editor, kind);
    let selected = options
        .iter()
        .position(|phase| *phase == current)
        .unwrap_or(0);
    let id = ui.make_persistent_id("contextual-workspace-tabs");
    let blocker = navigation_blocker(editor);
    let enabled: Vec<_> = options
        .iter()
        .map(|phase| *phase == current || (blocker.is_none() && phase.enabled(editor)))
        .collect();
    let width = header.width();
    let rect = egui::Rect::from_center_size(
        header.center(),
        egui::vec2(width, widgets::tabs::WORKSPACE_HEIGHT),
    );
    let mut tabs = ui.new_child(
        egui::UiBuilder::new()
            .id_salt("activity-switcher")
            .max_rect(rect)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    let choice = widgets::tabs::row(&mut tabs, id, selected, &enabled, |ui, index, active| {
        let phase = options[index];
        let label = if phase == Phase::Hardware && Activity::current(editor) == Activity::Develop {
            "Hardware Test"
        } else {
            phase.label()
        };
        widgets::tabs::workspace(ui, phase.icon(), label, active, enabled[index])
            .on_disabled_hover_text(
                blocker.unwrap_or("This workspace is unavailable for the current document."),
            )
    });
    if let Some(index) = choice.filter(|&index| index != selected) {
        options[index].select(editor);
    }
}

fn scope_label(ui: &mut egui::Ui, editor: &Editor, kind: Kind) {
    if let Some((label, color)) = super::super::header::execution_status(editor) {
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(kind.label()).small().weak());
            ui.add(egui::Label::new(egui::RichText::new(label).small().color(color)).truncate())
                .on_hover_text("Playback uses a captured configuration.");
        });
        return;
    }
    let text = if crate::scenario_ui::visual_active(editor) {
        "Read-only test capture".into()
    } else if crate::try_system::active(editor) {
        "Simulation preview · changes affect this setup".into()
    } else if super::hardware_active(editor) {
        "Hardware test".into()
    } else if crate::construction::sketch::picking_plane(editor) {
        "Select a sketch plane".into()
    } else if let Some(sketch) = crate::construction::sketch::editing_label(editor) {
        sketch
    } else if editor.design_draft.is_some() {
        "In-context Component draft".into()
    } else if Activity::current(editor) == Activity::Test
        && let Some(source) = crate::run_ui::other_simulation(editor)
    {
        format!("Simulation retained · {}", source.header().name)
    } else if super::design_active(editor) && editor.has_unapplied_editor_draft() {
        "Draft edits".into()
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
    } else if super::test_active(editor) && kind.is_assembly() {
        match kind {
            Kind::System => "System under test",
            Kind::Component => "Component under test",
            _ => kind.label(),
        }
        .into()
    } else if !editor.occurrence.is_empty() {
        "Definition · edits affect every reference".into()
    } else {
        kind.label().into()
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
        editor.cancel_viewport_command();
        editor.back();
    } else if history.can_move(forward)
        && let Err(error) = navigation::navigate_entity_history(editor, forward)
    {
        editor.fail(error);
    }
}
