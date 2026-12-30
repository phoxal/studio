//! Scene presentation. Initial placement and physical intervention retain their existing owners.
use super::*;
use crate::run::Mode;
use crate::source::{Placement, SceneReference};
mod assembly;
mod names;
pub(super) mod parts;
pub(super) use assembly::command as assembly_command;
#[cfg(test)]
mod qualification;

pub(super) fn active(editor: &Editor) -> bool {
    editor.document().is_some_and(|doc| doc.kind().is_world())
}
pub(crate) fn authoring_setup(editor: &Editor) -> bool {
    !crate::scenario_ui::visual_active(editor)
        && (!crate::run_ui::scene_visible(editor)
            || ((editor.run.state.mode == Mode::Stopped || editor.run.editing_start)
                && !editor.run.preparing
                && !editor.run.state.resetting))
}

pub(super) fn linked_scene(editor: &Editor) -> Option<(std::path::PathBuf, String)> {
    let document = editor.document()?;
    let Definition::Scenario(scenario) = document.definition() else {
        return None;
    };
    scenario.template.as_ref()?;
    let root = editor.resolved.as_ref()?;
    let path = &root.world.as_ref()?.environment_source;
    let source = root.definitions.get(path)?;
    (source.document.kind() == Kind::Scene)
        .then(|| (path.clone(), source.document.header().name.clone()))
}

pub(super) fn open_linked_scene(editor: &mut Editor, path: std::path::PathBuf) {
    editor.request(Intent::Open(path));
}

pub(crate) fn test_context(
    ui: &mut egui::Ui,
    root: Option<&crate::resolution::ResolvedRoot>,
    work_name: Option<&str>,
    document_name: &str,
) {
    let Some(root) = root else { return };
    let world = root.world.as_ref();
    let environment = root
        .scene_document()
        .filter(|_| world.is_some_and(|world| world.environment_source != root.entry))
        .map(|scene| scene.header().name.as_str());
    let primary = world.and_then(|world| world.primary.as_ref());
    let subject = primary.and_then(|id| {
        let occurrence = root
            .occurrences
            .iter()
            .find(|occurrence| occurrence.path.instances.as_slice() == std::slice::from_ref(id))?;
        let document = &root.definitions.get(&occurrence.source)?.document;
        Some((document.kind(), document.header().name.as_str()))
    });

    let (subject_role, short_subject_role) =
        if subject.is_some_and(|(kind, _)| kind == Kind::Component) {
            ("Component under test", "Component")
        } else {
            ("System under test", "System")
        };
    for (role, short_role, name, same_as_other) in [
        ("Scene", "Scene", environment, None),
        (
            subject_role,
            short_subject_role,
            subject.map(|(_, name)| name),
            environment,
        ),
    ] {
        let Some(name) = name else { continue };
        let label_width = ui.available_width() - 1. - 2. * ui.spacing().item_spacing.x;
        if label_width < 80. {
            break;
        }
        let label_width = label_width.min(256.);
        let full = format!("{role} · {name}");
        let compact_label = format!("{short_role} · {name}");
        let label =
            if work_name == Some(name) || name == document_name || same_as_other == Some(name) {
                let font = egui::TextStyle::Body.resolve(ui.style());
                let role_width = ui.fonts_mut(|fonts| {
                    fonts
                        .layout_no_wrap(role.into(), font, egui::Color32::WHITE)
                        .size()
                        .x
                });
                if role_width <= label_width {
                    role
                } else {
                    short_role
                }
            } else if label_width < 180. {
                &compact_label
            } else {
                &full
            };
        let (divider, _) = ui.allocate_exact_size(egui::vec2(1., 18.), egui::Sense::hover());
        ui.painter().vline(
            divider.center().x,
            divider.y_range(),
            egui::Stroke::new(1., theme::DIVIDER.color()),
        );
        ui.scope_builder(egui::UiBuilder::new(), |ui| {
            ui.set_max_width(label_width);
            ui.add(egui::Label::new(egui::RichText::new(label).weak()).truncate())
                .on_hover_text(&full);
        });
    }
}

fn import_mesh(ui: &mut egui::Ui, editor: &mut Editor, point: Option<[f64; 2]>) {
    if widgets::submenu::command(
        ui,
        Icon::Folder,
        if point.is_some() {
            "Import GLB here…"
        } else {
            "Import GLB…"
        },
        "",
        crate::scene_ui::can_add_part(editor),
        "Preview a chassis or an object from a GLB mesh. You can also drop the file on the room.",
    ) {
        crate::construction::begin_import_at(editor, point);
        ui.close();
    }
}

pub(super) fn system_add(ui: &mut egui::Ui, editor: &mut Editor) {
    let ready = crate::scene_ui::can_add_part(editor);
    ui.add_enabled_ui(ready, |ui| {
        widgets::submenu::section(ui, "Parts and robots");
        let chassis = crate::scene_ui::RoomPart::Chassis;
        if widgets::submenu::command(
            ui,
            Icon::System,
            chassis.label(),
            "",
            editor.editable(),
            "Place a chassis and open it to add motors, sensors and other parts.",
        ) {
            if let Err(error) = chassis.begin(editor) {
                editor.fail(error);
            }
            ui.close();
        }
        import_mesh(ui, editor, None);
        system::design_component(ui, editor);
        if widgets::submenu::command(
            ui,
            Icon::Tags,
            "From Library…",
            "",
            editor.editable(),
            "Choose a part or robot from the Library.",
        ) {
            crate::library_ui::open(editor, crate::library_ui::Mode::AddToRoom);
            ui.close();
        }
        if widgets::submenu::command(
            ui,
            Icon::Folder,
            "From File…",
            "",
            editor.editable(),
            "Choose a saved component or robot and preview its placement.",
        ) {
            crate::assembly_ui::use_existing(editor);
            ui.close();
        }
        widgets::submenu::section(ui, "Simple objects");
        if editor
            .document()
            .is_some_and(|doc| doc.kind() == Kind::Scene)
            && widgets::submenu::command(
                ui,
                Icon::Transform,
                "Add Frame…",
                "",
                editor.editable(),
                "Mark a position and orientation in the scene.",
            )
        {
            crate::scene_ui::frame::open(editor, None);
            ui.close();
        }
        if widgets::submenu::command(
            ui,
            Icon::Box,
            "Box",
            "",
            editor.editable(),
            "Place a box above the floor, then press Play to see it fall.",
        ) {
            if let Err(error) = crate::scene_ui::RoomPart::Box.begin(editor) {
                editor.fail(error);
            }
            ui.close();
        }
    })
    .response
    .on_disabled_hover_text("Apply or cancel the current edit before adding an object.");
}
pub(super) fn tools(ui: &mut egui::Ui, editor: &mut Editor) {
    if authoring_setup(editor) {
        return;
    }
    let compact = ui.available_width() < 245.;
    if super::viewport_commands::tool_button(ui,Icon::Select,"Select",
        "Click to inspect. Drag a loose object to pull it. Edit start changes its starting position.",
        !editor.run.grab_tool, true,compact).clicked()
    {
        if editor.run.grab_tool
            && matches!(editor.run.state.mode, Mode::Running | Mode::Paused)
            && let Err(e) = editor.run.grab(None)
        {
            editor.fail(e);
        }
        editor.run.grab_tool = false;
        editor.run.grabbed = None;
        spatial::cancel(editor);
    }
    if super::viewport_commands::tool_button(ui,Icon::Grab,"Grab",
        "Drag any movable body to pull it. Release to let go. When paused, step or resume to see the force.",
        editor.run.grab_tool,
        !editor.run.replay.active() && matches!(editor.run.state.mode, Mode::Running | Mode::Paused),
        compact).clicked()
    {
        spatial::cancel(editor);
        editor.run.grab_tool = !editor.run.grab_tool;
        if !editor.run.grab_tool {
            editor.run.grabbed = None;
            if let Err(e) = editor.run.grab(None) {
                editor.fail(e);
            }
        }
    }
}
pub(super) fn interaction_feedback(ui: &mut egui::Ui, editor: &Editor) {
    let paused = editor.run.state.mode == Mode::Paused;
    let observation = editor.run.state.observation.as_ref();
    let label = if editor.run.replay.active() {
        None
    } else if editor.run.preparing && editor.run.state.mode == Mode::Stopped {
        Some("Placement is locked during preparation".into())
    } else if editor.run.grab_tool {
        let target = editor
            .run
            .grab_target
            .as_ref()
            .zip(editor.run.state.prepared.as_ref());
        Some(if let Some((body, prepared)) = target {
            let name = observation
                .and_then(|observation| observation.runtime_bodies.get(body))
                .map_or_else(
                    || prepared.object_name(body),
                    |runtime| prepared.spawned_body_name(runtime),
                );
            let action = if prepared.fixed_solids.contains(body) {
                "Fixed to Scene"
            } else if editor.run.grabbed.is_some() && observation.is_some_and(|o| o.grab_pending) {
                if paused {
                    "Grab queued · Step or Resume"
                } else {
                    "Grab active · Release to let go"
                }
            } else if paused {
                "Drag, then Step or Resume"
            } else {
                "Drag to apply force"
            };
            format!("{name} · {action}")
        } else if paused {
            "Drag a body · Step or Resume to apply".into()
        } else {
            "Drag a body to apply force".into()
        })
    } else {
        crate::viewport::system_camera::following_name(editor).map(str::to_owned)
    };
    if let Some(label) = label
        && ui.available_width() >= 52.
    {
        let help = editor
            .run
            .grab_tool
            .then_some(editor.run.grab_target.as_ref())
            .flatten()
            .map_or_else(|| label.clone(), |body| format!("{label}\n{body}"));
        ui.add(egui::Label::new(label).truncate())
            .on_hover_text(help);
    }
}
pub(super) fn structure(ui: &mut egui::Ui, editor: &mut Editor) {
    shelf::sidebar(ui, editor, tree);
}

fn tree(ui: &mut egui::Ui, editor: &mut Editor) {
    let Some(authored) = editor.document() else {
        return;
    };
    widgets::tree::scroll(ui, "scene-structure", |ui| {
        let simple = matches!(authored.definition(), Definition::Scenario(setup)
            if setup.program.is_none() && setup.template.is_none() && setup.spawn_templates.is_empty());
        if !simple {
            environment_row(ui, editor, &authored);
            ui.add_space(8.);
        }
        if let Some(scene) = authored.definition().world() {
            super::structure::collection(
                ui,
                editor,
                &authored,
                "Materials",
                Some(crate::ui::material::add_menu),
                |ui, editor| crate::ui::material::structure_rows(ui, editor, &authored),
            );
            super::structure::collection(ui, editor, &authored, "Objects", None, |ui, editor| {
                for child in &scene.occurrences {
                    let id = ObjectId::new(child.id.as_str()).unwrap();
                    let status = if matches!(child.placement, Placement::Free) {
                        "Free"
                    } else {
                        "Fixed"
                    };
                    let kind = system::occurrence_context_in(
                        editor.resolved.as_ref(),
                        &editor.occurrence,
                        child,
                    )
                    .0;
                    object_row(
                        ui,
                        editor,
                        &authored,
                        &id,
                        kind.map_or(Icon::Box, Icon::definition),
                        status,
                    );
                    if editor.selected() == Some(&id)
                        && crate::scene_ui::placement_available(editor)
                        && !crate::scene_ui::spatial_task_open(editor)
                    {
                        ui.indent(id.as_str(), |ui| placement_summary(ui, editor, &id));
                    }
                }
            });
            super::structure::collection(
                ui,
                editor,
                &authored,
                "Frames",
                authoring_setup(editor).then_some(frame_add as fn(&mut egui::Ui, &mut Editor)),
                |ui, editor| {
                    for frame in &scene.frames {
                        object_row(ui, editor, &authored, &frame.id, Icon::Transform, "");
                        if editor.selected() == Some(&frame.id)
                            && crate::scene_ui::can_edit_placement(editor)
                            && !crate::scene_ui::spatial_task_open(editor)
                        {
                            ui.indent(&frame.id, |ui| {
                                if ui.button("Edit Frame…").clicked() {
                                    crate::scene_ui::frame::open(editor, Some(&frame.id));
                                }
                            });
                        }
                    }
                },
            );
        }
        if matches!(authored.definition(), Definition::Scenario(_)) {
            let objects = crate::run_ui::room_objects(editor);
            if objects.is_empty() && simple {
                ui.add_space(5.);
                ui.weak("No objects yet");
                ui.add_space(6.);
            } else if !objects.is_empty() {
                super::structure::collection(
                    ui,
                    editor,
                    &authored,
                    "Objects",
                    None,
                    |ui, editor| {
                        for object in objects.iter() {
                            ui.push_id(&object.id, |ui| {
                                object_entry(
                                    ui,
                                    editor,
                                    &object.id,
                                    &object.name,
                                    Icon::definition(object.kind),
                                    object.detail,
                                    &object.summary,
                                );
                                if editor.selected() == Some(&object.id)
                                    && crate::scene_ui::placement_available(editor)
                                    && !crate::scene_ui::spatial_task_open(editor)
                                {
                                    ui.indent("position", |ui| {
                                        placement_summary(ui, editor, &object.id)
                                    });
                                }
                            });
                        }
                    },
                );
            }
            linked_frames(ui, editor, &authored);
        }
        let tests = authored.kind() == Kind::Scenario;
        let resources = authoring_setup(editor);
        if tests || resources {
            ui.separator();
            ui.add_space(4.);
            let mut options = |ui: &mut egui::Ui| {
                if simple {
                    environment_row(ui, editor, &authored);
                }
                if tests {
                    crate::scenario_ui::structure(ui, editor);
                }
                if resources {
                    crate::integration_ui::resources(ui, editor);
                }
            };
            if simple {
                egui::CollapsingHeader::new("Room settings")
                    .id_salt(("room-settings", &authored.header().uid))
                    .show(ui, options);
            } else {
                options(ui);
            }
        }
    });
}

fn frame_add(ui: &mut egui::Ui, editor: &mut Editor) {
    if ui.button("Add Frame…").clicked() {
        crate::scene_ui::frame::open(editor, None);
        ui.close();
    }
}

fn linked_frames(ui: &mut egui::Ui, editor: &mut Editor, scenario: &crate::source::SourceDocument) {
    let Some(scene) = editor
        .resolved
        .as_ref()
        .and_then(|root| root.scene_document())
        .filter(|doc| {
            doc.definition()
                .world()
                .is_some_and(|scene| !scene.frames.is_empty())
        })
        .cloned()
    else {
        return;
    };
    super::structure::collection(ui, editor, scenario, "Scene Frames", None, |ui, _| {
        for frame in &scene.definition().world().expect("resolved Scene").frames {
            egui::CollapsingHeader::new(scene.object_name(&frame.id))
                .id_salt(&frame.id)
                .show(ui, |ui| {
                    widgets::inspector::readout(ui, "Frame ID", frame.id.as_str(), "");
                    widgets::inspector::vector(ui, "Position", "m", frame.pose.position);
                    let (x, y, z) = bevy::math::DQuat::from_array(frame.pose.rotation)
                        .to_euler(bevy::math::EulerRot::XYZ);
                    widgets::inspector::vector(
                        ui,
                        "Rotation XYZ",
                        "°",
                        [x.to_degrees(), y.to_degrees(), z.to_degrees()],
                    );
                });
        }
    });
}
fn environment_row(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    document: &crate::source::SourceDocument,
) {
    let can_edit = authoring_setup(editor) && editor.editable() && !editor.navigation_has_edit();
    let Definition::Scenario(scenario) = document.definition() else {
        let row = widgets::tree::TreeRow {
            label: "Environment",
            icon: Icon::Scene,
            icon_color: theme::SECONDARY.color(),
            selected: crate::scene_ui::environment_open(editor),
            muted: !can_edit,
        };
        if ui
            .add_enabled_ui(can_edit, |ui| row.show(ui))
            .inner
            .clicked()
        {
            editor.cancel_viewport_command();
            crate::scene_ui::open_environment(editor);
        }
        return;
    };
    let linked = linked_scene(editor);
    let name = linked
        .as_ref()
        .map(|(_, name)| name.as_str())
        .unwrap_or_else(|| {
            if scenario.template.is_some() {
                "Scene unavailable"
            } else {
                "Default ground"
            }
        });
    let detail = scenario
        .template
        .as_ref()
        .map(|link| match &link.reference {
            SceneReference::Local(path) => path.clone(),
            SceneReference::Library(alias) => editor
                .project_presentation
                .as_ref()
                .and_then(|presentation| presentation.project.as_ref()?.library_release.as_ref())
                .map_or_else(
                    || format!("Library Scene · {alias}"),
                    |release| format!("Library {} · {alias}\n{}", release.tag(), release.commit()),
                ),
        });
    widgets::surface::Surface::Inset.show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.weak("Environment");
        let label = ui.add(
            egui::Label::new(egui::RichText::new(name).font(ui::typography::semibold(14.)))
                .truncate(),
        );
        label.on_hover_text(detail.as_deref().unwrap_or(name));
        if linked.is_none()
            && let Some(reference) = &detail
        {
            ui.colored_label(theme::ERROR.color(), reference);
        }
        if editor.editable() {
            ui.add_space(4.);
            let change = widgets::button::dropdown_action(
                ui,
                Icon::Scene,
                if scenario.template.is_some() {
                    "Change Scene"
                } else {
                    "Choose environment"
                },
                widgets::Action::Ordinary,
                can_edit,
            )
            .on_disabled_hover_text(
                "Finish the current edit or stop the simulation to change this Scene.",
            );
            if change.clicked() {
                editor.cancel_viewport_command();
            }
            widgets::submenu::popup(&change, |ui| {
                if linked.is_some()
                    && widgets::submenu::command(
                        ui,
                        Icon::Settings,
                        "Environment settings",
                        "",
                        true,
                        "Inspect gravity, lighting, and the ground used in this setup.",
                    )
                {
                    editor.cancel_viewport_command();
                    crate::scene_ui::open_environment(editor);
                    ui.close();
                }
                if let Some((path, _)) = &linked
                    && widgets::submenu::command(
                        ui,
                        Icon::Scene,
                        "Open Scene",
                        "",
                        true,
                        "Open the environment as its own document.",
                    )
                {
                    open_linked_scene(editor, path.clone());
                    ui.close();
                }
                if scenario.template.is_some()
                    && widgets::submenu::command(
                        ui,
                        Icon::Scene,
                        "Use default ground",
                        "",
                        scenario.overrides.is_empty(),
                        if scenario.overrides.is_empty() {
                            "Remove the linked Scene."
                        } else {
                            "Remove Scenario placement overrides before unlinking the Scene."
                        },
                    )
                {
                    if let Err(error) = editor.apply(&[crate::source::Edit::ClearTemplate]) {
                        editor.fail(error);
                    }
                    ui.close();
                }
                if widgets::submenu::command(
                    ui,
                    Icon::Folder,
                    "Choose Scene File…",
                    "",
                    true,
                    "Use an existing Scene and its placements.",
                ) {
                    editor.picker(PickerPurpose::SceneTemplate);
                    ui.close();
                }
                if widgets::submenu::command(
                    ui,
                    Icon::Folder,
                    "Browse Library Scenes…",
                    "",
                    true,
                    "Use a reusable Scene from the Library.",
                ) {
                    crate::library_ui::open(editor, crate::library_ui::Mode::SceneTemplate);
                    ui.close();
                }
            });
        } else if let Some((path, _)) = &linked
            && widgets::button::icon_action(
                ui,
                Icon::Forward,
                "Open Scene",
                widgets::Action::Toolbar,
                super::activity::navigation_blocker(editor).is_none(),
            )
            .clicked()
        {
            open_linked_scene(editor, path.clone());
        }
    });
}

fn object_name(
    document: &crate::source::SourceDocument,
    graph: Option<&crate::assembly::Graph>,
    id: &ObjectId,
) -> String {
    let child = document
        .definition()
        .children()
        .iter()
        .find(|child| child.id.as_str() == id.as_str());
    child
        .and_then(|child| graph?.named_scope(std::slice::from_ref(&child.id)))
        .map_or_else(|| document.object_name(id), str::to_owned)
}

pub(super) fn object_row(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    document: &crate::source::SourceDocument,
    id: &ObjectId,
    icon: Icon,
    detail: &str,
) {
    let name = object_name(document, editor.graph.as_ref(), id);
    object_entry(ui, editor, id, &name, icon, detail, "");
}

fn object_entry(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    id: &ObjectId,
    label: &str,
    icon: Icon,
    detail: &str,
    summary: &str,
) {
    let editing = authoring_setup(editor) && super::object_editor::prepare_name(ui, editor, id);
    let was_selected = editor.selected() == Some(id);
    let response = widgets::tree::TreeRow {
        label,
        icon,
        icon_color: theme::SECONDARY.color(),
        selected: crate::construction::selected(editor, id),
        muted: false,
    }
    .editable(ui, detail, summary, editing);
    let name_rect = response.name_rect;
    let response = response.response;
    if editing {
        super::object_editor::name_field(ui, editor, id, name_rect);
        return;
    }
    if response.clicked() && crate::construction::move_browser_pick(editor, id) {
        return;
    }
    if response.clicked() {
        editor.cancel_viewport_command();
        crate::construction::select(
            editor,
            id.clone(),
            ui::click_modifiers(ui.ctx(), &response).shift,
        );
        super::object_editor::selection_clicked(editor);
        crate::run_ui::select_root(editor);
    }
    if response.secondary_clicked() && !crate::construction::selected(editor, id) {
        editor.select(id.clone());
        crate::run_ui::select_root(editor);
    }
    if authoring_setup(editor)
        && response.clicked()
        && (is_authored_occurrence(editor, id) || is_authored_frame(editor, id))
    {
        super::object_editor::row_click(ui, editor, id, was_selected, &response);
    }
    if response.double_clicked() {
        open_selected(editor);
    }
    super::structure::row(ui, editor, id, &response);
    response.context_menu(|ui| widgets::submenu::content(ui, |ui| object_actions(ui, editor, id)));
}

pub(crate) fn open_selected(editor: &mut Editor) {
    let Some(id) = editor.selected() else {
        return;
    };
    if is_authored_frame(editor, id) {
        crate::scene_ui::frame::open(editor, Some(&id.clone()));
    } else if is_authored_occurrence(editor, id) {
        open_authored_participant(editor, &id.clone());
    } else if !authoring_setup(editor) && crate::run_ui::scene_visible(editor) {
        inspect_selected(editor);
    } else if editor
        .document()
        .is_some_and(|document| document.kind() == Kind::Scenario)
        && let Ok(child) = phoxal::model::identity::InstanceId::new(id.as_str())
        && let Err(error) = super::activity::open_occurrence(editor, &child)
    {
        editor.fail(error);
    }
}
fn open_authored_participant(editor: &mut Editor, id: &ObjectId) {
    let Ok(instance) = phoxal::model::identity::InstanceId::new(id.as_str()) else {
        return;
    };
    if let Err(error) = super::activity::open_occurrence(editor, &instance) {
        editor.fail(error);
    }
}

pub(super) fn inspect_selected(editor: &mut Editor) {
    crate::run_ui::select_root(editor);
    crate::run_ui::open_inspection(editor);
}
fn is_authored_occurrence(editor: &Editor, id: &ObjectId) -> bool {
    editor.document().is_some_and(|document| {
        document
            .definition()
            .children()
            .iter()
            .any(|child| child.id.as_str() == id.as_str())
    })
}

fn is_authored_frame(editor: &Editor, id: &ObjectId) -> bool {
    editor.document().is_some_and(|doc| {
        doc.definition()
            .world()
            .is_some_and(|scene| scene.frames.iter().any(|frame| &frame.id == id))
    })
}

pub(crate) fn object_actions(ui: &mut egui::Ui, editor: &mut Editor, id: &ObjectId) {
    if is_authored_frame(editor, id) {
        if ui
            .add_enabled(
                crate::scene_ui::can_edit_placement(editor),
                egui::Button::new("Edit Frame…"),
            )
            .clicked()
        {
            editor.select(id.clone());
            crate::scene_ui::frame::open(editor, Some(id));
            ui.close();
        }
        if ui.button("Center view on Frame").clicked() {
            editor.select(id.clone());
            crate::viewport::fit(editor);
            ui.close();
        }
        if ui
            .add_enabled(
                crate::scene_ui::can_edit_placement(editor),
                egui::Button::new("Remove Frame…"),
            )
            .clicked()
        {
            super::object_editor::review_removal(editor, id);
            ui.close();
        }
        return;
    }
    let authored = is_authored_occurrence(editor, id);
    if authored
        && authoring_setup(editor)
        && widgets::submenu::command(
            ui,
            Icon::Rename,
            "Rename…",
            "F2",
            editor.editable(),
            "Rename this occurrence without changing its definition.",
        )
    {
        super::object_editor::begin_rename(editor, id);
    }
    if authored
        && authoring_setup(editor)
        && widgets::submenu::command(
            ui,
            Icon::Duplicate,
            "Duplicate",
            "",
            editor.editable() && !editor.edit_in_progress_except_occurrence_inspection(),
            "Add a copy nearby. Both objects use the same definition.",
        )
    {
        object_tools::duplicate(editor, id);
        ui.close();
    }
    if crate::scene_ui::placement_available(editor)
        && widgets::submenu::command(
            ui,
            Icon::Transform,
            "Edit initial placement…",
            "",
            crate::scene_ui::can_edit_placement(editor),
            "Edit how the object is anchored in the room and enter exact starting coordinates.",
        )
    {
        crate::scene_ui::open_placement(editor, id);
        ui.close();
    }
    if !authoring_setup(editor)
        && crate::run_ui::scene_visible(editor)
        && widgets::submenu::command(
            ui,
            Icon::Info,
            "Inspect simulation",
            "",
            true,
            "Inspect the captured physical occurrence.",
        )
    {
        editor.select(id.clone());
        inspect_selected(editor);
        ui.close();
    }
    let testing = super::activity::setup_active(editor);
    let source_label = if testing {
        "Open definition"
    } else {
        crate::assembly_ui::open_occurrence_label(editor, id)
    };
    if authored
        && widgets::submenu::command(
            ui,
            Icon::Folder,
            source_label,
            if testing { "" } else { "Enter" },
            true,
            "Open this occurrence’s authored definition.",
        )
    {
        editor.select(id.clone());
        open_authored_participant(editor, id);
        ui.close();
    }
    if authored && authoring_setup(editor) {
        widgets::submenu::branch(
            ui,
            Icon::Folder,
            "Source",
            "",
            "Manage the source definition and its ownership.",
            |ui| {
                for (label, unique) in [
                    (crate::reuse_ui::SEPARATE_COPY, true),
                    ("Create Independent Copy…", false),
                ] {
                    if widgets::submenu::command(
                        ui,
                        Icon::Duplicate,
                        label,
                        "",
                        true,
                        if unique {
                            crate::reuse_ui::SEPARATE_COPY_HELP
                        } else {
                            "Create a standalone copy. Existing instances keep using the original."
                        },
                    ) {
                        editor.select(id.clone());
                        crate::reuse_ui::begin(editor, unique);
                        ui.close();
                    }
                }
            },
        );
        widgets::submenu::separator(ui);
        if widgets::submenu::command(
            ui,
            Icon::Delete,
            "Remove",
            "Delete",
            editor.editable(),
            "Remove this occurrence from the Scene. Undo restores it.",
        ) {
            if let Err(error) = crate::assembly_ui::remove(editor, id.clone()) {
                editor.fail(error);
            }
            ui.close();
        }
    }
}
pub(super) fn canvas_context(response: &egui::Response, editor: &mut Editor) {
    let key = response.id.with("scene-context-target");
    if response.secondary_clicked() {
        let pointer = response.interact_pointer_pos();
        let hit = pointer.and_then(|point| crate::viewport::pick(editor, point));
        if let Some(id) = &hit {
            if !crate::construction::selected(editor, id) {
                crate::construction::select(editor, id.clone(), false);
            }
            if spatial::pointer::enabled(editor) {
                object_editor::keep_on_canvas(editor);
            }
            crate::run_ui::select_root(editor);
        }
        let mods = ui::click_modifiers(&response.ctx, response);
        let floor = pointer
            .filter(|_| hit.is_none())
            .and_then(|pos| crate::construction::point_on_grid(editor, pos, 0., mods));
        response
            .ctx
            .data_mut(|data| data.insert_temp(key, (hit, floor)));
    }
    response.context_menu(|ui| {
        let (hit, floor) = ui
            .ctx()
            .data(|data| data.get_temp::<(Option<ObjectId>, Option<[f64; 2]>)>(key))
            .unwrap_or_default();
        if let Some(id) = hit {
            object_actions(ui, editor, &id);
            return;
        }
        widgets::submenu::content(ui, |ui| {
            if let Some(point) = floor.filter(|_| crate::scene_ui::can_add_part(editor)) {
                use crate::scene_ui::RoomPart;
                for (part, icon, label, help) in [
                    (
                        RoomPart::Box,
                        Icon::Box,
                        "Place box here",
                        "Rest a 24 cm box at the clicked grid point.",
                    ),
                    (
                        RoomPart::Chassis,
                        Icon::System,
                        "Build robot here",
                        "Start a chassis here with clearance for the wheels.",
                    ),
                ] {
                    if widgets::submenu::command(ui, icon, label, "", true, help) {
                        parts::place(editor, part, point);
                        ui.close();
                    }
                }
                import_mesh(ui, editor, Some(point));
                widgets::submenu::separator(ui);
            }
            if widgets::submenu::command(
                ui,
                Icon::Focus,
                "Frame all",
                "Shift+F",
                true,
                "Fit the whole room in view.",
            ) {
                crate::viewport::fit_all(editor);
                ui.close();
            }
        });
    });
}

pub(super) fn labels(ui: &mut egui::Ui, editor: &mut Editor) {
    if let Some(part) = editor.construction.room_part {
        parts::placement_guide(ui, editor, part);
        return;
    }
    if !crate::scenario_ui::visual_active(editor)
        && authoring_setup(editor)
        && !spatial::dragging(editor)
        && let Some(pose) = crate::scene_ui::frame::selected_pose(editor)
    {
        let origin = bevy::math::DVec3::from_array(pose.position);
        if let Some(point) = super::spatial::project(editor, origin)
            && editor.canvas.contains(point)
        {
            let painter = ui.painter().with_clip_rect(editor.canvas);
            let rotation = bevy::math::DQuat::from_array(pose.rotation);
            let length = f64::from(editor.view.distance) * 0.09;
            for (axis, color) in [
                bevy::math::DVec3::X,
                bevy::math::DVec3::Y,
                bevy::math::DVec3::Z,
            ]
            .into_iter()
            .zip(theme::AXES)
            {
                if let Some(end) =
                    super::spatial::project(editor, origin + rotation * axis * length)
                {
                    painter.line_segment([point, end], egui::Stroke::new(2., color));
                    painter.circle_filled(end, 2.5, color);
                }
            }
            painter.circle_filled(point, 3., theme::TEXT.color());
        }
    }
    if !crate::scenario_ui::visual_active(editor)
        && let Some(grab) = editor.run.grabbed.as_ref().filter(|grab| grab.dragging)
        && let Some((_, observation)) = editor.displayed_capture()
        && let Some(pose) = observation.poses.get(&grab.spec.body)
    {
        let project = |point| spatial::project(editor, bevy::math::DVec3::from_array(point));
        let start = crate::mechanics::point(*pose, grab.spec.local);
        if let (Some(a), Some(b)) = (project(start), project(grab.spec.target)) {
            let p = ui.painter().with_clip_rect(editor.canvas);
            let ink = theme::ACCENT.color();
            p.line_segment([a, b], egui::Stroke::new(4., theme::CANVAS.color()));
            p.line_segment([a, b], egui::Stroke::new(2., ink));
            p.circle_filled(a, 4., ink);
            p.circle_stroke(b, 6., egui::Stroke::new(2., ink));
            ui::annotations::feedback(
                ui,
                editor.canvas,
                b,
                if editor.run.state.mode == Mode::Paused {
                    "Grab queued · Step or resume"
                } else {
                    "Pulling · Release to let go"
                },
                "Simulation only · Esc to cancel",
            );
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        }
        return;
    }
    names::show(ui, editor);
}

fn placement_summary(ui: &mut egui::Ui, editor: &mut Editor, id: &ObjectId) {
    if crate::assembly_ui::placing_reference(editor) {
        return;
    }
    let Some(participant) = crate::scene_ui::participant(editor, id) else {
        return;
    };
    let position = participant.pose.position;
    ui.add_space(4.);
    if matches!(participant.placement, Placement::Fixed(_)) {
        ui.weak("Anchored during play");
    }
    let (unit, factor) = crate::construction::length_display(editor);
    ui.strong(format!("Initial position ({unit})"));
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 10.;
        for (axis, position) in ["X", "Y", "Z"].into_iter().zip(position) {
            let value = crate::ui::quantity::compact_trimmed(position / factor, 3);
            ui.add(
                egui::Label::new(egui::RichText::new(format!("{axis} {value}")).weak()).extend(),
            );
        }
    });
    if !crate::scene_ui::can_edit_placement(editor) {
        ui.weak("Read-only placement");
        return;
    }
    if crate::workbench::spatial::has_draft(editor) {
        return;
    }
    let ready = !editor.navigation_has_edit();
    let offset = crate::scene_ui::ground_offset(editor).unwrap_or(0.);
    if offset > 1e-6 {
        ui.colored_label(theme::WARNING.color(), "Geometry intersects Ground");
    }
    if offset.abs() > 1e-6 {
        ui.add_space(3.);
        if widgets::button::action(ui, "Place on Ground", widgets::Action::Ordinary, ready)
            .on_hover_text("Move this object vertically until it rests on the ground.")
            .clicked()
        {
            editor.cancel_viewport_command();
            if let Err(error) = crate::scene_ui::place_on_ground(editor) {
                editor.fail(error);
            }
        }
    }
}
