use super::*;
mod entities;
#[cfg(target_os = "macos")]
pub(crate) use explorer::{
    available as project_panel_available, toggle_visibility as toggle_project,
    visible as project_panel_visible,
};
pub(super) mod explorer;
mod navigation;
pub(super) use entities::{
    activity_rail, can_browse, history_shortcut, move_history, navigation_blocker,
    related_entities, scoped_history,
};
pub(crate) use navigation::{
    DESIGN_KINDS, EntityNavigation, EntityVisit, navigate_entity_history, open_occurrence,
};
pub(super) use navigation::{open_authored_target, open_entity, open_root, project_manifest};

#[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub(super) enum Activity {
    #[default]
    Design,
    Wiring,
    Setup,
    Hardware,
}

pub(crate) fn open_design_label(kind: Kind) -> &'static str {
    match kind {
        Kind::System => "Open in Assemble",
        Kind::Component => "Open in Design",
        Kind::Scene | Kind::Scenario => "Open room",
        Kind::Behavior => "Open in Wiring",
    }
}

#[derive(Default)]
pub(crate) struct State {
    selected: Activity,
    explorer_focus: Option<Kind>,
    pub(super) dashboard: super::dashboard::State,
    pub(super) analysis_tray: super::analysis_tray::State,
    #[cfg(unix)]
    pub(super) hardware: super::test_hardware::State,
    #[cfg(unix)]
    pub(super) component_hardware: super::test_hardware::Benches,
    #[cfg(unix)]
    pub(super) component_hardware_picker:
        Option<crate::preparation::Job<Option<std::path::PathBuf>>>,
    pub(super) maximized: bool,
    pub(super) camera_history: super::navigation::History,
    pub(super) panels: super::workspace::Panels,
    pub(super) devices: super::devices::State,
    pub(super) setting_geometry: Option<super::design_setting_geometry::Task>,
    pub(super) design_targets: Option<super::design_targets::Targets>,
    pub(super) component_properties: Option<super::component_properties::Target>,
    pub(super) design_overlay: super::design_overlay::State,
    pub(super) solid_visibility: super::solid_visibility::State,
    pub(super) search: Option<super::search::Search>,
}

impl State {
    pub(crate) fn for_source(kind: Kind) -> Self {
        Self {
            selected: Activity::initial(kind),
            ..Self::default()
        }
    }

    /// Entering another definition ends any file inspection. Keep the current
    /// activity only when it belongs to the new definition.
    pub(crate) fn opened_definition(&mut self, kind: Kind) {
        self.panels.preview = None;
        self.selected = self.selected.for_kind(kind);
    }
}

pub(crate) fn design_active(editor: &Editor) -> bool {
    Activity::current(editor) == Activity::Design
}

pub(crate) fn authoring_active(editor: &Editor) -> bool {
    design_active(editor)
        || (setup_active(editor) && scene::active(editor) && scene::authoring_setup(editor))
}

pub(crate) fn setup_active(editor: &Editor) -> bool {
    Activity::current(editor) == Activity::Setup
}

#[cfg(unix)]
pub(crate) fn retained_hardware_candidate(
    editor: &Editor,
    system: &std::path::Path,
) -> Option<(
    std::sync::Arc<crate::powered::build::hardware::Candidate>,
    Option<std::sync::Arc<phoxal_host::management::hardware::TestReport>>,
)> {
    let hardware = &editor.activity.hardware;
    let candidate = hardware
        .candidate
        .as_ref()
        .filter(|candidate| candidate.root.entry == system)?;
    let report = hardware
        .test_report
        .as_ref()
        .filter(|report| report.candidate_sha256 == candidate.bundle.staged().id())
        .cloned();
    Some((candidate.clone(), report))
}

pub(super) fn hardware_active(editor: &Editor) -> bool {
    cfg!(unix)
        && Activity::current(editor) == Activity::Hardware
        && entities::current_kind(editor).is_some_and(Kind::is_assembly)
}

pub(crate) fn show_design(editor: &mut Editor) {
    Activity::Design.select(editor);
}

pub(crate) fn captured_occurrence_is_current(
    root: &crate::resolution::ResolvedRoot,
    entry: &std::path::Path,
    captured: &crate::resolution::Occurrence,
) -> bool {
    root.entry == entry
        && root.occurrences.iter().any(|current| {
            !current.path.instances.is_empty()
                && current.path.instances == captured.path.instances
                && current.definition == captured.definition
                && current.source == captured.source
        })
}

pub(crate) fn open_captured_occurrence_in_design(
    editor: &mut Editor,
    entry: &std::path::Path,
    captured: &crate::resolution::Occurrence,
) -> Result<(), String> {
    navigation::open_authored_target(
        editor,
        Activity::Design,
        entry,
        &captured.path.instances,
        |root| {
            captured_occurrence_is_current(root, entry, captured)
                .then_some(())
                .ok_or_else(|| {
                    "This captured occurrence no longer matches the authored setup.".into()
                })
        },
    )
}

impl Activity {
    pub(super) fn current(editor: &Editor) -> Self {
        editor.activity.selected
    }

    pub(super) fn initial(kind: Kind) -> Self {
        entities::activities(kind)[0]
    }

    fn for_kind(self, kind: Kind) -> Self {
        if entities::activities(kind).contains(&self) {
            self
        } else {
            Self::initial(kind)
        }
    }

    pub(super) fn has_model(self, editor: &Editor) -> bool {
        match self {
            Self::Design => system::active(editor) && !crate::scenario_ui::visual_active(editor),
            Self::Wiring | Self::Hardware => false,
            Self::Setup => scene::active(editor) || crate::scenario_ui::visual_active(editor),
        }
    }

    pub(super) fn select(self, editor: &mut Editor) {
        let next = entities::current_kind(editor).map_or(self, |kind| self.for_kind(kind));
        if next == Self::current(editor)
            || editor.design_draft.is_some()
            || crate::construction::shaping_active(editor)
            || crate::construction::import_active(editor)
            || super::hardware_navigation_allowed(editor).is_err()
        {
            return;
        }
        super::clear_inspection(editor);
        editor.activity.selected = next;
        if next == Self::Wiring && crate::assembly_ui::dismiss_clean_occurrence(editor) {
            object_editor::selection_clicked(editor);
        }
        editor.revision = editor.revision.wrapping_add(1);
    }

    pub(super) fn switch_here(self, editor: &mut Editor) {
        if self != Self::Design && super::design_setting_geometry::active(editor) {
            if self == Self::Wiring {
                super::design_setting_geometry::finish(editor);
                return;
            }
            super::design_setting_geometry::dismiss(editor);
        }
        if let Err(error) = navigation::switch_here(editor, self) {
            editor.fail(error);
        }
    }
}

pub(super) fn behavior(ui: &mut egui::Ui, editor: &mut Editor) {
    let Some(doc) = editor.document().filter(|doc| doc.kind() == Kind::Behavior) else {
        return;
    };
    egui::ScrollArea::vertical().show(ui, |ui| {
        ui.set_max_width(620.);
        ui.heading(&doc.header().name);
        ui.colored_label(theme::document(doc.kind()).color(), doc.kind().label());
        ui.add_space(12.);
        ui.label("This Behavior runs as part of a System.");
        if ui.button("Open Code…").clicked()
            && let Some(owner) = editor.active.clone()
        {
            super::workspace::open_source(editor, &owner);
        }
    });
}
