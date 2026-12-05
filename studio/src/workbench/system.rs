//! Shared authoring shell and System presentation. Source transactions remain in their existing owners.
pub(super) mod behaviors;
mod capabilities;
pub(super) mod connections;
pub(super) mod program_settings;
#[cfg(test)]
mod qualification;
#[cfg(test)]
mod structure_qualification;
use super::*;
use crate::source::SourceDocument;
use capabilities::{Capability, capability_rows, joint_row};

pub fn active(editor: &Editor) -> bool {
    editor
        .document()
        .is_some_and(|doc| doc.kind().is_assembly())
}

pub fn header(ui: &mut egui::Ui, editor: &mut Editor, design_context: bool) {
    let sketch_editing = design_context && crate::construction::sketch::drawing_active(editor);
    if sketch_editing {
        let context = editor.document().and_then(|doc| {
            let role = super::design_context::role(&doc)?;
            Some(
                super::design_context::distinct_breadcrumb(editor, &doc.header().name)
                    .map_or_else(|| role.to_owned(), |path| format!("{role} › {path}")),
            )
        });
        if crate::construction::sketch::picking_plane(editor) {
            ui.allocate_ui_with_layout(
                egui::vec2(ui.available_width(), 36.),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.label(context.as_deref().unwrap_or("Component Design"));
                },
            );
        } else {
            crate::construction::sketch::editing_context(ui, editor, context.as_deref());
        }
        return;
    }
    let height = if design_context { 44. } else { 56. };
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), height),
        egui::Sense::hover(),
    );
    let width = rect.width();
    let mut actions = ui.new_child(
        egui::UiBuilder::new()
            .id_salt("document-actions")
            .max_rect(rect)
            .layout(egui::Layout::right_to_left(egui::Align::Center)),
    );
    header_actions(&mut actions, editor, width);
    if design_context && !crate::construction::feature_task_active(editor) {
        super::design_context::actions(&mut actions, editor);
        super::design_overlay::inspector_control(&mut actions, editor);
        if width >= 980. && !crate::try_system::active(editor) {
            super::component_properties::button(&mut actions, editor);
        }
    }

    let right = (actions.min_rect().left() - ui.spacing().item_spacing.x).max(rect.left());
    let mut identity = ui.new_child(
        egui::UiBuilder::new()
            .id_salt("document-identity")
            .max_rect(rect.with_max_x(right))
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    header_identity(&mut identity, editor, width, design_context);
}

fn header_text_width(ui: &egui::Ui, text: &str) -> f32 {
    ui.painter()
        .layout_no_wrap(
            text.into(),
            egui::TextStyle::Body.resolve(ui.style()),
            theme::TEXT.color(),
        )
        .size()
        .x
}

fn header_identity(ui: &mut egui::Ui, editor: &mut Editor, width: f32, design_context: bool) {
    let compact = width < 1200.;
    let icon_only = width < 800.;
    let returning_to_test = editor.can_return_to_scenario_test();
    if returning_to_test
        && widgets::button::icon_action(
            ui,
            Icon::Back,
            "Return to test",
            widgets::Action::Ordinary,
            true,
        )
        .on_hover_text("Return to the Scenario test runner with the current seeds.")
        .clicked()
    {
        editor.return_to_scenario_test();
    }
    if !design_context
        && !editor.history.is_empty()
        && (!returning_to_test || editor.history.len() > 1)
        && widgets::button::icon_action(ui, Icon::Back, "Back", widgets::Action::Ordinary, true)
            .on_hover_text("Return to the containing definition without discarding edits.")
            .clicked()
    {
        editor.back();
    }
    let Some(doc) = editor.document() else {
        return;
    };
    let role = design_context
        .then(|| super::design_context::role(&doc))
        .flatten();
    let show_modes = design_context && super::cad_commands::has_mode_tabs(editor);
    let modes_width = if show_modes {
        super::cad_commands::MODE_TABS_WIDTH
    } else {
        0.
    };
    if role.is_some() && editor.design_draft.is_some() {
        ui.scope(|ui| {
            ui.set_max_width((ui.available_width() - modes_width).max(0.));
            super::design_context::show_draft(ui, editor, &doc.header().name);
        });
        if show_modes {
            super::cad_commands::mode_tabs(ui);
        }
        return;
    }
    let test_context =
        super::activity::Activity::current(editor) == super::activity::Activity::Test;
    let trying = crate::try_system::active(editor);
    let name = doc.header().name.clone();
    let distinct = role.and_then(|_| super::design_context::distinct_breadcrumb(editor, &name));
    if let Some(role) = role.filter(|_| distinct.is_some()) {
        ui.weak(role);
    }
    let test_world = test_context && doc.kind().is_world();
    let test_role = match doc.kind() {
        Kind::System => "System under test",
        Kind::Component => "Component under test",
        kind => kind.label(),
    };
    let preview_scene = editor
        .try_system
        .as_ref()
        .filter(|_| trying && test_world)
        .map(|setup| {
            setup
                .environment
                .as_deref()
                .unwrap_or("Default ground")
                .to_owned()
        });
    let context_name = preview_scene.as_deref().unwrap_or(&name);
    let test_role_only = test_context && super::header::work_name_matches(editor, context_name);
    let path = if test_role_only {
        test_role.into()
    } else {
        role.map_or_else(
            || context_name.to_owned(),
            |role| distinct.unwrap_or_else(|| role.into()),
        )
    };
    let manifest = role.and_then(|_| super::design_targets::manifest(editor));
    let change_status = if icon_only || editor.design_draft.is_some() {
        None
    } else if editor.has_unapplied_editor_draft() && (!test_context || trying) {
        Some("Draft edits")
    } else if trying && editor.source_dirty() {
        Some("Preview changes")
    } else {
        None
    };
    let status_width = change_status.map_or(0., |label| {
        header_text_width(ui, label) + ui.spacing().item_spacing.x
    });
    let read_only = role.is_some() && !editor.editable();
    let read_only_width = if read_only {
        header_text_width(ui, "Read-only") + ui.spacing().item_spacing.x
    } else {
        0.
    };
    let name_width = (ui.available_width() - status_width - modes_width - read_only_width).max(64.);
    if test_context && !test_role_only {
        ui.weak(test_role);
    }
    let name_width = if test_context {
        // Share the row with the linked Scene and test subject when they are present.
        let context_width = if test_world {
            ui.available_width() * 0.6
        } else {
            ui.available_width()
        };
        name_width
            .min(context_width)
            .min(widgets::button::dropdown_action_size(ui, &path).x)
    } else if show_modes {
        name_width.min(widgets::button::dropdown_action_size(ui, &path).x)
    } else {
        name_width
    };
    ui.allocate_ui_with_layout(
        egui::vec2(name_width, 32.),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.set_max_width(name_width);
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
            let fallback = format!("… › {name}");
            let label = if path.contains(" › ")
                && widgets::button::dropdown_action_size(ui, &path).x > name_width
            {
                &fallback
            } else {
                &path
            };
            let menu = widgets::button::dropdown_action(
                ui,
                Icon::definition(doc.kind()),
                label,
                widgets::Action::Ordinary,
                true,
            );
            if manifest.is_some() && menu.clicked() {
                editor.activity.design_targets = None;
            }
            widgets::submenu::popup(&menu, |ui| {
                if role.is_some()
                    && super::design_context::navigation(ui, editor, manifest.as_deref())
                {
                    return;
                }
                if test_context
                    && doc.kind().is_world()
                    && super::activity::project_manifest(editor).is_some()
                {
                    if let Some(path) = super::test_targets::menu_contents(ui, editor) {
                        if let Err(error) = super::activity::open_test_target(editor, &path) {
                            editor.fail(error);
                        }
                        ui.close();
                        return;
                    }
                    ui.separator();
                }
                crate::reuse_ui::progress(ui, editor);
                if widgets::submenu::command(
                    ui,
                    Icon::Settings,
                    "Definition details…",
                    "",
                    true,
                    "Name and properties of this source definition.",
                ) {
                    editor.properties = true;
                    ui.close();
                }
                if doc.kind() == Kind::System
                    && editor.occurrence.is_empty()
                    && editor
                        .resolved
                        .as_ref()
                        .is_some_and(|root| root.root().kind() == Kind::System)
                    && widgets::submenu::command(
                        ui,
                        Icon::Box,
                        "Bill of Materials…",
                        "",
                        true,
                        "Review the installed Component quantities and modeled materials.",
                    )
                {
                    crate::integration_ui::open_bom(editor);
                    ui.close();
                }
                if doc.kind().is_assembly()
                    && widgets::submenu::command(
                        ui,
                        Icon::FileCode,
                        "Related Scenarios…",
                        "",
                        true,
                        "Find Scenarios that reference this definition.",
                    )
                {
                    crate::scenario_ui::related(editor);
                    ui.close();
                }
                if doc.kind() == Kind::Scenario && !trying {
                    crate::scenario_ui::run_folder_tests(ui, editor);
                }
                if (trying || editor.has_preview_return())
                    && widgets::submenu::command(
                        ui,
                        Icon::Close,
                        "Close preview…",
                        "",
                        true,
                        "Close the temporary simulation and keep working on the source.",
                    )
                {
                    editor.request(Intent::ClosePreview);
                }
                if widgets::submenu::command(
                    ui,
                    Icon::Duplicate,
                    if editor.editable() {
                        "Create Independent Copy…"
                    } else {
                        "Make Editable Copy…"
                    },
                    "",
                    true,
                    "Review a copy as an independent source package.",
                ) {
                    crate::reuse_ui::begin_definition(editor);
                    ui.close();
                }
            });
        },
    )
    .response
    .on_hover_text(&path);
    if show_modes {
        super::cad_commands::mode_tabs(ui);
    }
    if editor.design_draft.is_some() {
        return;
    }
    if test_world {
        let preview = editor.try_system.as_ref().filter(|_| trying);
        let root = editor
            .displayed_capture()
            .map(|(capture, _)| &capture.root)
            .or(editor.resolved.as_ref());
        super::scene::test_context(
            ui,
            root,
            preview,
            super::header::work_name(editor),
            context_name,
        );
    }
    let fits = |ui: &egui::Ui, label: &str| {
        ui.available_width() >= header_text_width(ui, label) + status_width
    };
    let kind = format!("{:?}", doc.kind());
    if role.is_none() && !test_context && !trying && !compact && fits(ui, &kind) {
        ui.weak(kind);
    }
    let uses = editor.resolved.as_ref().map_or(0, |r| {
        r.occurrences
            .iter()
            .filter(|o| Some(&o.source) == editor.active.as_ref())
            .count()
    });
    let uses = uses.max(editor.run.state.prepared.as_ref().map_or(0, |capture| {
        capture
            .root
            .occurrences
            .iter()
            .filter(|o| Some(&o.source) == editor.active.as_ref())
            .count()
    }));
    let ownership = if crate::try_system::free_simulation(editor) {
        "Free simulation"
    } else if crate::try_system::active(editor) {
        crate::try_system::PREVIEW_LABEL
    } else if editor.untitled() {
        "Local draft"
    } else if editor.editable() {
        "Owned source"
    } else {
        "Linked · read-only"
    };
    if role.is_some() {
        if read_only {
            ui.weak("Read-only");
        }
        let sharing = format!("{uses} uses");
        if uses > 1 && fits(ui, &sharing) {
            ui.weak(sharing)
                .on_hover_text("Number of occurrences of this definition.");
        }
    } else if width < 1400. && uses > 1 {
        let short = if editor.editable() { "Owned" } else { "Linked" };
        let label = format!("{short} · shared {uses}");
        if fits(ui, &label) {
            ui.weak(label)
                .on_hover_text(format!("{ownership}. This definition has {uses} uses."));
        }
    } else if (!compact && !test_context
        || trying && !test_world
        || ownership == "Local draft"
        || !test_world && ownership == "Linked · read-only")
        && fits(ui, ownership)
    {
        ui.weak(ownership);
        let shared = format!("Shared · {uses} uses");
        if uses > 1 && fits(ui, &shared) {
            ui.weak(shared);
        }
    }
    if let Some(status) = change_status {
        ui.colored_label(theme::WARNING.color(), status)
            .on_hover_text("Save writes applied source changes to disk. Unapplied edits stay in the editor until Apply or Undo.");
    }
}

pub(super) fn save_action(ui: &mut egui::Ui, editor: &mut Editor) {
    let trying = crate::try_system::active(editor);
    if widgets::button::icon_action(
        ui,
        Icon::Save,
        if trying {
            "Save as Scenario…"
        } else if editor.untitled() {
            "Save…"
        } else {
            "Save"
        },
        if super::scene::active(editor) && !trying {
            widgets::Action::Ordinary
        } else {
            widgets::Action::Primary
        },
        editor.can_save_work(),
    )
    .on_hover_text(if trying {
        "Save this preview as a reusable Scenario (⌘S)."
    } else {
        "Save applied source changes to disk. Unapplied editor fields stay open. (⌘S)"
    })
    .on_disabled_hover_text(
        "Open the owning source to save. Apply or cancel drafts before saving the Scenario.",
    )
    .clicked()
        && let Err(error) = editor.save_work()
    {
        editor.fail(error);
    }
}

fn header_actions(ui: &mut egui::Ui, editor: &mut Editor, width: f32) {
    if editor.design_draft.is_some() {
        return;
    }
    let icon_only = width < 800.;
    let trying = crate::try_system::active(editor);
    super::source_conflict(ui, editor);
    if crate::construction::feature_task_active(editor)
        || crate::construction::import_active(editor)
        || crate::construction::pending_import_label(editor).is_some()
        || crate::assembly_ui::tentative_active(editor)
        || crate::assembly_ui::reviewing_attachment(editor)
        || super::spatial::alignment_picking(editor)
        || super::spatial::alignment_properties_route(editor).is_some()
    {
        return;
    }
    let in_test = super::activity::test_active(editor);
    let test_world = in_test && super::scene::active(editor);
    let design_in_world = !in_test
        && editor
            .session
            .as_ref()
            .is_some_and(|session| session.root().kind().is_world());
    let editable = editor.editable();
    let read_only_design = super::activity::design_active(editor) && !editable;
    if test_world && !editable && !trying {
        ui.weak("Read-only");
    } else if !read_only_design
        && (!super::activity::test_active(editor) || !active(editor) || editor.source_dirty())
    {
        save_action(ui, editor);
    }
    if (test_world || design_in_world)
        && !crate::scenario_ui::visual_active(editor)
        && !editor.can_return_to_scenario_test()
    {
        let (label, icon, help) = if test_world {
            (
                "Edit in Design",
                Icon::Solid,
                "Edit this Scene while keeping the simulation capture in Test.",
            )
        } else {
            (
                "Open in Test",
                Icon::Experiment,
                "Test this Scene and its applied source changes.",
            )
        };
        let enabled = !editor.edit_in_progress_except_occurrence_inspection()
            && super::hardware_navigation_allowed(editor).is_ok();
        let action = if test_world {
            widgets::Action::Ordinary
        } else {
            widgets::Action::Primary
        };
        let clicked = widgets::button::icon_action(ui, icon, label, action, enabled)
            .on_hover_text(help)
            .on_disabled_hover_text("Apply or cancel the current edit first.")
            .clicked();
        if clicked && let Some(entry) = editor.session.as_ref().map(|session| session.entry.clone())
        {
            let result = if test_world {
                super::activity::open_authored_target(
                    editor,
                    super::activity::Activity::Design,
                    &entry,
                    &[],
                    |_| Ok(()),
                )
            } else {
                super::activity::open_test_target(editor, &entry)
            };
            if let Err(error) = result {
                editor.fail(error);
            }
        }
    }
    if !in_test && !design_in_world && crate::try_system::available(editor) {
        let label = "Open Simulation";
        let empty_system = editor.document().is_some_and(|doc| {
            doc.kind() == Kind::System
                && matches!(doc.definition(), Definition::Assembly(system)
                    if system.solids.is_empty() && system.integration.children.is_empty())
        });
        let blocked = if empty_system {
            Some(crate::try_system::EMPTY_SYSTEM_HELP)
        } else if parts_awaiting_connection(editor) {
            Some("Connect the loose parts before opening the simulation.")
        } else {
            None
        };
        let help = blocked.unwrap_or(
            "Open a temporary simulation setup. Start it with Play, or save it as a Scenario.",
        );
        let action = if icon_only {
            widgets::button::toolbar_icon(ui, Icon::Scene, label, help, None, blocked.is_none())
        } else {
            widgets::button::icon_action(
                ui,
                Icon::Scene,
                label,
                widgets::Action::Ordinary,
                blocked.is_none(),
            )
            .on_hover_text(help)
            .on_disabled_hover_text(help)
        };
        ui.ctx()
            .accesskit_node_builder(action.id, |node| node.set_description(help));
        if action.clicked() {
            editor.request(Intent::OpenSimulationPreview);
        }
    }
    if active(editor) && !design_in_world && editor.run.state.prepared.is_none() {
        let enabled = !editor.has_editor_draft();
        let action = if icon_only {
            widgets::button::toolbar_icon(
                ui,
                Icon::FileCode,
                "Create Scenario",
                "Create a Scenario for this System.",
                None,
                enabled,
            )
        } else {
            widgets::button::icon_action(
                ui,
                Icon::FileCode,
                "Create Scenario",
                widgets::Action::Ordinary,
                enabled,
            )
        };
        if action.clicked() {
            editor.begin_create(Kind::Scenario);
        }
    }
    if crate::run_ui::scene_visible(editor) {
        crate::run_ui::source_lifecycle(ui, editor);
        if crate::try_system::free_simulation(editor)
            && widgets::button::icon_action(
                ui,
                Icon::Back,
                "Close setup",
                widgets::Action::Ordinary,
                !editor.has_editor_draft(),
            )
            .on_hover_text("Return to Test to choose a Scene or open a saved Scenario.")
            .clicked()
        {
            editor.request(Intent::ClosePreview);
        } else if crate::try_system::active(editor)
            && !crate::try_system::free_simulation(editor)
            && widgets::button::icon_action(
                ui,
                Icon::Back,
                "Return to source",
                widgets::Action::Ordinary,
                true,
            )
            .on_hover_text(
                "Return to the authored definition and keep the simulation setup and playback.",
            )
            .clicked()
        {
            crate::try_system::return_to_source(editor);
        }
    }
    if editor.can_return_from_scenario()
        && !editor.can_return_to_scenario_test()
        && !trying
        && widgets::button::icon_action(
            ui,
            Icon::Back,
            "Return to Scene",
            widgets::Action::Ordinary,
            true,
        )
        .clicked()
    {
        editor.request(Intent::ReturnScenarioOrigin);
    }
    if !editor.can_return_to_scenario_test()
        && editor.source_return_kind() == Some(Kind::Scenario)
        && editor
            .document()
            .is_some_and(|doc| doc.kind() == Kind::Scene)
        && widgets::button::icon_action(
            ui,
            Icon::Back,
            "Return to Scenario",
            widgets::Action::Ordinary,
            editor.run.state.mode == crate::run::Mode::Stopped && !editor.run.preparing,
        )
        .clicked()
    {
        editor.request(Intent::ReturnToScene);
    }
    if !editor.can_return_to_scenario_test()
        && (editor.has_preview_return()
            || (!crate::run_ui::scene_visible(editor) && editor.has_scene_return()))
    {
        let preview = editor.has_preview_return();
        let target = if preview { "simulation" } else { "Scene" };
        let label = format!("Return to {target} · {:?}", editor.run.state.mode);
        let stale = crate::run_ui::source_changed(editor);
        let stale_label = if preview {
            "Preview uses earlier source"
        } else {
            "Run uses earlier source"
        };
        let action_width = widgets::button::action_size(ui, &label).x;
        let width = action_width
            + if stale {
                header_text_width(ui, stale_label) + ui.spacing().item_spacing.x
            } else {
                0.
            };
        // Keep navigation and its source warning in the same left-to-right slot.
        ui.allocate_ui_with_layout(
            egui::vec2(width, 32.),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
                if stale {
                    ui.colored_label(theme::WARNING.color(), stale_label)
                        .on_hover_text(if preview {
                            "This preview uses an earlier version. Return to the preview to restart with the current source."
                        } else {
                            "This simulation uses an earlier version. Return to Scene to restart with the current source."
                        });
                }
                if widgets::button::action(ui, &label, widgets::Action::Ordinary, true).clicked() {
                    editor.request(Intent::ReturnToScene);
                }
            },
        );
    }
}

pub fn open_selected(editor: &mut Editor) {
    if crate::construction::has_draft(editor)
        || crate::assembly_ui::mount::has_changes(editor)
        || crate::mechanism_edit::has_draft(editor)
        || crate::integration_ui::has_draft(editor)
    {
        editor
            .fail("Apply or cancel the current editor draft before opening another object".into());
        return;
    }
    let Some(id) = editor.selected().cloned() else {
        return;
    };
    let Some(doc) = editor.document() else {
        return;
    };
    if doc.object_element(id.as_str()).is_some_and(|i| {
        matches!(
            doc.syntax().elements()[i].name(),
            "requirement" | "provider"
        )
    }) {
        crate::integration_ui::open_interfaces(editor);
        return;
    }
    if matches!(doc.definition(), Definition::Scenario(scenario) if scenario.program.as_ref().is_some_and(|program| program.id == id))
    {
        crate::scenario_ui::open_program(editor, id);
        return;
    }
    if doc
        .object_element(id.as_str())
        .is_some_and(|i| ui::object_summary::kind(doc.syntax().elements()[i].name()).is_some())
    {
        crate::integration_ui::open_feature(editor, id);
        restore_work_area_for_panel(editor, "integration-editor");
        return;
    }
    if doc.materials().contains_key(&id) {
        crate::ui::material::open(editor, Some(id), false);
        return;
    }
    if let Definition::Assembly(c) = doc.definition() {
        if c.sketches.iter().any(|sketch| sketch.id == id) {
            crate::construction::open_sketch(editor, &id);
            return;
        }
        if crate::assembly_ui::mount::open(editor, &id) {
            return;
        }
        if let Some(solid) = c.solids.iter().find(|s| s.id == id) {
            restore_work_area_for_panel(editor, "solid-editor");
            crate::construction::open_solid(editor, solid.clone());
            return;
        }
        if c.joints.iter().any(|j| j.id == id) {
            restore_work_area_for_panel(editor, "mechanism-editor");
            crate::mechanism_edit::edit_joint(editor, &id);
            return;
        }
    }
    if doc
        .definition()
        .integration()
        .is_some_and(|i| i.attachments.iter().any(|a| a.id == id))
    {
        restore_work_area_for_panel(editor, "mechanism-editor");
        crate::mechanism_edit::edit_attachment(editor, &id);
    } else if let Some(child) = doc
        .definition()
        .children()
        .iter()
        .find(|child| child.id.as_str() == id.as_str())
        && let Err(error) = editor.enter(&child.id)
    {
        editor.fail(error);
    }
}

fn remove(editor: &mut Editor, id: ObjectId) {
    if let Err(error) = crate::assembly_ui::remove(editor, id) {
        editor.fail(error);
    }
}

pub(super) fn object_row(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    id: &ObjectId,
    icon: Icon,
) -> egui::Response {
    object_row_with_detail(ui, editor, id, icon, "")
}

fn object_row_with_detail(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    id: &ObjectId,
    icon: Icon,
    detail: &str,
) -> egui::Response {
    let name = editor
        .document()
        .map(|d| ui::object_summary::label(&d, id))
        .unwrap_or_default();
    object_row_named(ui, editor, id, icon, detail, &name)
}

pub(super) fn object_row_named(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    id: &ObjectId,
    icon: Icon,
    detail: &str,
    name: &str,
) -> egui::Response {
    object_row_preview(ui, editor, id, icon, RowText::Detail(detail), name, None)
}
/// Occurrences keep their local name distinct from their shared source and ownership.
pub(super) fn occurrence_context(editor: &Editor, child: &crate::source::Include) -> String {
    occurrence_context_in(editor.resolved.as_ref(), &editor.occurrence, child).1
}
pub(super) fn occurrence_context_in(
    root: Option<&crate::resolution::ResolvedRoot>,
    scope: &[phoxal::model::identity::InstanceId],
    child: &crate::source::Include,
) -> (Option<Kind>, String) {
    let ownership = if matches!(child.reference, crate::source::Reference::Owned(_)) {
        "Owned"
    } else {
        "Linked"
    };
    let scope = crate::assembly::child_scope(scope, &child.id);
    let Some(root) = root else {
        return (None, format!("{ownership} · Unavailable source"));
    };
    let Some(occurrence) = root.occurrences.iter().find(|o| o.path.instances == scope) else {
        return (None, format!("{ownership} · Unavailable source"));
    };
    let Some(definition) = root.definitions.get(&occurrence.source) else {
        return (None, format!("{ownership} · Unavailable source"));
    };
    let uses = root
        .occurrences
        .iter()
        .filter(|o| o.source == occurrence.source)
        .count();
    let name = &definition.document.header().name;
    let shared = if uses > 1 {
        format!("{uses} uses · ")
    } else {
        String::new()
    };
    let description = if child.label.as_deref() == Some(name.as_str()) {
        format!("{shared}{ownership}")
    } else {
        format!("{shared}{name} · {ownership}")
    };
    (Some(definition.document.kind()), description)
}

enum RowText<'a> {
    Detail(&'a str),
    WrappedDetail(&'a str, Option<egui::Color32>),
    Subtitle(&'a str),
}

fn object_row_preview(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    id: &ObjectId,
    icon: Icon,
    text: RowText<'_>,
    name: &str,
    preview: Option<&[Capability]>,
) -> egui::Response {
    let editing = super::object_editor::prepare_name(ui, editor, id);
    let was_selected = editor.selected() == Some(id);
    let hidden = super::solid_visibility::hidden(editor, id);
    let row = widgets::tree::TreeRow {
        label: name,
        icon,
        icon_color: match text {
            RowText::WrappedDetail(_, Some(color)) => color,
            _ => theme::SECONDARY.color(),
        },
        selected: editor.selected() == Some(id) || editor.construction.additional.contains(id),
        muted: hidden,
    };
    let (detail, subtitle) = match text {
        _ if hidden => ("", "Hidden"),
        RowText::Detail(detail) | RowText::WrappedDetail(detail, _) => (detail, ""),
        RowText::Subtitle(subtitle) => ("", subtitle),
    };
    let draw = |ui: &mut egui::Ui| match text {
        RowText::WrappedDetail(..) => row.editable_wrapped(ui, detail, editing),
        _ => row.editable(ui, detail, subtitle, editing),
    };
    let response = match preview {
        Some(capabilities) => capabilities::preview(ui, editor, id, name, capabilities, draw),
        None => draw(ui),
    };
    let name_rect = response.name_rect;
    let mut response = response.response;
    if detail.is_empty()
        && subtitle.is_empty()
        && let Some(context) = editor.document().and_then(|doc| {
            if let Definition::Assembly(c) = doc.definition() {
                c.joints.iter().find(|j| &j.id == id).map(|j| {
                    format!(
                        "{} · {} ↔ {}",
                        match j.kind {
                            crate::source::JointKind::Fixed => "Fixed",
                            crate::source::JointKind::Rotational => "Rotational",
                            crate::source::JointKind::Linear => "Linear",
                        },
                        doc.object_name(&j.a),
                        doc.object_name(&j.b)
                    )
                })
            } else {
                None
            }
        })
    {
        ui.ctx()
            .accesskit_node_builder(response.id, |n| n.set_description(context.as_str()));
        if !editing {
            response = response.on_hover_text(context);
        }
    }
    if editing {
        super::object_editor::name_field(ui, editor, id, name_rect);
        return response;
    }
    if response.clicked() {
        crate::construction::select(
            editor,
            id.clone(),
            ui::click_modifiers(ui.ctx(), &response).shift,
        );
        super::object_editor::selection_clicked(editor);
    }
    super::structure::row(ui, editor, id, &response);
    super::object_editor::row_click(ui, editor, id, was_selected, &response);
    if response.double_clicked()
        || (response.has_focus()
            && super::can_open_selection_with_enter(editor)
            && ui.input(|i| i.key_pressed(egui::Key::Enter)))
    {
        crate::construction::select(editor, id.clone(), false);
        open_selected(editor);
    }
    if response.secondary_clicked() && !crate::construction::selected(editor, id) {
        crate::construction::select(editor, id.clone(), false);
    }
    response.context_menu(|ui| widgets::submenu::content(ui, |ui| object_actions(ui, editor, id)));
    response
}

pub(super) fn object_actions(ui: &mut egui::Ui, editor: &mut Editor, id: &ObjectId) {
    use widgets::submenu as menu;
    let Some(doc) = editor.document() else { return };
    let sketch = matches!(doc.definition(), Definition::Assembly(c) if c.sketches.iter().any(|s| &s.id == id));
    let solid =
        matches!(doc.definition(),Definition::Assembly(c) if c.solids.iter().any(|s| s.id == *id));
    if !sketch && spatial::transform_available(editor) {
        menu::branch(
            ui,
            Icon::Transform,
            "Transform",
            "",
            "Edit placement, coordinate space and snap increments for the selected physical owner.",
            |ui| spatial::transform_menu(ui, editor),
        );
        if spatial::connect_available(editor)
            && menu::command(
                ui,
                Icon::Connect,
                "Connect…",
                "C",
                true,
                "Choose two physical surfaces and review their Joint or attachment.",
            )
        {
            crate::construction::begin_connect(editor);
        }
    }
    let opens_system = editor.document().is_some_and(|document| {
        document
            .definition()
            .children()
            .iter()
            .any(|child| child.id.as_str() == id.as_str())
    });
    if menu::command(
        ui,
        if opens_system {
            Icon::Folder
        } else if sketch {
            Icon::Sketch
        } else {
            Icon::Settings
        },
        if opens_system {
            crate::assembly_ui::open_occurrence_label(editor, id)
        } else if sketch {
            "Edit Sketch"
        } else {
            "Edit properties…"
        },
        "Enter",
        !sketch || editor.editable(),
        "Open the source definition or edit this object's properties.",
    ) {
        editor.select(id.clone());
        open_selected(editor);
    }
    if solid && super::activity::design_active(editor) {
        solid_visibility_menu(ui, editor, id);
    }
    if !sketch
        && menu::command(
            ui,
            Icon::Focus,
            "Frame",
            "F",
            true,
            "Fit this object and its relevant physical geometry in the viewport.",
        )
    {
        editor.select(id.clone());
        if solid && super::solid_visibility::hidden(editor, id) {
            super::solid_visibility::set_hidden(editor, id, false);
        }
        crate::viewport::fit(editor);
    }
    let editable = editor.editable()
        && !spatial::has_draft(editor)
        && !crate::construction::has_draft(editor)
        && !crate::mechanism_edit::has_draft(editor)
        && !crate::integration_ui::has_draft(editor);
    if menu::command(
        ui,
        Icon::Rename,
        "Rename…",
        "F2",
        editable,
        "Change the display name without changing its stable ID or physical relationships.",
    ) {
        if solid {
            super::object_editor::begin_rename(editor, id);
        } else {
            crate::assembly_ui::rename_object(editor, id);
        }
    }
    let child = doc
        .definition()
        .children()
        .iter()
        .find(|child| child.id.as_str() == id.as_str())
        .cloned();
    if (solid || child.is_some())
        && menu::command(
            ui,
            Icon::Duplicate,
            "Duplicate",
            "",
            editable && duplicate_available(editor, id),
            "Copy an ordinary Solid or occurrence in one undoable transaction. Occurrences share their definition. Use Make Unique for independent source. A Solid with owned capabilities requires a copy of its Component.",
        )
        && let Err(error) = duplicate(editor, id)
    {
        editor.fail(error);
    }
    if solid
        && menu::command(
            ui,
            Icon::Move,
            "Duplicate and move…",
            "",
            editable && duplicate_available(editor, id),
            "Preview an independent copy and set its offset before creating it.",
        )
        && let Definition::Assembly(component) = doc.definition()
        && let Some(solid) = component.solids.iter().find(|solid| &solid.id == id)
    {
        crate::construction::duplicate_and_move(
            editor,
            solid.clone(),
            format!("{} copy", doc.object_name(id)),
        );
    }
    if solid {
        menu::branch(
            ui,
            Icon::Hardware,
            "Add capability",
            "",
            "Add a physical capability owned by this Solid.",
            |ui| crate::integration_ui::add_feature_menu(ui, editor, Some(id)),
        );
        if menu::command(
            ui,
            Icon::Solid,
            "Set as primary body",
            "",
            editable,
            "Use this Solid as the assembly's primary body.",
        ) && let Err(error) =
            editor.apply(&[Edit::SetPrimary(crate::source::Primary::Body(id.clone()))])
        {
            editor.fail(error);
        }
    }
    if let Some(child) = child {
        menu::branch(
            ui,
            Icon::FileCode,
            "Source",
            "",
            "Manage this occurrence's shared definition.",
            |ui| {
                if doc.kind() == Kind::System
                    && menu::command(
                        ui,
                        Icon::FileCode,
                        "Replace Component…",
                        "",
                        editable
                            && crate::assembly_ui::can_replace_project_component(editor, &child.id),
                        "Choose a replacement and review the existing attachments.",
                    )
                {
                    super::object_editor::select_for_task(editor, id.clone());
                    crate::assembly_ui::replace_project_component(editor, &child.id);
                }
                if menu::command(
                    ui,
                    Icon::Duplicate,
                    "Make Unique…",
                    "",
                    editable,
                    "Review an independent copy of this occurrence's owned source.",
                ) {
                    editor.select(id.clone());
                    crate::reuse_ui::begin(editor, true);
                }
                if menu::command(
                    ui,
                    Icon::Folder,
                    if editor.editable() {
                        "Create Independent Copy…"
                    } else {
                        "Make Editable Copy…"
                    },
                    "",
                    editable,
                    "Review publishing this source as an independently openable root.",
                ) {
                    editor.select(id.clone());
                    crate::reuse_ui::begin(editor, false);
                }
            },
        );
        if doc.kind().is_assembly()
            && menu::command(
                ui,
                Icon::System,
                "Use this occurrence's primary body",
                "",
                editable,
                "Use the included assembly's primary body as this assembly's primary body.",
            )
            && let Err(error) = editor.apply(&[Edit::SetPrimary(crate::source::Primary::Child(
                child.id.clone(),
            ))])
        {
            editor.fail(error);
        }
        if super::system::active(editor)
            && menu::command(
                ui,
                Icon::Connect,
                "Connect surfaces…",
                "",
                editable,
                "Pick two surfaces or choose two bodies to attach them at their current placement.",
            )
        {
            crate::construction::begin_connect(editor);
        }
        if menu::command(
            ui,
            Icon::Settings,
            "Occurrence details…",
            "",
            true,
            "Edit this occurrence’s name and any pack settings, or inspect its source.",
        ) {
            crate::assembly_ui::occurrence_properties(editor, id);
        }
    }
    menu::separator(ui);
    if menu::command(
        ui,
        Icon::Close,
        "Remove",
        "Delete",
        editable,
        "Remove this object through the existing dependency-aware owner transaction. Undo restores the source.",
    ) {
        remove(editor, id.clone());
    }
}

fn solid_visibility_menu(ui: &mut egui::Ui, editor: &mut Editor, id: &ObjectId) {
    use super::solid_visibility as visibility;
    let hidden = visibility::hidden(editor, id);
    let isolated = visibility::isolated(editor, id);
    let enabled = !editor.edit_in_progress();
    if widgets::submenu::command(
        ui,
        Icon::View,
        if hidden { "Show Solid" } else { "Hide Solid" },
        "",
        enabled,
        if hidden {
            "Make this Solid visible in Design."
        } else {
            "Hide this Solid in Design."
        },
    ) {
        visibility::set_hidden(editor, id, !hidden);
    }
    if widgets::submenu::command(
        ui,
        Icon::Focus,
        if isolated {
            "Exit Isolate"
        } else {
            "Isolate Solid"
        },
        "",
        enabled,
        if isolated {
            "Restore the viewport visibility from before isolation."
        } else {
            "Show only this Solid in the Design viewport."
        },
    ) {
        visibility::set_isolated(editor, id, !isolated);
    }
}

fn duplicate_available(editor: &Editor, id: &ObjectId) -> bool {
    let Some(doc) = editor.document() else {
        return false;
    };
    if doc
        .definition()
        .children()
        .iter()
        .any(|c| c.id.as_str() == id.as_str())
    {
        return true;
    }
    doc.kind() == Kind::Component
        && matches!(doc.definition(), Definition::Assembly(c) if c.solids.iter().any(|s| &s.id == id)
        && !c.batteries.iter().any(|v| v.body.as_ref() == Some(id)) && !c.computing.iter().any(|v| v.body.as_ref() == Some(id))
        && !c.charge_ports.iter().any(|v| &v.body == id) && !c.contact_sensors.iter().any(|v| &v.body == id)
        && !c.perception_sensors.iter().any(|v| &v.body == id)
        && !c.imus.iter().any(|v| &v.body == id) && !c.lights.iter().any(|v| &v.body == id)
        && !c.vacuums.iter().any(|v| &v.body == id))
}
fn duplicate(editor: &mut Editor, id: &ObjectId) -> Result<(), String> {
    if !duplicate_available(editor, id) {
        return Err(
            "Duplicate this capability-bearing object through an explicit System source copy"
                .into(),
        );
    }
    let doc = editor.document().ok_or("Open a definition first")?;
    let copy = crate::construction::id("copy");
    let edit = if let Definition::Assembly(c) = doc.definition()
        && let Some(solid) = c.solids.iter().find(|s| &s.id == id)
    {
        let mut solid = solid.clone();
        solid.id = copy.clone();
        Edit::AddSolid(solid)
    } else {
        let mut child = doc
            .definition()
            .children()
            .iter()
            .find(|c| c.id.as_str() == id.as_str())
            .ok_or("Select a Solid or System occurrence")?
            .clone();
        child.id =
            phoxal::model::identity::InstanceId::new(copy.as_str()).map_err(|e| e.to_string())?;
        Edit::AddInclude(child)
    };
    let name = format!("{} copy", doc.object_name(id));
    editor.apply(&[
        edit,
        Edit::Rename {
            id: copy.clone(),
            label: name,
        },
    ])?;
    editor.select(copy);
    Ok(())
}

#[derive(Clone)]
struct CanvasContextTarget {
    pointer: egui::Pos2,
    local: Option<crate::viewport::SurfaceHit>,
    reference: Option<crate::viewport::modeling_context::Target>,
    local_plane: Option<Result<crate::viewport::PlanarFacePick, String>>,
    reference_plane: Option<Result<crate::viewport::PlanarFacePick, String>>,
}

pub fn canvas_context(response: &egui::Response, editor: &mut Editor) {
    let key = response.id.with("authoring-context-target");
    if response.secondary_clicked() {
        let target = response.interact_pointer_pos().map(|pointer| {
            use crate::viewport::{
                PlanarTarget, capture_planar_face, modeling_reference_at, surface,
            };

            let local = surface(editor, pointer);
            let reference = modeling_reference_at(editor, pointer);
            let local_plane = local
                .as_ref()
                .filter(|surface| surface.body.scope == editor.occurrence)
                .map(|surface| {
                    capture_planar_face(editor, PlanarTarget::Solid(surface.body.clone()), pointer)
                });
            let reference_plane = reference.as_ref().map(|reference| {
                capture_planar_face(editor, PlanarTarget::Reference(reference.clone()), pointer)
            });
            CanvasContextTarget {
                pointer,
                local,
                reference,
                local_plane,
                reference_plane,
            }
        });
        if let Some(surface) = target.as_ref().and_then(|target| target.local.as_ref())
            && !crate::construction::selected(editor, &surface.id)
        {
            crate::construction::select(editor, surface.id.clone(), false);
        }
        response.ctx.data_mut(|data| data.insert_temp(key, target));
    }
    response.context_menu(|ui| {
        widgets::submenu::content(ui, |ui| {
            let target = ui
                .ctx()
                .data(|data| data.get_temp::<Option<CanvasContextTarget>>(key))
                .flatten();
            if let Some(surface) = target.as_ref().and_then(|target| target.local.as_ref()) {
                object_actions(ui, editor, &surface.id);
            } else {
                super::viewport_tools::restore_solid_visibility(ui, editor);
                if ui.button("Frame all").clicked() {
                    crate::viewport::fit_all(editor);
                    ui.close();
                }
            }
            let Some(target) = target.filter(|_| {
                editor.editable()
                    && editor.document().is_some_and(|doc| {
                        doc.kind() == Kind::Component && !doc.is_composite_component()
                    })
            }) else {
                return;
            };
            let enabled = crate::construction::can_begin_sketch(editor);
            if let Some(surface) = target.local.as_ref()
                && surface.body.scope == editor.occurrence
            {
                if let Some(pick) = target.local_plane
                    && widgets::submenu::command(
                        ui,
                        Icon::Sketch,
                        "Create Sketch on Face",
                        "",
                        enabled,
                        "Use the selected planar face as the fixed sketch plane for a new Solid.",
                    )
                {
                    crate::construction::begin_sketch_on_face(editor, pick);
                    ui.close();
                }
                crate::construction::stock_edge_treatment_actions(
                    ui,
                    editor,
                    &surface.body,
                    target.pointer,
                );
            }
            if let Some(reference) = target.reference
                && crate::viewport::modeling_context::has_target(editor, &reference)
                && let Some(pick) = target.reference_plane
                && widgets::submenu::command(
                    ui,
                    Icon::Sketch,
                    "Create Sketch on Reference Face",
                    "",
                    enabled,
                    "Capture a read-only reference face as the sketch plane for a new Solid.",
                )
            {
                crate::construction::begin_sketch_on_face(editor, pick);
                ui.close();
            }
        })
    });
}

pub(super) fn composition_menu(ui: &mut egui::Ui, editor: &mut Editor) {
    component_sources(ui, editor);
    if widgets::submenu::command(
        ui,
        Icon::Hardware,
        "Design a Component",
        "",
        editor.editable(),
        "Design a new Component using this assembly as a reference.",
    ) {
        crate::assembly_ui::create_internal_component(editor);
        ui.close();
    }
}

fn component_sources(ui: &mut egui::Ui, editor: &mut Editor) {
    let project_help = if crate::assembly_ui::occurrence_has_changes(editor) {
        "Apply or cancel the changes in the occurrence editor first."
    } else {
        "Choose a saved Project Component or an installed Library pin in this Project."
    };
    if widgets::submenu::command(
        ui,
        Icon::Hardware,
        "Use Component from Project…",
        "",
        crate::assembly_ui::can_use_project_component(editor),
        project_help,
    ) {
        crate::assembly_ui::use_project_component(editor);
        ui.close();
    }
    if widgets::submenu::command(
        ui,
        Icon::Folder,
        "Use Component from Library…",
        "",
        editor.editable(),
        "Search the offline Library for reusable Components.",
    ) {
        crate::library_ui::open(editor, crate::library_ui::Mode::AddComponent);
        ui.close();
    }
    if widgets::submenu::command(
        ui,
        Icon::Folder,
        "Choose Component File…",
        "",
        editor.editable(),
        "Choose a Component and preview its placement in the viewport before adding it.",
    ) {
        crate::assembly_ui::use_existing(editor);
        ui.close();
    }
}

fn joint_prerequisite(solids: usize) -> Option<&'static str> {
    match solids {
        0 => Some("Add two local Solids."),
        1 => Some("Add one more local Solid."),
        _ => None,
    }
}

fn joint_add_menu(ui: &mut egui::Ui, editor: &mut Editor) {
    let prerequisite = editor
        .document()
        .and_then(|doc| match doc.definition() {
            Definition::Assembly(system) => Some(system.solids.len()),
            _ => None,
        })
        .map_or(
            Some("Open an integrated Component to add a Joint."),
            joint_prerequisite,
        );
    let ready = prerequisite.is_none();
    if widgets::submenu::command(
        ui,
        Icon::Joint,
        "Connect two Solids…",
        if ready { "C" } else { "" },
        ready,
        prerequisite.unwrap_or(
            "Choose a surface on each local Solid, then review the Joint type, axis and alignment.",
        ),
    ) {
        crate::construction::begin_connect(editor);
    }
    if let Some(prerequisite) = prerequisite {
        ui.add(
            egui::Label::new(
                egui::RichText::new(prerequisite)
                    .small()
                    .color(theme::SECONDARY.color()),
            )
            .wrap(),
        );
    }
}

fn responsibility(ui: &mut egui::Ui, title: &str) {
    ui.label(
        egui::RichText::new(title)
            .font(ui::typography::semibold(11.))
            .color(theme::SECONDARY.color()),
    );
    ui.add_space(4.);
}

fn object_branch(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    id: &ObjectId,
    icon: Icon,
    capabilities: &[Capability],
    children: impl FnOnce(&mut egui::Ui, &mut Editor),
) {
    let mut state = egui::collapsing_header::CollapsingState::load_with_default_open(
        ui.ctx(),
        ui.make_persistent_id(("component-object-children", &editor.active, id)),
        false,
    );
    if let Some(selected) = super::structure::reveal(ui, editor)
        && editor
            .document()
            .is_some_and(|doc| super::structure::owns(&doc, id, &selected))
    {
        state.set_open(true);
    }
    let requested = ui
        .ctx()
        .data_mut(|d| {
            d.remove_temp::<bool>(egui::Id::new((
                "object-children-reveal",
                &editor.active,
                id,
            )))
        })
        .unwrap_or(false);
    if requested {
        state.set_open(true);
    }
    let header = widgets::tree::branch_header(
        ui,
        &mut state,
        &format!("Toggle details for {id}"),
        |ui, open| {
            let name = editor
                .document()
                .map(|d| d.object_name(id))
                .unwrap_or_default();
            // Retain the preview layout identity even when expanded rows replace its icons.
            let preview =
                (!capabilities.is_empty()).then_some(if open { &[] } else { capabilities });
            object_row_preview(ui, editor, id, icon, RowText::Detail(""), &name, preview)
        },
    );
    if header.inner.clicked() && !state.is_open() {
        state.set_open(true);
        super::object_editor::cancel_name_delay(editor);
    }
    let body = state.show_body_indented(&header.response, ui, |ui| {
        egui::Frame::NONE
            .inner_margin(egui::Margin::symmetric(2, 2))
            .show(ui, |ui| children(ui, editor));
    });
    let name = editor
        .document()
        .map(|d| d.object_name(id))
        .unwrap_or_default();
    widgets::tree::remember_branch(
        ui,
        &name,
        icon,
        &header.inner,
        body.map(|b| b.response.rect),
    );
}

pub(super) fn connections(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    integration: &crate::source::Integration,
) {
    let Some(document) = editor.document() else {
        return;
    };
    for attachment in &integration.attachments {
        attachment_row(ui, editor, &document, attachment);
    }
    if integration.attachments.is_empty() {
        ui.weak("Connect two bodies or align their surfaces.");
    }
}

pub(super) fn attachment_row(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    document: &SourceDocument,
    attachment: &crate::source::Attachment,
) {
    let parent = document.object_name(&super::relationships::target(&attachment.a));
    let attached = document.object_name(&super::relationships::target(&attachment.b));
    let name = ui::object_summary::label(document, &attachment.id);
    let authored = document
        .object_element(attachment.id.as_str())
        .is_some_and(|index| {
            document.syntax().elements()[index]
                .attribute("label")
                .is_some_and(|label| !label.value().is_empty())
        });
    let (title, subtitle) = if name == "Rigid attachment" && !authored {
        (parent.as_str(), format!("↔ {attached}"))
    } else {
        (name.as_str(), connection_subtitle(ui, &parent, &attached))
    };
    let endpoints = format!(
        "{} ↔ {}",
        endpoint_name(editor, document, &attachment.a),
        endpoint_name(editor, document, &attachment.b),
    );
    let response = object_row_preview(
        ui,
        editor,
        &attachment.id,
        Icon::Connect,
        RowText::Subtitle(&subtitle),
        title,
        None,
    );
    ui.ctx()
        .accesskit_node_builder(response.id, |node| node.set_description(endpoints.as_str()));
    if super::object_editor::renaming(editor) != Some(&attachment.id) {
        response.on_hover_text(endpoints);
    }
}

fn connection_subtitle(ui: &egui::Ui, parent: &str, attached: &str) -> String {
    let font = egui::FontId::proportional(11.);
    let color = theme::SECONDARY.color();
    let measure = |text: &str| {
        ui.painter()
            .layout_no_wrap(text.to_owned(), font.clone(), color)
            .size()
            .x
    };
    let separator = " ↔ ";
    // Allow room for the tree row's leading icon and trailing padding.
    let available = (ui.available_width() - 38. - measure(separator)).max(1.);
    let (parent_width, attached_width) = (measure(parent), measure(attached));
    if parent_width + attached_width <= available {
        return format!("{parent}{separator}{attached}");
    }
    let clipped = |text: &str, other: f32| {
        let width = available - other.min(available * 0.5);
        let mut job = egui::text::LayoutJob::simple(text.to_owned(), font.clone(), color, width);
        job.wrap.max_rows = 1;
        job.wrap.break_anywhere = true;
        job.wrap.overflow_character = Some('…');
        ui.painter()
            .layout_job(job)
            .rows
            .first()
            .map(|row| row.text())
            .unwrap_or_default()
    };
    format!(
        "{}{separator}{}",
        clipped(parent, attached_width),
        clipped(attached, parent_width)
    )
}

fn endpoint_name(
    editor: &Editor,
    document: &SourceDocument,
    endpoint: &crate::source::Endpoint,
) -> String {
    let name = super::relationships::label(
        document,
        editor.resolved.as_ref(),
        &editor.occurrence,
        endpoint,
    );
    if matches!(endpoint, crate::source::Endpoint::Mount { .. })
        && let Some(solid) = editor.graph.as_ref().and_then(|graph| {
            let interface = graph.endpoint(&editor.occurrence, endpoint).ok()?;
            graph.names.get(&interface.body)
        })
    {
        return format!("{name} ({solid})");
    }
    name
}

pub fn structure(ui: &mut egui::Ui, editor: &mut Editor) {
    ui.spacing_mut().item_spacing.y = 2.;
    let Some(doc) = editor.document() else { return };
    let Definition::Assembly(c) = doc.definition().clone() else {
        return;
    };
    let component = doc.kind() == Kind::Component;
    let composite = doc.is_composite_component();
    collision_policy(ui, editor, c.self_collision);
    ui.add_space(4.);
    widgets::tree::scroll(ui, "system-structure", |ui| {
        if super::activity::Activity::current(editor) != super::activity::Activity::Design {
            responsibility(
                ui,
                if component && !composite {
                    "Component"
                } else {
                    "Assembly"
                },
            );
        }
        if component && !composite {
            let axes_visible = crate::construction::sketch::drawing_active(editor)
                || editor.view.axes_visible(None);
            if (widgets::tree::TreeRow {
                label: "Origin",
                icon: Icon::Transform,
                icon_color: theme::SECONDARY.color(),
                selected: false,
                muted: false,
            })
            .action(ui, if axes_visible { "Visible" } else { "Hidden" }, false)
            .on_hover_text("Show or hide the Component origin axes.")
            .clicked()
            {
                editor.view.set_axes_visible(None, !axes_visible);
            }
            ui.add_space(4.);
            super::structure::collection(
                ui,
                editor,
                &doc,
                "Sketches",
                Some(crate::construction::sketch_add_menu),
                |ui, editor| {
                    for sketch in &c.sketches {
                        let [profiles, paths, lines] =
                            crate::construction::sketch::draft_counts(editor, &sketch.id)
                                .unwrap_or([
                                    sketch.profiles.len(),
                                    sketch.open_paths.len(),
                                    sketch.construction_lines.len(),
                                ]);
                        let contents = [
                            (profiles, "profile"),
                            (paths, "open path"),
                            (lines, "construction line"),
                        ]
                        .into_iter()
                        .filter(|(count, _)| *count != 0)
                        .map(|(count, noun)| {
                            let plural = if count == 1 { "" } else { "s" };
                            format!("{count} {noun}{plural}")
                        })
                        .collect::<Vec<_>>();
                        let summary = contents.first().map_or("Empty", String::as_str);
                        let row =
                            object_row_with_detail(ui, editor, &sketch.id, Icon::Sketch, summary);
                        if contents.len() > 1 {
                            let detail = contents.join(" · ");
                            ui.ctx().accesskit_node_builder(row.id, |node| {
                                node.set_description(detail.as_str())
                            });
                            row.on_hover_text(detail);
                        }
                    }
                },
            );
            super::structure::collection(
                ui,
                editor,
                &doc,
                "Solids",
                Some(crate::construction::add_menu),
                |ui, editor| {
                    for solid in &c.solids {
                        let features = c
                            .batteries
                            .iter()
                            .filter(|v| v.body.as_ref() == Some(&solid.id))
                            .map(|v| (&v.id, "Battery", Icon::Battery))
                            .chain(
                                c.computing
                                    .iter()
                                    .filter(|v| v.body.as_ref() == Some(&solid.id))
                                    .map(|v| (&v.id, "Computing", Icon::Host)),
                            )
                            .chain(
                                c.charge_ports
                                    .iter()
                                    .filter(|v| v.body == solid.id)
                                    .map(|v| (&v.id, "Charging port", Icon::ChargePort)),
                            )
                            .chain(
                                c.contact_sensors
                                    .iter()
                                    .filter(|v| v.body == solid.id)
                                    .map(|v| (&v.id, "Contact sensor", Icon::ContactSensor)),
                            )
                            .chain(
                                c.perception_sensors
                                    .iter()
                                    .filter(|v| v.body == solid.id)
                                    .map(|v| (&v.id, v.label(), Icon::ContactSensor)),
                            )
                            .chain(
                                c.imus
                                    .iter()
                                    .filter(|v| v.body == solid.id)
                                    .map(|v| (&v.id, "IMU", Icon::Imu)),
                            )
                            .chain(
                                c.lights
                                    .iter()
                                    .filter(|v| v.body == solid.id)
                                    .map(|v| (&v.id, "Indicator Light", Icon::Light)),
                            )
                            .chain(
                                c.vacuums
                                    .iter()
                                    .filter(|v| v.body == solid.id)
                                    .map(|v| (&v.id, "Vacuum", Icon::Actuation)),
                            )
                            .collect::<Vec<_>>();
                        let features = features
                            .into_iter()
                            .map(|(id, kind, icon)| Capability {
                                id: id.clone(),
                                name: ui::object_summary::label(&doc, id),
                                kind,
                                icon,
                                section: None,
                            })
                            .collect::<Vec<_>>();
                        if features.is_empty() {
                            object_row(ui, editor, &solid.id, Icon::Solid);
                        } else {
                            object_branch(
                                ui,
                                editor,
                                &solid.id,
                                Icon::Solid,
                                &features,
                                |ui, editor| {
                                    capability_rows(ui, editor, &solid.id, &features);
                                },
                            );
                        }
                    }
                },
            );
            super::structure::collection(
                ui,
                editor,
                &doc,
                "Joints",
                Some(joint_add_menu),
                |ui, editor| {
                    for joint in &c.joints {
                        joint_row(ui, editor, &doc, joint);
                    }
                },
            );
        }
        if component {
            super::structure::collection(
                ui,
                editor,
                &doc,
                "Mounts",
                (!c.solids.is_empty() || !c.integration.children.is_empty())
                    .then_some(crate::assembly_ui::mount::add_menu),
                |ui, editor| {
                    for mount in &c.mounts {
                        object_row_with_detail(
                            ui,
                            editor,
                            &mount.id,
                            Icon::Transform,
                            &doc.object_name(&mount.body),
                        );
                    }
                    for export in &c.mount_exports {
                        let child = ObjectId::new(export.child.as_str())
                            .map_or_else(|_| export.child.to_string(), |id| doc.object_name(&id));
                        let summary = format!("{child} · {}", export.mount);
                        object_row_with_detail(ui, editor, &export.id, Icon::Transform, &summary);
                    }
                },
            );
        }
        if component && !composite {
            super::structure::collection(
                ui,
                editor,
                &doc,
                "Capabilities",
                Some(|ui, editor| crate::integration_ui::add_feature_menu(ui, editor, None)),
                |ui, editor| {
                    for computing in c.computing.iter().filter(|board| board.body.is_none()) {
                        object_row(ui, editor, &computing.id, Icon::Host);
                    }
                    for battery in c.batteries.iter().filter(|battery| battery.body.is_none()) {
                        object_row(ui, editor, &battery.id, Icon::Battery);
                    }
                },
            );
        }
        components(ui, editor, &doc, &c.integration);
        let can_add_connection = crate::assembly_ui::can_connect_mounts(editor)
            || crate::assembly_ui::can_attach_at_current_positions(editor);
        if can_add_connection || !c.integration.attachments.is_empty() {
            super::structure::collection(
                ui,
                editor,
                &doc,
                "Connections",
                can_add_connection.then_some(crate::assembly_ui::connections_menu),
                |ui, editor| connections(ui, editor, &c.integration),
            );
        }
    });
}

fn collision_policy(ui: &mut egui::Ui, editor: &mut Editor, current: crate::source::SelfCollision) {
    use crate::source::SelfCollision;

    let mut policy = current;
    let summary = match current {
        SelfCollision::Authored => "Rules",
        SelfCollision::Off => "Off",
    };
    let mechanics = widgets::tree::TreeRow {
        label: "Self-collision",
        icon: Icon::Settings,
        icon_color: theme::SECONDARY.color(),
        selected: false,
        muted: false,
    }
    .action(ui, summary, true);
    widgets::submenu::popup(&mechanics, |ui| {
        ui.set_max_width(300.);
        ui.strong("Internal collisions");
        ui.add_enabled_ui(
            editor.editable() && !editor.has_active_editor_draft(),
            |ui| {
                ui.selectable_value(
                    &mut policy,
                    SelfCollision::Authored,
                    "Use Joint and connection rules",
                );
                ui.selectable_value(
                    &mut policy,
                    SelfCollision::Off,
                    "Disable internal collisions",
                );
            },
        );
        ui.weak("Applies within each occurrence. Separate placements keep their own collisions.");
        if policy != current {
            ui.close();
        }
    });
    if policy != current
        && let Err(error) = editor.apply(&[Edit::SetSelfCollision(policy)])
    {
        editor.fail(error);
    }
}

fn components(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    doc: &crate::source::SourceDocument,
    integration: &crate::source::Integration,
) {
    if doc.can_include_components() {
        super::structure::collection(
            ui,
            editor,
            doc,
            "Components",
            Some(composition_menu),
            |ui, editor| {
                let colors = crate::viewport::component_browser_colors(editor);
                for child in &integration.children {
                    let id = ObjectId::new(child.id.as_str()).unwrap();
                    let ownership = occurrence_context(editor, child);
                    let scope = crate::assembly::child_scope(&editor.occurrence, &child.id);
                    let icon = editor
                        .graph
                        .as_ref()
                        .and_then(|graph| graph.assembly(&scope))
                        .map_or(Icon::System, |assembly| Icon::definition(assembly.kind()));
                    let name = ui::object_summary::label(doc, &id);
                    let color = colors.as_ref().and_then(|colors| colors.get(&scope)).map(
                        |&[r, g, b, _]| {
                            egui::Color32::from_rgb(
                                (255. * r).round() as u8,
                                (255. * g).round() as u8,
                                (255. * b).round() as u8,
                            )
                        },
                    );
                    object_row_preview(
                        ui,
                        editor,
                        &id,
                        icon,
                        RowText::WrappedDetail(&ownership, color),
                        &name,
                        None,
                    );
                }
            },
        );
    }
}

pub(super) fn component_development(ui: &mut egui::Ui, editor: &mut Editor, doc: &SourceDocument) {
    let Definition::Assembly(c) = doc.definition() else {
        return;
    };
    let composite = doc.is_composite_component();
    components(ui, editor, doc, &c.integration);
    if doc.kind() == Kind::Component
        && !composite
        && (c.solids.is_empty() || c.computing.iter().any(|model| model.body.is_none()))
    {
        ui.horizontal(|ui| {
            ui.weak("Computing");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let add = widgets::button::toolbar_icon(
                    ui,
                    Icon::Plus,
                    "Add Computing",
                    "Add a Computing board without a Solid.",
                    None,
                    editor.editable(),
                );
                widgets::submenu::popup(&add, |ui| {
                    crate::integration_ui::add_feature_menu(ui, editor, None)
                });
            });
        });
        for computing in c.computing.iter().filter(|model| model.body.is_none()) {
            object_row(ui, editor, &computing.id, Icon::Host);
        }
    }
    if !composite {
        crate::integration_ui::resources(ui, editor);
    }
    if crate::integration_ui::can_own_driver(doc) {
        driver_section(ui, editor, &c.integration);
    }
}

fn driver_section(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    integration: &crate::source::Integration,
) {
    ui.add_space(6.);
    egui::Frame::new()
        .fill(theme::SURFACE.color())
        .stroke(egui::Stroke::new(1., theme::DIVIDER.color()))
        .corner_radius(8)
        .inner_margin(10)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.label(egui::RichText::new("Driver").font(ui::typography::semibold(12.)));
            if integration.driver.is_some() {
                crate::driver_check::label(ui, editor);
                ui.add_space(5.);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 3.;
                    let available = !crate::code_editor::launching(editor);
                    let action = if ui.available_width()
                        >= widgets::button::icon_action_size(ui, "Open Code").x + 66.
                    {
                        widgets::button::icon_action(
                            ui,
                            Icon::FileCode,
                            "Open Code",
                            widgets::Action::Ordinary,
                            available,
                        )
                    } else {
                        widgets::button::action(
                            ui,
                            "Open Code",
                            widgets::Action::Ordinary,
                            available,
                        )
                    };
                    if action
                        .on_hover_text("Open the Driver’s Cargo project in your preferred editor.")
                        .clicked()
                        && let Err(error) = crate::integration_ui::open_driver(editor)
                    {
                        editor.fail(error);
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if widgets::button::toolbar_icon(
                            ui,
                            Icon::Delete,
                            "Delete Driver",
                            "Review removal of this Driver declaration. Cargo files are kept.",
                            None,
                            editor.editable(),
                        )
                        .clicked()
                        {
                            crate::integration_ui::delete_prompt(editor);
                        }
                        if widgets::button::toolbar_icon(
                            ui,
                            Icon::Settings,
                            "Configure Driver",
                            "Change execution limits and Rust parameters.",
                            None,
                            true,
                        )
                        .clicked()
                        {
                            crate::integration_ui::open_driver_task(editor);
                        }
                    });
                });
            } else {
                ui.add_space(5.);
                if widgets::button::icon_action(
                    ui,
                    Icon::Plus,
                    "Add Driver…",
                    widgets::Action::Ordinary,
                    editor.editable(),
                )
                .on_hover_text("Create a Driver workspace in this Component.")
                .clicked()
                {
                    crate::integration_ui::open_driver_task(editor);
                }
            }
        });
}

pub(super) fn parts_awaiting_connection(editor: &Editor) -> bool {
    active(editor)
        && editor
            .graph
            .as_ref()
            .is_some_and(|graph| graph.assembly_disconnected(&editor.occurrence))
}

pub(super) fn construction_guidance(ui: &mut egui::Ui, editor: &mut Editor) -> bool {
    if !parts_awaiting_connection(editor)
        || !editor.editable()
        || crate::construction::has_draft(editor)
        || crate::mechanism_edit::has_draft(editor)
        || crate::integration_ui::has_draft(editor)
        || editor.construction.placing.is_some()
        || editor.construction.connect_pick.is_some()
    {
        return false;
    }
    let response = egui::Area::new(egui::Id::new("construction-next-step"))
        .pivot(egui::Align2::LEFT_BOTTOM)
        .fixed_pos(editor.canvas.left_bottom() + egui::vec2(12., -12.))
        .show(ui.ctx(), |ui| {
            widgets::surface::viewport(ui, 12., |ui| {
                let can_place = spatial::can_place(editor);
                ui.set_width(260_f32.min((editor.canvas.width() - 48.).max(120.)));
                ui.strong("Connect parts to simulate");
                ui.label(
                    egui::RichText::new(
                        "Join the loose parts to the assembly, then open the simulation.",
                    )
                    .small()
                    .color(theme::SECONDARY.color()),
                );
                ui.add_space(6.);
                if widgets::button::icon_action(
                    ui,
                    Icon::Connect,
                    if can_place {
                        "Place & attach…"
                    } else {
                        "Connect parts…"
                    },
                    widgets::Action::Ordinary,
                    true,
                )
                .clicked()
                {
                    if can_place {
                        spatial::begin_placement(editor);
                    } else {
                        crate::construction::begin_connect(editor);
                    }
                }
            });
        });
    response.response.contains_pointer()
}

/// A small first action on the actual viewport, shown only before physical content exists.
pub(super) fn empty_definition(ui: &mut egui::Ui, editor: &mut Editor) -> bool {
    if !active(editor)
        || crate::viewport::modeling_context::visible(editor)
        || crate::viewport::modeling_context::temporary_info(editor)
            .next()
            .is_some()
        || crate::viewport::measurement::active(editor)
        || crate::construction::has_draft(editor)
        || editor.construction.placing.is_some()
        || crate::assembly_ui::placing_reference(editor)
        || !editor.editable()
        || !editor.document().is_some_and(|d| match d.definition() {
            Definition::Assembly(c) => {
                c.solids.is_empty() && c.sketches.is_empty() && c.integration.children.is_empty()
            }
            _ => false,
        })
    {
        return false;
    }
    let key = egui::Id::new(("design-start-prompt-dismissed", &editor.active));
    if ui
        .ctx()
        .data(|data| data.get_temp::<bool>(key))
        .unwrap_or(false)
    {
        return false;
    }
    let component = editor
        .document()
        .is_some_and(|doc| doc.kind() == Kind::Component);
    let extent = editor.canvas.shrink(16.).size();
    if extent.x < 250. || extent.y < 103. {
        return false;
    }
    let prompt_width = if component { 248. } else { 428. };
    let size = egui::vec2(extent.x.min(prompt_width), 100.);
    let rect = egui::Rect::from_center_size(editor.canvas.center(), size);
    let centered_row = egui::Layout::left_to_right(egui::Align::Center)
        .with_main_align(egui::Align::Center)
        .with_main_wrap(true);
    ui.scope_builder(
        egui::UiBuilder::new()
            .max_rect(rect)
            .layout(egui::Layout::top_down(egui::Align::Center)),
        |ui| {
            ui.allocate_ui_with_layout(egui::vec2(size.x, 30.), centered_row, |ui| {
                ui.label(
                    egui::RichText::new(if component {
                        "Create your first Sketch"
                    } else {
                        "Add a Component to begin"
                    })
                    .font(crate::ui::typography::semibold(18.)),
                );
                if widgets::button::toolbar_icon(
                    ui,
                    Icon::Close,
                    "Dismiss getting started",
                    "Dismiss getting started",
                    None,
                    true,
                )
                .clicked()
                {
                    ui.ctx().data_mut(|data| data.insert_temp(key, true));
                }
            });
            ui.add_space(4.);
            ui.allocate_ui_with_layout(egui::vec2(size.x, 28.), centered_row, |ui| {
                if component {
                    super::viewport_tools::create_sketch_button(
                        ui,
                        editor,
                        widgets::Action::Primary,
                        false,
                    );
                } else {
                    let create = widgets::button::icon_action(
                        ui,
                        Icon::Plus,
                        "Design a Component",
                        widgets::Action::Primary,
                        true,
                    );
                    let existing = "Add Existing Component…";
                    let help = "Choose an existing Component to add to this assembly.";
                    if crate::assembly_ui::can_use_project_component(editor) {
                        let sources = widgets::button::dropdown_action(
                            ui,
                            Icon::Folder,
                            existing,
                            widgets::Action::Ordinary,
                            true,
                        )
                        .on_hover_text(help);
                        widgets::submenu::popup(&sources, |ui| component_sources(ui, editor));
                    } else if widgets::button::icon_action(
                        ui,
                        Icon::Folder,
                        existing,
                        widgets::Action::Ordinary,
                        true,
                    )
                    .on_hover_text(help)
                    .clicked()
                    {
                        crate::assembly_ui::use_existing(editor);
                    }
                    if create.clicked() {
                        crate::assembly_ui::create_internal_component(editor);
                    }
                }
            });
        },
    )
    .response
    .contains_pointer()
}

/// These guides project existing source frames and qualified surface picks; they own no physics.
pub fn viewport_feedback(ui: &mut egui::Ui, editor: &Editor) {
    if crate::assembly_ui::placing_reference(editor) {
        return;
    }
    use bevy::math::DVec3;
    let length = editor.view.distance as f64 * crate::camera::VERTICAL_FACTOR as f64 * 40.
        / editor.canvas.height().max(1.) as f64;
    let project = |point| spatial::project(editor, DVec3::from_array(point));
    let label = |at: egui::Pos2, text: String, color: egui::Color32| {
        let mut job =
            egui::text::LayoutJob::simple(text, egui::FontId::proportional(12.), color, 300.);
        job.wrap.max_rows = 1;
        job.wrap.break_anywhere = true;
        job.wrap.overflow_character = Some('…');
        let galley = ui.painter().layout_job(job);
        let rect = egui::Rect::from_min_size(at, galley.size()).expand(4.);
        ui::annotations::paint(ui.painter(), rect, || {
            ui.painter().rect_filled(rect, 4., theme::SURFACE.color());
            ui.painter().galley(at, galley, color);
        });
    };
    if let Some((pose, axis, kind, moving)) = crate::construction::joint_guide(editor) {
        super::markers::joint_reference(
            ui,
            editor,
            pose,
            (
                if moving {
                    kind
                } else {
                    crate::source::JointKind::Fixed
                },
                axis,
                pose,
            ),
            theme::ACCENT.color(),
        );
        if let Some(origin) = project(pose.position) {
            label(
                origin + egui::vec2(8., 8.),
                if moving {
                    "Joint axis / anchor"
                } else {
                    "Connection anchor"
                }
                .into(),
                theme::ACCENT.color(),
            );
        }
    }
    if spatial::dragging(editor) {
        return;
    }
    let fixed = crate::assembly_ui::surface_repick_fixed(editor).or_else(|| {
        editor
            .construction
            .connect_pick
            .as_ref()
            .and_then(Option::as_ref)
    });
    if let Some(point) = fixed
        .and_then(|first| project(first.position))
        .filter(|point| editor.canvas.contains(*point))
    {
        ui.painter().circle_filled(point, 6., theme::CANVAS.color());
        ui.painter()
            .circle_stroke(point, 6., egui::Stroke::new(1.5, theme::ACCENT.color()));
        ui.painter().circle_filled(point, 2., theme::ACCENT.color());
    }
    let Some(pointer) = ui.ctx().pointer_hover_pos().filter(|point| {
        editor.canvas.contains(*point) && ui.ctx().layer_id_at(*point) == Some(ui.layer_id())
    }) else {
        return;
    };
    let Some(hit) = crate::viewport::surface(editor, pointer) else {
        return;
    };
    let connecting = spatial::connecting(editor);
    let repick_target = crate::assembly_ui::surface_repick_target(editor);
    let picking = connecting || repick_target.is_some();
    let valid = if let Some(body) = repick_target {
        if body == &hit.body {
            Ok(())
        } else {
            Err("Choose the highlighted part".into())
        }
    } else if connecting {
        crate::construction::connect_target(editor, &hit)
    } else {
        Ok(())
    };
    let color = if valid.is_ok() {
        theme::ACCENT.color()
    } else {
        theme::WARNING.color()
    };
    if let Some(point) = project(hit.position) {
        ui.painter().circle_stroke(
            point,
            if picking { 6. } else { 3. },
            egui::Stroke::new(1.5, color),
        );
        if picking
            && valid.is_ok()
            && let Some(normal) = project(
                (DVec3::from_array(hit.position) + DVec3::from_array(hit.normal) * length)
                    .to_array(),
            )
        {
            ui.painter()
                .arrow(point, normal - point, egui::Stroke::new(1.5, color));
        }
    }
    let name = editor.document().unwrap().object_name(&hit.id);
    let text = match valid {
        Err(reason) => reason,
        Ok(()) if repick_target.is_some() => return,
        Ok(()) if connecting => {
            if hit.body.scope == editor.occurrence {
                format!("{name} · choose Joint point")
            } else {
                format!("{name} · primary attachment surface")
            }
        }
        Ok(()) => name,
    };
    label(pointer + egui::vec2(14., 18.), text, color);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::documents::DocumentSession;
    use std::sync::atomic::AtomicBool;

    fn header_system(package: &std::path::Path, name: &str) -> std::path::PathBuf {
        std::fs::write(package.join("component.xml"), r#"<component schema="1" uid="uid://mmjljon26etxb7l5y4yhc2n7um" name="Part"><solid id="body" geometry="box" size="0.1 0.1 0.1"/><primary body="body"/></component>"#).unwrap();
        let uid = phoxal::model::identity::DefinitionUid::from_bytes([202; 16]).unwrap();
        let system = package.join("system.xml");
        std::fs::write(&system, format!(r#"<system schema="1" uid="{uid}" name="{name}"><include id="part" ownership="owned" path="component.xml"/><primary child="part"/></system>"#)).unwrap();
        system
    }

    #[test]
    fn compact_header_reserves_space_for_actions_when_source_and_fields_are_dirty() {
        let dir = tempfile::tempdir().unwrap();
        let path = header_system(
            dir.path(),
            "An intentionally long System definition for qualification",
        );
        let mut editor = Editor::testing(DocumentSession::open(&path).unwrap());
        let path = editor.active.clone().unwrap();
        let part = ObjectId::new("part").unwrap();
        editor
            .apply(&[Edit::Rename {
                id: part.clone(),
                label: "Edited".into(),
            }])
            .unwrap();
        editor
            .session
            .as_mut()
            .unwrap()
            .set_draft(
                &path,
                DraftKey {
                    object: Some(part),
                    field: "construction.transform.position0@m".into(),
                },
                "0.18".into(),
            )
            .unwrap();

        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        ctx.enable_accesskit();
        let width = 960.;
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(width, 720.),
                )),
                ..Default::default()
            },
            |ui| header(ui, &mut editor, false),
        );
        let nodes = output
            .platform_output
            .accesskit_update
            .as_ref()
            .unwrap()
            .nodes
            .clone();
        let shapes = std::mem::take(&mut output.shapes);
        output.drop_without_applying_deltas();
        let bounds = |label: &str| {
            nodes
                .iter()
                .find(|(_, node)| node.label() == Some(label))
                .unwrap_or_else(|| panic!("Missing {label} at {width}"))
                .1
                .bounds()
                .unwrap()
        };
        let mut right = 0.;
        for label in [
            "An intentionally long System definition for qualification",
            "Create Scenario",
            "Open Simulation",
            "Save",
        ] {
            let rect = bounds(label);
            assert!(
                rect.x0 >= right && rect.x1 <= f64::from(width),
                "{label} at {rect:?} follows {right}"
            );
            right = rect.x1;
        }
        for label in ["Create Scenario", "Open Simulation", "Save"] {
            assert!(
                shapes.iter().any(|shape| {
                    let egui::Shape::Text(text) = &shape.shape else {
                        return false;
                    };
                    text.galley.job.text == label
                        && !text.galley.elided
                        && shape
                            .clip_rect
                            .contains_rect(egui::Rect::from_min_size(text.pos, text.galley.size()))
                }),
                "{label} must be readable at {width}"
            );
        }
    }

    #[test]
    fn structure_headers_keep_add_actions_inside_the_resizable_sidebar() {
        let dir = tempfile::tempdir().unwrap();
        let component = dir.path().join("component.xml");
        std::fs::write(&component, r#"<component schema="1" uid="uid://mmjljon26etxb7l5y4yhc2n7um" name="Sidebar qualification"><solid id="body" label="An intentionally long named Solid within the authored Component" geometry="box" size="0.1 0.1 0.1"/><primary body="body"/><driver manifest="driver/Cargo.toml" tick_ns="10000000" memory_bytes="131072" fuel_per_callback="2000000"/></component>"#).unwrap();
        for width in [200., 248., 300.] {
            let mut editor = Editor::testing(DocumentSession::open(&component).unwrap());
            assert!(
                editor
                    .document()
                    .unwrap()
                    .definition()
                    .integration()
                    .unwrap()
                    .driver
                    .is_some()
            );
            editor.preferences.structure_width = width;
            let ctx = egui::Context::default();
            crate::ui::install(&ctx);
            ctx.enable_accesskit();
            let draw = |editor: &mut Editor| {
                ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(1440., 900.),
                        )),
                        ..Default::default()
                    },
                    |ui| super::super::structure::sidebar(ui, editor),
                )
            };
            draw(&mut editor).drop_without_applying_deltas();
            let mut output = draw(&mut editor);
            output.textures_delta.clear();
            let sidebar =
                egui::containers::panel::PanelState::load(&ctx, egui::Id::new("structure"))
                    .unwrap()
                    .outer_rect;
            assert!((sidebar.width() - width).abs() <= 0.5, "{sidebar:?}");
            assert_eq!(editor.preferences.structure_width, width);
            for heading in ["Solids", "Joints", "Mounts"] {
                assert!(
                    output.shapes.iter().any(|shape| {
                        let egui::Shape::Text(text) = &shape.shape else {
                            return false;
                        };
                        let rect = egui::Rect::from_min_size(text.pos, text.galley.size());
                        text.galley.job.text == heading
                            && !text.galley.elided
                            && sidebar.contains_rect(rect)
                            && shape.clip_rect.contains_rect(rect)
                    }),
                    "{heading} heading clipped in Structure {sidebar:?}"
                );
            }
            let nodes = &output
                .platform_output
                .accesskit_update
                .as_ref()
                .unwrap()
                .nodes;
            for name in ["Add to Solids", "Add to Joints", "Add to Mounts"] {
                let node = nodes
                    .iter()
                    .find_map(|(_, node)| (node.label() == Some(name)).then_some(node))
                    .unwrap_or_else(|| panic!("Missing {name}"));
                let rect = node.bounds().unwrap();
                assert!(
                    rect.x0 >= f64::from(sidebar.left()) && rect.x1 <= f64::from(sidebar.right()),
                    "{name} lies outside Structure {sidebar:?}: {rect:?}"
                );
            }
            for name in ["Open Code", "Configure Driver", "Delete Driver"] {
                assert!(
                    nodes.iter().all(|(_, node)| node.label() != Some(name)),
                    "{name} belongs in Develop"
                );
            }
            output.drop_without_applying_deltas();
        }
    }

    #[test]
    fn retained_capture_header_keeps_return_and_stale_status_visible_without_overlap() {
        let dir = tempfile::tempdir().unwrap();
        let system = header_system(dir.path(), "An intentionally long shared System definition");
        let scene = dir.path().join("scene.xml");
        std::fs::write(&scene, r#"<scene schema="1" uid="uid://fivcukrkfivcukrkfivcukrkfi"><environment gravity="0 0 0"/><include id="left" ownership="owned" path="system.xml"/><include id="right" ownership="owned" path="system.xml" position="1 0 0"/></scene>"#).unwrap();
        let capture = crate::run::Prepared::capture(&scene, &AtomicBool::new(false)).unwrap();
        for width in [1440., 1280., 1024.] {
            let mut editor = Editor::testing(DocumentSession::open(&scene).unwrap());
            editor.run.state.prepared = Some(capture.clone());
            editor.run.state.mode = crate::run::Mode::Paused;
            editor.execute(Intent::OpenSource(system.clone())).unwrap();
            assert!(editor.has_scene_return());
            editor
                .apply(&[Edit::Rename {
                    id: ObjectId::new("part").unwrap(),
                    label: "Changed part".into(),
                }])
                .unwrap();
            let ctx = egui::Context::default();
            crate::ui::install(&ctx);
            ctx.enable_accesskit();
            let draw = |editor: &mut Editor| {
                ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(width, 720.),
                        )),
                        ..Default::default()
                    },
                    |ui| header(ui, editor, false),
                )
            };
            draw(&mut editor).drop_without_applying_deltas();
            let output = draw(&mut editor);
            assert!(
                output
                    .platform_output
                    .accesskit_update
                    .as_ref()
                    .unwrap()
                    .nodes
                    .iter()
                    .any(|(_, node)| {
                        node.label() == Some("Return to Scene · Paused")
                            && node.role() == egui::accesskit::Role::Button
                    })
            );
            let labels: Vec<_> = output
                .shapes
                .iter()
                .filter_map(|shape| {
                    if let egui::Shape::Text(t) = &shape.shape {
                        Some((
                            t.galley.job.text.clone(),
                            egui::Rect::from_min_size(t.pos, t.galley.size()),
                            shape.clip_rect,
                        ))
                    } else {
                        None
                    }
                })
                .collect();
            let find = |text: &str| {
                labels
                    .iter()
                    .find(|(label, _, _)| label.contains(text))
                    .unwrap_or_else(|| panic!("missing {text} at {width}: {labels:?}"))
            };
            let (_, return_rect, clip) = find("Return to Scene");
            let (_, stale_rect, _) = find("Run uses earlier source");
            assert!(
                clip.contains_rect(*return_rect) && return_rect.bottom() <= 64.,
                "return link clipped at {width}: {labels:?}"
            );
            assert!(clip.contains_rect(*stale_rect) && stale_rect.bottom() <= 64.);
            assert!(
                !return_rect.intersects(*stale_rect),
                "capture state overlaps navigation at {width}: {labels:?}"
            );
            for (i, (label, rect, _)) in labels.iter().enumerate() {
                assert!(
                    rect.left() >= 0. && rect.right() <= width && rect.bottom() <= 64.,
                    "header overflow at {width}: {labels:?}"
                );
                if !label.is_empty() {
                    for (other, next, _) in &labels[i + 1..] {
                        assert!(
                            other.is_empty() || !rect.intersects(*next),
                            "overlapping header text at {width}: {labels:?}"
                        );
                    }
                }
            }
            output.drop_without_applying_deltas();
        }
    }
}
