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
    write_owner: Option<AuthoringLease>,
    resolved: Option<ResolvedRoot>,
    active: Option<PathBuf>,
    occurrence: Vec<InstanceId>,
    history: Vec<Visit>,
    source_return: Option<Visit>,
    scenario_return: Option<(Visit, crate::run::Controller)>,
    pending_frame: Option<crate::viewport::PendingFrame>,
    resize_frame: Option<crate::viewport::ResizeFrame>,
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
}

#[derive(Default)]
pub(super) struct Tabs {
    parked: Vec<Tab>,
    order: Vec<PathBuf>,
}

pub(crate) struct TabLabel {
    pub path: PathBuf,
    pub name: String,
    pub active: bool,
    pub dirty: bool,
    pub kind: Kind,
    pub run_status: Option<&'static str>,
}

impl Editor {
    pub(crate) fn document_tabs(&mut self) -> Vec<TabLabel> {
        self.register_active_tab();
        let active = self.session.as_ref();
        self.tabs
            .order
            .iter()
            .filter_map(|path| {
                let current = active.is_some_and(|session| &session.entry == path);
                let session = if current {
                    active
                } else {
                    self.tabs
                        .parked
                        .iter()
                        .find(|tab| &tab.entry == path)
                        .and_then(|tab| tab.workspace.session.as_ref())
                }?;
                let run = if current {
                    &self.run
                } else {
                    &self
                        .tabs
                        .parked
                        .iter()
                        .find(|tab| &tab.entry == path)?
                        .workspace
                        .run
                };
                let run_status = if run.preparing {
                    Some("Preparing")
                } else {
                    match run.state.mode {
                        crate::run::Mode::Running => Some("Running"),
                        crate::run::Mode::Paused => Some("Paused"),
                        _ => None,
                    }
                };
                Some(TabLabel {
                    path: path.clone(),
                    name: session.root().header().name.clone(),
                    active: current,
                    dirty: state::dirty(session),
                    kind: session.root().kind(),
                    run_status,
                })
            })
            .collect()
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
        if let Some(session) = &self.session
            && !self.tabs.order.contains(&session.entry)
        {
            self.tabs.order.push(session.entry.clone());
        }
    }

    pub(super) fn replace_tab_entry(&mut self, from: &Path, to: PathBuf) {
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
        let workspace = Workspace::park(self);
        self.tabs.parked.push(Tab {
            entry,
            workspace,
            view,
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
            self.preferences.opened(session.entry.clone());
        }
        if let Err(error) = self.refresh() {
            self.fail(error);
        }
        self.revision = self.revision.wrapping_add(1);
        true
    }

    pub(super) fn open_in_tab(&mut self, intent: Intent) -> Result<(), String> {
        let entry = intent.open_path().cloned();
        let previous = self.session.as_ref().map(|session| session.entry.clone());
        if entry.is_some() && entry == previous {
            return Ok(());
        }
        self.park_tab()?;
        if entry.as_ref().is_some_and(|path| self.restore_tab(path)) {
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

    pub(crate) fn close_clean_parked_tab(&mut self, entry: &Path) {
        if self.tab_navigation_allowed().is_err() {
            return;
        }
        let Some(index) = self.tabs.parked.iter().position(|tab| {
            tab.entry == entry
                && tab
                    .workspace
                    .session
                    .as_ref()
                    .is_some_and(|session| !state::dirty(session))
        }) else {
            return;
        };
        self.tabs.parked.remove(index);
        self.tabs.order.retain(|path| path != entry);
    }

    pub(super) fn after_tab_closed(&mut self, path: &Path) {
        self.tabs.order.retain(|entry| entry != path);
        if let Some(entry) = self.tabs.parked.last().map(|tab| tab.entry.clone()) {
            self.restore_tab(&entry);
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
