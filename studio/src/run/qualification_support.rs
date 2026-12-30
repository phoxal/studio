use super::{Command, Mode, PlaybackAction, Prepared, Readout, Simulation, Worker};
use crate::{app::Editor, documents::DocumentSession};
use phoxal::model::identity::{ExecutionIdentity, ObjectId, RunGeneration};
use std::sync::Arc;

pub(super) fn paused(prepared: Arc<Prepared>) -> (Worker, ExecutionIdentity, Readout) {
    let sim = Simulation::new(prepared, RunGeneration::INITIAL).unwrap();
    let id = sim.identity.clone();
    let worker = Worker::new();
    worker.send(Command::Adopt(Ok(Box::new(sim)))).unwrap();
    worker.send(Command::Pause(id.clone())).unwrap();
    let state = worker.inspect();
    assert_eq!(state.mode, Mode::Paused);
    (worker, id, state)
}

pub(crate) fn editor(prepared: Arc<Prepared>) -> Editor {
    let session = DocumentSession::open(&prepared.root.entry).unwrap();
    let mut editor = Editor::testing(session);
    editor.run.purpose = prepared.purpose;
    let (worker, _, state) = paused(prepared);
    editor.run.worker = worker;
    editor.run.state = state;
    editor.select(ObjectId::new("robot").unwrap());
    editor
}

pub(crate) fn sync_editor(editor: &mut Editor) {
    editor.run.state = editor.run.worker.inspect();
}

pub(crate) fn step_editor(editor: &mut Editor) {
    editor.run.action(PlaybackAction::Step).unwrap();
    sync_editor(editor);
}
