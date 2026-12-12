//! Workspace destinations within the open Project's authoring session.
use super::*;
use crate::app::Visit;
use std::path::{Path, PathBuf};

const WORLDS: &[Kind] = &[Kind::Scene, Kind::Scenario];
pub(crate) const DESIGN_KINDS: &[Kind] =
    &[Kind::System, Kind::Component, Kind::Scene, Kind::Scenario];
const DEVELOP_KINDS: &[Kind] = &[
    Kind::System,
    Kind::Component,
    Kind::Behavior,
    Kind::Scene,
    Kind::Scenario,
];

#[derive(Clone)]
pub(super) struct Location {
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

impl Activity {
    pub(super) fn kinds(self) -> &'static [Kind] {
        match self {
            Self::Design => DESIGN_KINDS,
            Self::Develop => DEVELOP_KINDS,
            Self::Test => WORLDS,
        }
    }
}

pub(in crate::workbench) fn project_manifest(editor: &Editor) -> Option<&Path> {
    if editor.has_scene_return() || crate::try_system::owns_session(editor) {
        return None;
    }
    let manifest = editor.session.as_ref()?.project_manifest()?;
    (!phoxal_project::catalog_source(manifest)).then_some(manifest)
}

/// Activity changes stay on the current definition and occurrence.
/// Only explicit entity and test-target navigation may replace them.
pub(in crate::workbench) fn switch_here(
    editor: &mut Editor,
    destination: Activity,
) -> Result<(), String> {
    let previous = Activity::current(editor);
    if previous == destination {
        return Ok(());
    }
    crate::workbench::hardware_navigation_allowed(editor)?;
    editor.cancel_viewport_command();
    if destination == Activity::Develop {
        if crate::scene_ui::has_spatial_draft(editor) {
            return Err("Apply or cancel the Scene edit before opening Develop.".into());
        }
        if crate::construction::editing(editor).is_some() && editor.has_active_editor_draft() {
            return Err("Apply or cancel the Solid edit before opening Develop.".into());
        }
    }
    if previous == Activity::Test {
        crate::run_ui::release_viewport(editor)?;
    }
    // Record the authored location only after restoring its own camera.
    let parked = previous == Activity::Test && crate::scenario_ui::park_for_workspace(editor);
    let visit = EntityVisit::current(editor);
    let remembered = visit.as_ref().and_then(|current| {
        editor
            .navigation
            .recent_matching(&current.location, destination)
            .cloned()
    });
    if let Some(target) = &remembered
        && let Err(error) = target.location.clone().restore(editor)
    {
        if parked {
            crate::scenario_ui::resume_for_workspace(editor);
        }
        return Err(error);
    }
    if let Some(visit) = visit {
        editor.navigation.record(visit);
    }
    if destination == Activity::Develop {
        crate::scene_ui::cancel(editor);
    }
    enter_activity(editor, destination, remembered.as_ref());
    if previous == Activity::Test && Activity::current(editor) != Activity::Test {
        editor.run.pause_for_authoring()?;
    }
    Ok(())
}

#[derive(Clone)]
pub(crate) struct EntityVisit {
    activity: Activity,
    location: Location,
    #[cfg(unix)]
    hardware: bool,
}

impl EntityVisit {
    fn new(editor: &Editor, location: Location) -> Self {
        Self {
            activity: Activity::current(editor),
            location,
            #[cfg(unix)]
            hardware: super::hardware_active(editor),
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
    fn recent_matching(&self, location: &Location, activity: Activity) -> Option<&EntityVisit> {
        self.recent.iter().find(|saved| {
            let saved_location = &saved.location;
            saved.activity == activity
                && saved_location.root == location.root
                && saved_location.visit.source == location.visit.source
                && saved_location.visit.occurrence == location.visit.occurrence
        })
    }

    pub(crate) fn forget(&mut self, entry: &Path) {
        for visits in [&mut self.back, &mut self.forward, &mut self.recent] {
            visits.retain(|v| v.location.root != entry);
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

pub(super) fn navigate_entity_history(editor: &mut Editor, forward: bool) -> Result<(), String> {
    let history = &editor.navigation;
    let target = (if forward {
        &history.forward
    } else {
        &history.back
    })
    .last()
    .cloned()
    .ok_or("No navigation history in that direction.")?;
    require_entity_navigation(editor)?;
    let parked = leave_test_for_navigation(editor)?;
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
    enter_activity(editor, target.activity, Some(&target));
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
    require_entity_navigation(editor)?;
    if editor.session.as_ref().is_some_and(|s| s.entry == path) {
        let previous = EntityVisit::current(editor);
        enter_scope(editor, &[])?;
        if let Some(visit) = previous {
            editor.navigation.record(visit);
        }
        return Ok(());
    }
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
    if !crate::try_system::active(editor)
        && editor.design_draft.is_none()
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
    let parked = leave_test_for_navigation(editor)?;
    let previous = EntityVisit::current(editor);
    if let Err(error) = editor.enter(occurrence) {
        if parked {
            crate::scenario_ui::resume_for_workspace(editor);
        }
        return Err(error);
    }
    if let Some(previous) = previous {
        let activity = if previous.activity == Activity::Develop {
            Activity::Develop
        } else {
            Activity::Design
        };
        editor.navigation.record(previous);
        enter_activity(editor, activity, None);
    }
    Ok(())
}

fn require_entity_navigation(editor: &mut Editor) -> Result<(), String> {
    crate::workbench::hardware_navigation_allowed(editor)?;
    editor.require_no_design_draft()?;
    if editor.navigation_has_edit()
        || super::super::develop::has_cable_draft(editor)
        || crate::scenario_ui::has_draft(editor)
        || editor.recovery.is_some()
    {
        return Err("Apply or cancel the current edit before opening another entity.".into());
    }
    editor.cancel_viewport_command();
    Ok(())
}

fn leave_test_for_navigation(editor: &mut Editor) -> Result<bool, String> {
    if Activity::current(editor) != Activity::Test {
        return Ok(false);
    }
    crate::run_ui::release_viewport(editor)?;
    editor.run.pause_for_authoring()?;
    Ok(crate::scenario_ui::park_for_workspace(editor))
}

fn enter_activity(editor: &mut Editor, activity: Activity, _visit: Option<&EntityVisit>) {
    activity.select(editor);
    #[cfg(unix)]
    {
        editor.activity.in_hardware = _visit.is_some_and(|visit| visit.hardware);
    }
    if activity == Activity::Test && !super::hardware_active(editor) {
        crate::scenario_ui::resume_for_workspace(editor);
    }
}

pub(in crate::workbench) fn open_test_target(
    editor: &mut Editor,
    path: &Path,
) -> Result<(), String> {
    require_test_target(editor, path)?;
    if editor.session.as_ref().is_none_or(|s| s.entry != path) {
        let kind = crate::resolution::read_source(path)?.kind();
        if !WORLDS.contains(&kind) {
            return Err("Choose a Scene or Scenario.".into());
        }
        open_entity(editor, path, kind)?;
        enter_activity(editor, Activity::Test, None);
        return Ok(());
    }
    let parked = crate::scenario_ui::park_for_workspace(editor);
    let previous = Activity::current(editor);
    let visit = EntityVisit::current(editor);
    let remembered = editor
        .activity
        .locations
        .get(&Activity::Test)
        .filter(|location| location.root == path && location.visit.occurrence.is_empty())
        .cloned();
    let result = if previous != Activity::Test
        && let Some(location) = remembered
    {
        location.restore(editor)
    } else {
        enter_scope(editor, &[])
    };
    if let Err(error) = result {
        if parked {
            crate::scenario_ui::resume_for_workspace(editor);
        }
        return Err(error);
    }
    if let Some(visit) = visit
        && (previous != Activity::Test || !visit.location.visit.occurrence.is_empty())
    {
        if previous.kinds().contains(&visit.location.visit.kind) {
            editor
                .activity
                .locations
                .insert(previous, visit.location.clone());
        }
        editor.navigation.record(visit);
    }
    enter_activity(editor, Activity::Test, None);
    Ok(())
}

fn require_test_target(editor: &Editor, path: &Path) -> Result<(), String> {
    if editor.run.preparing || editor.run.state.mode != crate::run::Mode::Stopped {
        let owner = editor
            .run
            .state
            .prepared
            .as_ref()
            .map(|capture| capture.root.entry.as_path())
            .or(editor.run.preparation_source.as_deref());
        if owner != Some(path) {
            return Err("Stop the current simulation before opening another test target.".into());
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
    if destination == Activity::Test {
        require_test_target(editor, root)?;
        if editor.run.preparing || editor.run.state.mode != crate::run::Mode::Stopped {
            return Err("Stop the current simulation before opening authored Test setup.".into());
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
                check(&candidate.select_project_root(root, destination.kinds())?)?;
            }
            editor.activate_document(Intent::Open(root.to_owned()))?;
            check(editor.resolved.as_ref().ok_or("Source is unresolved.")?)?;
        }
        let remembered = editor
            .activity
            .locations
            .get(&destination)
            .filter(|location| {
                same_root && location.root == root && location.visit.occurrence == scope
            })
            .cloned();
        if previous != destination
            && let Some(location) = remembered
        {
            location.restore(editor)
        } else {
            enter_scope(editor, scope)
        }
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
    if previous == Activity::Test && destination != Activity::Test {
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
    fn activity_history_uses_the_same_back_and_forward_controls() {
        let project = crate::scenario::qualification::fixture();
        let session = DocumentSession::open(project.path().join("system.xml")).unwrap();
        let mut editor = Editor::testing(session);
        let ctx = crate::ui_qualification::context();
        crate::ui_qualification::click(&ctx, &mut editor, "Develop");
        assert_eq!(Activity::current(&editor), Activity::Develop);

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
                    Activity::Develop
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
        switch_here(&mut editor, Activity::Develop).unwrap();
        assert_eq!(editor.active.as_ref(), Some(&component));
        editor.view.yaw = 0.56;

        open_entity(&mut editor, &scenario, Kind::Scenario).unwrap();
        assert_eq!(Activity::current(&editor), Activity::Design);
        switch_here(&mut editor, Activity::Test).unwrap();
        editor.view.yaw = 0.24;
        navigate_entity_history(&mut editor, false).unwrap();
        assert_eq!(Activity::current(&editor), Activity::Design);
        navigate_entity_history(&mut editor, false).unwrap();
        assert_eq!(Activity::current(&editor), Activity::Develop);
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

        for _ in 0..4 {
            navigate_entity_history(&mut editor, true).unwrap();
        }
        assert_eq!(editor.active.as_ref(), Some(&scenario));
        assert_eq!(Activity::current(&editor), Activity::Test);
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
        open_test_target(&mut editor, &path.join("scenario.xml")).unwrap();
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
        switch_here(&mut editor, Activity::Develop).unwrap();
        switch_here(&mut editor, Activity::Design).unwrap();
        editor.select_design_target(&component).unwrap();
        editor.view.yaw = 0.87;
        switch_here(&mut editor, Activity::Develop).unwrap();
        assert_eq!(editor.active.as_ref(), Some(&component));
        editor.view.yaw = 0.42;
        switch_here(&mut editor, Activity::Design).unwrap();
        assert_eq!(editor.active.as_ref(), Some(&component));
        assert_eq!(editor.view.yaw, 0.87);
        switch_here(&mut editor, Activity::Develop).unwrap();
        assert_eq!(editor.view.yaw, 0.42);
    }
}
