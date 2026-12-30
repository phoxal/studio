//! Revision-checked actions over the open document's simulation.
use super::{Session, hex};
use crate::app::Editor;
use crate::powered::live;
use crate::run::{Mode, PlaybackAction};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::time::Instant;
use tokio::sync::oneshot::Sender;
use uuid::Uuid;

const MAX_ERROR_BYTES: usize = 4096;

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Action {
    Start,
    StartManual,
    Select(String),
    Pause,
    Resume,
    Step,
    Reset,
    Stop,
}

#[derive(Deserialize, Serialize)]
pub(super) struct Request {
    pub entry: PathBuf,
    pub control: Option<Control>,
}

#[derive(Deserialize, Serialize)]
pub(super) struct Control {
    pub action: Action,
    pub expected_state: String,
}

#[derive(Deserialize, Serialize)]
pub(super) struct PublicPort {
    pub entry: PathBuf,
    pub expected_state: String,
    pub call: live::Call,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Hold {
    pub entry: PathBuf,
    pub expected_state: String,
    pub devices: Vec<crate::run::input::Device>,
    pub duration_ms: u64,
}

#[derive(Clone, PartialEq, Eq, Deserialize, Serialize)]
struct Capture {
    run: String,
    generation: u64,
    configuration: String,
}

#[derive(Deserialize, Serialize)]
pub(super) struct Snapshot {
    session: Uuid,
    entry: PathBuf,
    state_revision: String,
    status: super::RunStatus,
    untitled: bool,
    purpose: crate::run::Purpose,
    manual_participants: std::collections::BTreeMap<String, String>,
    selected_participant: Option<String>,
    editing_start: bool,
    replay: bool,
    manual_input: Option<String>,
    resetting: bool,
    capture: Option<Capture>,
    tick: Option<u64>,
    time_ns: Option<u64>,
    pending: Option<Action>,
    error: Option<String>,
}

#[derive(Deserialize, Serialize)]
pub(super) struct Outcome {
    accepted: Option<Action>,
    #[serde(flatten)]
    state: Snapshot,
}

struct Pending {
    action: Action,
    entry: PathBuf,
    before: Snapshot,
}

impl Pending {
    fn waiting(&self, entry: &Path, state: &Snapshot) -> bool {
        use super::RunStatus::{Paused, Preparing, Running, Stopped};
        if self.entry != entry || (state.error.is_some() && self.before.error != state.error) {
            return false;
        }
        match self.action {
            Action::Start | Action::StartManual => state.status == Preparing,
            Action::Select(_) => false,
            Action::Pause => state.status == Running && self.before.capture == state.capture,
            Action::Resume => state.status == Paused && self.before.capture == state.capture,
            Action::Step => {
                state.status == Paused
                    && self.before.capture == state.capture
                    && self.before.tick == state.tick
            }
            Action::Reset => state.status != Stopped && self.before.capture == state.capture,
            Action::Stop => state.status != Stopped,
        }
    }
}

#[derive(Default)]
pub(super) struct State {
    pending: Option<Pending>,
}

impl State {
    fn require_running(
        &self,
        editor: &Editor,
        session: Option<Session>,
        entry: &Path,
        expected_state: &str,
    ) -> Result<phoxal::model::identity::ExecutionIdentity, String> {
        let session = session
            .filter(|session| session.entry.as_path() == entry)
            .ok_or("The Studio session changed its open document. Select it again.")?;
        require_owner(editor, session.entry.as_path(), false)?;
        editor.require_no_design_draft()?;
        if crate::scenario_ui::visual_active(editor) {
            return Err("Return to the authored setup to control simulation.".into());
        }
        let state = self.snapshot(editor, &session);
        if expected_state != state.state_revision {
            return Err("The Run state changed. Run studio run inspect again.".into());
        }
        if state.status != super::RunStatus::Running
            || state.resetting
            || state.replay
            || state.editing_start
            || state.pending.is_some()
        {
            return Err(
                "Return to a running simulation in Studio and inspect the run again.".into(),
            );
        }
        editor
            .run
            .state
            .observation
            .as_ref()
            .map(|observation| observation.identity.clone())
            .ok_or_else(|| "The Run has not published its capture yet.".into())
    }

    pub(super) fn hold(
        &self,
        editor: &mut Editor,
        session: Option<Session>,
        request: Hold,
        expires: Instant,
        reply: Sender<Result<crate::run::input::Receipt, String>>,
    ) {
        if reply.is_closed() || Instant::now() >= expires {
            return;
        }
        if let Err(error) =
            self.require_running(editor, session, &request.entry, &request.expected_state)
        {
            let _ = reply.send(Err(error));
            return;
        }
        editor
            .run
            .attach_input(request.devices, request.duration_ms, expires, reply);
    }

    pub(super) fn queue_public_port(
        &self,
        editor: &Editor,
        session: Option<Session>,
        request: PublicPort,
        expires: Instant,
        reply: Sender<Result<live::Receipt, String>>,
    ) {
        if reply.is_closed() || Instant::now() >= expires {
            return;
        }
        let identity =
            self.require_running(editor, session, &request.entry, &request.expected_state);

        match identity {
            Ok(identity) => editor.run.queue_public_port(
                identity,
                live::Source::Attached,
                request.call,
                expires,
                reply,
            ),
            Err(error) => {
                let _ = reply.send(Err(error));
            }
        }
    }

    pub(super) fn apply(
        &mut self,
        editor: &mut Editor,
        session: Option<Session>,
        request: Request,
        live: impl Fn() -> bool,
    ) -> Result<Outcome, String> {
        let session = session
            .filter(|session| session.entry.as_path() == request.entry)
            .ok_or("The Studio session changed its open document. Select it again.")?;
        let allow_design = request
            .control
            .as_ref()
            .is_none_or(|control| matches!(control.action, Action::Start | Action::StartManual));
        require_owner(editor, session.entry.as_path(), allow_design)?;
        let mut state = self.snapshot(editor, &session);
        if self
            .pending
            .as_ref()
            .is_some_and(|p| !p.waiting(session.entry.as_path(), &state))
        {
            self.pending = None;
            state = self.snapshot(editor, &session);
        }
        let Some(control) = request.control else {
            return Ok(Outcome {
                accepted: None,
                state,
            });
        };
        if control.action != Action::Stop {
            editor.require_no_design_draft()?;
        }
        if crate::scenario_ui::visual_active(editor) {
            return Err("Return to the authored setup in Studio to control simulation.".into());
        }
        if control.expected_state != state.state_revision {
            return Err("The Run state changed. Run studio run inspect again.".into());
        }
        if let Some(pending) = &state.pending
            && (control.action != Action::Stop || *pending == Action::Stop)
        {
            return Err("A Run action is still pending. Run studio run inspect again.".into());
        }
        if !live() {
            return Err("The Run client left before the action was accepted.".into());
        }
        apply_action(editor, control.action.clone(), live)?;
        let session = Session::for_run(session.id, editor)
            .ok_or("This room is no longer active. Run studio run inspect again.")?;
        // Selection changes the visible target synchronously, without a worker command.
        self.pending = (!matches!(control.action, Action::Select(_))).then(|| Pending {
            action: control.action.clone(),
            entry: session.entry.clone(),
            before: state,
        });
        Ok(Outcome {
            accepted: Some(control.action),
            state: self.snapshot(editor, &session),
        })
    }

    fn snapshot(&self, editor: &Editor, session: &Session) -> Snapshot {
        let run = &editor.run;
        let observation = run.state.observation.as_deref().filter(|_| {
            run.state
                .prepared
                .as_ref()
                .is_some_and(|prepared| prepared.root.entry == session.entry.as_path())
        });
        let capture = observation.map(|observation| Capture {
            run: observation.identity.run.to_string(),
            generation: observation.identity.generation.get(),
            configuration: hex(observation.identity.configuration.as_bytes()),
        });
        let (tick, time_ns) = observation
            .map(|value| (Some(value.tick), Some(value.time_ns)))
            .unwrap_or_default();
        let status = super::RunStatus::from_readout(run.preparing, &run.state);
        let pending = self.pending.as_ref().map(|pending| pending.action.clone());
        let error = run
            .error
            .as_deref()
            .or(run.state.error.as_deref())
            .map(|error| {
                if error.len() > MAX_ERROR_BYTES {
                    let end = error.floor_char_boundary(MAX_ERROR_BYTES);
                    format!(
                        "{}\nSee the Studio Console for the full diagnostic.",
                        &error[..end]
                    )
                } else {
                    error.to_owned()
                }
            });
        // Running samples advance without invalidating Pause and Stop.
        let stable_tick = tick.filter(|_| status == super::RunStatus::Paused);
        let purpose = if run.preparing || status == super::RunStatus::Stopped {
            run.purpose
        } else {
            run.state
                .prepared
                .as_ref()
                .map_or(run.purpose, |c| c.purpose)
        };
        let manual_participants = run
            .state
            .prepared
            .as_ref()
            .filter(|capture| {
                capture.purpose == crate::run::Purpose::Manual
                    && matches!(status, super::RunStatus::Running | super::RunStatus::Paused)
            })
            .map(|capture| {
                capture
                    .subjects
                    .iter()
                    .map(|id| {
                        (
                            id.to_string(),
                            capture
                                .graph
                                .scope_name(std::slice::from_ref(id))
                                .to_owned(),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        let selected_participant = run
            .subject
            .as_ref()
            .filter(|_| purpose == crate::run::Purpose::Manual)
            .map(ToString::to_string);
        let editing_start = run.editing_start;
        let replay = run.replay.active();
        let manual_input = run.input.as_ref().map(|_| {
            if run.attached() {
                "attached"
            } else {
                "desktop"
            }
            .to_owned()
        });
        // Editor::revision includes viewport redraws and every new physics sample.
        // Bind requests to the applied files, including edits inside an owned robot.
        // The capture configuration separately identifies the exact simulated inputs.
        let source_revision = editor
            .authoring_digest_with_assets([])
            .ok()
            .map(|digest| hex(digest.as_bytes()));
        let state_input = serde_json::to_vec(&(
            (&selected_participant, editing_start, replay, &manual_input),
            purpose,
            session.id,
            session.entry.as_path().as_os_str().as_encoded_bytes(),
            &session.document_revision,
            source_revision,
            run.control_revision,
            status,
            run.state.resetting,
            &capture,
            stable_tick,
            &pending,
        ))
        .expect("Run state identifiers serialize");
        Snapshot {
            session: session.id,
            entry: session.entry.clone(),
            state_revision: hex(&Sha256::digest(state_input)),
            status,
            untitled: session.untitled,
            purpose,
            manual_participants,
            selected_participant,
            editing_start,
            replay,
            manual_input,
            resetting: run.state.resetting,
            capture,
            tick,
            time_ns,
            pending,
            error,
        }
    }
}

fn require_owner(editor: &Editor, entry: &Path, allow_design: bool) -> Result<(), String> {
    let design = allow_design
        && editor
            .document()
            .is_some_and(|document| document.kind().is_assembly());
    if editor.active.as_deref() != Some(entry) || (!design && !crate::run_ui::scene_visible(editor))
    {
        return Err("Open the simulation setup in this Studio session.".into());
    }
    let run = &editor.run;
    if (run.preparing && run.preparation_source.as_deref() != Some(entry))
        || (run.state.mode != Mode::Stopped
            && run
                .state
                .prepared
                .as_ref()
                .is_some_and(|prepared| prepared.root.entry != entry))
    {
        return Err("The active Run belongs to a different document.".into());
    }
    Ok(())
}

fn apply_action(
    editor: &mut Editor,
    action: Action,
    live: impl Fn() -> bool,
) -> Result<(), String> {
    let editing = action == Action::Resume && editor.edit_in_progress();
    let run = &mut editor.run;
    let mode = run.state.mode;
    if action == Action::Stop && (mode != Mode::Stopped || run.preparing) {
        return run.stop();
    }
    if run.editing_start && action != Action::Pause {
        return Err("Finish editing the start in Studio before controlling this run.".into());
    }
    if run.preparing || run.state.resetting {
        return Err("The Run is still preparing. Inspect it before retrying.".into());
    }
    match action {
        Action::Start | Action::StartManual if mode == Mode::Stopped => {
            let purpose = if action == Action::StartManual {
                crate::run::Purpose::Manual
            } else {
                crate::run::Purpose::Programs
            };
            crate::run_ui::start_from_cli(editor, purpose, live)
        }
        Action::Select(id) => {
            if run.input.is_some() {
                return Err(
                    "Manual control is in use. Wait for release before selecting a robot.".into(),
                );
            }
            let id =
                phoxal::model::identity::InstanceId::new(id).map_err(|error| error.to_string())?;
            run.select_subject(id)
        }
        Action::Pause if mode == Mode::Running => run.action(PlaybackAction::Pause),
        Action::Resume if mode == Mode::Paused && !editing => run.action(PlaybackAction::Resume),
        Action::Step if mode == Mode::Paused => run.action(PlaybackAction::Step),
        Action::Reset if mode != Mode::Stopped => run.action(PlaybackAction::Reset),
        Action::Start | Action::StartManual => {
            Err("Stop the current Run before starting a new Run.".into())
        }
        Action::Pause => Err("Pause requires a running simulation.".into()),
        Action::Resume => Err("Resume requires a paused simulation and no unfinished edit.".into()),
        Action::Step => Err("Step requires a paused simulation.".into()),
        Action::Reset | Action::Stop => Err("There is no active Run.".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::documents::DocumentSession;
    use std::fs;
    use std::time::{Duration, Instant};

    #[test]
    fn attached_selection_distinguishes_identical_robots_and_cannot_take_over() {
        use crate::run::{
            Prepared, Purpose, input::Device, live_inspector::Direct, qualification_support,
        };
        use bevy_egui::egui;
        let (_dir, path) = crate::run::testing::two_rovers();
        let entry = path.canonicalize().unwrap();
        let capture = Prepared::capture_saved(
            crate::resolution::resolve(&entry).unwrap(),
            Purpose::Manual,
            &std::sync::atomic::AtomicBool::new(false),
            |_| {},
        )
        .unwrap();
        let mut editor = qualification_support::editor(capture);
        let mut state = State::default();
        let id = Uuid::new_v4();
        let session = |editor: &Editor| Session::for_run(id, editor).unwrap();
        let select = |state: &mut State, editor: &mut Editor, previous: &Snapshot, target: &str| {
            let current = session(editor);
            state.apply(
                editor,
                Some(current),
                Request {
                    entry: entry.clone(),
                    control: Some(Control {
                        action: Action::Select(target.to_owned()),
                        expected_state: previous.state_revision.clone(),
                    }),
                },
                || true,
            )
        };
        let before = state.snapshot(&editor, &session(&editor));
        assert_eq!(before.selected_participant, None);
        assert_eq!(before.manual_participants.len(), 2);
        for id in ["rover", "second"] {
            assert_eq!(before.manual_participants[id], format!("Rover · {id}"));
        }
        assert!(select(&mut state, &mut editor, &before, "crate").is_err());
        let next = select(&mut state, &mut editor, &before, "second")
            .unwrap()
            .state;
        assert_eq!(next.pending, None);
        assert_eq!(next.selected_participant.as_deref(), Some("second"));
        assert_ne!(before.state_revision, next.state_revision);
        assert!(select(&mut state, &mut editor, &before, "rover").is_err());
        assert_eq!(editor.run.subject.as_ref().unwrap().as_str(), "second");
        editor.run.action(PlaybackAction::Resume).unwrap();
        qualification_support::sync_editor(&mut editor);
        let running = state.snapshot(&editor, &session(&editor));
        let hold = |state: &State, editor: &mut Editor, robot: &str| {
            let (send, receive) = tokio::sync::oneshot::channel();
            let current = session(editor);
            state.hold(
                editor,
                Some(current),
                Hold {
                    entry: entry.clone(),
                    expected_state: running.state_revision.clone(),
                    duration_ms: 5000,
                    devices: vec![Device {
                        target: format!("{robot}/left/axle"),
                        command: Direct::Velocity(1.),
                    }],
                },
                Instant::now() + Duration::from_secs(8),
                send,
            );
            receive
        };
        assert!(
            hold(&state, &mut editor, "rover")
                .try_recv()
                .unwrap()
                .is_err()
        );
        let mut active = hold(&state, &mut editor, "second");
        assert!(editor.run.attached());
        let held = state.snapshot(&editor, &session(&editor));
        assert!(select(&mut state, &mut editor, &held, "rover").is_err());
        assert!(editor.run.attached());
        let ctx = crate::ui_qualification::context();
        crate::ui_qualification::frame(&ctx, &mut editor, vec![]);
        assert!(editor.run.attached());
        crate::ui_qualification::frame(
            &ctx,
            &mut editor,
            vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                modifiers: egui::Modifiers::NONE,
                pressed: true,
                repeat: false,
            }],
        );
        assert!(
            !editor.run.attached(),
            "Escape must release the attached controller immediately"
        );
        assert!(active.try_recv().unwrap().is_err());
        let released = state.snapshot(&editor, &session(&editor));
        let switched = select(&mut state, &mut editor, &released, "rover")
            .unwrap()
            .state;
        assert_eq!(switched.selected_participant.as_deref(), Some("rover"));
        assert!(editor.run.input.is_none());
    }

    #[test]
    fn attached_manual_input_requires_fresh_state_and_releases_on_disconnect_pause_or_reset() {
        use crate::run::input::{Device, Receipt};
        use crate::run::live_inspector::Direct;
        use crate::ui_qualification as ui;
        use tokio::sync::oneshot;
        let temp = tempfile::tempdir().unwrap();
        let entry = crate::setup::starter::instantiate(temp.path())
            .unwrap()
            .canonicalize()
            .unwrap();
        let mut editor = Editor::testing(DocumentSession::open(&entry).unwrap());
        let id = Uuid::new_v4();
        let mut state = State::default();
        let session = |editor: &Editor| Session::for_run(id, editor).unwrap();
        let snapshot = |editor: &Editor, state: &State| state.snapshot(editor, &session(editor));
        let initial = snapshot(&editor, &state);
        let current = session(&editor);
        state
            .apply(
                &mut editor,
                Some(current),
                Request {
                    entry: entry.clone(),
                    control: Some(Control {
                        action: Action::StartManual,
                        expected_state: initial.state_revision.clone(),
                    }),
                },
                || true,
            )
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(12);
        let wait = |editor: &mut Editor, ready: &dyn Fn(&Editor) -> bool| {
            loop {
                editor.poll();
                assert!(
                    Instant::now() < deadline
                        && editor.error.is_none()
                        && editor.run.error.is_none()
                        && editor.run.state.error.is_none(),
                    "{:?} {:?} {:?} {:?}",
                    editor.run.state.mode,
                    editor.error,
                    editor.run.error,
                    editor.run.state.error
                );
                if ready(editor) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(6));
            }
        };
        wait(&mut editor, &|e| {
            e.run.state.mode == Mode::Running
                && e.run
                    .state
                    .observation
                    .as_ref()
                    .is_some_and(|o| o.time_ns > 100_000_000)
        });
        let current = session(&editor);
        let observed = state
            .apply(
                &mut editor,
                Some(current),
                Request {
                    entry: entry.clone(),
                    control: None,
                },
                || true,
            )
            .unwrap()
            .state;
        assert_eq!(observed.purpose, crate::run::Purpose::Manual);
        assert_eq!(observed.selected_participant.as_deref(), Some("rover"));
        let previous_tick = observed.tick;
        let render = editor.revision;
        wait(&mut editor, &|e| {
            e.revision != render
                && e.run
                    .state
                    .observation
                    .as_ref()
                    .is_some_and(|o| Some(o.tick) > previous_tick)
        });
        assert_eq!(
            observed.state_revision,
            snapshot(&editor, &state).state_revision
        );
        let hold = |editor: &mut Editor,
                    state: &mut State,
                    expected_state: String,
                    right: f64,
                    ms: u64|
         -> oneshot::Receiver<Result<Receipt, String>> {
            let (send, reply) = oneshot::channel();
            let current = session(editor);
            state.hold(
                editor,
                Some(current),
                Hold {
                    expected_state,
                    entry: entry.clone(),
                    duration_ms: ms,
                    devices: vec![
                        Device {
                            target: "rover/left/axle".into(),
                            command: Direct::Velocity(2.),
                        },
                        Device {
                            target: "rover/right/axle".into(),
                            command: Direct::Velocity(right),
                        },
                    ],
                },
                Instant::now() + Duration::from_secs(8),
                send,
            );
            reply
        };
        let request = |editor: &mut Editor, state: &mut State, ms: u64| {
            let revision = snapshot(editor, state).state_revision;
            hold(editor, state, revision, -2., ms)
        };
        let cleared = |e: &Editor| {
            e.run
                .state
                .observation
                .as_ref()
                .is_some_and(|o| o.actuation.values().all(|v| v.target.is_none()))
        };
        assert!(
            hold(&mut editor, &mut state, initial.state_revision, -2., 500)
                .try_recv()
                .unwrap()
                .is_err()
        );
        assert!(
            hold(&mut editor, &mut state, observed.state_revision, 1000., 500)
                .try_recv()
                .unwrap()
                .is_err()
        );
        assert!(!editor.run.attached() && cleared(&editor));
        // A client can be delayed across a complete desktop interaction. The room
        // is running again but the previous permission to start a hold is stale.
        let ctx = ui::context();
        let before_pause = snapshot(&editor, &state).state_revision;
        ui::click(&ctx, &mut editor, "Pause");
        wait(&mut editor, &|e| e.run.state.mode == Mode::Paused);
        ui::click(&ctx, &mut editor, "Resume");
        wait(&mut editor, &|e| e.run.state.mode == Mode::Running);
        assert!(
            hold(&mut editor, &mut state, before_pause, -2., 500)
                .try_recv()
                .is_ok_and(|response| response.is_err()),
            "stale hold accepted after Pause and Resume"
        );
        assert!(!editor.run.attached() && cleared(&editor));
        let reply = request(&mut editor, &mut state, 3000);
        wait(&mut editor, &|e| {
            e.run
                .state
                .observation
                .as_ref()
                .is_some_and(|o| o.actuation.values().filter(|v| v.target.is_some()).count() == 2)
        });
        let capture =
            super::super::run_observation::Published::read(&editor, Some(session(&editor)), &entry)
                .unwrap();
        let observe = |targets: &[&str]| {
            capture
                .answer(super::super::run_observation::Query::Observe {
                    targets: targets.iter().map(|s| s.to_string()).collect(),
                })
                .map(|(report, _)| report.data)
        };
        let left = "rover/left/axle";
        let right = "rover/right/axle";
        let body = "rover/frame/chassis";
        let data = observe(&[left, right, body]).unwrap();
        assert_eq!(
            data["tick"],
            serde_json::json!(editor.run.state.observation.as_ref().unwrap().tick)
        );
        let parts = data["observation"].as_array().unwrap();
        assert_eq!(parts.len(), 3);
        for (i, target) in [left, right, body].iter().enumerate() {
            assert_eq!(parts[i]["target"], *target);
            assert_eq!(parts[i]["signals_time_ns"], parts[0]["signals_time_ns"]);
            assert_eq!(parts[i], observe(&[target]).unwrap()["observation"]);
        }
        assert_eq!(parts[0]["actuation"]["target"]["value"], 2.);
        assert_eq!(parts[1]["actuation"]["target"]["value"], -2.);
        assert!(parts[2]["pose"]["position_m"].is_array());
        assert!(observe(&[]).is_err());
        assert!(observe(&[left, left]).is_err());
        assert!(observe(&[body, "rover/absent"]).is_err());
        assert!(observe(&[left; 33]).is_err());
        let labels = ui::frame(&ctx, &mut editor, vec![]);
        assert!(labels.contains_key("Release control"));
        assert_eq!(
            snapshot(&editor, &state).manual_input.as_deref(),
            Some("attached")
        );
        assert!(
            request(&mut editor, &mut state, 400)
                .try_recv()
                .unwrap()
                .is_err()
        );
        drop(reply);
        wait(&mut editor, &cleared);
        assert!(!editor.run.attached());
        let mut delivered = request(&mut editor, &mut state, 200);
        wait(&mut editor, &|e| !e.run.attached());
        assert!(delivered.try_recv().unwrap().is_ok());
        wait(&mut editor, &cleared);
        let mut paused = request(&mut editor, &mut state, 3000);
        wait(&mut editor, &|e| !cleared(e));
        editor.run.action(PlaybackAction::Pause).unwrap();
        wait(&mut editor, &|e| e.run.state.mode == Mode::Paused);
        assert!(paused.try_recv().unwrap().is_err());
        assert!(
            request(&mut editor, &mut state, 300)
                .try_recv()
                .unwrap()
                .is_err()
        );
        assert!(snapshot(&editor, &state).manual_input.is_none());
        let tick = snapshot(&editor, &state).tick;
        editor.run.action(PlaybackAction::Step).unwrap();
        wait(&mut editor, &|e| snapshot(e, &state).tick > tick);
        assert!(cleared(&editor));
        editor.run.action(PlaybackAction::Resume).unwrap();
        wait(&mut editor, &|e| e.run.state.mode == Mode::Running);
        wait(&mut editor, &cleared);
        let old = snapshot(&editor, &state);
        let mut reset = request(&mut editor, &mut state, 3000);
        editor.run.action(PlaybackAction::Reset).unwrap();
        assert!(reset.try_recv().unwrap().is_err());
        let before = old.capture.unwrap().generation;
        while editor
            .run
            .state
            .observation
            .as_ref()
            .unwrap()
            .identity
            .generation
            .get()
            == before
        {
            assert!(Instant::now() < deadline);
            editor.poll();
            std::thread::sleep(Duration::from_millis(4));
        }
        assert!(
            hold(&mut editor, &mut state, old.state_revision, -2., 500)
                .try_recv()
                .unwrap()
                .is_err()
        );
        assert!(cleared(&editor));
    }

    #[test]
    fn saved_design_opens_an_independent_setup_with_live_controls_and_observations() {
        use super::super::RunStatus::{Paused, Running, Stopped};
        use crate::app::Intent;
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("component.xml");
        let source = r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae" name="Bench">
  <solid id="body" geometry="box" size="0.1 0.1 0.1" position="0 0 0.05"/>
  <primary body="body"/>
</component>"#;
        fs::write(&path, source).unwrap();
        let path = path.canonicalize().unwrap();
        let mut editor = Editor::testing(DocumentSession::open(&path).unwrap());
        let mut state = State::default();
        let id = Uuid::new_v4();
        let request = |editor: &mut Editor, state: &mut State, control, live: &dyn Fn() -> bool| {
            let session = Session::for_run(id, editor).unwrap();
            let entry = session.entry.clone();
            state.apply(editor, Some(session), Request { entry, control }, live)
        };
        let start = |revision: String| {
            Some(Control {
                action: Action::Start,
                expected_state: revision,
            })
        };
        let saved = request(&mut editor, &mut state, None, &|| true)
            .unwrap()
            .state;
        assert_eq!(saved.entry, path);
        assert!(!saved.untitled);
        assert_eq!(saved.status, Stopped);

        let calls = std::cell::Cell::new(0);
        let cancelled = request(
            &mut editor,
            &mut state,
            start(saved.state_revision.clone()),
            &|| {
                calls.set(calls.get() + 1);
                calls.get() < 3
            },
        );
        assert!(cancelled.is_err());
        assert_eq!(editor.document_tabs().len(), 1);
        assert_eq!(editor.active.as_ref(), Some(&path));
        assert_eq!(fs::read_to_string(&path).unwrap(), source);

        let revision = request(&mut editor, &mut state, None, &|| true)
            .unwrap()
            .state
            .state_revision;
        let accepted = request(&mut editor, &mut state, start(revision), &|| true).unwrap();
        assert_eq!(accepted.accepted, Some(Action::Start));
        assert_eq!(accepted.state.entry, *editor.active.as_ref().unwrap());
        assert!(accepted.state.untitled);
        assert!(Session::from_editor(id, &editor).is_none());
        let live = Session::for_run(id, &editor).unwrap();
        assert_ne!(live.entry.as_path(), path);
        assert_eq!(live.project, live.entry.parent().unwrap());
        let wait = |editor: &mut Editor, state: &mut State, status| {
            let deadline = Instant::now() + Duration::from_secs(8);
            loop {
                editor.run.poll();
                let snapshot = request(editor, state, None, &|| true).unwrap().state;
                assert!(snapshot.error.is_none(), "{:?}", snapshot.error);
                if snapshot.status == status && snapshot.pending.is_none() {
                    return snapshot;
                }
                assert!(Instant::now() < deadline, "waiting for {status:?}");
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        let running = wait(&mut editor, &mut state, Running);
        request(
            &mut editor,
            &mut state,
            Some(Control {
                action: Action::Pause,
                expected_state: running.state_revision,
            }),
            &|| true,
        )
        .unwrap();
        let paused = wait(&mut editor, &mut state, Paused);
        let world = live.entry.as_path().to_path_buf();
        let observed = super::super::run_observation::Published::read(&editor, Some(live), &world)
            .unwrap()
            .answer(super::super::run_observation::Query::Observe {
                targets: vec!["subject/body".into()],
            })
            .unwrap()
            .0;
        assert_eq!(observed.data["entry"], serde_json::json!(world));
        assert_eq!(observed.data["tick"], serde_json::json!(paused.tick));
        request(
            &mut editor,
            &mut state,
            Some(Control {
                action: Action::Stop,
                expected_state: paused.state_revision,
            }),
            &|| true,
        )
        .unwrap();
        wait(&mut editor, &mut state, Stopped);
        editor.execute(Intent::Close).unwrap();
        assert_eq!(editor.active.as_ref(), Some(&path));
        assert_eq!(fs::read_to_string(&path).unwrap(), source);
    }

    #[test]
    fn controls_one_live_run_with_stale_and_cancelled_request_rejection() {
        let directory = tempfile::tempdir().unwrap();
        let source = crate::test_data::path("examples/getting-started/scenario-basics");
        fs::create_dir_all(directory.path().join("components/cube")).unwrap();
        for file in ["scene.xml", "system.xml", "components/cube/component.xml"] {
            fs::copy(source.join(file), directory.path().join(file)).unwrap();
        }
        let mut editor =
            Editor::testing(DocumentSession::open(directory.path().join("scene.xml")).unwrap());
        let mut state = State::default();
        let id = Uuid::new_v4();
        let request = |editor: &mut Editor, state: &mut State, control, live| {
            let session = Session::from_editor(id, editor).unwrap();
            let entry = session.entry.clone();
            state.apply(editor, Some(session), Request { entry, control }, || live)
        };
        let inspect = |editor: &mut Editor, state: &mut State| {
            request(editor, state, None, true).unwrap().state
        };
        let apply = |editor: &mut Editor, state: &mut State, action, before: &Snapshot, live| {
            let control = Control {
                action,
                expected_state: before.state_revision.clone(),
            };
            request(editor, state, Some(control), live)
        };
        let wait = |editor: &mut Editor, state: &mut State, status| {
            let deadline = Instant::now() + Duration::from_secs(8);
            loop {
                editor.run.poll();
                let snapshot = inspect(editor, state);
                assert!(snapshot.error.is_none(), "{:?}", snapshot.error);
                if snapshot.status == status && snapshot.pending.is_none() {
                    return snapshot;
                }
                assert!(Instant::now() < deadline, "waiting for {status:?}");
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        use super::super::RunStatus::{Paused, Running, Stopped};

        let stopped = inspect(&mut editor, &mut state);
        assert_eq!(stopped.status, Stopped);
        assert!(apply(&mut editor, &mut state, Action::Start, &stopped, false).is_err());
        assert_eq!(
            apply(&mut editor, &mut state, Action::Start, &stopped, true)
                .unwrap()
                .accepted,
            Some(Action::Start)
        );
        assert!(apply(&mut editor, &mut state, Action::Start, &stopped, true).is_err());
        let running = wait(&mut editor, &mut state, Running);
        assert!(apply(&mut editor, &mut state, Action::Step, &running, true).is_err());
        apply(&mut editor, &mut state, Action::Pause, &running, true).unwrap();

        let paused = wait(&mut editor, &mut state, Paused);
        apply(&mut editor, &mut state, Action::Step, &paused, true).unwrap();
        assert!(apply(&mut editor, &mut state, Action::Step, &paused, true).is_err());
        let stepped = wait(&mut editor, &mut state, Paused);
        assert_eq!(stepped.tick, paused.tick.map(|tick| tick + 1));
        apply(&mut editor, &mut state, Action::Reset, &stepped, true).unwrap();

        let reset = wait(&mut editor, &mut state, Paused);
        assert_eq!(reset.tick, Some(0));
        assert_eq!(
            reset.capture.as_ref().unwrap().generation,
            stepped.capture.as_ref().unwrap().generation + 1
        );
        apply(&mut editor, &mut state, Action::Resume, &reset, true).unwrap();
        let resumed = wait(&mut editor, &mut state, Running);
        apply(&mut editor, &mut state, Action::Stop, &resumed, true).unwrap();
        wait(&mut editor, &mut state, Stopped);
    }
}
