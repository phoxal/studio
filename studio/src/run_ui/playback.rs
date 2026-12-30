//! One set of controls for a room, its starting arrangement and its recorded observations.
use super::*;
use crate::run::PlaybackAction;

pub(crate) fn source_lifecycle(ui: &mut egui::Ui, editor: &mut Editor) {
    if !scene_visible(editor) {
        return;
    }
    if editor.run.build_failure.is_some()
        && ui
            .button("Run build failed…")
            .on_hover_text("Review compiler diagnostics, Open Code and explicit Retry")
            .clicked()
    {
        editor.run.build_result_open = true;
    }
    if let Some(error) = editor
        .run
        .state
        .error
        .as_ref()
        .or(editor.run.error.as_ref().filter(|error| {
            editor
                .run
                .build_failure
                .as_ref()
                .is_none_or(|failure| *error != &failure.output)
        }))
        .cloned()
    {
        ui.menu_button(
            egui::RichText::new("Run issue").color(theme::ERROR.color()),
            |ui| {
                ui.set_max_width(360.);
                egui::ScrollArea::vertical()
                    .max_height(240.)
                    .show(ui, |ui| {
                        ui.label(error);
                    });
                if ui.button("Show in Console").clicked() {
                    crate::workbench::open_console_history(editor);
                    ui.close();
                }
            },
        );
    }
}
pub(crate) fn panel(root: &mut egui::Ui, editor: &mut Editor) {
    if !scene_visible(editor) {
        return;
    }
    let reviewing = editor.run.replay.active() && editor.displayed_capture().is_some();
    if !reviewing {
        widgets::transport::panel(root, "scene-playback", |ui| strip(ui, editor));
    }
    if (editor.run.timeline_open || reviewing)
        && editor.run.replay.bounds().is_some()
        && editor.displayed_capture().is_some()
    {
        super::timeline::panel(root, editor);
    }
}

/// The transport and Find Action share labels, states and effects.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Control {
    Play,
    PlayChanges,
    Pause,
    Resume,
    Step,
    Stop,
    Reset,
    EditStart,
    BackToRun,
    BackToLive,
}

impl Control {
    pub(crate) const fn presentation(self) -> (Icon, &'static str, &'static str) {
        use Control::*;
        match self {
            Play => (Icon::Play, "Play", "Start from the positions in this room."),
            PlayChanges => (
                Icon::Play,
                "Play changes",
                "Start a new run from the edited arrangement.",
            ),
            Pause => (
                Icon::Pause,
                "Pause",
                "Freeze time and release the controls.",
            ),
            Resume => (
                Icon::Play,
                "Resume",
                "Continue this run from the paused position.",
            ),
            Step => (Icon::Step, "Step", "Advance one simulation step."),
            Stop => (
                Icon::Stop,
                "Stop",
                "End playback and return to the editable starting positions.",
            ),
            Reset => (
                Icon::Reset,
                "Reset run",
                "Return to the positions captured when this run started.",
            ),
            EditStart => (
                Icon::Move,
                "Edit start",
                "Pause and edit the starting positions. This keeps the current run available.",
            ),
            BackToRun => (
                Icon::Back,
                "Back to run",
                "Show the paused run. Your edits stay in the starting arrangement.",
            ),
            BackToLive => (
                Icon::Back,
                "Back to live",
                "Leave replay and show the latest observation.",
            ),
        }
    }

    fn visible(self, editor: &Editor) -> bool {
        use Control::*;
        let run = &editor.run;
        if run.replay.active() {
            return self == BackToLive;
        }
        let mode = run.state.mode;
        let editing = run.editing_start;
        match self {
            Play => mode == Mode::Stopped,
            PlayChanges => mode != Mode::Stopped && !run.preparing && source_changed(editor),
            Pause => mode == Mode::Running && !editing,
            Resume | Step => mode == Mode::Paused && !editing,
            Reset | Stop => mode != Mode::Stopped,
            EditStart | BackToRun => {
                matches!(mode, Mode::Running | Mode::Paused)
                    && editor.editable()
                    && editing == (self == BackToRun)
            }
            BackToLive => false,
        }
    }

    fn ready(self, editor: &Editor) -> bool {
        if self == Self::Stop {
            !editor.run.state.resetting
        } else {
            start_ready(editor)
        }
    }

    pub(crate) fn available(self, editor: &Editor) -> bool {
        scene_visible(editor)
            && !crate::scenario_ui::visual_active(editor)
            && self.visible(editor)
            && self.ready(editor)
    }

    pub(crate) fn invoke(self, editor: &mut Editor) {
        if let Err(error) = self.execute(editor) {
            editor.fail(error);
        }
    }

    fn execute(self, editor: &mut Editor) -> Result<(), String> {
        use Control::*;
        match self {
            Play | PlayChanges => {
                super::restart(editor)?;
                if self == PlayChanges {
                    editor.run.play_when_admitted();
                }
            }
            Pause => editor.run.action(PlaybackAction::Pause)?,
            Resume => editor.run.action(PlaybackAction::Resume)?,
            Step => editor.run.action(PlaybackAction::Step)?,
            Stop => editor.run.stop()?,
            Reset => {
                editor.run.action(PlaybackAction::Reset)?;
                if editor.run.editing_start {
                    leave_start_editor(editor);
                    editor.run.editing_start = false;
                }
            }
            EditStart => {
                super::release_viewport(editor)?;
                editor.run.pause_for_authoring()?;
                editor.run.editing_start = true;
                if let Some(id) = editor
                    .run
                    .inspector
                    .selection
                    .as_ref()
                    .and_then(|selected| inspection::starting_participant(editor, selected))
                {
                    crate::workbench::object_editor::select_for_task(editor, id);
                }
            }
            BackToRun => {
                leave_start_editor(editor);
                editor.run.editing_start = false;
            }
            BackToLive => editor.run.replay.live(),
        }
        Ok(())
    }
}

fn strip(ui: &mut egui::Ui, editor: &mut Editor) {
    ui.set_min_height(32.);
    let editing = editor.edit_in_progress_except_occurrence_inspection();
    let mut setup = (!editor.run.preparing && !editing)
        .then(|| super::readiness::inspect(ui.ctx(), editor))
        .flatten();
    let blocked = setup.as_ref().is_some_and(super::readiness::Setup::blocked);
    let stopped = editor.run.state.mode == Mode::Stopped;
    let stale = Control::PlayChanges.visible(editor);
    let purpose = if editor.run.purpose == crate::run::Purpose::Manual {
        "Simulation · Manual"
    } else {
        "Simulation · Programs"
    };
    ui.strong(purpose).on_hover_text(if stopped {
        "Choose who controls the simulated devices in Run options."
    } else {
        "Stop playback before switching between manual control and installed programs."
    });
    let mut review = None;
    if stopped || stale {
        let control = if stale {
            Control::PlayChanges
        } else {
            Control::Play
        };
        let (icon, label, help) = control.presentation();
        let response = widgets::button::icon_action(
            ui,
            icon,
            label,
            if blocked || super::drive::offers_first_drive(editor) {
                widgets::Action::Ordinary
            } else {
                widgets::Action::Primary
            },
            control.ready(editor),
        )
        .on_disabled_hover_text(if editing {
            FINISH_EDIT
        } else {
            "Preparing the simulation."
        })
        .on_hover_text(if blocked {
            "Review the issues preventing playback."
        } else {
            help
        });
        if response.clicked() {
            // The user can retry faster than the periodic source check.
            if blocked
                && editor
                    .resolved
                    .as_ref()
                    .is_some_and(|root| root.has_restored_reference())
            {
                if let Err(error) = editor.refresh() {
                    editor.fail(error);
                    return;
                }
                setup = super::readiness::inspect(ui.ctx(), editor);
            }
            if setup.as_ref().is_some_and(super::readiness::Setup::blocked) {
                review = Some(response.id);
            } else {
                control.invoke(editor);
            }
        }
    }
    if !stopped {
        run_controls(ui, editor, stale);
    }
    if !stopped || editor.run.preparing {
        readout(ui, editor);
    }
    run_options(ui, editor, stale);
    crate::scenario_ui::setup_runner_action(ui, editor);
    if editing && !editor.run.preparing {
        ui.weak("Apply or cancel the edit to play.");
    } else if let Some(setup) = setup.filter(|_| !editor.run.preparing && (stopped || blocked)) {
        setup.show(ui, editor, review);
    }
}

fn run_controls(ui: &mut egui::Ui, editor: &mut Editor, stale: bool) {
    use Control::*;
    let mut pressed = None;
    for control in [Pause, Resume, Step, Stop, Reset, EditStart, BackToRun] {
        if !control.visible(editor) {
            continue;
        }
        let (icon, label, help) = control.presentation();
        let help = if control == Reset && stale {
            "Reset to this run’s original start. Your edits stay in the room. Use Play changes to try them."
        } else {
            help
        };
        let ready = control.ready(editor);
        let clicked = if matches!(control, Step | Stop) {
            let help = if !ready && editor.run.state.resetting {
                "Wait for the reset to finish."
            } else if !ready {
                FINISH_EDIT
            } else {
                help
            };
            widgets::button::toolbar_icon(ui, icon, label, help, None, ready).clicked()
        } else {
            widgets::button::icon_action(ui, icon, label, widgets::Action::Ordinary, ready)
                .on_hover_text(help)
                .on_disabled_hover_text(FINISH_EDIT)
                .clicked()
        };
        if clicked {
            pressed = Some(control);
        }
    }
    if let Some(control) = pressed {
        control.invoke(editor);
    }
    let editing = editor.run.editing_start;
    let ready = start_ready(editor);
    if !editing
        && editor.run.replay.bounds().is_some()
        && widgets::button::toolbar_icon(
            ui,
            Icon::Realtime,
            "Timeline",
            "Scrub the recorded frames without changing the live simulation.",
            Some(editor.run.timeline_open),
            ready,
        )
        .clicked()
    {
        editor.run.timeline_open = !editor.run.timeline_open;
    }
}

fn run_options(ui: &mut egui::Ui, editor: &mut Editor, stale: bool) {
    use widgets::submenu::{command, section};
    let retained = editor.run.state.prepared.is_some() && editor.run.state.mode != Mode::Stopped;
    let button = widgets::button::dropdown_action(
        ui,
        Icon::Settings,
        "Run options",
        widgets::Action::Toolbar,
        !editor.run.preparing && !editor.run.state.resetting,
    )
    .on_hover_text("Control, speed and recorded data.")
    .on_disabled_hover_text("Wait for the simulation to finish preparing.");
    widgets::submenu::popup_above(&button, |ui| {
        section(ui, "Control");
        for (purpose, label, help) in [
            (
                crate::run::Purpose::Manual,
                "Manual",
                "Operate simulated devices directly. No project code runs.",
            ),
            (
                crate::run::Purpose::Programs,
                "Installed programs",
                "Run installed software in the simulator.",
            ),
        ] {
            ui.add_enabled_ui(!retained, |ui| {
                widgets::form::menu_choice(ui, &mut editor.run.purpose, purpose, label)
                    .on_hover_text(help)
                    .on_disabled_hover_text("Stop the run to switch control.");
            });
        }
        section(ui, "Playback speed");
        for (pace, label) in [
            (crate::run::Pacing::Realtime, "Realtime"),
            (crate::run::Pacing::Fast, "Fast"),
        ] {
            let mut selected = editor.run.state.pacing;
            if widgets::form::menu_choice(ui, &mut selected, pace, label).changed()
                && let Err(error) = editor.run.pacing(selected)
            {
                editor.fail(error);
            }
        }
        if crate::scenario_ui::setup_program(editor).is_some() {
            section(ui, "Tests");
            crate::workbench::file_actions::FileAction::RunFolderTests.row(ui, editor);
        }
        if !retained {
            if editor.displayed_capture().is_some() {
                super::inspection::capture_menu(ui, editor);
            }
            return;
        }
        section(ui, "This run");
        if !editor.run.editing_start
            && editor.run.purpose == crate::run::Purpose::Manual
            && command(
                ui,
                Icon::Grid,
                if editor.run.views_open {
                    "Close extra views"
                } else {
                    "Camera views and plots"
                },
                "",
                true,
                "Choose additional camera feeds, plots and layouts.",
            )
        {
            editor.run.views_open = !editor.run.views_open;
        }
        super::inspection::capture_menu(ui, editor);
        if editor.editable()
            && editor
                .document()
                .is_some_and(|doc| doc.kind() == crate::source::Kind::Scenario)
            && command(
                ui,
                Icon::Check,
                "Use current poses as start",
                "",
                !stale && start_ready(editor) && super::retainable_poses(editor).next().is_some(),
                "Copy the current positions of free objects to the starting arrangement as one undoable edit.",
            )
            && let Err(error) = super::keep_scenario_poses(editor)
        {
            editor.fail(error);
        }
    });
}

fn readout(ui: &mut egui::Ui, editor: &Editor) {
    let mode = editor.run.state.mode;
    let status = if editor.run.state.resetting {
        "Resetting"
    } else if editor.run.preparing {
        "Preparing"
    } else {
        match mode {
            Mode::Stopped => "Stopped",
            Mode::Running => "Running",
            Mode::Paused => "Paused",
            Mode::Faulted => "Faulted",
        }
    };
    let available = !editor.run.preparing && !editor.run.state.resetting;
    let elapsed = editor
        .run
        .state
        .observation
        .as_ref()
        .filter(|_| available)
        .map(|observation| observation.time_ns);
    let ratio = editor
        .run
        .speed
        .ratio
        .filter(|_| available && mode == Mode::Running);
    let status = widgets::transport::status(
        ui,
        status,
        elapsed,
        if available && mode == Mode::Running && ui.available_width() > 385. {
            widgets::transport::Speed::Visible(ratio)
        } else {
            widgets::transport::Speed::Hidden
        },
        theme::TEXT.color(),
        &[
            "Resetting",
            "Preparing",
            "Stopped",
            "Running",
            "Paused",
            "Faulted",
        ],
    );
    if editor.run.preparing {
        status.on_hover_text(editor.run.preparation_status());
    }
}

#[cfg(test)]
mod qualification {
    use super::*;
    use crate::run::qualification_support::{editor, sync_editor};
    use crate::ui_qualification::{click, context, frame, frame_size};

    #[test]
    fn blocked_restart_offers_the_repair_and_keeps_the_paused_capture() {
        use crate::source::Edit;

        let (_folder, prepared) = crate::run::testing::switch_fixture();
        let mut editor = editor(prepared);
        let ctx = context();
        let tick = editor.run.state.observation.as_ref().unwrap().tick;
        let mut environment = editor
            .document()
            .unwrap()
            .definition()
            .world()
            .unwrap()
            .environment
            .clone();
        environment.step_ns = 4_000_000;
        editor.apply(&[Edit::SetEnvironment(environment)]).unwrap();
        click(&ctx, &mut editor, "Play changes");
        let labels = frame(&ctx, &mut editor, vec![]);
        assert!(
            labels.contains_key("Switch contact · Sample period 2\u{a0}ms"),
            "{labels:?}"
        );
        assert_eq!(editor.run.state.mode, Mode::Paused);
        assert_eq!(editor.run.state.observation.as_ref().unwrap().tick, tick);
        assert!(!editor.run.preparing && editor.run.error.is_none());
    }
    #[test]
    fn playback_buttons_change_modes_and_fit_narrow_and_wide_viewports() {
        let (_folder, prepared) = crate::run::testing::switch_fixture();
        let mut editor = editor(prepared);
        let ctx = context();
        assert!(!super::super::source_changed(&editor));
        for size in [
            egui::vec2(1440., 900.),
            egui::vec2(1280., 800.),
            egui::vec2(1024., 640.),
        ] {
            for _ in 0..3 {
                frame_size(&ctx, &mut editor, vec![], size);
            }
            let labels = frame_size(&ctx, &mut editor, vec![], size);
            let panel = |name| {
                egui::containers::panel::PanelState::load(&ctx, egui::Id::new(name))
                    .unwrap()
                    .outer_rect
            };
            let transport = panel("scene-playback");
            let bottom = if editor.run.timeline_open && editor.run.replay.bounds().is_some() {
                let recording = panel("recording");
                assert!((recording.bottom() - transport.top()).abs() < 1.);
                assert!(recording.contains(labels["Back one second"]));
                recording.top()
            } else {
                transport.top()
            };
            assert!(labels.contains_key("Views") && labels.contains_key("Layout"));
            assert!(crate::ui_qualification::structure_rect(&ctx).contains(labels["Room"]));
            assert!(!transport.contains(labels["Room"]));
            assert!((editor.canvas.left() - transport.left()).abs() < 1.);
            assert!(
                editor.canvas.right() <= transport.right() + 1. && editor.canvas.width() > 200.
            );
            assert!((editor.canvas.bottom() - bottom).abs() < 1.);
            for label in [
                "Resume",
                "Reset run",
                "Step",
                "Stop",
                "Run options",
                "Paused",
            ] {
                assert!(
                    transport.contains(labels[label]),
                    "{label} must fit at {size:?}"
                );
            }
            assert!(!labels.contains_key("Reset capture"));
            assert!(labels.contains_key("Paused"));
            assert!(!labels.contains_key("Play changes"));
            assert!(!labels.keys().any(|label| label.ends_with('×')));
            assert!(!labels.contains_key("Fast"));
            for old in ["0.25×", "0.5×", "2×", "4×", "8×"] {
                assert!(!labels.contains_key(old));
            }
        }
        let tick = editor.run.state.observation.as_ref().unwrap().tick;
        click(&ctx, &mut editor, "Run options");
        click(&ctx, &mut editor, "Fast");
        assert_eq!(editor.run.state.pacing, crate::run::Pacing::Fast);
        assert_eq!(editor.run.state.observation.as_ref().unwrap().tick, tick);
        click(&ctx, &mut editor, "Step");
        assert_eq!(
            editor.run.state.observation.as_ref().unwrap().tick,
            tick + 1
        );
        click(&ctx, &mut editor, "Run options");
        click(&ctx, &mut editor, "Realtime");
        click(&ctx, &mut editor, "Resume");
        assert_eq!(editor.run.state.mode, Mode::Running);
        click(&ctx, &mut editor, "Pause");
        assert_eq!(editor.run.state.mode, Mode::Paused);
        click(&ctx, &mut editor, "Reset run");
        assert_eq!(editor.run.state.observation.as_ref().unwrap().tick, 0);
        let document = editor.document().unwrap();
        let crate::source::Definition::Scene(scene) = document.definition() else {
            panic!("expected a Scene");
        };
        let mut environment = scene.environment.clone();
        environment.ground = !environment.ground;
        editor
            .apply(&[crate::source::Edit::SetEnvironment(environment)])
            .unwrap();
        assert!(super::super::source_changed(&editor));
        assert!(frame(&ctx, &mut editor, vec![]).contains_key("Play changes"));
        click(&ctx, &mut editor, "Stop");
        sync_editor(&mut editor);
        assert_eq!(editor.run.state.mode, Mode::Stopped);
        frame(&ctx, &mut editor, vec![]);
    }

    #[test]
    fn transport_stays_with_the_model_below_the_anchored_inspector() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("scene.xml");
        std::fs::write(&path, r#"<scene schema="1" uid="uid://mmjljon26etxb7l5y4yhc2n7um" name="Viewport transport"><environment gravity="0 0 -9.81"/></scene>"#).unwrap();
        let mut editor = Editor::testing(crate::documents::DocumentSession::open(&path).unwrap());
        crate::scene_ui::open_environment(&mut editor);
        let ctx = context();
        let size = egui::vec2(1440., 900.);
        for _ in 0..3 {
            frame_size(&ctx, &mut editor, vec![], size);
        }
        let transport =
            egui::containers::panel::PanelState::load(&ctx, egui::Id::new("scene-playback"))
                .unwrap()
                .outer_rect;
        let inspector =
            crate::ui::panels::object_rect(&ctx).expect("anchored Environment inspector");
        assert!(editor.canvas.contains_rect(inspector));
        assert!(inspector.bottom() <= transport.top());
        assert!((transport.right() - editor.canvas.right()).abs() < 1.);
        assert!(transport.right() > size.x - 2.);
    }
}
