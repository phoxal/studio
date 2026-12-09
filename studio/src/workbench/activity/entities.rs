//! Project entities and the activities that operate on the open definition.

use super::*;
use phoxal::model::identity::InstanceId;

pub(super) fn current_kind(editor: &Editor) -> Option<Kind> {
    if crate::try_system::active(editor) {
        return editor.try_system.as_ref().map(|preview| preview.visit.kind);
    }
    editor.document().map(|document| document.kind())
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
    editor.simulation_parent().is_none()
        && navigation_blocker(editor).is_none()
        && navigation::project_manifest(editor).is_some()
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::workbench) enum Phase {
    Design,
    Develop,
    Test,
    Simulate,
    PreviewScene,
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
            Self::PreviewScene => "Preview Scene",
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
            Self::Simulate | Self::PreviewScene | Self::Run => Icon::Play,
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
            Self::Test | Self::Simulate | Self::PreviewScene | Self::Run | Self::Hardware => {
                Activity::Test
            }
        }
    }

    pub(in crate::workbench) fn available(self, editor: &Editor) -> bool {
        navigation_blocker(editor).is_none()
            && self.enabled(editor)
            && current_kind(editor).is_some_and(|kind| {
                let local_scenario = editor.simulation_parent().is_some()
                    && matches!(self, Self::Configure | Self::Run);
                (local_scenario || phases(editor, kind).contains(&self))
                    && active_phase(editor, kind) != self
            })
    }

    pub(in crate::workbench) fn select(self, editor: &mut Editor) {
        if navigation_blocker(editor).is_some() {
            return;
        }
        editor.cancel_viewport_command();
        if self == Self::Simulate {
            editor.switch_tab_simulation(crate::app::SimulationTarget::Resume);
            return;
        }
        if matches!(self, Self::Design | Self::Develop | Self::Hardware)
            && let Err(error) = editor.leave_tab_simulation()
        {
            editor.fail(error);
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
        Kind::Scene => &[Design, PreviewScene],
        Kind::Scenario => &[Configure, Run],
        Kind::Behavior => &[Develop],
    }
}

fn active_phase(editor: &Editor, kind: Kind) -> Phase {
    if super::hardware_active(editor) {
        return Phase::Hardware;
    }
    match (kind, Activity::current(editor)) {
        (Kind::Scene, Activity::Test) => Phase::PreviewScene,
        (Kind::Scenario, Activity::Test) => Phase::Run,
        (Kind::Scenario, Activity::Design) => Phase::Configure,
        (_, Activity::Design) => Phase::Design,
        (_, Activity::Develop) => Phase::Develop,
        (_, Activity::Test) => Phase::Test,
    }
}

pub(in crate::workbench) fn activity_rail(root: &mut egui::Ui, editor: &mut Editor) {
    let Some(kind) = editor
        .simulation_parent_kind()
        .or_else(|| current_kind(editor))
    else {
        return;
    };
    let phase = if editor.simulation_parent().is_some() {
        Phase::Simulate
    } else {
        active_phase(editor, kind)
    };
    let id = egui::Id::new("activity-labels");
    let expanded = root.data(|data| data.get_temp::<bool>(id).unwrap_or_default());
    egui::Panel::left("document-activity-rail")
        .exact_size(if expanded { 148. } else { 42. })
        .frame(
            widgets::surface::Surface::Chrome
                .frame()
                .inner_margin(egui::Margin::symmetric(5, 6)),
        )
        .show(root, |ui| {
            let rect = ui.max_rect();
            ui.painter().vline(
                rect.right() + 4.,
                rect.y_range(),
                egui::Stroke::new(1., theme::DIVIDER.color()),
            );
            ui.spacing_mut().item_spacing.y = 4.;
            if rail_button(
                ui,
                Icon::PanelLeft,
                if expanded {
                    "Hide activity labels"
                } else {
                    "Show activity labels"
                },
                if expanded { "Hide labels" } else { "" },
                None,
                true,
            )
            .clicked()
            {
                ui.data_mut(|data| data.insert_temp(id, !expanded));
                ui.ctx().request_repaint();
            }
            ui.add_space(3.);
            let blocker = navigation_blocker(editor);
            for &option in phases(editor, kind) {
                let active = option == phase;
                let enabled = active || (blocker.is_none() && option.enabled(editor));
                if rail_button(
                    ui,
                    option.icon(),
                    if option == Phase::Hardware && phase == Phase::Develop {
                        "Hardware Test"
                    } else {
                        option.label()
                    },
                    if expanded { option.label() } else { "" },
                    Some(active),
                    enabled,
                )
                .on_disabled_hover_text(blocker.unwrap_or("Unavailable for this document."))
                .clicked()
                    && !active
                {
                    option.select(editor);
                }
            }
        });
}

fn rail_button(
    ui: &mut egui::Ui,
    icon: Icon,
    label: &str,
    text: &str,
    selected: Option<bool>,
    enabled: bool,
) -> egui::Response {
    let font = ui::typography::semibold(13.);
    let galley = (!text.is_empty()).then(|| {
        ui.painter()
            .layout_no_wrap(text.into(), font, theme::TEXT.color())
    });
    let size = egui::vec2(ui.available_width(), 34.);
    widgets::button::toolbar_glyph(
        ui,
        label,
        label,
        selected,
        enabled,
        size,
        |painter, center, color| {
            let x = if galley.is_none() {
                center.x
            } else {
                center.x - size.x / 2. + 16.
            };
            ui::icons::paint(painter, egui::pos2(x, center.y), icon, color);
            if let Some(galley) = galley {
                let y = center.y - galley.size().y / 2.;
                painter.galley_with_override_text_color(egui::pos2(x + 15., y), galley, color);
            }
            if selected == Some(true) {
                painter.vline(
                    center.x - size.x / 2. + 1.,
                    (center.y - 9.)..=(center.y + 9.),
                    egui::Stroke::new(2., theme::ACCENT.color()),
                );
            }
        },
    )
}

pub(in crate::workbench) fn simulation_phases(ui: &mut egui::Ui, editor: &mut Editor) {
    let active = active_phase(editor, Kind::Scenario);
    for phase in [Phase::Configure, Phase::Run] {
        let selected = active == phase;
        if widgets::tabs::workspace(
            ui,
            phase.icon(),
            phase.label(),
            selected,
            selected || navigation_blocker(editor).is_none(),
        )
        .clicked()
            && !selected
        {
            phase.select(editor);
        }
    }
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

pub(in crate::workbench) fn related_entities(ui: &mut egui::Ui, editor: &mut Editor) {
    if editor.simulation_parent().is_some()
        || crate::try_system::active(editor)
        || crate::scenario_ui::visual_active(editor)
    {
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

fn has_scoped_history(editor: &Editor) -> bool {
    !editor.history.is_empty() || editor.activity.entity_navigation.has_entity_history(editor)
}

pub(in crate::workbench) fn scoped_history(ui: &mut egui::Ui, editor: &mut Editor) {
    if !has_scoped_history(editor) {
        return;
    }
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
    if !has_scoped_history(editor) || navigation_blocker(editor).is_some() {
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
