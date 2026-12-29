//! Scene-only playback presentation over the existing Controller and worker commands.
use super::*;
use crate::run::PlaybackAction;

const RESTART_HELP: &str =
    "Start a new run at time zero using the current source. A paused run stays paused.";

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
use widgets::button::transport as control;
pub(crate) fn panel(root: &mut egui::Ui, editor: &mut Editor) {
    if !scene_visible(editor) {
        return;
    }
    if editor.run.replay.active() {
        widgets::transport::panel(root, "scene-playback", |ui| {
            ui.set_min_height(32.);
            ui.colored_label(
                theme::WARNING.color(),
                if editor.run.replay.playing() && editor.run.state.mode == Mode::Running {
                    "Catching up · 2×"
                } else {
                    "Replay · Read only"
                },
            );
            let t = editor.run.replay.time().unwrap();
            if let Some((at, label)) = editor
                .run
                .replay
                .marks
                .iter()
                .rev()
                .find(|(at, _)| *at <= t)
            {
                ui.label(format!("{:.2} s   {label}", *at as f64 / 1e9));
            }
        });
        super::timeline::panel(root, editor);
        return;
    }
    widgets::transport::panel(root, "scene-playback", |ui| {
        let alongside_results = crate::scenario_ui::results_visible(editor);
        let editing = editor.edit_in_progress();
        let setup = if !editor.run.preparing && !editing {
            super::readiness::inspect(ui.ctx(), editor)
        } else {
            None
        };
        let stale = !editor.run.preparing
            && editor.run.state.mode != Mode::Stopped
            && source_changed(editor);
        if alongside_results {
            ui.strong("Free simulation")
                .on_hover_text("Play the current setup independently of the test result below.");
        }
        let blocked = setup.as_ref().is_some_and(super::readiness::Setup::blocked);
        let play_review = ui
            .horizontal(|ui| {
                let review = controls(
                    ui,
                    editor,
                    editor.run.state.mode == Mode::Stopped && blocked,
                );
                ui.separator();
                readout(ui, editor);
                review
            })
            .inner;
        if !scenario_playback(editor)
            && let Some(pace) = widgets::transport::pace(ui, editor.run.state.pacing, true)
            && let Err(error) = editor.run.pacing(pace)
        {
            editor.fail(error);
        }
        if scenario_playback(editor) && editor.displayed_capture().is_some() {
            let ready = matches!(editor.run.state.mode, Mode::Running | Mode::Paused)
                && !editor.run.preparing
                && !editor.run.state.resetting;
            let pose_count = super::retainable_poses(editor).count();
            if editor.editable()
                && widgets::button::icon_action(
                    ui,
                    Icon::Check,
                    "Use poses in Setup",
                    widgets::Action::Ordinary,
                    ready && !stale && pose_count > 0 && !editor.edit_in_progress(),
                )
                .on_hover_text(format!(
                    "Update {pose_count} starting placements and return to Setup."
                ))
                .on_disabled_hover_text(if stale {
                    "Restart with changes before keeping poses."
                } else if pose_count == 0 {
                    "This run has no free participant poses to retain."
                } else {
                    FINISH_EDIT
                })
                .clicked()
                && let Err(error) = super::keep_scenario_poses(editor)
            {
                editor.fail(error);
            }
        }

        let capture_restart = run_options(ui, editor, stale, blocked);
        crate::scenario_ui::setup_runner_action(ui, editor);
        let capture_status = capture_outdated(editor, stale);
        if editing && !editor.run.preparing {
            ui.add(egui::Label::new(egui::RichText::new("Finish the edit first.").weak()).extend())
                .on_hover_text(FINISH_EDIT);
        }
        let restart = if stale {
            let label = "Restart with changes";
            let message = (capture_status == Some(true)).then_some("Capture out of date");
            let mut size = widgets::button::action_size(ui, label);
            if let Some(message) = message {
                size.x += transport_text_width(ui, message) + ui.spacing().item_spacing.x;
            }
            if size.x > ui.available_size_before_wrap().x {
                ui.end_row();
            }
            ui.allocate_ui_with_layout(
                size,
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    if let Some(message) = message {
                        ui.colored_label(theme::WARNING.color(), message)
                            .on_hover_text(
                                "This simulation still uses the earlier captured source.",
                            );
                    }
                    let action = if blocked {
                        widgets::Action::Ordinary
                    } else {
                        widgets::Action::Primary
                    };
                    let response = widgets::action(ui, label, action, start_ready(editor))
                        .on_hover_text(if blocked {
                            "Review the setup issues that prevent restarting."
                        } else {
                            RESTART_HELP
                        })
                        .on_disabled_hover_text(FINISH_EDIT);
                    response.clicked().then_some(response.id)
                },
            )
            .inner
        } else {
            None
        }
        .or(capture_restart);
        if restart.is_some()
            && !blocked
            && let Err(error) = super::restart(editor)
        {
            editor.fail(error);
        }
        let stopped = editor.run.state.mode == Mode::Stopped;
        if let Some(setup) = setup.filter(|_| !editor.run.preparing && (stopped || blocked)) {
            let label = "Ready to play";
            let ready = (stopped
                && !alongside_results
                && transport_text_width(ui, label) <= ui.available_size_before_wrap().x)
                .then_some(label);
            setup.show(ui, editor, ready, play_review.or(restart));
        }
    });
    if editor.run.replay.bounds().is_some() && editor.displayed_capture().is_some() {
        super::timeline::panel(root, editor);
    }
}

fn scenario_playback(editor: &Editor) -> bool {
    editor
        .document()
        .is_some_and(|document| document.kind() == crate::source::Kind::Scenario)
}

fn transport_text_width(ui: &egui::Ui, label: &str) -> f32 {
    let font = egui::TextStyle::Body.resolve(ui.style());
    ui.fonts_mut(|fonts| {
        fonts
            .layout_no_wrap(label.into(), font, ui.visuals().text_color())
            .size()
            .x
    })
}

fn capture_outdated(editor: &Editor, stale: bool) -> Option<bool> {
    if editor.run.preparing || editor.run.state.mode == Mode::Stopped {
        return None;
    }
    let capture = editor.run.state.prepared.as_ref()?;
    let current = editor.resolved.as_ref()?;
    (current.entry == capture.root.entry && (stale || !editor.assets.is_loading())).then_some(stale)
}

fn controls(ui: &mut egui::Ui, editor: &mut Editor, setup_blocked: bool) -> Option<egui::Id> {
    let mode = editor.run.state.mode;
    let retained = editor.run.state.prepared.is_some() && mode != Mode::Stopped;
    let ready = start_ready(editor);
    let play = widgets::button::transport_response(
        ui,
        Icon::Play,
        if mode == Mode::Paused {
            "Resume"
        } else {
            "Play"
        },
        ready && matches!(mode, Mode::Stopped | Mode::Paused),
        mode == Mode::Running && !editor.run.state.resetting,
        if editor.edit_in_progress() {
            FINISH_EDIT
        } else if setup_blocked {
            "Review the setup issues that prevent playback."
        } else {
            "Play the Scene or resume the paused simulation."
        },
    );
    if play.clicked() && !setup_blocked {
        let result = if mode == Mode::Paused {
            editor.run.action(PlaybackAction::Resume)
        } else {
            start(editor, crate::powered::HostMode::LinuxVm)
        };
        if let Err(error) = result {
            editor.fail(error);
        }
    }
    if control(
        ui,
        Icon::Pause,
        "Pause",
        mode == Mode::Running && !editor.run.state.resetting,
        mode == Mode::Paused && !editor.run.state.resetting,
        "Pause the simulation.",
    ) && let Err(error) = editor.run.action(PlaybackAction::Pause)
    {
        editor.fail(error);
    }
    if control(
        ui,
        Icon::Step,
        "Step",
        mode == Mode::Paused && !editor.run.state.resetting,
        false,
        "Advance one simulation step while paused.",
    ) && let Err(error) = editor.run.action(PlaybackAction::Step)
    {
        editor.fail(error);
    }
    if widgets::action(
        ui,
        "Stop",
        widgets::Action::Ordinary,
        retained && !editor.run.preparing,
    )
    .on_hover_text("Stop the simulation and return to editing placement.")
    .on_disabled_hover_text("Start a simulation before stopping it.")
    .clicked()
        && let Err(error) = editor.run.stop()
    {
        editor.fail(error);
    }
    if scenario_playback(editor)
        && retained
        && control(
            ui,
            Icon::Reset,
            "Restart",
            ready && matches!(mode, Mode::Running | Mode::Paused),
            false,
            "Return to the captured starting setup.",
        )
        && let Err(error) = editor.run.action(PlaybackAction::Reset)
    {
        editor.fail(error);
    }
    (play.clicked() && setup_blocked).then_some(play.id)
}
fn run_options(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    stale: bool,
    blocked: bool,
) -> Option<egui::Id> {
    let retained = editor.run.state.prepared.is_some() && editor.run.state.mode != Mode::Stopped;
    let button = widgets::button::dropdown_action(
        ui,
        Icon::Settings,
        "Run options",
        widgets::Action::Ordinary,
        scenario_playback(editor) || retained || super::inspection::capture(editor).is_some(),
    )
    .on_disabled_hover_text("Start a simulation to make run data and playback actions available.");
    let mut restart = false;
    widgets::submenu::popup(&button, |ui| {
        super::inspection::capture_menu(ui, editor);
        if scenario_playback(editor) {
            widgets::submenu::section(ui, "Playback speed");
            for (pace, label) in [
                (crate::run::Pacing::Realtime, "Realtime"),
                (crate::run::Pacing::Fast, "Fast"),
            ] {
                if ui
                    .selectable_label(editor.run.state.pacing == pace, label)
                    .clicked()
                {
                    if let Err(error) = editor.run.pacing(pace) {
                        editor.fail(error);
                    }
                    ui.close();
                }
            }
        }
        if !scenario_playback(editor)
            && widgets::submenu::command(
                ui,
                Icon::Reset,
                "Reset capture",
                "",
                retained && !editor.run.preparing && !editor.run.state.resetting,
                "Return to time zero using the captured source and application.",
            )
            && let Err(error) = editor.run.action(PlaybackAction::Reset)
        {
            editor.fail(error);
        }
        restart = !stale
            && widgets::submenu::command(
                ui,
                Icon::Reset,
                "Restart from current source",
                "",
                start_ready(editor) && retained,
                if editor.edit_in_progress() {
                    FINISH_EDIT
                } else if blocked {
                    "Review the setup issues that prevent restarting."
                } else {
                    RESTART_HELP
                },
            );
    });
    restart.then_some(button.id)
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
        widgets::transport::Speed::Visible(ratio),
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
        click(&ctx, &mut editor, "Restart with changes");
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
            let bottom = if editor.run.replay.bounds().is_some() {
                let recording = panel("recording");
                assert!((recording.bottom() - transport.top()).abs() < 1.);
                assert!(recording.contains(labels["Back one second"]));
                recording.top()
            } else {
                transport.top()
            };
            assert!(labels.contains_key("Views") && labels.contains_key("Layout"));
            assert!(crate::ui_qualification::structure_rect(&ctx).contains(labels["Browser"]));
            assert!(!transport.contains(labels["Browser"]));
            assert!((editor.canvas.left() - transport.left()).abs() < 1.);
            assert!(
                editor.canvas.right() <= transport.right() + 1. && editor.canvas.width() > 200.
            );
            assert!((editor.canvas.bottom() - bottom).abs() < 1.);
            for label in [
                "Resume",
                "Pause",
                "Step",
                "Stop",
                "Run options",
                "Realtime",
                "Actual speed",
            ] {
                assert!(
                    transport.contains(labels[label]),
                    "{label} must fit at {size:?}"
                );
            }
            assert!(!labels.contains_key("Reset capture"));
            assert!(labels.contains_key("Paused"));
            assert!(!labels.contains_key("Capture out of date"));
            assert!(!labels.keys().any(|label| label.ends_with('×')));
            assert!(!labels.contains_key("Fast"));
            for old in ["0.25×", "0.5×", "2×", "4×", "8×"] {
                assert!(!labels.contains_key(old));
            }
        }
        let tick = editor.run.state.observation.as_ref().unwrap().tick;
        click(&ctx, &mut editor, "Realtime");
        click(&ctx, &mut editor, "Fast");
        assert_eq!(editor.run.state.pacing, crate::run::Pacing::Fast);
        assert_eq!(editor.run.state.observation.as_ref().unwrap().tick, tick);
        click(&ctx, &mut editor, "Step");
        assert_eq!(
            editor.run.state.observation.as_ref().unwrap().tick,
            tick + 1
        );
        click(&ctx, &mut editor, "Fast");
        click(&ctx, &mut editor, "Realtime");
        click(&ctx, &mut editor, "Resume");
        assert_eq!(editor.run.state.mode, Mode::Running);
        click(&ctx, &mut editor, "Pause");
        assert_eq!(editor.run.state.mode, Mode::Paused);
        click(&ctx, &mut editor, "Run options");
        click(&ctx, &mut editor, "Reset capture");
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
        assert!(frame(&ctx, &mut editor, vec![]).contains_key("Capture out of date"));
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
