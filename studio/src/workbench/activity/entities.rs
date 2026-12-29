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
        || super::super::devices::has_cable_draft(editor)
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
    Assemble,
    Design,
    Devices,
    Source,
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
            Self::Assemble => "Assemble",
            Self::Design => "Design",
            Self::Devices => "Devices",
            Self::Source => "Source",
            Self::Test => "Test",
            Self::Simulate => "Simulate",
            Self::PreviewScene => "Preview Scene",
            Self::Configure => "Setup",
            Self::Run => "Play",
            Self::Hardware => "Hardware Test",
        }
    }

    fn icon(self) -> Icon {
        match self {
            Self::Assemble => Icon::System,
            Self::Design => Icon::Design,
            Self::Devices => Icon::Hardware,
            Self::Source => Icon::FileCode,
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
            Self::Assemble | Self::Design | Self::Configure => Activity::Design,
            Self::Devices | Self::Source => Activity::Devices,
            Self::Test | Self::Simulate | Self::PreviewScene | Self::Run | Self::Hardware => {
                Activity::Test
            }
        }
    }

    pub(in crate::workbench) fn available(self, editor: &Editor) -> bool {
        navigation_blocker(editor).is_none()
            && self.enabled(editor)
            && if matches!(self, Self::Configure | Self::Run) {
                current_kind(editor) == Some(Kind::Scenario)
                    && active_phase(editor, Kind::Scenario) != self
            } else {
                rail_kind(editor).is_some_and(|kind| {
                    phases(editor, kind).contains(&self) && rail_phase(editor, kind) != self
                })
            }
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
        if matches!(
            self,
            Self::Assemble | Self::Design | Self::Devices | Self::Hardware
        ) && let Err(error) = editor.leave_tab_simulation()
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
        Kind::System => &[Assemble, Devices, Simulate, Hardware],
        Kind::Component => &[Design, Devices, Simulate, Hardware],
        Kind::Scene => &[Design, PreviewScene],
        Kind::Scenario => &[Configure, Run],
        Kind::Behavior => &[Source],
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
        (Kind::System, Activity::Design) => Phase::Assemble,
        (_, Activity::Design) => Phase::Design,
        (Kind::Behavior, Activity::Devices) => Phase::Source,
        (_, Activity::Devices) => Phase::Devices,
        (_, Activity::Test) => Phase::Test,
    }
}

fn rail_kind(editor: &Editor) -> Option<Kind> {
    editor
        .simulation_parent_kind()
        .or_else(|| current_kind(editor))
}

fn rail_phase(editor: &Editor, kind: Kind) -> Phase {
    if editor.simulation_parent().is_some() {
        Phase::Simulate
    } else {
        active_phase(editor, kind)
    }
}

pub(in crate::workbench) fn activity_rail(root: &mut egui::Ui, editor: &mut Editor) {
    const BUTTON_SIZE: f32 = 56.;
    const SIDE_PADDING: i8 = 3;
    const ICON_SIZE: f32 = 21.;

    let Some(kind) = rail_kind(editor) else {
        return;
    };
    if phases(editor, kind).len() < 2 {
        return;
    }
    let phase = rail_phase(editor, kind);
    egui::Panel::left("document-activity-rail")
        .show_separator_line(false)
        .exact_size(BUTTON_SIZE + 2. * f32::from(SIDE_PADDING))
        .frame(
            widgets::surface::Surface::Chrome
                .frame()
                .inner_margin(egui::Margin::symmetric(SIDE_PADDING, 10)),
        )
        .show(root, |ui| {
            ui.spacing_mut().item_spacing.y = 5.;
            let blocker = navigation_blocker(editor);
            for &option in phases(editor, kind) {
                let active = option == phase;
                let enabled = active || (blocker.is_none() && option.enabled(editor));
                let label = option.label();
                let response = widgets::button::toolbar_glyph_button(
                    ui,
                    label,
                    Some(active),
                    enabled,
                    egui::Vec2::splat(BUTTON_SIZE),
                    |painter, center, color| {
                        let caption = match option {
                            Phase::Hardware => "HW Test",
                            Phase::PreviewScene => "Preview",
                            _ => label,
                        };
                        ui::icons::paint_sized(
                            painter,
                            center - egui::vec2(0., 8.),
                            option.icon(),
                            color,
                            ICON_SIZE,
                        );
                        painter.text(
                            center + egui::vec2(0., 13.),
                            egui::Align2::CENTER_CENTER,
                            caption,
                            egui::FontId::proportional(11.),
                            color,
                        );
                    },
                );
                let mut tooltip = if enabled {
                    egui::Tooltip::for_enabled(&response)
                } else {
                    egui::Tooltip::for_disabled(&response)
                };
                tooltip.popup = tooltip
                    .popup
                    .align(egui::RectAlign::RIGHT)
                    .gap(f32::from(SIDE_PADDING) + 4.)
                    .frame(
                        egui::Frame::popup(ui.style())
                            .inner_margin(egui::Margin::symmetric(12, 7))
                            .corner_radius(10),
                    );
                tooltip.show(|ui| {
                    ui.label(egui::RichText::new(label).strong());
                    if !enabled {
                        ui.label(blocker.unwrap_or("Unavailable for this document."));
                    }
                });
                if response.clicked() && !active {
                    option.select(editor);
                }
            }
        });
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
                Icon::definition(Kind::Scene),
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

pub(in crate::workbench) fn scoped_history(ui: &mut egui::Ui, editor: &mut Editor) {
    let enabled = navigation_blocker(editor).is_none();
    let back = ui.ctx().format_shortcut(&history_shortcut(false));
    let forward = ui.ctx().format_shortcut(&history_shortcut(true));
    if widgets::button::toolbar_icon(
        ui,
        Icon::Back,
        "Back in navigation",
        &format!("Return to the containing definition or previous workspace. {back}"),
        None,
        enabled && (!editor.history.is_empty() || editor.navigation.can_move(false)),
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
        enabled && editor.navigation.can_move(true),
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
    let history = &editor.navigation;
    if !forward && !editor.history.is_empty() && !history.has_context_visit(editor) {
        editor.cancel_viewport_command();
        editor.back();
    } else if history.can_move(forward)
        && let Err(error) = navigation::navigate_entity_history(editor, forward)
    {
        editor.fail(error);
    }
}
