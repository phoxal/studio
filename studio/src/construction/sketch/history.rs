use super::{CurveEdit, Mode, Task, egui, plane_picker, sketch_owner, start_curve_edit};
use crate::{
    app::Editor,
    source::{ComponentSketch, Pose},
};
use std::collections::VecDeque;

const CAPACITY: usize = 64;

#[derive(Clone, PartialEq)]
struct Snapshot {
    sketch: ComponentSketch,
    custom_plane: Option<Pose>,
    face_label: Option<String>,
    face_outline: Option<Result<plane_picker::FaceProfile, &'static str>>,
}

#[derive(Default)]
pub(super) struct History {
    current: Option<Snapshot>,
    undo: VecDeque<Snapshot>,
    redo: Vec<Snapshot>,
    unrecorded: bool,
}

impl History {
    fn record(&mut self, snapshot: Option<Snapshot>) -> bool {
        let Some(snapshot) = snapshot else {
            return !std::mem::replace(&mut self.unrecorded, true);
        };
        let was_unrecorded = std::mem::take(&mut self.unrecorded);
        if self.current.as_ref() == Some(&snapshot) {
            return was_unrecorded;
        }
        if let Some(previous) = self.current.replace(snapshot) {
            if self.undo.len() == CAPACITY {
                self.undo.pop_front();
            }
            self.undo.push_back(previous);
            self.redo.clear();
        }
        true
    }

    fn available(&self, redo: bool) -> bool {
        if redo {
            !self.unrecorded && !self.redo.is_empty()
        } else {
            !self.undo.is_empty() || (self.unrecorded && self.current.is_some())
        }
    }

    fn step(&mut self, redo: bool) -> Option<&Snapshot> {
        if redo {
            let next = self.redo.pop()?;
            self.undo.push_back(self.current.replace(next)?);
        } else if !std::mem::take(&mut self.unrecorded) {
            let previous = self.undo.pop_back()?;
            self.redo.push(self.current.replace(previous)?);
        }
        self.current.as_ref()
    }
}

impl Task {
    pub(super) fn record_history(&mut self) -> bool {
        if !self.plane_choice.ready() || self.busy() {
            return false;
        }
        let valid_plane = self.valid_plane();
        let Mode::Sketch(draft) = &mut self.mode else {
            return false;
        };
        draft.refresh_derived_geometry();
        let snapshot = if valid_plane && draft.valid() {
            draft.authored(self.plane).ok().map(|sketch| Snapshot {
                sketch,
                custom_plane: self.custom_pose,
                face_label: self.face_label.clone(),
                face_outline: self.face_outline.clone(),
            })
        } else {
            None
        };
        self.history.record(snapshot)
    }

    fn history_available(&self, redo: bool) -> bool {
        !self.busy()
            && !self.drawing.unfinished()
            && matches!(&self.mode, Mode::Sketch(draft) if !draft.editing_dimension())
            && self.history.available(redo)
    }
}

pub(crate) fn available(editor: &Editor, redo: bool) -> Option<bool> {
    let task = editor.construction.sketch.as_ref()?;
    (task.plane_choice.ready() && matches!(task.mode, Mode::Sketch(_)))
        .then(|| task.history_available(redo))
}

pub(crate) fn step(editor: &mut Editor, redo: bool) {
    let document = editor.document();
    let component = document.as_deref().and_then(sketch_owner);
    let Some(task) = &mut editor.construction.sketch else {
        return;
    };
    if !task.history_available(redo) {
        return;
    }
    let Mode::Sketch(draft) = &mut task.mode else {
        return;
    };
    let Some(snapshot) = task.history.step(redo) else {
        return;
    };
    draft.restore_history(&snapshot.sketch);
    task.plane = snapshot.sketch.plane;
    task.custom_pose = snapshot.custom_plane;
    task.plane_fields = Default::default();
    task.face_label.clone_from(&snapshot.face_label);
    task.face_outline.clone_from(&snapshot.face_outline);
    task.curve_edit = match task.curve_edit.take() {
        Some(CurveEdit::Intersection(edit)) => draft
            .can_edit_curve(edit.tool)
            .then(|| start_curve_edit(draft, component, edit.tool)),
        Some(CurveEdit::Offset(_)) => draft
            .can_offset()
            .then(|| CurveEdit::Offset(draft.start_offset())),
        None => None,
    };
    task.coincident = None;
    task.point_symmetry = None;
    task.profile_join = None;
    task.reference_line = None;
    task.face_projection = None;
    task.error = None;
    task.review.error = None;
}

pub(crate) fn record_frame(ctx: &egui::Context, editor: &mut Editor) {
    let Some(task) = &mut editor.construction.sketch else {
        return;
    };
    // Sample after input dispatch and after a drag has ended, so one gesture is one edit.
    let edited = ctx.input(|input| {
        !input.pointer.any_down()
            && input.raw.events.iter().any(|event| {
                !matches!(
                    event,
                    egui::Event::PointerMoved(_) | egui::Event::MouseMoved(_)
                )
            })
    });
    if (edited || task.history.current.is_none()) && task.record_history() {
        ctx.request_repaint();
    }
}
