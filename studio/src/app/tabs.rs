//! Documents retain their authoring and execution state when another tab takes the viewport.
use super::*;
use std::path::Path;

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
    suspended_save: Option<Box<NewRoot>>,
    write_owner: Option<AuthoringLease>,
    resolved: Option<ResolvedRoot>,
    active: Option<PathBuf>,
    occurrence: Vec<InstanceId>,
    history: Vec<Visit>,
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
    properties: bool,
}

struct Tab {
    entry: PathBuf,
    workspace: Workspace,
    view: camera::View,
    revision: u64,
    unapplied: bool,
}

impl Tab {
    fn needs_review(&self) -> bool {
        self.unapplied || self.workspace.session.as_ref().is_some_and(state::dirty)
    }
}

#[derive(Default)]
pub(super) struct Tabs {
    parked: Vec<Tab>,
    order: Vec<PathBuf>,
}

pub(crate) struct TabLabel {
    pub path: PathBuf,
    pub name: String,
    pub draft: bool,
    pub active: bool,
    pub dirty: bool,
    pub kind: Kind,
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
                Some(TabLabel {
                    path: path.clone(),
                    name: session.root().header().name.clone(),
                    draft: is_untitled_entry(path),
                    active: visible.as_ref() == Some(path),
                    dirty: if visible.as_ref() == Some(path) {
                        state::dirty(session) || self.has_unapplied_editor_draft()
                    } else {
                        self.tabs
                            .parked
                            .iter()
                            .any(|tab| &tab.entry == path && tab.needs_review())
                    },
                    kind: session.root().kind(),
                    run_status: self.tab_run_status(path),
                })
            })
            .collect()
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

    pub(super) fn poll_parked_rooms(&mut self) {
        for tab in &mut self.tabs.parked {
            tab.workspace.run.poll_parked();
        }
    }

    fn tab_run_status(&self, path: &Path) -> Option<&'static str> {
        let visible = self.current_tab() == Some(path);
        let (run, tests) = if visible {
            (&self.run, &self.scenarios)
        } else {
            let workspace = &self
                .tabs
                .parked
                .iter()
                .find(|tab| tab.entry == path)?
                .workspace;
            (&workspace.run, &workspace.scenarios)
        };
        if let Some(status) = crate::scenario_ui::task_status(tests) {
            return Some(status);
        }
        if run.preparing {
            return Some("Preparing");
        }
        let mode = if visible {
            run.state.mode
        } else {
            run.parked_mode()
        };
        match mode {
            crate::run::Mode::Running => Some("Running"),
            crate::run::Mode::Paused => Some("Paused"),
            _ => None,
        }
    }

    fn current_tab(&self) -> Option<&Path> {
        self.session.as_ref().map(|session| session.entry.as_path())
    }

    pub(crate) fn tab_leases(&self) -> impl Iterator<Item = &AuthoringLease> {
        self.tabs
            .parked
            .iter()
            .filter_map(|tab| tab.workspace.write_owner.as_ref())
    }

    pub(super) fn source_has_parked_draft(&self, path: &Path) -> bool {
        self.parked_draft_owner(path).is_some()
    }

    pub(super) fn parked_draft_owner(&self, path: &Path) -> Option<&Path> {
        self.tabs
            .parked
            .iter()
            .find(|tab| {
                tab.workspace
                    .session
                    .as_ref()
                    .and_then(|session| session.files().get(path))
                    .is_some_and(|source| source.is_dirty() || !source.drafts.is_empty())
            })
            .map(|tab| tab.entry.as_path())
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
        if let Some(path) = self
            .tabs
            .order
            .iter_mut()
            .find(|path| path.as_path() == from)
        {
            *path = to;
        }
    }

    pub(super) fn previous_tab_reviews_test(&self) -> bool {
        self.navigation.previous_root().is_some_and(|entry| {
            self.tabs.parked.iter().any(|tab| {
                tab.entry == entry
                    && crate::scenario_ui::setup_review_origin(&tab.workspace.scenarios)
                        == Some(entry)
            })
        })
    }

    pub(crate) fn tab_navigation_allowed(&self) -> Result<(), String> {
        crate::workbench::hardware_navigation_allowed(self)?;
        self.require_no_design_draft()?;
        if crate::workbench::spatial::dragging(self)
            || self.navigation_has_edit()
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
        if self.run.purpose == crate::run::Purpose::Manual {
            self.run.pause_for_authoring()?;
        }
        // A tab owns its unfinished placement or numeric edit. Navigation is
        // neither Apply nor Cancel, and closing a parked draft still needs review.
        let unapplied = self.has_unapplied_editor_draft();
        if !unapplied {
            self.cancel_viewport_command();
        }
        self.persist_recovery()?;
        self.register_active_tab();
        let entry = self.session.as_ref().unwrap().entry.clone();
        let view = std::mem::replace(&mut self.view, self.preferences.view());
        self.reuse.close_root();
        self.materials = None;
        self.temporary_reference = None;
        self.viewport_hover = None;
        let workspace = Workspace::park(self);
        self.tabs.parked.push(Tab {
            entry,
            workspace,
            view,
            revision: self.revision,
            unapplied,
        });
        self.revision = self.revision.wrapping_add(1);
        Ok(())
    }

    pub(crate) fn browse_recents(&mut self) {
        match self.park_tab() {
            Ok(()) => self.recent_files.focus_search = true,
            Err(error) => self.fail(error),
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
        if !self.untitled()
            && let Some(session) = &self.session
        {
            self.preferences.opened(session);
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
        let entry = intent.open_path().cloned();
        let previous = self.session.as_ref().map(|session| session.entry.clone());
        if entry.is_some() && entry == previous {
            return Ok(());
        }
        self.park_tab()?;
        if let Some(path) = entry.as_ref()
            && self.restore_tab(path)
        {
            return Ok(());
        }
        let result = if let Some(path) = entry.as_deref() {
            self.prepare_definition(path, None, true)
                .map(|document| self.adopt_definition(document, true))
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
        } else if self
            .tabs
            .parked
            .iter()
            .any(|tab| tab.entry == entry && tab.needs_review())
        {
            if let Err(error) = self.park_tab() {
                self.fail(error);
                return;
            }
            self.restore_tab(entry);
            self.request(Intent::Close);
        } else {
            self.tabs.parked.retain(|tab| tab.entry != entry);
            self.forget_tab(entry);
            self.trim_history();
        }
    }

    fn forget_tab(&mut self, entry: &Path) {
        self.navigation.forget(entry);
        self.tabs.order.retain(|path| path != entry);
    }

    pub(super) fn after_tab_closed(&mut self, path: &Path) {
        self.forget_tab(path);
        if let Some(entry) = self.tabs.parked.last().map(|tab| tab.entry.clone()) {
            self.restore_tab(&entry);
            self.trim_history();
        }
    }

    fn trim_history(&mut self) {
        if let Some(current) = crate::workbench::activity::EntityVisit::current(self) {
            self.navigation.trim_current(&current);
        }
    }

    pub(super) fn review_parked_tabs_before_quit(&mut self) -> Result<bool, String> {
        let Some(entry) = self
            .tabs
            .parked
            .iter()
            .rev()
            .find(|tab| tab.needs_review())
            .map(|tab| tab.entry.clone())
        else {
            return Ok(false);
        };
        if let Some(entry) = self.current_tab().map(Path::to_owned) {
            // The active tab has already passed the normal quit review.
            self.forget_tab(&entry);
            drop(Workspace::park(self));
        }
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
    fn quitting_clean_starter_and_empty_room_cleans_both_temporary_packages() {
        let mut editor = Editor::empty(Preferences::default());
        editor.request(Intent::Starter);
        let first = editor.session.as_ref().unwrap().entry.clone();
        editor.request(Intent::ScenarioSetup(None));
        let second = editor.session.as_ref().unwrap().entry.clone();
        assert_ne!(first, second);
        assert!(first.is_file() && second.is_file());
        assert_eq!(editor.initial_rooms.len(), 2);
        editor.request(Intent::Quit);
        assert!(editor.quit, "{:?}", editor.error);
        assert!(!first.parent().unwrap().exists());
        assert!(!second.parent().unwrap().exists());
    }

    #[test]
    fn project_actions_resume_only_after_first_save_in_the_chosen_folder() {
        use crate::project_settings::Action;
        let mut editor = Editor::empty(Preferences::default());
        editor.request(Intent::ScenarioSetup(None));
        let scratch = editor
            .session
            .as_ref()
            .unwrap()
            .entry
            .with_file_name("project.xml");
        let before = std::fs::read(&scratch).unwrap();
        Action::Create(Kind::System).open(&mut editor, &scratch);
        assert!(editor.project_settings.is_none());
        let form = editor.new_root.as_ref().unwrap();
        assert!(form.first_save && form.kind == Kind::Scenario);
        editor.new_root = None;
        assert!(editor.untitled() && editor.project_settings.is_none());
        Action::Create(Kind::System).open(&mut editor, &scratch);
        let destination = tempfile::tempdir().unwrap();
        let target = destination.path().canonicalize().unwrap().join("desk");
        editor
            .first_save(&target, "Desk".into(), true, false)
            .unwrap();
        assert!(!editor.untitled());
        assert!(editor.project_settings.is_some());
        assert_eq!(
            editor.session.as_ref().unwrap().project_manifest(),
            Some(target.join("project.xml").as_path())
        );
        assert_eq!(std::fs::read(&scratch).unwrap(), before);
        assert!(!scratch.with_file_name("system.xml").exists());
        editor.request(Intent::Quit);
    }

    #[test]
    fn opening_the_starter_robot_in_its_own_tab_uses_the_saved_member() {
        let mut editor = Editor::empty(Preferences::default());
        editor.request(Intent::Starter);
        let scratch = editor.active.as_ref().unwrap().with_file_name("system.xml");
        use crate::ui_qualification::{click, context, frame};
        let ctx = context();
        click(&ctx, &mut editor, "Show Project");
        let target = "Save before opening Rover in a new tab";
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !frame(&ctx, &mut editor, vec![]).contains_key(target) {
            assert!(
                std::time::Instant::now() < deadline,
                "Missing Rover in Project"
            );
            std::thread::yield_now();
        }
        click(&ctx, &mut editor, target);
        assert!(editor.untitled());
        assert_eq!(editor.document_tabs().len(), 1);
        assert!(editor.new_root.as_ref().unwrap().first_save);
        let destination = tempfile::tempdir().unwrap();
        let target = destination.path().canonicalize().unwrap().join("desk");
        editor
            .first_save(&target, "Desk".into(), true, false)
            .unwrap();
        assert_eq!(editor.active.as_ref().unwrap(), &target.join("system.xml"));
        let tabs = editor.document_tabs();
        assert_eq!(tabs.len(), 2);
        assert!(
            tabs.iter()
                .all(|tab| !tab.draft && tab.path.starts_with(&target))
        );
        editor.request(Intent::Quit);
        assert!(editor.quit);
        assert!(!scratch.exists());
    }

    #[test]
    fn closing_a_second_starter_never_exposes_scratch_paths_or_an_empty_history_step() {
        use crate::ui_qualification as ui;
        let local = state::state_directory().join("untitled");
        std::fs::create_dir_all(&local).unwrap();
        let working = tempfile::tempdir_in(local).unwrap();
        let starter = || {
            crate::setup::starter::instantiate(working.path())
                .unwrap()
                .canonicalize()
                .unwrap()
        };
        let first = starter();
        let second = starter();
        let mut editor = Editor::testing(DocumentSession::open_independent(&first).unwrap());
        editor.open_in_tab(Intent::Open(second.clone())).unwrap();
        let ctx = ui::context();
        let labels = ui::frame(&ctx, &mut editor, Vec::new());
        assert!(labels.contains_key("Close Draft 1 · First room"));
        assert!(labels.contains_key("Close Draft 2 · First room"));
        assert!(!labels.keys().any(|label| label.contains("scenario.xml")));
        crate::workbench::activity::navigate_entity_history(&mut editor, false).unwrap();
        assert_eq!(editor.active.as_ref(), Some(&first));
        crate::workbench::activity::navigate_entity_history(&mut editor, true).unwrap();
        assert_eq!(editor.active.as_ref(), Some(&second));
        editor.close_document_tab(&second);
        assert!(editor.navigation.previous_root().is_none());
        assert_eq!(editor.active.as_ref(), Some(&first));
        assert!(ui::frame(&ctx, &mut editor, Vec::new()).contains_key("Close First room"));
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
        editor.browse_recents();
        assert!(editor.session.is_none());
        editor.request(Intent::Open(component));
        assert_eq!(editor.session.as_ref().unwrap().root().digest(), revision);
        assert!(editor.dirty());
        assert_eq!(editor.document_tabs().len(), 2);
    }

    #[test]
    fn browsing_recents_keeps_an_in_context_design_reachable() {
        let directory = tempfile::tempdir().unwrap();
        let uid = DefinitionUid::from_bytes(*uuid::Uuid::new_v4().as_bytes()).unwrap();
        let mut system =
            DocumentSession::create(directory.path(), Kind::System, uid, "Rig").unwrap();
        system.save().unwrap();
        let mut editor = Editor::testing(system);
        crate::assembly_ui::create_internal_component(&mut editor);
        assert!(editor.design_draft.is_some(), "{:?}", editor.error);
        let component = editor.active.clone();
        editor.browse_recents();
        assert_eq!(editor.active, component);
        assert!(editor.design_draft.is_some());
        assert!(editor.session.is_some());
    }

    #[test]
    fn first_save_identifies_an_unsaved_link_and_returns_to_the_same_room_after_review() {
        use crate::ui_qualification as ui;
        let temp = tempfile::tempdir().unwrap();
        let uid = DefinitionUid::from_bytes(*uuid::Uuid::new_v4().as_bytes()).unwrap();
        let mut component =
            DocumentSession::create(temp.path(), Kind::Component, uid, "Wheel").unwrap();
        let wheel = component.entry.clone();
        component
            .apply(
                &wheel,
                &[Edit::AddSolid(crate::construction::new_solid(
                    Geometry::Box([0.1; 3]),
                ))],
            )
            .unwrap();
        component.save().unwrap();
        let original = component.root().digest();
        let mut editor = Editor::testing(component);
        editor.new_scenario_from_active();
        let room = editor.active.clone().unwrap();
        assert_ne!(room, wheel);
        assert!(editor.untitled());
        editor.apply(&[Edit::RenameRoot("My room".into())]).unwrap();
        let revision = editor.document().unwrap().digest();
        editor.view.distance = 2.5;
        let view = editor.view.clone();
        editor.open_in_tab(Intent::Open(wheel.clone())).unwrap();
        editor
            .apply(&[Edit::RenameRoot("Reviewed wheel".into())])
            .unwrap();
        let changed = editor.document().unwrap().digest();
        assert_ne!(original, changed);
        editor.open_in_tab(Intent::Open(room.clone())).unwrap();
        assert_eq!(
            editor.resolved.as_ref().unwrap().definitions[&wheel]
                .document
                .digest(),
            original
        );
        assert!(editor.view == view);
        editor.save_work().unwrap();
        let ctx = ui::context();
        assert!(
            editor
                .new_root
                .as_ref()
                .unwrap()
                .saved_links
                .iter()
                .any(|link| link.path == wheel && link.review_tab.as_ref() == Some(&wheel))
        );
        let labels = ui::frame(&ctx, &mut editor, vec![]);
        assert!(labels.contains_key("Wheel · Unsaved edits"));
        assert!(labels.contains_key("Save without linked edits"));
        let draft = editor.new_root.as_mut().unwrap();
        draft.name = "Studio session".into();
        draft.parent_location = temp.path().display().to_string();
        draft.update_location();
        let wanted = draft.destination().unwrap();
        ui::click(&ctx, &mut editor, "Review edits");
        assert!(editor.new_root.is_none());
        assert_eq!(editor.active.as_ref(), Some(&wheel));
        assert_eq!(editor.document().unwrap().digest(), changed);
        assert!(editor.source_dirty());
        editor.save().unwrap();
        editor.open_in_tab(Intent::Open(room.clone())).unwrap();
        assert!(editor.view == view);
        assert_eq!(editor.document().unwrap().digest(), revision);
        assert!(editor.source_dirty());
        assert_eq!(
            editor.resolved.as_ref().unwrap().definitions[&wheel]
                .document
                .digest(),
            changed
        );
        editor.save_work().unwrap();
        assert_eq!(
            editor.new_root.as_ref().unwrap().destination().unwrap(),
            wanted
        );
        assert!(editor.new_root.as_ref().unwrap().focus_name);
        let labels = ui::frame(&ctx, &mut editor, vec![]);
        assert!(!labels.contains_key("Review edits"));
        assert!(!labels.contains_key("Wheel · Unsaved edits"));
        assert!(!labels.contains_key("Save without linked edits"));
        assert!(ctx.text_edit_focused());
        assert!(
            editor
                .new_root
                .as_ref()
                .unwrap()
                .saved_links
                .iter()
                .any(|link| link.path == wheel && link.review_tab.is_none())
        );
        editor.new_root = None;
        let dest = temp.path().join("saved");
        assert!(
            editor
                .first_save(&dest, "My room".into(), false, false)
                .is_err()
        );
        assert_eq!(editor.active.as_ref(), Some(&room));
        assert_eq!(editor.document().unwrap().digest(), revision);
        assert!(editor.source_dirty());
        editor
            .first_save(&dest, "My room".into(), true, false)
            .unwrap();
        assert_ne!(editor.active.as_ref(), Some(&room));
        assert_eq!(editor.document_tabs().len(), 2);
        assert!(editor.view == view);
        let reopened = crate::resolution::resolve(dest.join("scenario.xml")).unwrap();
        reopened.require_valid().unwrap();
        assert_eq!(reopened.definitions[&wheel].document.digest(), changed);
        assert!(!reopened.definitions[&wheel].editable);
    }

    #[test]
    fn linked_rooms_and_successfully_saved_copies_release_their_scratch_files() {
        let temp = tempfile::tempdir().unwrap();
        let uid = DefinitionUid::from_bytes(*uuid::Uuid::new_v4().as_bytes()).unwrap();
        let mut part = DocumentSession::create(temp.path(), Kind::Component, uid, "Wheel").unwrap();
        let original = part.entry.clone();
        part.apply(
            &original,
            &[Edit::AddSolid(crate::construction::new_solid(
                Geometry::Box([0.1; 3]),
            ))],
        )
        .unwrap();
        part.save().unwrap();
        let mut editor = Editor::testing(part);
        editor.new_scenario_from_active();
        let linked = editor.session.as_ref().unwrap().package.clone();

        editor.open_in_tab(Intent::Open(original.clone())).unwrap();
        editor
            .apply(&[Edit::RenameRoot("Blue wheel".into())])
            .unwrap();
        editor.new_scenario_from_active();
        let staged = editor.session.as_ref().unwrap().package.clone();
        assert_ne!(linked, staged);
        assert!(staged.join("component.xml").is_file(), "{:?}", editor.error);
        let destination = temp.path().join("independent");
        editor
            .first_save(&destination, "Independent".into(), true, false)
            .unwrap();
        editor.open_in_tab(Intent::Open(original.clone())).unwrap();
        assert!(editor.source_dirty());
        editor.save().unwrap();
        editor.request(Intent::Quit);
        assert!(editor.quit, "{:?}", editor.error);
        assert!(!linked.exists(), "linked setup left a temporary package");
        assert!(!staged.exists(), "saved copy left a temporary package");
        assert!(original.is_file());
        let room = crate::resolution::resolve(destination.join("scenario.xml")).unwrap();
        room.require_valid().unwrap();
        assert!(
            room.definitions
                .values()
                .any(|d| d.editable && d.document.header().name == "Blue wheel")
        );
        assert!(!room.definitions.contains_key(&original));
    }

    #[test]
    fn scenario_routes_share_setup_and_save_linked_sources_in_schema_one() {
        let directory = tempfile::tempdir().unwrap();
        let uid = || DefinitionUid::from_bytes(*uuid::Uuid::new_v4().as_bytes()).unwrap();
        let mut component =
            DocumentSession::create(directory.path(), Kind::Component, uid(), "Wheel").unwrap();
        component
            .apply(
                &component.entry.clone(),
                &[Edit::AddSolid(crate::construction::new_solid(
                    crate::source::Geometry::Box([0.1; 3]),
                ))],
            )
            .unwrap();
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
        let room = phoxal_tooling::project::Project::open(&target)
            .expect("A linked room must support placing Library parts on an owned chassis");
        assert_eq!(room.entry, resolved.entry);
        assert_eq!(room.definitions, std::slice::from_ref(&room.entry));
        assert!(room.library.is_none());
    }

    #[test]
    fn a_standalone_camera_check_owns_its_board_in_the_new_room_only() {
        let path =
            crate::test_data::path("library/components/sensing/realsense-d435/component.xml");
        let before = std::fs::read(&path).unwrap();
        let mut editor = Editor::testing(DocumentSession::open(&path).unwrap());
        editor.new_scenario_from_active();
        let root = editor.resolved.as_ref().unwrap();
        assert_eq!(root.root().kind(), Kind::Scenario, "{:?}", editor.error);
        root.require_valid().unwrap();
        let board = root
            .root()
            .definition()
            .children()
            .iter()
            .find(|child| child.id.as_str() == "camera_target")
            .expect("temporary target");
        assert!(matches!(
            board.placement,
            crate::source::Placement::Fixed(_)
        ));
        let crate::source::Reference::Owned(file) = &board.reference else {
            panic!("target must be local")
        };
        let project = phoxal_tooling::project::Project::open(&root.package).unwrap();
        assert!(project.definitions.contains(&root.package.join(file)));
        assert_eq!(std::fs::read(path).unwrap(), before);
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
        let project = phoxal_tooling::project::Project::open(&root.package)
            .expect("The room must own its simulation-only files");
        let owned = root
            .definitions
            .values()
            .filter(|source| source.editable)
            .map(|source| source.path.clone())
            .collect::<std::collections::BTreeSet<_>>();
        assert_eq!(
            project
                .definitions
                .into_iter()
                .collect::<std::collections::BTreeSet<_>>(),
            owned
        );
        assert!(owned.len() >= 3);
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
