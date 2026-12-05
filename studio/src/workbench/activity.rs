use super::*;
mod empty;
mod navigation;
pub(crate) use navigation::DESIGN_KINDS;
pub(super) use navigation::{open_authored_target, open_test_target, project_manifest};

#[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub(super) enum Activity {
    #[default]
    Design,
    Develop,
    Test,
}

#[derive(Default)]
pub(crate) struct State {
    selected: Activity,
    locations: std::collections::BTreeMap<Activity, navigation::Location>,
    pub(super) test_tray: super::test_tray::State,
    pub(super) test_targets: Option<super::test_targets::Targets>,
    pub(super) simulation_scene: Option<super::free_simulation::SceneChoice>,
    #[cfg(unix)]
    pub(super) hardware: super::test_hardware::State,
    #[cfg(unix)]
    in_hardware: bool,
    pub(super) maximized: bool,
    pub(super) camera_history: super::navigation::History,
    pub(super) develop: super::develop::State,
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

    /// Explicitly opening a definition enters its editor. A rail switch keeps its own destination.
    pub(crate) fn opened_definition(&mut self, kind: Kind) {
        if !self.selected.kinds().contains(&kind) {
            self.selected = Activity::initial(kind);
        }
    }
}

pub(crate) fn design_active(editor: &Editor) -> bool {
    Activity::current(editor) == Activity::Design
}

pub(crate) fn test_active(editor: &Editor) -> bool {
    Activity::current(editor) == Activity::Test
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

pub(super) fn hardware_active(_editor: &Editor) -> bool {
    #[cfg(unix)]
    {
        test_active(_editor) && _editor.activity.in_hardware
    }
    #[cfg(not(unix))]
    {
        false
    }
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

pub(crate) fn show_test(editor: &mut Editor) {
    Activity::Test.select(editor);
}

impl Activity {
    const ALL: [Self; 3] = [Self::Design, Self::Develop, Self::Test];

    pub(super) fn current(editor: &Editor) -> Self {
        editor.activity.selected
    }

    fn initial(kind: Kind) -> Self {
        match kind {
            Kind::Component | Kind::System => Self::Design,
            Kind::Behavior => Self::Develop,
            Kind::Scene | Kind::Scenario => Self::Test,
        }
    }

    pub(super) fn has_model(self, editor: &Editor) -> bool {
        match self {
            Self::Design => workspace(editor) && !crate::scenario_ui::visual_active(editor),
            Self::Develop => false,
            Self::Test => {
                !hardware_active(editor)
                    && (scene::active(editor) || crate::scenario_ui::visual_active(editor))
            }
        }
    }

    pub(super) fn needs_project_target(self, editor: &Editor) -> bool {
        self != Self::Test
            && navigation::project_manifest(editor).is_some()
            && editor
                .document()
                .is_some_and(|doc| !self.kinds().contains(&doc.kind()))
    }

    pub(super) fn select(self, editor: &mut Editor) {
        let previous = Self::current(editor);
        if self != previous
            && (editor.design_draft.is_some()
                || crate::construction::sketch::active(editor)
                || crate::construction::import_active(editor)
                || super::hardware_navigation_allowed(editor).is_err())
        {
            return;
        }
        editor.activity.selected = self;
        let current = Self::current(editor);
        if current != previous {
            if current == Self::Develop && crate::assembly_ui::dismiss_clean_occurrence(editor) {
                object_editor::selection_clicked(editor);
            }
            editor.revision = editor.revision.wrapping_add(1);
        }
    }

    pub(super) fn switch_to(self, editor: &mut Editor) {
        if self != Self::Design && super::design_setting_geometry::active(editor) {
            if self == Self::Develop {
                super::design_setting_geometry::finish(editor);
                return;
            }
            super::design_setting_geometry::dismiss(editor);
        }
        if let Err(error) = navigation::switch_to(editor, self) {
            editor.fail(error);
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Design => "Design",
            Self::Develop => "Develop",
            Self::Test => "Test",
        }
    }

    fn description(self) -> &'static str {
        match self {
            Self::Design => "Design Components, assemblies and Scene placement.",
            Self::Develop => "Compose software, configure Drivers and validate the System.",
            Self::Test => "Simulate a Scene, run a Scenario, or test a Development Host.",
        }
    }

    fn icon(self) -> Icon {
        match self {
            Self::Design => Icon::Solid,
            Self::Develop => Icon::Driver,
            Self::Test => Icon::Experiment,
        }
    }
}

/// Keep navigation hit targets and keyboard behavior independent from form-button decoration.
fn rail_item(
    ui: &mut egui::Ui,
    activity: Activity,
    selected: bool,
    enabled: bool,
) -> egui::Response {
    let response = ui.add_enabled(
        enabled,
        egui::Button::new("")
            .frame(false)
            .min_size(egui::vec2(ui.available_width(), 64.)),
    );
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::Button,
            enabled,
            selected,
            activity.label(),
        )
    });
    let rect = response.rect;
    let surface = rect.shrink2(egui::vec2(4., 0.));
    if selected || response.hovered() {
        ui.painter().rect_filled(
            surface,
            4.,
            if selected {
                theme::SELECTED.color()
            } else {
                theme::HOVER.color()
            },
        );
    }
    if selected {
        let stripe = egui::Rect::from_center_size(
            egui::pos2(rect.left() + 1.5, rect.center().y),
            egui::vec2(3., 44.),
        );
        ui.painter().rect_filled(stripe, 1.5, theme::ACCENT.color());
    }
    let ink = if !enabled {
        theme::DISABLED.color()
    } else if selected {
        theme::ACCENT.color()
    } else {
        theme::SECONDARY.color()
    };
    ui::icons::paint_sized(
        ui.painter(),
        egui::pos2(rect.center().x, rect.top() + 22.),
        activity.icon(),
        ink,
        20.,
    );
    ui.painter().text(
        egui::pos2(rect.center().x, rect.top() + 44.),
        egui::Align2::CENTER_CENTER,
        activity.label(),
        egui::FontId::proportional(12.),
        ink,
    );
    if response.has_focus() {
        theme::focus_field(ui, surface.shrink(1.), 4);
    }
    response
}

pub(super) fn bar(root: &mut egui::Ui, editor: &mut Editor) -> Activity {
    let mut activity = Activity::current(editor);
    let editing_sketch = crate::construction::sketch::active(editor);
    let editing_component = editor.design_draft.is_some();
    let importing = crate::construction::import_active(editor);
    let hardware_locked = super::hardware_navigation_allowed(editor).is_err();
    egui::Panel::left("activity-bar")
        .exact_size(76.)
        .frame(widgets::surface::Surface::Chrome.frame())
        .show(root, |ui| {
            ui.spacing_mut().item_spacing.y = 4.;
            for option in Activity::ALL {
                let selected = activity == option;
                let enabled = selected
                    || !(editing_sketch || editing_component || importing || hardware_locked);
                let response = ui
                    .push_id(option, |ui| rail_item(ui, option, selected, enabled))
                    .inner;
                let response = if hardware_locked && !selected {
                    response.on_disabled_hover_text(
                        "Stop the hardware test before switching workspaces.",
                    )
                } else if editing_component && !selected {
                    response.on_disabled_hover_text(crate::app::DESIGN_DRAFT_FINISH)
                } else if editing_sketch && !selected {
                    response.on_disabled_hover_text("Finish or cancel the current sketch.")
                } else if importing && !selected {
                    response.on_disabled_hover_text("Finish or cancel the geometry import.")
                } else {
                    response.on_hover_text(option.description())
                };
                if response.clicked() && !selected {
                    option.switch_to(editor);
                    activity = Activity::current(editor);
                    ui.ctx().request_repaint();
                }
            }
        });
    activity
}

pub(super) fn test_destinations(_root: &mut egui::Ui, _editor: &mut Editor, _activity: Activity) {
    #[cfg(unix)]
    if _activity == Activity::Test {
        let editor = _editor;
        egui::Panel::top("test-destinations")
            .frame(
                widgets::surface::Surface::Chrome
                    .frame()
                    .inner_margin(egui::Margin::symmetric(12, 0)),
            )
            .show(_root, |ui| {
                ui.allocate_ui_with_layout(
                    egui::vec2(ui.available_width(), 40.),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        let id = ui.make_persistent_id("test-mode");
                        let current = usize::from(editor.activity.in_hardware);
                        let choice = ui
                            .add_enabled_ui(
                                super::hardware_navigation_allowed(editor).is_ok(),
                                |ui| {
                                    widgets::tabs::inline(
                                        ui,
                                        id,
                                        current,
                                        &[("Simulation", "Simulation"), ("Hardware", "Hardware")],
                                    )
                                },
                            )
                            .inner;
                        match choice {
                            Some(1) if current == 0 => {
                                if let Err(error) = crate::run_ui::release_viewport(editor) {
                                    editor.fail(error);
                                    return;
                                }
                                crate::scenario_ui::park_for_workspace(editor);
                                editor.activity.in_hardware = true;
                            }
                            Some(0) if current == 1 => {
                                editor.activity.in_hardware = false;
                                crate::scenario_ui::resume_for_workspace(editor);
                            }
                            _ => (),
                        }
                    },
                );
            });
    }
}

pub(super) fn content(ui: &mut egui::Ui, editor: &mut Editor, activity: Activity) {
    let Some(doc) = editor.document() else {
        return;
    };
    if activity.needs_project_target(editor) {
        empty::show(ui, editor, activity);
        return;
    }
    if activity == Activity::Test
        && doc.kind().is_assembly()
        && !editor.has_scene_return()
        && !editor.has_preview_return()
    {
        egui::ScrollArea::vertical().show(ui, |ui| {
            super::free_simulation::show(ui, editor);
            if navigation::project_manifest(editor).is_some() {
                ui.add_space(theme::GAP * 3.);
                super::test_targets::landing(ui, editor, true);
            }
        });
        return;
    }
    if activity == Activity::Test && navigation::project_manifest(editor).is_some() {
        super::test_targets::landing(ui, editor, false);
        return;
    }
    egui::ScrollArea::vertical().show(ui, |ui| {
        ui.set_max_width(620.);
        ui.heading(&doc.header().name);
        ui.weak(doc.kind().label());
        ui.add_space(12.);
        match (activity, doc.kind()) {
            (Activity::Develop, Kind::Behavior) => {
                if widgets::button::icon_action(
                    ui,
                    Icon::FileCode,
                    "Open Code…",
                    widgets::Action::Ordinary,
                    editor.editable() && !crate::code_editor::launching(editor),
                )
                .on_disabled_hover_text("Open Code is available for an editable Behavior.")
                .clicked()
                    && let Some(owner) = editor.active.clone()
                    && let Err(error) = crate::code_editor::open(
                        editor,
                        &owner,
                        &owner.with_file_name("Cargo.toml"),
                    )
                {
                    editor.fail(error);
                }
            }
            (Activity::Develop, Kind::Component) => {
                system::component_development(ui, editor, &doc);
            }
            (Activity::Design | Activity::Develop, kind) if kind.is_world() => {
                world_sources(ui, editor, activity);
            }
            (Activity::Test, kind) if kind.is_assembly() => {
                if editor.has_scene_return() || editor.has_preview_return() {
                    ui.label("Return to the Scene to continue its simulation or Scenario.");
                } else {
                    ui.label(
                        "Use Open Simulation in Design for a temporary setup, or create a repeatable Scenario.",
                    );
                }
            }
            _ => {
                let (message, action) = match activity {
                    Activity::Design => (
                        "Open a Component or System to design its assembly.",
                        "Open Definition…",
                    ),
                    Activity::Develop => (
                        "Open a Component, System, or Behavior to develop.",
                        "Open Definition…",
                    ),
                    Activity::Test => (
                        "Open a Scene or Scenario to start a simulation or test.",
                        "Open Scene or Scenario…",
                    ),
                };
                ui.label(message);
                if ui.button(action).clicked() {
                    editor.picker(PickerPurpose::Open);
                }
            }
        }
    });
}

fn world_sources(ui: &mut egui::Ui, editor: &mut Editor, activity: Activity) {
    if crate::scenario_ui::visual_active(editor) {
        ui.label("Return to Scenario setup in Test to open an authored definition.");
        return;
    }
    let sources = editor
        .resolved
        .as_ref()
        .into_iter()
        .flat_map(|root| {
            root.occurrences.iter().filter_map(|occurrence| {
                let [id] = occurrence.path.instances.as_slice() else {
                    return None;
                };
                let definition = &root.definitions.get(&occurrence.source)?.document;
                definition.kind().is_assembly().then(|| {
                    (
                        id.clone(),
                        definition.kind(),
                        definition.header().name.clone(),
                    )
                })
            })
        })
        .collect::<Vec<_>>();
    if sources.is_empty() {
        ui.label("This Scene has no participants with a development context yet.");
        if ui.button("Open Scene in Design").clicked() {
            Activity::Design.switch_to(editor);
        }
        return;
    }
    ui.label("Choose a participant to work on its software.");
    ui.add_space(8.);
    for (id, kind, name) in sources {
        let label = format!("{name} · {}", id.as_str());
        if widgets::button::icon_action(
            ui,
            Icon::definition(kind),
            &label,
            widgets::Action::Ordinary,
            true,
        )
        .clicked()
        {
            match editor.enter(&id) {
                Ok(()) => activity.select(editor),
                Err(error) => editor.fail(error),
            }
            break;
        }
    }
}
