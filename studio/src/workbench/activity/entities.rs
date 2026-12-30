//! Project entities and the activities that operate on the open definition.

use super::*;
use phoxal::model::identity::InstanceId;

pub(super) fn current_kind(editor: &Editor) -> Option<Kind> {
    editor.document().map(|document| document.kind())
}

pub(in crate::workbench) fn navigation_blocker(editor: &Editor) -> Option<&'static str> {
    if super::super::hardware_navigation_allowed(editor).is_err() {
        Some("Stop the hardware test before switching entities.")
    } else if editor.design_draft.is_some() {
        Some(crate::app::DESIGN_DRAFT_FINISH)
    } else if crate::construction::import_active(editor) {
        Some("Finish or cancel the geometry import.")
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
    navigation_blocker(editor).is_none() && navigation::project_manifest(editor).is_some()
}

impl Activity {
    pub(in crate::workbench) fn available(self, editor: &Editor) -> bool {
        navigation_blocker(editor).is_none()
            && self != Self::current(editor)
            && current_kind(editor).is_some_and(|kind| activities(kind).contains(&self))
            && (self != Self::Hardware || cfg!(unix))
    }

    fn label(self, kind: Kind) -> &'static str {
        match self {
            Self::Design if kind == Kind::System => "Assemble",
            Self::Design => "Design",
            Self::Wiring => "Wiring",
            Self::Setup => "Room",
            Self::Hardware => "Hardware Test",
        }
    }

    fn icon(self) -> Icon {
        match self {
            Self::Design => Icon::Design,
            Self::Wiring => Icon::Driver,
            Self::Setup => Icon::Scene,
            Self::Hardware => Icon::Hardware,
        }
    }
}

/// The first activity is the default when entering this kind of definition.
pub(super) fn activities(kind: Kind) -> &'static [Activity] {
    use Activity::*;
    match kind {
        Kind::System | Kind::Component => &[Design, Wiring, Hardware],
        Kind::Scene | Kind::Scenario => &[Setup],
        Kind::Behavior => &[Wiring],
    }
}

pub(in crate::workbench) fn activity_rail(root: &mut egui::Ui, editor: &mut Editor) {
    const BUTTON_SIZE: f32 = 56.;
    const SIDE_PADDING: i8 = 3;
    const ICON_SIZE: f32 = 21.;

    let Some(kind) = current_kind(editor) else {
        return;
    };
    if activities(kind).len() < 2 {
        return;
    }
    let current = Activity::current(editor);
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
            for &option in activities(kind) {
                let active = option == current;
                let enabled = active || option.available(editor);
                let label = option.label(kind);
                let response = widgets::button::toolbar_glyph_button(
                    ui,
                    label,
                    Some(active),
                    enabled,
                    egui::Vec2::splat(BUTTON_SIZE),
                    |painter, center, color| {
                        let physical = option == Activity::Hardware;
                        ui::icons::paint_sized(
                            painter,
                            center - egui::vec2(0., if physical { 13. } else { 8. }),
                            option.icon(),
                            color,
                            ICON_SIZE,
                        );
                        let caption = |text, offset| {
                            painter.text(
                                center + egui::vec2(0., offset),
                                egui::Align2::CENTER_CENTER,
                                text,
                                egui::FontId::proportional(11.),
                                color,
                            );
                        };
                        if physical {
                            caption("Hardware", 5.);
                            caption("Test", 18.);
                        } else {
                            caption(label, 13.);
                        }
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
                    option.switch_here(editor);
                }
            }
        });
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
    if crate::scenario_ui::visual_active(editor) {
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
    if child.is_none() && scene.is_none() {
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
        }
    });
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
