//! Workspace destinations within the open Project's authoring session.
use super::*;
use crate::app::Visit;
use std::path::{Path, PathBuf};

pub(crate) const DESIGN_KINDS: &[Kind] = &[Kind::System, Kind::Component];

#[derive(Clone)]
struct Location {
    root: PathBuf,
    visit: Visit,
    parents: Vec<Visit>,
    frame_on_return: bool,
}

impl Location {
    fn current(editor: &Editor) -> Option<Self> {
        let session = editor.session.as_ref()?;
        let kind = editor.document()?.kind();
        Some(Self {
            root: session.entry.clone(),
            visit: Visit {
                source: editor.active.clone()?,
                kind,
                occurrence: editor.occurrence.clone(),
                view: editor.view.clone(),
                selection: session.selection.clone(),
                additional: editor.construction.additional.clone(),
            },
            parents: editor.history.clone(),
            frame_on_return: kind.is_world()
                && crate::viewport::model_frame_awaits_geometry(editor),
        })
    }

    fn restore(self, editor: &mut Editor) -> Result<(), String> {
        let same_root = editor
            .session
            .as_ref()
            .is_some_and(|session| session.entry == self.root);
        let check = |root: &crate::resolution::ResolvedRoot| {
            let reachable = |visit: &Visit| {
                if visit.occurrence.is_empty() {
                    visit.source == root.entry
                } else {
                    root.occurrences.iter().any(|item| {
                        item.path.instances == visit.occurrence && item.source == visit.source
                    })
                }
            };
            (reachable(&self.visit) && self.parents.iter().all(reachable))
                .then_some(())
                .ok_or_else(|| "This occurrence is no longer available in the Project.".to_owned())
        };
        if !same_root {
            if let Some(root) = editor.tab_root(&self.root) {
                check(root)?;
            }
            editor.activate_document(Intent::Open(self.root.clone()))?;
        }
        let root = editor.resolved.as_ref().ok_or("Source is unresolved.")?;
        check(root)?;
        let source = root
            .definitions
            .get(&self.visit.source)
            .ok_or("Source is unresolved.")?;
        let document = std::sync::Arc::clone(&source.document);
        let selection =
            self.visit.selection.filter(|selection| {
                document.object_element(selection.object.as_str()).is_some()
                    || root.occurrences.iter().any(|occurrence| {
                        occurrence.declaration.is_some()
                            && occurrence.path.instances.split_last().is_some_and(
                                |(child, parent)| {
                                    parent == self.visit.occurrence
                                        && child.as_str() == selection.object.as_str()
                                },
                            )
                    })
            });
        if editor.active.as_ref() != Some(&self.visit.source)
            || editor.occurrence != self.visit.occurrence
        {
            enter_scope(editor, &self.visit.occurrence)?;
        }
        editor.history = self.parents;
        editor.active = Some(self.visit.source);
        editor.occurrence = self.visit.occurrence;
        editor.view = self.visit.view;
        editor.preferences.configure_view(&mut editor.view);
        editor.construction.additional = self
            .visit
            .additional
            .into_iter()
            .filter(|id| document.object_element(id.as_str()).is_some())
            .collect();
        if let Some(session) = &mut editor.session {
            session.selection = selection;
        }
        editor.revision = editor.revision.wrapping_add(1);
        if self.frame_on_return {
            crate::viewport::fit(editor);
        }
        Ok(())
    }
}

pub(in crate::workbench) fn project_manifest(editor: &Editor) -> Option<&Path> {
    let manifest = editor.session.as_ref()?.project_manifest()?;
    (!phoxal_project::catalog_source(manifest)).then_some(manifest)
}

/// Activity changes stay on the current definition and occurrence.
/// Only explicit navigation may replace them.
pub(in crate::workbench) fn switch_here(
    editor: &mut Editor,
    destination: Activity,
) -> Result<(), String> {
    if !destination.available(editor) {
        return Ok(());
    }
    // Only assemblies have a choice of activities. Leaving a room is handled
    // by navigation, which owns pausing its run and releasing held controls.
    editor.cancel_viewport_command();
    if let Some(visit) = EntityVisit::current(editor) {
        restore_activity_view(editor, destination)?;
        editor.navigation.record(visit);
    }
    destination.select(editor);
    Ok(())
}

#[derive(Clone)]
pub(crate) struct EntityVisit {
    activity: Activity,
    location: Location,
}

impl EntityVisit {
    fn new(editor: &Editor, location: Location) -> Self {
        Self {
            activity: Activity::current(editor),
            location,
        }
    }

    pub(crate) fn current(editor: &Editor) -> Option<Self> {
        Some(Self::new(editor, Location::current(editor)?))
    }
}

#[derive(Default)]
pub(crate) struct EntityNavigation {
    back: Vec<EntityVisit>,
    forward: Vec<EntityVisit>,
    recent: Vec<EntityVisit>,
}

impl EntityNavigation {
    pub(crate) fn previous_root(&self) -> Option<&Path> {
        self.back.last().map(|visit| visit.location.root.as_path())
    }

    pub(crate) fn forget(&mut self, entry: &Path) {
        for visits in [&mut self.back, &mut self.forward, &mut self.recent] {
            visits.retain(|v| v.location.root != entry);
        }
    }

    /// Closing a tab can restore the same place that Back or Forward would take us.
    pub(crate) fn trim_current(&mut self, current: &EntityVisit) {
        for stack in [&mut self.back, &mut self.forward] {
            while stack.last().is_some_and(|visit| {
                visit.activity == current.activity
                    && visit.location.root == current.location.root
                    && visit.location.visit.occurrence == current.location.visit.occurrence
            }) {
                stack.pop();
            }
        }
    }

    pub(crate) fn record(&mut self, visit: EntityVisit) {
        self.remember(&visit);
        self.back.push(visit);
        if self.back.len() > 32 {
            self.back.remove(0);
        }
        self.forward.clear();
    }

    fn remember(&mut self, visit: &EntityVisit) {
        self.recent.retain(|saved| {
            saved.activity != visit.activity
                || saved.location.root != visit.location.root
                || saved.location.visit.occurrence != visit.location.visit.occurrence
        });
        self.recent.insert(0, visit.clone());
        self.recent.truncate(16);
    }

    pub(in crate::workbench) fn can_move(&self, forward: bool) -> bool {
        !(if forward { &self.forward } else { &self.back }).is_empty()
    }

    pub(super) fn has_context_visit(&self, editor: &Editor) -> bool {
        self.back.last().is_some_and(|visit| {
            editor
                .session
                .as_ref()
                .is_some_and(|session| session.entry == visit.location.root)
                && editor
                    .occurrence
                    .starts_with(&visit.location.visit.occurrence)
        })
    }
}

/// Restore the selection and camera of this exact occurrence. Only Back and
/// Forward restore the chain of views above it. A revisit from a different
/// angle must keep the new parent view for "Return to room".
fn restore_activity_view(editor: &mut Editor, activity: Activity) -> Result<(), String> {
    let Some(session) = editor.session.as_ref() else {
        return Ok(());
    };
    let Some(saved) = editor.navigation.recent.iter().find(|saved| {
        saved.activity == activity
            && saved.location.root == session.entry
            && Some(&saved.location.visit.source) == editor.active.as_ref()
            && saved.location.visit.occurrence == editor.occurrence
    }) else {
        return Ok(());
    };
    Location {
        root: session.entry.clone(),
        visit: saved.location.visit.clone(),
        parents: editor.history.clone(),
        frame_on_return: false,
    }
    .restore(editor)
}

pub(crate) fn navigate_entity_history(editor: &mut Editor, forward: bool) -> Result<(), String> {
    let history = &editor.navigation;
    let target = (if forward {
        &history.forward
    } else {
        &history.back
    })
    .last()
    .cloned()
    .ok_or("No navigation history in that direction.")?;
    if editor
        .session
        .as_ref()
        .is_some_and(|s| s.entry == target.location.root)
    {
        require_entity_navigation(editor)?;
    } else {
        editor.tab_navigation_allowed()?;
    }
    let parked = leave_setup_for_navigation(editor)?;
    let previous = EntityVisit::current(editor);
    if let Err(error) = target.location.clone().restore(editor) {
        if parked {
            crate::scenario_ui::resume_for_workspace(editor);
        }
        return Err(error);
    }
    let history = &mut editor.navigation;
    if forward {
        history.forward.pop();
        if let Some(visit) = previous {
            history.remember(&visit);
            history.back.push(visit);
        }
    } else {
        history.back.pop();
        if let Some(visit) = previous {
            history.remember(&visit);
            history.forward.push(visit);
        }
    }
    enter_activity(editor, target.activity);
    Ok(())
}

pub(in crate::workbench) fn open_entity(
    editor: &mut Editor,
    path: &Path,
    kind: Kind,
) -> Result<(), String> {
    if editor.active.as_deref() == Some(path) && editor.occurrence.is_empty() {
        return Ok(());
    }
    if editor.session.as_ref().is_some_and(|s| s.entry == path) {
        return open_root(editor);
    }
    require_entity_navigation(editor)?;
    if !editor.has_document_tab(path) && crate::resolution::read_source(path)?.kind() != kind {
        return Err("The definition changed. Refresh the Project and try again.".into());
    }
    editor.open_in_tab(Intent::Open(path.to_owned()))
}

pub(crate) fn open_occurrence(
    editor: &mut Editor,
    occurrence: &phoxal::model::identity::InstanceId,
) -> Result<(), String> {
    require_entity_navigation(editor)?;
    let mut scope = editor.occurrence.clone();
    scope.push(occurrence.clone());
    if editor.design_draft.is_none()
        && !editor.session.as_ref().is_some_and(|session| {
            session.root().kind().is_world()
                && editor
                    .resolved
                    .as_ref()
                    .and_then(|root| {
                        root.occurrences
                            .iter()
                            .find(|item| item.path.instances == scope)
                    })
                    .is_some_and(|item| {
                        session
                            .files()
                            .get(&item.source)
                            .is_some_and(|file| file.editable)
                    })
        })
        && let Some(source) = editor
            .resolved
            .as_ref()
            .and_then(|root| {
                root.occurrences
                    .iter()
                    .find(|item| item.path.instances == scope)
            })
            .map(|item| item.source.clone())
        && (editor.has_document_tab(&source)
            || !editor
                .session
                .as_ref()
                .and_then(|s| s.files().get(&source))
                .is_some_and(|s| s.is_dirty()))
    {
        let kind = editor
            .resolved
            .as_ref()
            .and_then(|r| r.definitions.get(&source))
            .ok_or("Missing source definition.")?
            .document
            .kind();
        return open_entity(editor, &source, kind);
    }
    let parked = leave_setup_for_navigation(editor)?;
    let previous = EntityVisit::current(editor);
    if let Err(error) = editor.enter(occurrence) {
        if parked {
            crate::scenario_ui::resume_for_workspace(editor);
        }
        return Err(error);
    }
    if let Some(previous) = previous {
        let activity = if previous.activity == Activity::Wiring {
            Activity::Wiring
        } else {
            Activity::Design
        };
        editor.navigation.record(previous);
        enter_activity(editor, activity);
    }
    Ok(())
}

fn require_entity_navigation(editor: &mut Editor) -> Result<(), String> {
    crate::workbench::hardware_navigation_allowed(editor)?;
    editor.require_no_design_draft()?;
    if editor.navigation_has_edit()
        || (editor.viewport_command_active() && editor.has_unapplied_editor_draft())
        || super::super::devices::has_cable_draft(editor)
        || crate::scenario_ui::has_draft(editor)
        || editor.recovery.is_some()
    {
        return Err("Apply or cancel the current edit before opening another entity.".into());
    }
    editor.cancel_viewport_command();
    Ok(())
}

fn leave_setup_for_navigation(editor: &mut Editor) -> Result<bool, String> {
    if Activity::current(editor) != Activity::Setup {
        return Ok(false);
    }
    crate::run_ui::release_viewport(editor)?;
    editor.run.pause_for_authoring()?;
    Ok(crate::scenario_ui::park_for_workspace(editor))
}

fn enter_activity(editor: &mut Editor, activity: Activity) {
    activity.select(editor);
    if super::setup_active(editor) {
        crate::scenario_ui::resume_for_workspace(editor);
    }
}

/// The tab owns its root throughout in-place editing. Return to it without
/// re-opening the file, replacing the run or starting another tab.
pub(in crate::workbench) fn open_root(editor: &mut Editor) -> Result<(), String> {
    if editor.occurrence.is_empty() {
        return Ok(());
    }
    require_entity_navigation(editor)?;
    let previous = EntityVisit::current(editor);
    enter_scope(editor, &[])?;
    if let Some(visit) = previous {
        editor.navigation.record(visit);
    }
    if super::setup_active(editor) {
        crate::scenario_ui::resume_for_workspace(editor);
    }
    Ok(())
}

fn require_setup(editor: &Editor, path: &Path) -> Result<(), String> {
    if editor.run.preparing || editor.run.state.mode != crate::run::Mode::Stopped {
        let owner = editor
            .run
            .state
            .prepared
            .as_ref()
            .map(|capture| capture.root.entry.as_path())
            .or(editor.run.preparation_source.as_deref());
        if owner != Some(path) {
            return Err("Stop this run before switching rooms.".into());
        }
    }
    Ok(())
}

pub(in crate::workbench) fn open_authored_target(
    editor: &mut Editor,
    destination: Activity,
    root: &Path,
    scope: &[phoxal::model::identity::InstanceId],
    check: impl Fn(&crate::resolution::ResolvedRoot) -> Result<(), String>,
) -> Result<(), String> {
    require_entity_navigation(editor)?;
    if destination == Activity::Setup {
        require_setup(editor, root)?;
        if editor.run.preparing || editor.run.state.mode != crate::run::Mode::Stopped {
            return Err("Stop this run before editing the test.".into());
        }
    }
    let previous = Activity::current(editor);
    let parked = crate::scenario_ui::park_for_workspace(editor);
    let visit = EntityVisit::current(editor);
    let result = (|| {
        let same_root = editor
            .session
            .as_ref()
            .is_some_and(|session| session.entry == root);
        if same_root {
            check(editor.resolved.as_ref().ok_or("Source is unresolved.")?)?;
            if editor.occurrence != scope || previous != destination {
                crate::run_ui::release_viewport(editor)?;
            }
        } else {
            if let Some(parked) = editor.tab_root(root) {
                check(parked)?;
            } else {
                let mut candidate = editor.session.clone().ok_or("Open a Project first.")?;
                // The destination belongs to the occurrence, whose containing
                // document can be a different kind (e.g. a robot in a room).
                check(&candidate.select_project_root(root, &Kind::ALL)?)?;
            }
            editor.activate_document(Intent::Open(root.to_owned()))?;
            check(editor.resolved.as_ref().ok_or("Source is unresolved.")?)?;
        }
        enter_scope(editor, scope)?;
        if same_root && !scope.is_empty() && previous != destination {
            restore_activity_view(editor, destination)?;
        }
        Ok(())
    })();
    if result.is_err() {
        if parked {
            crate::scenario_ui::resume_for_workspace(editor);
        }
        return result;
    }
    if let Some(visit) = visit
        && (previous != destination
            || editor
                .session
                .as_ref()
                .is_some_and(|session| session.entry != visit.location.root)
            || editor.occurrence != visit.location.visit.occurrence)
    {
        editor.navigation.record(visit);
    }
    destination.select(editor);
    if previous == Activity::Setup && destination != Activity::Setup {
        editor.run.pause_for_authoring()?;
    }
    Ok(())
}

fn enter_scope(
    editor: &mut Editor,
    scope: &[phoxal::model::identity::InstanceId],
) -> Result<(), String> {
    while !scope.starts_with(&editor.occurrence) {
        if !editor.back() {
            return Err("Could not return to the containing definition.".into());
        }
    }
    for child in &scope[editor.occurrence.len()..] {
        editor.enter(child)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::documents::DocumentSession;
    use phoxal::model::identity::InstanceId;

    #[test]
    fn a_scene_only_project_opens_directly_in_its_room() {
        use crate::ui_qualification::{click, context, frame};
        let directory = tempfile::tempdir().unwrap();
        let folder = directory.path().canonicalize().unwrap();
        let scene = folder.join("scene.xml");
        let manifest = folder.join("project.xml");
        let project_xml = r#"<project schema="1" uid="uid://fivcukrkfivcukrkfivcukrkfi" name="Scene workspace review" entry="scene.xml"><definition path="scene.xml"/></project>"#;
        let scene_xml = r#"<scene schema="1" uid="uid://borkpyxqfjc3jlsgajq6vn3744" name="Only Scene"><environment ground="true"/></scene>"#;
        std::fs::write(&manifest, project_xml).unwrap();
        std::fs::write(&scene, scene_xml).unwrap();
        let mut editor = Editor::testing(DocumentSession::open(&scene).unwrap());
        let ctx = context();

        let room = frame(&ctx, &mut editor, vec![]);
        for label in ["Scene · Only Scene", "Add to room", "Place a box", "Play"] {
            assert!(room.contains_key(label), "{label} missing");
        }
        for label in ["Open Project Resources…", "Wiring", "Hardware Test"] {
            assert!(!room.contains_key(label));
        }
        click(&ctx, &mut editor, "Place a box");
        assert!(editor.construction.placing.is_some());
        assert_eq!(Activity::current(&editor), Activity::Setup);
        assert_eq!(editor.active.as_ref(), Some(&scene));
        assert_eq!(editor.session.as_ref().unwrap().recovery_key(), manifest);
        assert_eq!(std::fs::read_to_string(&manifest).unwrap(), project_xml);
        assert_eq!(std::fs::read_to_string(&scene).unwrap(), scene_xml);
    }

    #[test]
    fn activity_history_uses_the_same_back_and_forward_controls() {
        let project = crate::scenario::qualification::fixture();
        let session = DocumentSession::open(project.path().join("system.xml")).unwrap();
        let mut editor = Editor::testing(session);
        let ctx = crate::ui_qualification::context();
        crate::ui_qualification::click(&ctx, &mut editor, "Wiring");
        assert_eq!(Activity::current(&editor), Activity::Wiring);

        let labels = crate::ui_qualification::frame(&ctx, &mut editor, Vec::new());
        assert!(labels.contains_key("Back in navigation"));
        assert!(labels.contains_key("Forward in navigation"));

        for forward in [false, true] {
            let shortcut = super::super::history_shortcut(forward);
            crate::ui_qualification::frame(
                &ctx,
                &mut editor,
                vec![egui::Event::Key {
                    key: shortcut.logical_key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: shortcut.modifiers,
                }],
            );
            assert_eq!(
                Activity::current(&editor),
                if forward {
                    Activity::Wiring
                } else {
                    Activity::Design
                }
            );
        }
    }

    #[test]
    fn entity_and_activity_history_restore_the_scope_camera_selection_and_unsaved_source() {
        let folder = crate::scenario::qualification::fixture();
        let folder = folder.path().canonicalize().unwrap();
        let system = folder.join("system.xml");
        let scenario = folder.join("scenario.xml");
        let mut editor = Editor::testing(DocumentSession::open(&system).unwrap());
        editor.sync_project_presentation();
        let occurrence = InstanceId::new("geometry").unwrap();
        editor.select(ObjectId::new(occurrence.as_str()).unwrap());
        editor.view.yaw = 0.39;
        open_occurrence(&mut editor, &occurrence).unwrap();
        let component = editor.active.clone().unwrap();
        let source = std::fs::read(&component).unwrap();
        editor
            .apply(&[Edit::RenameRoot("Edited parcel".into())])
            .unwrap();
        editor.select(ObjectId::new("body").unwrap());
        editor.view.yaw = 0.81;
        switch_here(&mut editor, Activity::Wiring).unwrap();
        assert_eq!(editor.active.as_ref(), Some(&component));
        editor.view.yaw = 0.56;

        open_entity(&mut editor, &scenario, Kind::Scenario).unwrap();
        assert_eq!(Activity::current(&editor), Activity::Setup);
        editor.view.yaw = 0.24;
        navigate_entity_history(&mut editor, false).unwrap();
        assert_eq!(Activity::current(&editor), Activity::Wiring);
        assert!(editor.occurrence.is_empty());
        assert_eq!(editor.active.as_ref(), Some(&component));
        assert_eq!(editor.view.yaw, 0.56);
        assert_eq!(editor.document().unwrap().header().name, "Edited parcel");
        navigate_entity_history(&mut editor, false).unwrap();
        assert_eq!(Activity::current(&editor), Activity::Design);
        assert_eq!(editor.view.yaw, 0.81);
        assert_eq!(editor.selected().unwrap().as_str(), "body");
        navigate_entity_history(&mut editor, false).unwrap();
        assert_eq!(editor.active.as_ref(), Some(&system));
        assert_eq!(editor.view.yaw, 0.39);
        assert_eq!(editor.selected().unwrap().as_str(), occurrence.as_str());

        for _ in 0..3 {
            navigate_entity_history(&mut editor, true).unwrap();
        }
        assert_eq!(editor.active.as_ref(), Some(&scenario));
        assert_eq!(Activity::current(&editor), Activity::Setup);
        assert_eq!(editor.view.yaw, 0.24);
        assert!(!editor.source_dirty());
        assert!(
            editor
                .document_tabs()
                .iter()
                .any(|tab| tab.path == component && tab.dirty)
        );
        assert_eq!(std::fs::read(component).unwrap(), source);
    }

    #[test]
    fn explicit_test_target_keeps_the_edited_occurrence_in_history() {
        let folder = crate::scenario::qualification::fixture();
        let path = folder.path().canonicalize().unwrap();
        let mut editor = Editor::testing(DocumentSession::open(path.join("system.xml")).unwrap());
        editor.sync_project_presentation();
        editor.enter(&InstanceId::new("geometry").unwrap()).unwrap();
        editor.select(ObjectId::new("body").unwrap());
        editor.view.yaw = 0.71;
        open_entity(&mut editor, &path.join("scenario.xml"), Kind::Scenario).unwrap();
        editor.view.yaw = 0.23;
        navigate_entity_history(&mut editor, false).unwrap();
        assert_eq!(editor.document().unwrap().kind(), Kind::Component);
        assert_eq!(editor.occurrence[0].as_str(), "geometry");
        assert_eq!(editor.selected().unwrap().as_str(), "body");
        assert_eq!(editor.view.yaw, 0.71);
        navigate_entity_history(&mut editor, true).unwrap();
        assert_eq!(editor.active.as_ref(), Some(&path.join("scenario.xml")));
        assert_eq!(editor.view.yaw, 0.23);
    }

    #[test]
    fn switching_activities_never_substitutes_another_project_definition() {
        let folder = crate::scenario::qualification::fixture();
        let path = folder.path().canonicalize().unwrap();
        let system = path.join("system.xml");
        let component = path.join("parcel/component.xml");
        let mut editor = Editor::testing(DocumentSession::open(&system).unwrap());
        editor.sync_project_presentation();
        switch_here(&mut editor, Activity::Wiring).unwrap();
        switch_here(&mut editor, Activity::Design).unwrap();
        editor.select_design_target(&component).unwrap();
        editor.view.yaw = 0.87;
        switch_here(&mut editor, Activity::Wiring).unwrap();
        assert_eq!(editor.active.as_ref(), Some(&component));
        editor.view.yaw = 0.42;
        switch_here(&mut editor, Activity::Design).unwrap();
        assert_eq!(editor.active.as_ref(), Some(&component));
        assert_eq!(editor.view.yaw, 0.87);
        switch_here(&mut editor, Activity::Wiring).unwrap();
        assert_eq!(editor.view.yaw, 0.42);
    }
}
