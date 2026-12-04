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
    root_kind: Kind,
    visit: Visit,
    parents: Vec<Visit>,
}

impl Location {
    fn remember(editor: &Editor, activity: Activity) -> Option<Self> {
        let session = editor.session.as_ref()?;
        let kind = editor.document()?.kind();
        if !activity.kinds().contains(&kind) {
            return None;
        }
        Some(Self {
            root: session.entry.clone(),
            root_kind: session.root().kind(),
            visit: Visit {
                source: editor.active.clone()?,
                kind,
                occurrence: editor.occurrence.clone(),
                view: editor.view.clone(),
                selection: session.selection.clone(),
                additional: editor.construction.additional.clone(),
            },
            parents: editor.history.clone(),
        })
    }

    fn restore(self, editor: &mut Editor) -> Result<(), String> {
        let same_root = editor
            .session
            .as_ref()
            .is_some_and(|session| session.entry == self.root);
        if !same_root {
            editor.select_project_workspace_target(&self.root, &[self.root_kind])?;
        }
        let Some(root) = &editor.resolved else {
            return Ok(());
        };
        let reachable = |visit: &Visit| {
            if visit.occurrence.is_empty() {
                visit.source == root.entry
            } else {
                root.occurrences.iter().any(|item| {
                    item.path.instances == visit.occurrence && item.source == visit.source
                })
            }
        };
        if !reachable(&self.visit) || !self.parents.iter().all(reachable) {
            return Ok(());
        }
        let Some(source) = root.definitions.get(&self.visit.source) else {
            return Ok(());
        };
        let document = std::sync::Arc::clone(&source.document);
        if same_root
            && (editor.active.as_ref() != Some(&self.visit.source)
                || editor.occurrence != self.visit.occurrence)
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
            session.selection = self
                .visit
                .selection
                .filter(|selection| document.object_element(selection.object.as_str()).is_some());
        }
        editor.revision = editor.revision.wrapping_add(1);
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
    let manifest = &editor
        .project_presentation
        .as_ref()?
        .project
        .as_ref()?
        .manifest;
    (editor.session.as_ref()?.recovery_key() == manifest
        && !phoxal_project::catalog_source(manifest))
    .then_some(manifest)
}

pub(super) fn switch_to(editor: &mut Editor, destination: Activity) -> Result<(), String> {
    let previous = Activity::current(editor);
    if previous == destination {
        return Ok(());
    }
    crate::workbench::hardware_navigation_allowed(editor)?;
    if previous == Activity::Test {
        crate::run_ui::release_viewport(editor)?;
    }
    // Record the authored location only after restoring its own camera.
    let parked = previous == Activity::Test && crate::scenario_ui::park_for_workspace(editor);
    let location = Location::remember(editor, previous);
    let transition = route(editor, destination);
    if let Err(error) = transition {
        if parked {
            crate::scenario_ui::resume_for_workspace(editor);
        }
        return Err(error);
    }
    if let Some(location) = location {
        editor.activity.locations.insert(previous, location);
    }
    destination.select(editor);
    if previous == Activity::Test && Activity::current(editor) != Activity::Test {
        editor.run.pause_for_authoring()?;
    }
    if destination == Activity::Test && !super::hardware_active(editor) {
        crate::scenario_ui::resume_for_workspace(editor);
    }
    Ok(())
}

fn route(editor: &mut Editor, destination: Activity) -> Result<(), String> {
    let active_root = editor.session.as_ref().map(|session| &session.entry);
    let remembered = editor.activity.locations.get(&destination);
    // A standalone world shares the same session and uses the same workspace visits.
    if let Some(location) = remembered.filter(|location| Some(&location.root) == active_root) {
        return location.clone().restore(editor);
    }
    if destination == Activity::Test
        && editor
            .session
            .as_ref()
            .is_some_and(|session| session.root().kind().is_world())
        && !editor.occurrence.is_empty()
        && remembered.is_none()
    {
        return enter_scope(editor, &[]);
    }
    let Some(manifest) = project_manifest(editor) else {
        return Ok(());
    };
    let compatible = editor
        .document()
        .is_some_and(|doc| destination.kinds().contains(&doc.kind()));
    if compatible && remembered.is_none() {
        return Ok(());
    }
    let project = phoxal_tooling::project::Project::open(manifest)?;
    if let Some(location) =
        remembered.filter(|location| project.definitions.contains(&location.root))
    {
        return location.clone().restore(editor);
    }
    if compatible {
        return Ok(());
    }
    let default = match destination {
        Activity::Design | Activity::Develop => project.system.as_ref().or_else(|| {
            project.definitions.iter().find(|path| {
                crate::resolution::read_source(path)
                    .is_ok_and(|doc| destination.kinds().contains(&doc.kind()))
            })
        }),
        Activity::Test => Some(&project.entry).filter(|path| {
            crate::resolution::read_source(path).is_ok_and(|doc| doc.kind().is_world())
        }),
    };
    if let Some(path) = default {
        editor.select_project_workspace_target(path, destination.kinds())?;
    }
    Ok(())
}

pub(in crate::workbench) fn open_test_target(
    editor: &mut Editor,
    path: &Path,
) -> Result<(), String> {
    require_test_target(editor, path)?;
    let parked = crate::scenario_ui::park_for_workspace(editor);
    let previous = Activity::current(editor);
    let location = Location::remember(editor, previous);
    let same_root = editor
        .session
        .as_ref()
        .is_some_and(|session| session.entry == path);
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
    } else if same_root {
        enter_scope(editor, &[])
    } else {
        editor.select_project_workspace_target(path, WORLDS)
    };
    if let Err(error) = result {
        if parked {
            crate::scenario_ui::resume_for_workspace(editor);
        }
        return Err(error);
    }
    if previous != Activity::Test
        && let Some(location) = location
    {
        editor.activity.locations.insert(previous, location);
    }
    Activity::Test.select(editor);
    crate::scenario_ui::resume_for_workspace(editor);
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
    editor.require_no_design_draft()?;
    if editor.edit_in_progress_except_occurrence_inspection()
        || super::super::develop::has_cable_draft(editor)
        || crate::scenario_ui::has_draft(editor)
        || editor.recovery.is_some()
    {
        return Err(
            "Finish the active edit or recovery before opening another source context.".into(),
        );
    }
    if destination == Activity::Test {
        require_test_target(editor, root)?;
        if editor.run.preparing || editor.run.state.mode != crate::run::Mode::Stopped {
            return Err("Stop the current simulation before opening authored Test setup.".into());
        }
    }
    let previous = Activity::current(editor);
    let parked = crate::scenario_ui::park_for_workspace(editor);
    let location = Location::remember(editor, previous);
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
            editor.select_project_workspace_target_checked(root, destination.kinds(), &check)?;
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
    if previous != destination
        && let Some(location) = location
    {
        editor.activity.locations.insert(previous, location);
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

    #[test]
    fn project_workspaces_restore_their_own_target_occurrence_and_camera() {
        let folder = crate::scenario::qualification::fixture();
        let path = folder.path().canonicalize().unwrap();
        let system = path.join("system.xml");
        let component = path.join("parcel/component.xml");
        let scenario = path.join("scenario.xml");
        let mut editor = Editor::testing(DocumentSession::open(&system).unwrap());
        editor.sync_project_presentation();
        switch_to(&mut editor, Activity::Develop).unwrap();
        switch_to(&mut editor, Activity::Design).unwrap();
        editor.select_design_target(&component).unwrap();
        editor.view.yaw = 0.87;
        switch_to(&mut editor, Activity::Develop).unwrap();
        assert_eq!(editor.active.as_ref(), Some(&system));
        switch_to(&mut editor, Activity::Design).unwrap();
        assert_eq!(editor.active.as_ref(), Some(&component));
        assert_eq!(editor.view.yaw, 0.87);

        editor.select_design_target(&system).unwrap();
        editor
            .enter(&phoxal::model::identity::InstanceId::new("geometry").unwrap())
            .unwrap();
        editor.select(ObjectId::new("body").unwrap());
        editor.view.yaw = 0.71;
        switch_to(&mut editor, Activity::Test).unwrap();
        assert_eq!(editor.document().unwrap().kind(), Kind::Scene);
        open_test_target(&mut editor, &scenario).unwrap();
        editor.view.yaw = 0.23;
        switch_to(&mut editor, Activity::Design).unwrap();
        assert_eq!(editor.document().unwrap().kind(), Kind::Component);
        assert_eq!(editor.occurrence[0].as_str(), "geometry");
        assert_eq!(editor.selected().unwrap().as_str(), "body");
        assert_eq!(editor.history.len(), 1);
        assert_eq!(editor.view.yaw, 0.71);
        switch_to(&mut editor, Activity::Test).unwrap();
        assert_eq!(editor.active.as_ref(), Some(&scenario));
        assert_eq!(editor.view.yaw, 0.23);
    }
}
