//! Documents retain their authoring and execution state when another tab takes the viewport.
use super::*;
use std::{collections::BTreeMap, path::Path};

macro_rules! document_workspace {
    ($($field:ident: $type:ty),+ $(,)?) => {
        struct Workspace {
            $($field: $type,)+
        }
        impl Workspace {
            fn park(editor: &mut Editor) -> Self {
                Self {
                    $($field: std::mem::take(&mut editor.$field),)+
                }
            }

            fn activate(self, editor: &mut Editor) {
                $(editor.$field = self.$field;)+
            }
        }
    };
}

document_workspace! {
    session: Option<DocumentSession>,
    write_owner: Option<AuthoringLease>,
    resolved: Option<ResolvedRoot>,
    active: Option<PathBuf>,
    occurrence: Vec<InstanceId>,
    history: Vec<Visit>,
    source_return: Option<Visit>,
    scenario_return: Option<(Visit, crate::run::Controller)>,
    pending_frame: Option<crate::viewport::PendingFrame>,
    project_presentation: Option<ProjectPresentation>,
    recovery: Option<Recovery>,
    activity: crate::workbench::activity::State,
    assets: crate::assets::Preview,
    graph: Option<crate::assembly::Graph>,
    assembly: crate::assembly_ui::State,
    run: crate::run::Controller,
    scene: crate::scene_ui::State,
    scenarios: crate::scenario_ui::State,
    analysis: crate::analysis_ui::State,
    construction: crate::construction::State,
    object_editor: crate::workbench::object_editor::State,
    mechanism: crate::mechanism_edit::State,
    spatial: crate::workbench::spatial::State,
    integration: crate::integration_ui::State,
    modeling_context: Option<crate::viewport::modeling_context::State>,
    measurement: Option<crate::viewport::measurement::State>,
    section: Option<crate::viewport::section::State>,
    system_follow: Option<crate::viewport::system_camera::Follow>,
    try_system: Option<crate::try_system::Temporary>,
    properties: bool,
    scenario_save_parent: Option<PathBuf>,
}

struct Tab {
    entry: PathBuf,
    workspace: Workspace,
    view: camera::View,
    revision: u64,
}

#[derive(Default)]
pub(super) struct Tabs {
    parked: Vec<Tab>,
    order: Vec<PathBuf>,
    simulations: BTreeMap<PathBuf, Simulations>,
}

#[derive(Default)]
struct Simulations {
    entries: BTreeSet<PathBuf>,
    quick: Option<PathBuf>,
    selected: Option<PathBuf>,
    visible: bool,
}

pub(crate) enum SimulationTarget {
    Resume,
    Quick,
    Saved(PathBuf),
}

pub(crate) struct TabLabel {
    pub path: PathBuf,
    pub name: String,
    pub active: bool,
    pub dirty: bool,
    pub kind: Kind,
    pub simulation: bool,
    pub run_status: Option<&'static str>,
}

impl Editor {
    pub(crate) fn document_tabs(&mut self) -> Vec<TabLabel> {
        self.register_active_tab();
        let visible = self.current_tab().map(Path::to_owned);
        self.tabs
            .order
            .iter()
            .filter_map(|path| {
                let session = self.tab_session(path)?;
                let simulations = self.tabs.simulations.get(path);
                Some(TabLabel {
                    path: path.clone(),
                    name: session.root().header().name.clone(),
                    active: visible.as_ref() == Some(path),
                    dirty: state::dirty(session)
                        || simulations.is_some_and(|group| {
                            group
                                .entries
                                .iter()
                                .any(|entry| self.tab_session(entry).is_some_and(state::dirty))
                        }),
                    kind: session.root().kind(),
                    simulation: simulations.is_some_and(|group| group.visible),
                    run_status: self.tab_run_status(path).or_else(|| {
                        let group = simulations?;
                        group
                            .entries
                            .iter()
                            .find_map(|path| self.tab_run_status(path))
                    }),
                })
            })
            .collect()
    }

    /// Includes unsaved composition edits parked with the other document tabs.
    pub(crate) fn parked_captures(
        &self,
    ) -> impl Iterator<Item = (&crate::run::Prepared, &crate::run::Observation)> {
        self.tabs.parked.iter().filter_map(|tab| {
            let state = &tab.workspace.run.state;
            Some((state.prepared.as_deref()?, state.observation.as_deref()?))
        })
    }

    pub(crate) fn parked_systems(&self) -> impl Iterator<Item = &ResolvedRoot> {
        self.tabs
            .parked
            .iter()
            .filter_map(|tab| tab.workspace.resolved.as_ref())
            .filter(|root| root.root().kind() == Kind::System)
    }

    pub(crate) fn has_document_tab(&self, path: &Path) -> bool {
        self.tab_session(path).is_some()
    }

    pub(crate) fn project_tabs(&self) -> impl Iterator<Item = &DocumentSession> {
        let active = self.live_authoring_session();
        self.tabs
            .parked
            .iter()
            .filter_map(|tab| tab.workspace.session.as_ref())
            .filter(move |s| Some(s.workspace_owner()) == active.map(|a| a.workspace_owner()))
            .chain(active)
    }

    pub(crate) fn tab_root(&self, path: &Path) -> Option<&ResolvedRoot> {
        if self.session.as_ref().is_some_and(|s| s.entry == path) {
            return self.resolved.as_ref();
        }
        self.tabs
            .parked
            .iter()
            .find(|t| t.entry == path)?
            .workspace
            .resolved
            .as_ref()
    }

    pub(crate) fn tab_session(&self, path: &Path) -> Option<&DocumentSession> {
        self.session
            .as_ref()
            .filter(|session| session.entry == path)
            .or_else(|| {
                self.tabs
                    .parked
                    .iter()
                    .find(|tab| tab.entry == path)?
                    .workspace
                    .session
                    .as_ref()
            })
    }

    fn tab_run_status(&self, path: &Path) -> Option<&'static str> {
        let run = if self
            .session
            .as_ref()
            .is_some_and(|session| session.entry == path)
        {
            &self.run
        } else {
            &self
                .tabs
                .parked
                .iter()
                .find(|tab| tab.entry == path)?
                .workspace
                .run
        };
        if run.preparing {
            return Some("Preparing");
        }
        match run.state.mode {
            crate::run::Mode::Running => Some("Running"),
            crate::run::Mode::Paused => Some("Paused"),
            _ => None,
        }
    }

    fn tab_for(&self, entry: &Path) -> PathBuf {
        self.tabs
            .simulations
            .iter()
            .find_map(|(parent, group)| group.entries.contains(entry).then(|| parent.clone()))
            .unwrap_or_else(|| entry.to_owned())
    }

    fn current_tab(&self) -> Option<&Path> {
        self.simulation_parent()
            .or_else(|| self.session.as_ref().map(|session| session.entry.as_path()))
    }

    pub(crate) fn simulation_parent(&self) -> Option<&Path> {
        let entry = &self.session.as_ref()?.entry;
        self.tabs
            .simulations
            .iter()
            .find_map(|(parent, group)| group.entries.contains(entry).then_some(parent.as_path()))
    }

    pub(crate) fn simulation_parent_kind(&self) -> Option<Kind> {
        Some(self.tab_session(self.simulation_parent()?)?.root().kind())
    }

    pub(crate) fn quick_simulation(&self) -> bool {
        self.simulation_parent().is_some_and(|parent| {
            self.tabs.simulations[parent].quick.as_ref()
                == self.session.as_ref().map(|session| &session.entry)
        })
    }

    pub(crate) fn simulation_uses_saved_design(&self) -> bool {
        self.simulation_parent()
            .and_then(|parent| self.tab_session(parent))
            .is_some_and(state::source_dirty)
    }

    pub(crate) fn saved_simulation_entries(&self) -> Vec<(PathBuf, String)> {
        self.simulation_parent()
            .into_iter()
            .flat_map(|parent| {
                let group = &self.tabs.simulations[parent];
                group.entries.iter().filter_map(|path| {
                    let session = self.tab_session(path)?;
                    (group.quick.as_ref() != Some(path))
                        .then(|| (path.clone(), session.root().header().name.clone()))
                })
            })
            .collect()
    }

    pub(crate) fn leave_tab_simulation(&mut self) -> Result<(), String> {
        let Some(parent) = self.simulation_parent().map(Path::to_owned) else {
            return Ok(());
        };
        self.park_tab()?;
        let restored = self.restore_tab(&parent);
        debug_assert!(restored, "a Scenario retains its parent workspace");
        self.tabs.simulations.get_mut(&parent).unwrap().visible = false;
        Ok(())
    }

    pub(crate) fn switch_tab_simulation(&mut self, target: SimulationTarget) {
        if self.simulation_parent().is_none() && self.untitled() {
            self.cancel_viewport_command();
            self.begin_first_save(Some(FirstSaveAction::Simulate));
            return;
        }
        if let Err(error) = self.open_tab_simulation(target) {
            self.fail(error);
        }
    }

    fn open_tab_simulation(&mut self, target: SimulationTarget) -> Result<(), String> {
        let parent = self
            .current_tab()
            .ok_or("Open a Component or System first.")?
            .to_owned();
        let group = self.tabs.simulations.get(&parent);
        let entry = match target {
            SimulationTarget::Resume => group.and_then(|group| group.selected.clone()),
            SimulationTarget::Quick => group.and_then(|group| group.quick.clone()),
            SimulationTarget::Saved(path) => Some(crate::resolution::entry(&path)?),
        };
        let previous = self.session.as_ref().map(|session| session.entry.clone());
        if entry.is_some() && entry == previous {
            return Ok(());
        }
        let origin = if entry.is_none() {
            let session = self
                .tab_session(&parent)
                .ok_or("Open a Component or System first.")?;
            let document = session.root();
            let kind = document.kind();
            if !kind.is_assembly() {
                return Err("Open a Component or System first.".into());
            }
            // The linked Scenario references the saved definition. Keep the parent draft intact.
            let source = crate::resolution::read_source(&parent)?;
            Some(ScenarioOrigin {
                source: parent.clone(),
                package: None,
                kind,
                name: source.header().name.clone(),
                uid: source
                    .header()
                    .uid
                    .clone()
                    .ok_or("The definition needs a UID.")?,
                save_parent: session
                    .files()
                    .get(&parent)
                    .filter(|file| file.editable && !is_untitled_entry(&parent))
                    .map(|_| parent.with_file_name("scenarios")),
            })
        } else {
            None
        };
        if let Some(path) = entry.as_deref() {
            let tab = self.tab_for(path);
            if tab != path && tab != parent {
                return Err("This Scenario is already open under another document.".into());
            }
            if self
                .tab_session(path)
                .is_some_and(|session| session.root().kind() != Kind::Scenario)
            {
                return Err("Choose a Scenario document.".into());
            }
        }
        self.park_tab()?;
        let result = match entry {
            Some(path) if self.restore_tab(&path) => Ok(path),
            Some(path) => self
                .prepare_definition(&path, None, true)
                .and_then(|document| {
                    if document.session.root().kind() != Kind::Scenario {
                        return Err("Choose a Scenario document.".into());
                    }
                    self.adopt_open(document, false);
                    crate::workbench::activity::show_design(self);
                    Ok(path)
                }),
            None => self
                .open_scenario_setup(origin, true)
                .map(|()| self.session.as_ref().unwrap().entry.clone()),
        };
        let path = match result {
            Ok(path) => path,
            Err(error) => {
                if let Some(previous) = previous {
                    self.restore_tab(&previous);
                }
                return Err(error);
            }
        };
        self.tabs.order.retain(|entry| entry != &path);
        let quick = self.untitled();
        let group = self.tabs.simulations.entry(parent).or_default();
        if quick {
            group.quick = Some(path.clone());
        }
        group.entries.insert(path.clone());
        group.selected = Some(path);
        group.visible = true;
        Ok(())
    }

    pub(super) fn tab_leases(&self) -> impl Iterator<Item = &AuthoringLease> {
        self.tabs
            .parked
            .iter()
            .filter_map(|tab| tab.workspace.write_owner.as_ref())
    }

    pub(super) fn source_has_parked_draft(&self, path: &Path) -> bool {
        self.tabs.parked.iter().any(|tab| {
            tab.workspace
                .session
                .as_ref()
                .and_then(|session| session.files().get(path))
                .is_some_and(|source| source.is_dirty() || !source.drafts.is_empty())
        })
    }

    fn register_active_tab(&mut self) {
        if let Some(path) = self.current_tab().map(Path::to_owned)
            && !self.tabs.order.contains(&path)
        {
            self.tabs.order.push(path);
        }
    }

    pub(super) fn replace_tab_entry(&mut self, from: &Path, to: PathBuf) {
        self.navigation.forget(from);
        for group in self.tabs.simulations.values_mut() {
            if group.entries.remove(from) {
                group.entries.insert(to.clone());
                if group.selected.as_deref() == Some(from) {
                    group.selected = Some(to.clone());
                }
                if group.quick.as_deref() == Some(from) {
                    group.quick = None;
                }
                return;
            }
        }
        if let Some(path) = self
            .tabs
            .order
            .iter_mut()
            .find(|path| path.as_path() == from)
        {
            *path = to;
        }
    }

    pub(crate) fn tab_navigation_allowed(&self) -> Result<(), String> {
        crate::workbench::hardware_navigation_allowed(self)?;
        self.require_no_design_draft()?;
        if self.navigation_has_edit()
            || (self.has_file_drafts() && !self.viewport_command_active())
            || self.recovery.is_some()
            || self.pending.is_some()
        {
            return Err("Finish the current edit or recovery before switching documents.".into());
        }
        Ok(())
    }

    fn park_tab(&mut self) -> Result<(), String> {
        self.tab_navigation_allowed()?;
        if self.session.is_none() {
            return Ok(());
        }
        crate::run_ui::release_viewport(self)?;
        self.cancel_viewport_command();
        self.persist_recovery()?;
        self.register_active_tab();
        let entry = self.session.as_ref().unwrap().entry.clone();
        let view = std::mem::replace(&mut self.view, self.preferences.view());
        self.reuse.close_root();
        self.materials = None;
        self.temporary_reference = None;
        self.viewport_hover = None;
        crate::workbench::source_editor::suspend(self);
        let workspace = Workspace::park(self);
        self.tabs.parked.push(Tab {
            entry,
            workspace,
            view,
            revision: self.revision,
        });
        self.revision = self.revision.wrapping_add(1);
        Ok(())
    }

    pub(crate) fn home_tab(&mut self) {
        if let Err(error) = self.park_tab() {
            self.fail(error);
        }
    }

    fn restore_tab(&mut self, entry: &Path) -> bool {
        let Some(index) = self.tabs.parked.iter().position(|tab| tab.entry == entry) else {
            return false;
        };
        let tab = self.tabs.parked.remove(index);
        tab.workspace.activate(self);
        self.view = tab.view;
        self.preferences.configure_view(&mut self.view);
        if let Some(session) = &mut self.session {
            session.refresh();
        }
        if !self.quick_simulation()
            && let Some(session) = &self.session
        {
            self.preferences.opened(session.entry.clone());
        }
        if let Err(error) = self.refresh() {
            self.fail(error);
        }
        self.revision = self.revision.wrapping_add(1);
        crate::viewport::resume_pending_frame(self, tab.revision);
        true
    }

    pub(crate) fn open_in_tab(&mut self, intent: Intent) -> Result<(), String> {
        let previous = self.current_tab().map(Path::to_owned);
        let visit = crate::workbench::activity::EntityVisit::current(self);
        self.activate_document(intent)?;
        if self.current_tab() != previous.as_deref()
            && let Some(visit) = visit
        {
            self.navigation.record(visit);
        }
        Ok(())
    }

    /// History replay activates a document without creating another visit.
    pub(crate) fn activate_document(&mut self, intent: Intent) -> Result<(), String> {
        let entry = intent.open_path().map(|path| {
            self.tabs
                .simulations
                .get(path)
                .filter(|group| group.visible)
                .and_then(|group| group.selected.clone())
                .unwrap_or_else(|| path.clone())
        });
        let previous = self.session.as_ref().map(|session| session.entry.clone());
        if entry.is_some() && entry == previous {
            return Ok(());
        }
        self.park_tab()?;
        if let Some(path) = entry.as_ref()
            && self.restore_tab(path)
        {
            self.mark_visible_tab(path);
            return Ok(());
        }
        let result = if let Some(path) = entry.as_deref() {
            self.prepare_definition(path, None, true).map(|document| {
                let kind = document.session.root().kind();
                self.adopt_open(document, false);
                if kind.is_world() {
                    crate::workbench::activity::show_design(self);
                }
            })
        } else {
            self.execute(intent)
        };
        if let Err(error) = result {
            if let Some(previous) = previous {
                self.restore_tab(&previous);
            }
            return Err(error);
        }
        self.register_active_tab();
        Ok(())
    }

    pub(crate) fn close_document_tab(&mut self, entry: &Path) {
        if self.current_tab() == Some(entry) {
            self.request(Intent::Close);
        } else if let Some(dirty) = self.dirty_parked_in(entry) {
            if let Err(error) = self.park_tab() {
                self.fail(error);
                return;
            }
            self.restore_tab(&dirty);
            self.mark_visible_tab(&dirty);
            self.request(Intent::Close);
        } else {
            self.remove_tab_group(entry);
        }
    }

    fn dirty_parked_in(&self, parent: &Path) -> Option<PathBuf> {
        self.tabs
            .parked
            .iter()
            .rev()
            .find(|tab| {
                self.tab_for(&tab.entry) == parent
                    && tab.workspace.session.as_ref().is_some_and(state::dirty)
            })
            .map(|tab| tab.entry.clone())
    }

    fn remove_tab_group(&mut self, parent: &Path) {
        let group = self.tabs.simulations.remove(parent).unwrap_or_default();
        self.navigation.forget(parent);
        for entry in &group.entries {
            self.navigation.forget(entry);
        }
        self.tabs
            .parked
            .retain(|tab| tab.entry != parent && !group.entries.contains(&tab.entry));
        self.tabs.order.retain(|path| path != parent);
    }

    pub(super) fn focus_scenario_for_close(&mut self) -> Result<(), String> {
        let Some(parent) = self.current_tab().map(Path::to_owned) else {
            return Ok(());
        };
        if self.simulation_parent().is_none()
            && let Some(scenario) = self.dirty_parked_in(&parent)
        {
            self.park_tab()?;
            self.restore_tab(&scenario);
            self.mark_visible_tab(&scenario);
        }
        Ok(())
    }

    fn mark_visible_tab(&mut self, entry: &Path) {
        let parent = self.tab_for(entry);
        if let Some(group) = self.tabs.simulations.get_mut(&parent) {
            group.visible = entry != parent;
            if group.visible {
                group.selected = Some(entry.to_owned());
            }
        }
    }

    pub(super) fn after_tab_closed(&mut self, path: &Path) {
        let parent = self.tab_for(path);
        if let Some(group) = self.tabs.simulations.get_mut(&parent) {
            group.entries.remove(path);
            if group.quick.as_deref() == Some(path) {
                group.quick = None;
            }
            if group.selected.as_deref() == Some(path) {
                group.selected = group
                    .quick
                    .clone()
                    .or_else(|| group.entries.first().cloned());
            }
        }
        if let Some(next) = self.dirty_parked_in(&parent) {
            self.restore_tab(&next);
            self.mark_visible_tab(&next);
            self.pending = Some(Intent::Close);
            return;
        }
        self.remove_tab_group(&parent);
        if let Some(entry) = self.tabs.parked.last().map(|tab| tab.entry.clone()) {
            self.restore_tab(&entry);
            self.mark_visible_tab(&entry);
        }
    }

    pub(super) fn review_parked_tabs_before_quit(&mut self) -> Result<bool, String> {
        if !self
            .tabs
            .parked
            .iter()
            .any(|tab| tab.workspace.session.as_ref().is_some_and(state::dirty))
        {
            return Ok(false);
        }
        if let Some(session) = &self.session {
            // The active tab has already passed the normal quit review.
            self.tabs.order.retain(|path| path != &session.entry);
            drop(Workspace::park(self));
        }
        let entry = self
            .tabs
            .parked
            .iter()
            .rev()
            .find(|tab| tab.workspace.session.as_ref().is_some_and(state::dirty))
            .unwrap()
            .entry
            .clone();
        self.restore_tab(&entry);
        self.pending = Some(Intent::Quit);
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::Geometry;

    #[test]
    fn simulation_stays_under_its_owner_and_saves_only_the_visible_workspace() {
        let directory = tempfile::tempdir().unwrap();
        let create = |parent, kind, name| {
            let path = directory.path().join(parent);
            std::fs::create_dir_all(&path).unwrap();
            let uid = DefinitionUid::from_bytes(*uuid::Uuid::new_v4().as_bytes()).unwrap();
            let mut session = DocumentSession::create(&path, kind, uid, name).unwrap();
            session.save().unwrap();
            session
        };
        let component = create("wheel", Kind::Component, "Wheel");
        let parent = component.entry.clone();
        let other = create("bench", Kind::Scene, "Bench").entry;
        let mut editor = Editor::testing(component);
        editor
            .apply(&[Edit::RenameRoot("Edited wheel".into())])
            .unwrap();

        editor.switch_tab_simulation(SimulationTarget::Resume);
        assert!(editor.quick_simulation(), "{:?}", editor.error);
        assert_eq!(
            crate::workbench::dashboard::layout_owner(&editor, false),
            format!("quick/{}", parent.display())
        );
        assert!(editor.simulation_uses_saved_design());
        assert!(!editor.can_save_work());
        let tabs = editor.document_tabs();
        assert_eq!(tabs.len(), 1);
        assert_eq!(tabs[0].path, parent);
        assert_eq!(tabs[0].name, "Edited wheel");
        assert!(tabs[0].active && tabs[0].dirty && tabs[0].simulation);

        editor
            .apply(&[Edit::RenameRoot("Trial setup".into())])
            .unwrap();
        let scenario_directory = parent.with_file_name("scenarios").join("trial");
        editor
            .first_save(&scenario_directory, "Trial".into(), true, false)
            .unwrap();
        let scenario = scenario_directory.join("scenario.xml");
        assert!(!editor.quick_simulation());
        assert_eq!(editor.active.as_ref(), Some(&scenario));
        editor
            .apply(&[Edit::RenameRoot("Trial revised".into())])
            .unwrap();

        editor.request(Intent::Open(other.clone()));
        editor
            .apply(&[Edit::RenameRoot("Edited bench".into())])
            .unwrap();
        editor.home_tab();
        editor.request(Intent::Open(parent.clone()));
        assert_eq!(editor.active.as_ref(), Some(&scenario));
        editor.save_work().unwrap();
        assert_eq!(
            crate::resolution::read_source(&scenario)
                .unwrap()
                .header()
                .name,
            "Trial revised"
        );
        assert_eq!(
            crate::resolution::read_source(&parent)
                .unwrap()
                .header()
                .name,
            "Wheel"
        );
        assert_eq!(
            crate::resolution::read_source(&other)
                .unwrap()
                .header()
                .name,
            "Bench"
        );
        assert_eq!(
            editor.saved_simulation_entries(),
            [(scenario.clone(), "Trial revised".into())]
        );

        editor.leave_tab_simulation().unwrap();
        assert_eq!(editor.active.as_ref(), Some(&parent));
        assert!(editor.source_dirty());
        editor.switch_tab_simulation(SimulationTarget::Quick);
        assert!(editor.quick_simulation());
        editor.switch_tab_simulation(SimulationTarget::Saved(scenario.clone()));
        assert_eq!(editor.active.as_ref(), Some(&scenario));
        assert_eq!(editor.document_tabs().len(), 2);

        editor.close_document_tab(&parent);
        assert_eq!(editor.active.as_ref(), Some(&parent));
        assert!(matches!(editor.pending, Some(Intent::Close)));
        editor.continue_pending(false).unwrap();
        assert_eq!(editor.active.as_ref(), Some(&other));
        assert_eq!(editor.document_tabs().len(), 1);
        assert!(editor.source_dirty());
    }

    #[test]
    fn switching_documents_retains_drafts_and_reuses_the_existing_tab() {
        let directory = tempfile::tempdir().unwrap();
        let create = |kind, name| {
            let uid = DefinitionUid::from_bytes(*uuid::Uuid::new_v4().as_bytes()).unwrap();
            let mut session = DocumentSession::create(directory.path(), kind, uid, name).unwrap();
            session.save().unwrap();
            session.entry
        };
        let component = create(Kind::Component, "Wheel");
        let scene = create(Kind::Scene, "Bench");
        let mut editor = Editor::testing(DocumentSession::open(&component).unwrap());
        editor
            .apply(&[Edit::AddSolid(crate::construction::new_solid(
                Geometry::Box([0.1; 3]),
            ))])
            .unwrap();
        let revision = editor.session.as_ref().unwrap().root().digest();
        editor.request(Intent::Open(scene.clone()));
        assert_eq!(
            editor.session.as_ref().unwrap().entry,
            scene,
            "{:?}",
            editor.error
        );
        editor.home_tab();
        assert!(editor.session.is_none());
        editor.request(Intent::Open(component));
        assert_eq!(editor.session.as_ref().unwrap().root().digest(), revision);
        assert!(editor.dirty());
        assert_eq!(editor.document_tabs().len(), 2);
    }

    #[test]
    fn home_keeps_an_in_context_design_reachable() {
        let directory = tempfile::tempdir().unwrap();
        let uid = DefinitionUid::from_bytes(*uuid::Uuid::new_v4().as_bytes()).unwrap();
        let mut system =
            DocumentSession::create(directory.path(), Kind::System, uid, "Rig").unwrap();
        system.save().unwrap();
        let mut editor = Editor::testing(system);
        crate::assembly_ui::create_internal_component(&mut editor);
        assert!(editor.design_draft.is_some(), "{:?}", editor.error);
        let component = editor.active.clone();
        editor.home_tab();
        assert_eq!(editor.active, component);
        assert!(editor.design_draft.is_some());
        assert!(editor.session.is_some());
    }

    #[test]
    fn scenario_routes_share_setup_and_save_linked_sources_in_schema_one() {
        let directory = tempfile::tempdir().unwrap();
        let uid = || DefinitionUid::from_bytes(*uuid::Uuid::new_v4().as_bytes()).unwrap();
        let mut component =
            DocumentSession::create(directory.path(), Kind::Component, uid(), "Wheel").unwrap();
        component.save().unwrap();
        let mut scene =
            DocumentSession::create(directory.path(), Kind::Scene, uid(), "Bench").unwrap();
        scene.save().unwrap();

        let mut editor = Editor::testing(component);
        editor.new_scenario_from_active();
        let session = editor.session.as_ref().unwrap();
        assert_eq!(session.root().kind(), Kind::Scenario, "{:?}", editor.error);
        assert_eq!(session.root().definition().children().len(), 1);
        assert!(editor.resolved.as_ref().unwrap().world.is_some());
        assert!(
            editor.resolved.as_ref().unwrap().diagnostics.is_empty(),
            "{:?}",
            editor.resolved.as_ref().unwrap().diagnostics
        );
        let bindings = crate::bindings::scenario_source(editor.resolved.as_ref().unwrap()).unwrap();
        assert!(bindings.contains("frames: &[\n]"));
        crate::scenario_ui::link_template(&mut editor, &scene.entry).unwrap();
        let target = directory.path().join("scenarios/wheel-test");
        editor
            .first_save(&target, "Wheel test".into(), true, false)
            .unwrap();
        let resolved = crate::resolution::resolve(target.join("scenario.xml")).unwrap();
        resolved.require_valid().unwrap();
        assert!(resolved.root().source().contains("schema=\"1\""));
        assert_eq!(resolved.world.unwrap().environment_source, scene.entry);
    }

    #[test]
    fn component_scenario_assigns_a_virtual_host_to_the_ddsm115_driver() {
        let path =
            crate::test_data::path("library/components/motion-and-mechanics/ddsm115/component.xml");
        let mut editor = Editor::testing(DocumentSession::open(path).unwrap());
        editor.new_scenario_from_active();
        let root = editor.resolved.as_ref().unwrap();
        assert_eq!(root.root().kind(), Kind::Scenario, "{:?}", editor.error);
        root.require_valid().unwrap();
        let plan =
            crate::resources::Plan::resolve(root, root.world.as_ref().unwrap().environment.step_ns);
        plan.require_valid().unwrap();
        let driver = plan.drivers.first().expect("expected the DDSM115 Driver");
        assert!(plan.execution.contains_key(&driver.scope));
        let target = tempfile::tempdir().unwrap();
        std::fs::write(
            target.path().join("project.xml"),
            r#"<project schema="1" uid="uid://bgsdl2qykjd5zloxlzuy2ag7eu" name="Bench fixtures" entry="system.xml"><definition path="system.xml"/></project>"#,
        ).unwrap();
        std::fs::write(
            target.path().join("system.xml"),
            r#"<system schema="1" uid="uid://5xznrh2synb5jnc4vguhojdpha" name="Bench System"/>"#,
        )
        .unwrap();
        editor
            .first_save(
                &target.path().join("scenarios/motor-scenario"),
                "Motor scenario".into(),
                true,
                false,
            )
            .unwrap();
        editor.resolved.as_ref().unwrap().require_valid().unwrap();
    }
}
