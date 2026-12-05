//! Visibility belongs to the Design viewport and follows the active definition and occurrence.
use crate::app::Editor;
use phoxal::model::identity::{InstanceId, ObjectId};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
};

#[derive(Default)]
pub(super) struct State(BTreeMap<PathBuf, BTreeMap<Vec<InstanceId>, View>>);

#[derive(Default)]
pub(crate) struct View {
    hidden: BTreeSet<ObjectId>,
    isolated: Option<ObjectId>,
}

impl View {
    pub(crate) fn includes(&self, local: bool, id: &ObjectId) -> bool {
        match &self.isolated {
            Some(isolated) => local && id == isolated,
            None => !local || !self.hidden.contains(id),
        }
    }

    fn active(&self) -> bool {
        self.isolated.is_some() || !self.hidden.is_empty()
    }
}

pub(crate) fn current(editor: &Editor) -> Option<&View> {
    if !super::activity::design_active(editor) {
        return None;
    }
    editor
        .activity
        .solid_visibility
        .0
        .get(editor.active.as_ref()?)?
        .get(&editor.occurrence)
}

pub(super) fn hidden(editor: &Editor, id: &ObjectId) -> bool {
    current(editor).is_some_and(|view| !view.includes(true, id))
        && editor.document().is_some_and(|document| {
            matches!(document.definition(), crate::source::Definition::Assembly(assembly)
                if assembly.solids.iter().any(|solid| &solid.id == id))
        })
}

pub(super) fn isolated(editor: &Editor, id: &ObjectId) -> bool {
    current(editor).is_some_and(|view| view.isolated.as_ref() == Some(id))
}

fn update(editor: &mut Editor, change: impl FnOnce(&mut View)) {
    let Some(path) = editor.active.clone() else {
        return;
    };
    if !super::activity::design_active(editor) {
        return;
    }
    let state = &mut editor.activity.solid_visibility.0;
    let scopes = state.entry(path.clone()).or_default();
    let view = scopes.entry(editor.occurrence.clone()).or_default();
    change(view);
    if !view.active() {
        scopes.remove(&editor.occurrence);
        if scopes.is_empty() {
            state.remove(&path);
        }
    }
    editor.revision = editor.revision.wrapping_add(1);
}

pub(super) fn set_hidden(editor: &mut Editor, id: &ObjectId, hide: bool) {
    update(editor, |view| {
        if hide {
            view.hidden.insert(id.clone());
            if view.isolated.as_ref() == Some(id) {
                view.isolated = None;
            }
        } else {
            view.hidden.remove(id);
            if view.isolated.as_ref().is_some_and(|current| current != id) {
                view.isolated = None;
            }
        }
    });
}

pub(super) fn set_isolated(editor: &mut Editor, id: &ObjectId, isolate: bool) {
    update(editor, |view| view.isolated = isolate.then(|| id.clone()));
}

pub(super) fn restricted(editor: &Editor) -> bool {
    current(editor).is_some_and(View::active)
}

pub(super) fn show_all(editor: &mut Editor) {
    update(editor, |view| *view = View::default());
}
