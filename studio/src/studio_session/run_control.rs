//! Revision-checked actions over the open document's free simulation.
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Action {
    Start,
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
    before: Snapshot,
}

impl Pending {
    fn waiting(&self, state: &Snapshot) -> bool {
        use super::RunStatus::{Paused, Preparing, Running, Stopped};
        if self.before.entry != state.entry
            || (state.error.is_some() && self.before.error != state.error)
        {
            return false;
        }
        match self.action {
            Action::Start => state.status == Preparing,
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
    latest: Option<Uuid>,
    pending: Option<Pending>,
}

impl State {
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
        let identity = (|| {
            let session = session
                .filter(|session| session.entry == request.entry)
                .ok_or("The Studio session changed its open document. Select it again.")?;
            require_owner(editor, &session.entry)?;
            editor.require_no_design_draft()?;
            if crate::scenario_ui::visual_active(editor) {
                return Err("Return to the authored setup to control free simulation.".into());
            }
            let state = self.snapshot(editor, &session);
            if request.expected_state != state.state_revision {
                return Err("The Run state changed. Run studio run inspect again.".into());
            }
            if state.status != super::RunStatus::Running
                || state.resetting
                || state.pending.is_some()
            {
                return Err(
                    "Controller access requires a running, settled Scene. Inspect the Run again."
                        .into(),
                );
            }
            editor
                .run
                .state
                .observation
                .as_ref()
                .map(|observation| observation.identity.clone())
                .ok_or_else(|| "The Run has not published its capture yet.".into())
        })();
        match identity {
            Ok(identity) => editor
                .run
                .queue_public_port(identity, request.call, expires, reply),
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
            .filter(|session| session.entry == request.entry)
            .ok_or("The Studio session changed its open document. Select it again.")?;
        require_owner(editor, &session.entry)?;
        let mut state = self.snapshot(editor, &session);
        if self.pending.as_ref().is_some_and(|p| !p.waiting(&state)) {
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
            return Err(
                "Return to the authored setup in Studio to control free simulation.".into(),
            );
        }
        if control.expected_state != state.state_revision {
            return Err("The Run state changed. Run studio run inspect again.".into());
        }
        if let Some(pending) = state.pending
            && (control.action != Action::Stop || pending == Action::Stop)
        {
            return Err("A Run action is still pending. Run studio run inspect again.".into());
        }
        if !live() {
            return Err("The Run client left before the action was accepted.".into());
        }
        apply_action(editor, control.action, live)?;
        self.latest = Some(Uuid::new_v4());
        self.pending = Some(Pending {
            action: control.action,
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
                .is_some_and(|prepared| prepared.root.entry == session.entry)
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
        let pending = self.pending.as_ref().map(|pending| pending.action);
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
        let state_input = serde_json::to_vec(&(
            session.id,
            session.entry.as_os_str().as_encoded_bytes(),
            &session.document_revision,
            &self.latest,
            status,
            run.state.resetting,
            &capture,
            stable_tick,
            pending,
        ))
        .expect("Run state identifiers serialize");
        Snapshot {
            session: session.id,
            entry: session.entry.clone(),
            state_revision: hex(&Sha256::digest(state_input)),
            status,
            resetting: run.state.resetting,
            capture,
            tick,
            time_ns,
            pending,
            error,
        }
    }
}

fn require_owner(editor: &Editor, entry: &Path) -> Result<(), String> {
    if !crate::run_ui::scene_visible(editor) || editor.active.as_deref() != Some(entry) {
        return Err("Open a Scene or Scenario setup in this Studio session.".into());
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
    if run.preparing || run.state.resetting {
        return Err("The Run is still preparing. Inspect it before retrying.".into());
    }
    match action {
        Action::Start if mode == Mode::Stopped => crate::run_ui::start_from_cli(editor, live),
        Action::Pause if mode == Mode::Running => run.action(PlaybackAction::Pause),
        Action::Resume if mode == Mode::Paused && !editing => run.action(PlaybackAction::Resume),
        Action::Step if mode == Mode::Paused => run.action(PlaybackAction::Step),
        Action::Reset if mode != Mode::Stopped => run.action(PlaybackAction::Reset),
        Action::Start => Err("Stop the current Run before starting a new Run.".into()),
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
    fn controls_one_free_run_with_stale_and_cancelled_request_rejection() {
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
