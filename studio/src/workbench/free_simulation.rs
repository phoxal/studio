//! Choose an environment before opening the temporary simulation setup.
use super::*;
use std::path::{Path, PathBuf};

pub(super) struct SceneChoice {
    owner: PathBuf,
    path: PathBuf,
    name: String,
}

pub(crate) fn select_scene(editor: &mut Editor, owner: &Path, path: PathBuf) -> Result<(), String> {
    if editor.active.as_deref() != Some(owner) || !crate::try_system::available(editor) {
        return Err("The System changed. Choose a Scene from its Test workspace.".into());
    }
    let document = crate::resolution::read_source(&path)?;
    if document.kind() != Kind::Scene {
        return Err("Choose a Scene XML file for free simulation.".into());
    }
    editor.activity.simulation_scene = Some(SceneChoice {
        owner: owner.to_owned(),
        path,
        name: document.header().name.clone(),
    });
    Ok(())
}

pub(super) fn show(ui: &mut egui::Ui, editor: &mut Editor) {
    let Some(owner) = editor.active.clone() else {
        return;
    };
    let Some(document) = editor.document() else {
        return;
    };
    let chosen = editor
        .activity
        .simulation_scene
        .as_ref()
        .filter(|scene| scene.owner == owner);
    let scene = chosen.map(|scene| scene.path.clone());
    let scene_label = chosen
        .map_or("Default ground", |scene| scene.name.as_str())
        .to_owned();
    let enabled = crate::try_system::available(editor)
        && !editor.edit_in_progress_except_occurrence_inspection()
        && editor.recovery.is_none();
    let blocked = if document.kind() == Kind::System
        && matches!(document.definition(), Definition::Assembly(system)
            if system.solids.is_empty() && system.integration.children.is_empty())
    {
        Some(crate::try_system::EMPTY_SYSTEM_HELP)
    } else if super::system::parts_awaiting_connection(editor) {
        Some("Connect the loose parts before opening the simulation.")
    } else {
        None
    };
    ui.vertical(|ui| {
        ui.set_max_width(520.);
        ui.label(egui::RichText::new("Free simulation").font(ui::typography::semibold(20.)));
        ui.weak(if document.kind() == Kind::System {
            "Place the current System in a Scene and run it interactively."
        } else {
            "Place the current Component in a Scene and run it interactively."
        });
        ui.add_space(theme::GAP);
        widgets::surface::Surface::Card.show_full(ui, |ui| {
            ui.label("Scene");
            let selector = widgets::button::dropdown_action(
                ui,
                Icon::Scene,
                &scene_label,
                widgets::Action::Ordinary,
                enabled,
            );
            widgets::submenu::popup(&selector, |ui| {
                ui.set_width(384.0_f32.min(ui.ctx().viewport_rect().width() - 40.));
                if widgets::submenu::command(
                    ui,
                    Icon::Scene,
                    "Default ground",
                    "",
                    true,
                    "A ground plane with standard gravity. Available offline.",
                ) {
                    editor.activity.simulation_scene = None;
                }
                if widgets::submenu::command(
                    ui,
                    Icon::Folder,
                    "Choose Scene File…",
                    "",
                    true,
                    "Use a saved Scene's environment and participants.",
                ) {
                    editor.picker(PickerPurpose::FreeSimulationScene {
                        owner: owner.clone(),
                    });
                }
                if widgets::submenu::command(
                    ui,
                    Icon::Folder,
                    "Choose Library Scene…",
                    "",
                    true,
                    "Use a Scene from the offline Library.",
                ) {
                    crate::library_ui::open(editor, crate::library_ui::Mode::SimulationScene);
                }
                if let Some(path) = super::test_targets::scenes(ui, editor) {
                    if let Err(error) = select_scene(editor, &owner, path) {
                        editor.fail(error);
                    }
                    ui.close();
                }
            });
            ui.add_space(theme::GAP);
            let help = if enabled && blocked.is_none() {
                "Open an interactive setup in the selected Scene."
            } else {
                blocked.unwrap_or("Finish the current edit or stop the existing simulation.")
            };
            let open = widgets::button::icon_action(
                ui,
                Icon::Play,
                "Set up simulation",
                widgets::Action::Primary,
                enabled && blocked.is_none(),
            )
            .on_disabled_hover_text(help);
            ui.ctx()
                .accesskit_node_builder(open.id, |node| node.set_description(help));
            if let Some(reason) = blocked {
                ui.weak(reason);
            }
            if open.clicked() {
                editor.request(Intent::FreeSimulation(scene));
            }
        });
        ui.add_space(theme::GAP);
        if widgets::button::icon_action(
            ui,
            Icon::Experiment,
            "Create Scenario",
            widgets::Action::Ordinary,
            editor.can_save_work() && super::activity::navigation_blocker(editor).is_none(),
        )
        .on_hover_text("Create a repeatable test for this definition.")
        .clicked()
        {
            editor.begin_create(Kind::Scenario);
        }
    });
}

pub(super) fn placement_action(ui: &mut egui::Ui, editor: &mut Editor) {
    let Some(setup) = editor.try_system.as_ref() else {
        return;
    };
    if setup.environment.is_none() || !crate::try_system::active(editor) {
        return;
    }
    let subject = ObjectId::new(setup.subject.as_str()).unwrap();
    if !crate::scene_ui::can_edit_placement(editor) || editor.edit_in_progress() {
        return;
    }
    if widgets::button::icon_action(
        ui,
        Icon::Move,
        if setup.visit.kind == Kind::System {
            "Position System"
        } else {
            "Position Component"
        },
        widgets::Action::Ordinary,
        true,
    )
    .on_hover_text("Move or rotate the test subject in the Scene.")
    .clicked()
    {
        editor.select(subject);
        editor.spatial.transform_enabled = true;
    }
}
