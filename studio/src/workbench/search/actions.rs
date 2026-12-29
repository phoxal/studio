//! Searchable actions route to the same owners as the Workbench controls.

use crate::workbench::{activity::Activity, *};

#[derive(Clone, Copy)]
pub(in crate::workbench) struct Action {
    pub label: &'static str,
    pub detail: &'static str,
    pub icon: Icon,
    pub shortcut: Option<egui::KeyboardShortcut>,
    enabled: fn(&Editor) -> bool,
    run: fn(&mut Editor),
}

macro_rules! phase_action {
    ($phase:ident, $icon:ident, $label:literal, $detail:literal) => {
        Action {
            label: $label,
            detail: $detail,
            icon: Icon::$icon,
            shortcut: None,
            enabled: |editor| activity::Phase::$phase.available(editor),
            run: |editor| activity::Phase::$phase.select(editor),
        }
    };
}

const SYSTEMS: Action = entity(
    "Browse System",
    Icon::definition(Kind::System),
    egui::Key::Num1,
    |editor| {
        activity::explorer::reveal(editor, Kind::System);
    },
);
const COMPONENTS: Action = entity(
    "Browse Components",
    Icon::definition(Kind::Component),
    egui::Key::Num2,
    |editor| {
        activity::explorer::reveal(editor, Kind::Component);
    },
);
const SCENES: Action = entity(
    "Browse Scenes",
    Icon::definition(Kind::Scene),
    egui::Key::Num3,
    |editor| {
        activity::explorer::reveal(editor, Kind::Scene);
    },
);
const SCENARIOS: Action = entity(
    "Browse Scenarios",
    Icon::definition(Kind::Scenario),
    egui::Key::Num4,
    |editor| {
        activity::explorer::reveal(editor, Kind::Scenario);
    },
);

const BEHAVIORS: Action = Action {
    label: "Browse Behaviors",
    detail: "Browse the current Project's Behavior definitions.",
    icon: Icon::definition(Kind::Behavior),
    shortcut: None,
    enabled: activity::can_browse,
    run: |editor| activity::explorer::reveal(editor, Kind::Behavior),
};

const fn entity(label: &'static str, icon: Icon, key: egui::Key, run: fn(&mut Editor)) -> Action {
    Action {
        label,
        detail: "Browse the current Project's definitions.",
        icon,
        shortcut: Some(egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, key)),
        enabled: activity::can_browse,
        run,
    }
}

pub(in crate::workbench) fn workspace_shortcuts(ctx: &egui::Context, editor: &mut Editor) {
    if editor.run.grabbed.is_some() {
        return;
    }
    for action in [SYSTEMS, COMPONENTS, SCENES, SCENARIOS] {
        if let Some(shortcut) = action.shortcut
            && consume_workspace_shortcut(ctx, shortcut)
        {
            action.invoke(editor);
            return;
        }
    }
    for forward in [false, true] {
        if consume_workspace_shortcut(ctx, activity::history_shortcut(forward)) {
            activity::move_history(editor, forward);
            return;
        }
    }
}

// macOS capture chords share these number keys. Extra modifiers belong to the
// caller, even when the modifiers were released later in the same input frame.
fn consume_workspace_shortcut(ctx: &egui::Context, shortcut: egui::KeyboardShortcut) -> bool {
    ctx.input_mut(|input| {
        let match_index = input.events.iter().position(|event| {
            matches!(
                event,
                egui::Event::Key { key, pressed: true, repeat: false, modifiers, .. }
                    if *key == shortcut.logical_key && modifiers.matches_exact(shortcut.modifiers)
            )
        });
        if let Some(index) = match_index {
            input.events.remove(index);
            true
        } else {
            false
        }
    })
}

pub(in crate::workbench) const NEW_PROJECT: Action = Action {
    label: "New Project",
    detail: "Start with a System, Component, or Behavior.",
    icon: Icon::Plus,
    shortcut: None,
    enabled: can_open_source,
    run: Editor::begin_new_project,
};

pub(in crate::workbench) const OPEN_PROJECT: Action = Action {
    label: "Open Project",
    detail: "Open a Project or a standalone definition.",
    icon: Icon::Folder,
    shortcut: Some(egui::KeyboardShortcut::new(
        egui::Modifiers::COMMAND,
        egui::Key::O,
    )),
    enabled: can_open_source,
    run: |editor| editor.picker(PickerPurpose::Open),
};

pub(in crate::workbench) const SAVE: Action = Action {
    label: "Save",
    detail: "Write applied source edits to disk.",
    icon: Icon::Save,
    shortcut: Some(egui::KeyboardShortcut::new(
        egui::Modifiers::COMMAND,
        egui::Key::S,
    )),
    enabled: Editor::can_save_work,
    run: |editor| {
        if let Err(error) = editor.save_work() {
            editor.fail(error);
        }
    },
};

pub(in crate::workbench) const UNDO: Action = Action {
    label: "Undo",
    detail: "Undo the last change in the current editor.",
    icon: Icon::Undo,
    shortcut: Some(egui::KeyboardShortcut::new(
        egui::Modifiers::COMMAND,
        egui::Key::Z,
    )),
    enabled: |editor| history_available(editor, false),
    run: |editor| history(editor, false),
};

pub(in crate::workbench) const REDO: Action = Action {
    label: "Redo",
    detail: "Redo the last undone change.",
    icon: Icon::Redo,
    shortcut: Some(egui::KeyboardShortcut::new(
        egui::Modifiers {
            shift: true,
            ..egui::Modifiers::COMMAND
        },
        egui::Key::Z,
    )),
    enabled: |editor| history_available(editor, true),
    run: |editor| history(editor, true),
};

impl Action {
    pub fn available(&self, editor: &Editor) -> bool {
        !ui::modal::task_owns_input(editor) && (self.enabled)(editor)
    }

    pub fn invoke(&self, editor: &mut Editor) {
        if self.available(editor) {
            (self.run)(editor);
        }
    }
}

pub(in crate::workbench) const SETTINGS: Action = Action {
    label: "Settings",
    detail: "Open application settings.",
    icon: Icon::Settings,
    shortcut: if cfg!(target_os = "macos") {
        Some(egui::KeyboardShortcut::new(
            egui::Modifiers::COMMAND,
            egui::Key::Comma,
        ))
    } else {
        None
    },
    enabled: |_| true,
    run: crate::settings::open,
};

pub(in crate::workbench) const LIBRARY: Action = Action {
    label: "Library",
    detail: "Browse reusable Components, Behaviors and Scenes.",
    icon: Icon::Tags,
    shortcut: None,
    enabled: |editor| editor.design_draft.is_none(),
    run: |editor| match project_path(editor) {
        Some(path) => crate::library_ui::open_for_project(editor, &path),
        None => crate::library_ui::open(editor, crate::library_ui::Mode::Open),
    },
};

pub(super) const ACTIONS: &[Action] = &[
    NEW_PROJECT,
    OPEN_PROJECT,
    SAVE,
    UNDO,
    REDO,
    SYSTEMS,
    COMPONENTS,
    SCENES,
    SCENARIOS,
    BEHAVIORS,
    phase_action!(
        Assemble,
        System,
        "Go to Assemble",
        "Place and connect Components in this System."
    ),
    phase_action!(
        Design,
        Sketch,
        "Go to Design",
        "Edit the current definition."
    ),
    phase_action!(
        Develop,
        Driver,
        "Go to Develop",
        "Work on the current definition’s software."
    ),
    phase_action!(Test, Experiment, "Go to Test", "Test the current assembly."),
    phase_action!(
        Simulate,
        Play,
        "Go to Simulate",
        "Set up the current definition for simulation."
    ),
    phase_action!(
        Configure,
        Settings,
        "Go to Setup",
        "Edit the current Scenario’s setup."
    ),
    phase_action!(
        Run,
        Play,
        "Go to Play",
        "Open the current Scenario’s run workspace."
    ),
    Action {
        label: "Frame Selection",
        detail: "Fit the viewport to the selection.",
        icon: Icon::Focus,
        shortcut: Some(egui::KeyboardShortcut::new(
            egui::Modifiers::NONE,
            egui::Key::F,
        )),
        enabled: |editor| {
            has_model_viewport(editor)
                && (editor.selected().is_some()
                    || (Activity::current(editor) == Activity::Test
                        && crate::run_ui::inspector(editor).selection.is_some()))
        },
        run: crate::viewport::fit,
    },
    Action {
        label: "Frame All",
        detail: "Fit the viewport to the displayed model.",
        icon: Icon::Maximize,
        shortcut: Some(egui::KeyboardShortcut::new(
            egui::Modifiers::SHIFT,
            egui::Key::F,
        )),
        enabled: has_model_viewport,
        run: crate::viewport::fit_all,
    },
    Action {
        label: "Toggle Console",
        detail: "Show or hide Studio logs.",
        icon: Icon::Info,
        shortcut: None,
        enabled: |editor| editor.session.is_some(),
        run: toggle_console,
    },
    Action {
        label: "Show Charts",
        detail: "Inspect signals from the current simulation capture.",
        icon: Icon::View,
        shortcut: None,
        enabled: |editor| {
            Activity::current(editor) == Activity::Test && crate::run_ui::charts::available(editor)
        },
        run: show_test_charts,
    },
    LIBRARY,
    Action {
        label: "Project Settings",
        detail: "Review Project resources and dependencies.",
        icon: Icon::Settings,
        shortcut: None,
        enabled: |editor| editor.design_draft.is_none() && project_manifest(editor).is_some(),
        run: |editor| {
            if let Some(path) = project_path(editor) {
                crate::project_settings::open(editor, &path);
            }
        },
    },
    SETTINGS,
];

fn can_open_source(editor: &Editor) -> bool {
    editor.design_draft.is_none() && !crate::scenario_ui::visual_active(editor)
}

fn project_manifest(editor: &Editor) -> Option<&std::path::Path> {
    Some(
        &editor
            .project_presentation
            .as_ref()?
            .project
            .as_ref()?
            .manifest,
    )
}

fn project_path(editor: &Editor) -> Option<std::path::PathBuf> {
    project_manifest(editor).map(std::path::Path::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn screen_capture_chord_does_not_consume_the_scene_shortcut() {
        let ctx = egui::Context::default();
        let event = |modifiers, pressed| egui::Event::Key {
            key: egui::Key::Num3,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers,
        };
        let shortcut = SCENES.shortcut.unwrap();
        ctx.run_ui(
            egui::RawInput {
                events: vec![
                    event(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, true),
                    event(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, false),
                ],
                ..Default::default()
            },
            |ui| assert!(!consume_workspace_shortcut(ui.ctx(), shortcut)),
        )
        .drop_without_applying_deltas();
        ctx.run_ui(
            egui::RawInput {
                events: vec![event(egui::Modifiers::COMMAND, true)],
                ..Default::default()
            },
            |ui| assert!(consume_workspace_shortcut(ui.ctx(), shortcut)),
        )
        .drop_without_applying_deltas();
    }
}
