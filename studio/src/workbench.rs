//! Studio workspace presentation and shared document actions.
pub(crate) mod activity;
pub(crate) mod attachment_inspection;
pub(crate) mod cad_commands;
pub(crate) mod captured_driver;
mod component_properties;
pub(crate) mod console;
#[cfg(test)]
mod console_qualification;
#[cfg(test)]
mod creation_qualification;
pub(crate) mod dashboard;
mod design_context;
pub(crate) mod design_overlay;
pub(crate) mod design_setting_geometry;
pub(crate) use design_context::reference_toggle;
mod design_targets;
mod develop;
pub(crate) mod file_actions;
mod free_simulation;
pub(crate) mod source_editor;
pub(crate) use free_simulation::select_scene as select_simulation_scene;
mod header;
pub(crate) fn clear_inspection(editor: &mut Editor) {
    editor.activity.panels.preview = None;
}
mod workspace;
pub(crate) use header::{work_name, work_name_matches};
#[cfg(test)]
mod history_qualification;
pub(crate) mod object_editor;
mod scene;
pub(crate) mod search;
mod simulation_startup;
mod simulation_tools;
pub(crate) mod solid_visibility;
mod status;
pub(crate) use scene::{
    authoring_setup as scene_authoring_setup, object_actions as scene_object_actions,
    open_selected as open_scene_selection, test_context as simulation_context,
};
pub(crate) mod markers;
pub(crate) mod navigation;
pub(crate) mod relationships;
pub mod spatial;
mod structure;
pub(crate) use structure::heading as structure_heading;
pub(crate) fn browser_collapsed(editor: &Editor) -> bool {
    structure::collapsed(editor)
}
mod system;
#[cfg(unix)]
mod test_hardware;
#[cfg(unix)]
pub(crate) use test_hardware::stop_reason as hardware_stop_reason;
mod test_targets;
mod test_tray;
mod viewport_tools;
pub(crate) mod welcome;
use crate::{
    app::{Editor, Intent, PickerPurpose, UiAction},
    state::Recovery,
    ui::{self, icons::Icon, theme, widgets},
};
use crate::{
    documents::DraftKey,
    source::{Definition, Edit, Kind},
};
use bevy_egui::egui;
use phoxal::model::identity::ObjectId;

fn workspace(editor: &Editor) -> bool {
    system::active(editor) || scene::active(editor)
}

fn properties_route(editor: &Editor) -> Option<&'static str> {
    if crate::construction::sketch::active(editor)
        || crate::construction::feature_task_active(editor)
    {
        None
    } else if spatial::editing_exact(editor) {
        Some("transform-editor")
    } else if crate::construction::editing(editor).is_some() {
        Some("solid-editor")
    } else if crate::assembly_ui::tentative_active(editor)
        || crate::assembly_ui::reviewing_attachment(editor)
        || crate::assembly_ui::reviewing_replacement(editor)
        || crate::assembly_ui::editing(editor).is_some()
    {
        Some("assembly-editor")
    } else if crate::mechanism_edit::editing(editor).is_some() {
        Some("mechanism-editor")
    } else if crate::integration_ui::editing(editor).is_some() {
        Some("integration-editor")
    } else if component_properties::active(editor) {
        Some(component_properties::ROUTE)
    } else if crate::scene_ui::environment_open(editor) {
        Some("scene-editor")
    } else {
        None
    }
}

pub(crate) fn has_model_viewport(editor: &Editor) -> bool {
    activity::Activity::current(editor).has_model(editor)
        || (activity::hardware_active(editor) && editor.canvas.is_positive())
}

pub(crate) fn hardware_navigation_allowed(_editor: &Editor) -> Result<(), String> {
    #[cfg(unix)]
    if _editor.activity.hardware.locks_navigation() {
        return Err(test_hardware::STOP_BEFORE_LEAVING.into());
    }
    Ok(())
}

pub(crate) fn search_active(editor: &Editor) -> bool {
    search::active(editor)
}

pub(crate) use navigation::remember as remember_view;

pub(crate) fn scroll_sketch(ui: &egui::Ui, editor: &mut Editor) {
    navigation::scroll(ui.ctx(), editor, false);
}

pub(crate) fn navigate_preview(
    ui: &egui::Ui,
    editor: &mut Editor,
    response: &egui::Response,
    allowed: bool,
) {
    navigation::viewport_scroll(ui, editor, allowed);
    if allowed && (response.hovered() || response.dragged()) {
        let (delta, modifiers) = ui.input(|i| (i.pointer.delta(), i.modifiers));
        navigation::drag(editor, response, delta, modifiers);
    }
}

pub(crate) fn open_project_entity(
    editor: &mut Editor,
    path: &std::path::Path,
    kind: Kind,
) -> Result<(), String> {
    activity::open_entity(editor, path, kind)
}

pub(crate) fn select_develop_activity(editor: &mut Editor) {
    activity::Activity::Develop.select(editor);
}

pub(crate) fn select_develop_hardware(editor: &mut Editor) {
    select_develop_activity(editor);
    develop::reveal_hardware(editor);
}

pub(crate) fn work_area_maximized(editor: &Editor) -> bool {
    editor.activity.maximized
}

pub(crate) fn can_toggle_work_area(editor: &Editor) -> bool {
    work_area_maximized(editor)
        || editor.viewport_command_active()
        || !editor.has_active_editor_draft()
}

pub(crate) fn toggle_work_area(editor: &mut Editor) {
    let maximized = work_area_maximized(editor);
    if can_toggle_work_area(editor) {
        editor.activity.maximized = !maximized;
    }
}

pub(crate) fn restore_work_area(editor: &mut Editor) {
    editor.activity.maximized = false;
}

pub(crate) fn restore_work_area_for_panel(editor: &mut Editor, route: &str) {
    if work_area_maximized(editor)
        && (activity::design_active(editor)
            || !editor.preferences.panel_layouts.get(route).detached)
    {
        restore_work_area(editor);
    }
}

pub(crate) fn open_console(editor: &mut Editor) {
    restore_work_area_for_panel(editor, "console");
    editor.console = true;
}

pub(crate) fn open_current_issues(editor: &mut Editor) {
    editor.console_view.show_current(None);
    open_console(editor);
}

pub(crate) fn open_console_history(editor: &mut Editor) {
    editor.console_view.show_all();
    open_console(editor);
}

pub(crate) fn toggle_console(editor: &mut Editor) {
    if console_visible(editor) {
        editor.console = false;
    } else {
        open_console(editor);
    }
}

pub(crate) fn show_controller_data(editor: &mut Editor) {
    editor.activity.dashboard.reveal = true;
    test_tray::select(editor, test_tray::View::Controller);
}
pub(crate) fn show_test_charts(editor: &mut Editor) {
    restore_work_area(editor);
    test_tray::select(editor, test_tray::View::Charts);
}

pub(crate) fn select_test_results(editor: &mut Editor) {
    test_tray::select(editor, test_tray::View::Results);
}

pub(crate) fn test_results_selected(editor: &Editor) -> bool {
    test_tray::selected(editor, test_tray::View::Results)
}

pub(crate) fn collapse_test_auxiliary(editor: &mut Editor) -> bool {
    if editor.console
        && !work_area_maximized(editor)
        && !editor.preferences.panel_layouts.get("console").detached
    {
        editor.console = false;
        true
    } else {
        test_tray::collapse_auxiliary(editor)
    }
}

pub(crate) fn console_visible(editor: &Editor) -> bool {
    editor.console
        && (!work_area_maximized(editor)
            || editor.preferences.panel_layouts.get("console").detached)
}

fn follow_selection(ctx: &egui::Context, editor: &mut Editor) {
    if !work_area_maximized(editor) {
        object_editor::follow_selection(ctx, editor);
    }
}

/// Temporary controls are layered over the model's drawing and input rectangle.
fn viewport_toolbar_overlay(
    ui: &egui::Ui,
    editor: &mut Editor,
    show_transport: bool,
) -> egui::Rect {
    use crate::construction::sketch;
    let drawing = sketch::drawing_active(editor) && !sketch::picking_plane(editor);
    let show_transport = show_transport
        && (crate::scenario_ui::visual_active(editor)
            || crate::run_ui::scene_visible(editor)
            || (activity::test_active(editor)
                && scene::active(editor)
                && crate::run_ui::other_simulation(editor).is_some()));
    let task = !sketch::active(editor)
        && !crate::construction::feature_task_active(editor)
        && viewport_tools::task_active(editor);
    if !drawing && !task && !show_transport {
        return egui::Rect::NOTHING;
    }
    let mut bounds = editor.canvas;
    // Leave the viewport's corner navigation accessible while a tool is active.
    let orientation = widgets::orientation::bounds(bounds);
    if !drawing && orientation.left() - bounds.left() >= 320. {
        bounds.max.x = orientation.left() - 8.;
    }
    let response = egui::Area::new(egui::Id::new("viewport-toolbar-overlay"))
        .order(egui::Order::Middle)
        .fixed_pos(bounds.min)
        .default_width(bounds.width())
        .constrain(false)
        .fade_in(false)
        .enabled(ui.is_enabled())
        .show(ui.ctx(), |ui| {
            ui.set_width(bounds.width());
            ui.set_clip_rect(ui.clip_rect().intersect(bounds));
            if show_transport {
                viewport_transport(ui, editor);
            }
            if drawing {
                system::sketch_toolbar(ui, editor);
            } else if task {
                viewport_tools::show(ui, editor);
            }
        })
        .response;
    let rect = response.rect.intersect(bounds);
    if rect.is_positive() {
        ui::annotations::protect(ui.ctx(), rect);
    }
    rect
}

fn viewport_transport(ui: &mut egui::Ui, editor: &mut Editor) {
    if crate::scenario_ui::visual_active(editor) {
        crate::scenario_ui::visual_transport(ui, editor);
    } else if activity::test_active(editor)
        && scene::active(editor)
        && let Some(source) = crate::run_ui::other_simulation(editor)
        && let Some(path) = crate::run_ui::simulation_owner(editor).map(std::path::Path::to_owned)
    {
        let name = source.header().name.clone();
        let kind = source.kind();
        widgets::transport::panel(ui, "retained-simulation", |ui| {
            if widgets::button::icon_action(
                ui,
                Icon::Play,
                &format!("Return to simulation · {name}"),
                widgets::Action::Ordinary,
                activity::can_browse(editor),
            )
            .clicked()
            {
                match activity::open_entity(editor, &path, kind) {
                    Ok(()) => activity::Activity::Test.switch_here(editor),
                    Err(error) => editor.fail(error),
                }
            }
            crate::scenario_ui::setup_runner_action(ui, editor);
        });
    } else {
        crate::run_ui::transport(ui, editor);
    }
}

pub fn show(ctx: &egui::Context, editor: &mut Editor, clipboard: &mut bevy_egui::EguiClipboard) {
    show_workspace(ctx, editor, clipboard);
    if let Some(path) = editor.activity.panels.destination.take() {
        clear_inspection(editor);
        editor.request(crate::app::Intent::Open(path));
        ctx.request_repaint();
    }
}

fn show_workspace(
    ctx: &egui::Context,
    editor: &mut Editor,
    clipboard: &mut bevy_egui::EguiClipboard,
) {
    crate::viewport::system_camera::update(editor);
    editor.viewport_hover = None;
    design_setting_geometry::reconcile(editor);
    spatial::poll_alignment(editor);
    if spatial::alignment_active(editor) || crate::construction::connecting(editor) {
        restore_work_area(editor);
    }
    crate::cache_ui::reset_layout_context(ctx, editor);
    ui::annotations::begin(ctx);
    editor.sync_project_presentation();
    ui::measurements(ctx, editor);
    ui::panels::install(ctx, &editor.preferences.panel_layouts);
    ui::frosted::begin(ctx);
    // A single-line field can surrender focus on Return while leaving the event unconsumed.
    // Preserve its ownership through this frame so the same key cannot also open an object.
    // A popup can close during this frame. Its Escape must not also cancel the source task below it.
    let popup_owned_input = egui::Popup::is_any_open(ctx);
    let view_menu_owned_input = viewport_tools::view_menu_open(ctx);
    let camera_popup_clear = !popup_owned_input || view_menu_owned_input;
    let focused_surface_owns_keyboard = ctx.egui_wants_keyboard_input() || popup_owned_input;
    let text_owned_keyboard =
        focused_surface_owns_keyboard || crate::scenario_ui::reserves_keyboard(editor);
    if has_model_viewport(editor)
        && editor.construction.placing.is_some()
        && !popup_owned_input
        && !ctx.text_edit_focused()
        && !ui::modal::blocks_owner(editor)
    {
        crate::construction::placement_keys(editor, ctx);
    }
    if editor.native_modal.is_none() && editor.native_utility_focus.is_none() {
        native_actions(ctx, editor, clipboard);
    }
    if editor.session.is_some()
        && !popup_owned_input
        && !ctx.text_edit_focused()
        && !ui::modal::blocks_owner(editor)
        && !design_setting_geometry::active(editor)
    {
        search::actions::workspace_shortcuts(ctx, editor);
    }
    search::shortcuts(ctx, editor);
    ui::install(ctx);
    ui::theme::configure(ctx, editor.preferences.interface);
    crate::cache_ui::show(ctx, editor);
    let mut root = egui::Ui::new(
        ctx.clone(),
        "root-workbench".into(),
        egui::UiBuilder::new()
            .layer_id(egui::LayerId::background())
            .max_rect(ctx.viewport_rect()),
    );
    if ui::modal::blocks_owner(editor) {
        root.disable();
    }
    ctx.data_mut(|d| {
        d.insert_temp(
            egui::Id::new("object-editor-blocked"),
            ui::modal::blocks_owner(editor),
        )
    });
    header::document_tabs(&mut root, editor);
    if editor.session.is_none() {
        editor.canvas = egui::Rect::NOTHING;
        crate::run_ui::input_lifecycle(ctx, editor);
        welcome::show(&mut root, editor);
        crate::library_ui::show(ctx, editor);
        crate::reuse_ui::show(ctx, editor);
        dialogs(ctx, editor);
        settings(ctx, editor);
        crate::code_editor::show(ctx, editor);
        keyboard(
            ctx,
            editor,
            text_owned_keyboard,
            focused_surface_owns_keyboard,
        );
        return;
    }
    if ui::panels::take_docked_properties_request(ctx) {
        restore_work_area(editor);
    }
    status::show(&mut root, editor);
    if console_visible(editor) {
        console::show(&mut root, editor);
    }
    activity::activity_rail(&mut root, editor);
    // Keep Home and the rail continuous. The document boundary starts
    // at the workspace edge, even when either side panel is hidden.
    let workspace_rect = root.available_rect_before_wrap();
    root.painter().hline(
        workspace_rect.x_range(),
        workspace_rect.top() - 0.5,
        egui::Stroke::new(1., theme::DIVIDER.color()),
    );
    let activity = activity::Activity::current(editor);
    let hardware = activity::hardware_active(editor);
    let setting_geometry = design_setting_geometry::active(editor);
    crate::run_ui::input_lifecycle(ctx, editor);
    let maximized = work_area_maximized(editor);
    ui::panels::suppress_docked_properties(ctx, maximized);
    let model_visible = activity.has_model(editor);
    let design_overlays =
        activity == activity::Activity::Design && model_visible && !setting_geometry;
    if design_overlays
        && editor.pending.is_none()
        && editor.recovery.is_none()
        && editor.error.is_none()
    {
        crate::construction::sketch::advance(ctx, editor);
    }
    if model_visible
        && !setting_geometry
        && !crate::construction::sketch::active(editor)
        && !crate::construction::feature_task_active(editor)
    {
        follow_selection(ctx, editor);
    }
    let sketch_overlays = activity == activity::Activity::Design
        && crate::construction::sketch::drawing_active(editor)
        && !crate::construction::sketch::picking_plane(editor);
    let active_properties = properties_route(editor)
        .filter(|route| *route != "scene-editor" || !ui::panels::layout(ctx, route).detached);
    let scene_overlays = !design_overlays && model_visible && scene::active(editor) && !hardware;
    let inspector = if maximized {
        None
    } else if design_overlays {
        active_properties
    } else if scene_overlays {
        active_properties.filter(|route| *route == "scene-editor")
    } else {
        None
    };
    let overlay = &mut editor.activity.design_overlay;
    if overlay.inspector != inspector {
        overlay.inspector = inspector;
        overlay.inspector_folded = false;
    }
    let canvas_overlays = design_overlays || scene_overlays;
    if !canvas_overlays {
        overlay.panel_rect = egui::Rect::NOTHING;

        overlay.shown = design_overlay::Panels::default();
    }
    let structure_visible = model_visible
        && !setting_geometry
        && !maximized
        && !crate::construction::sketch::browser_hidden(editor);
    activity::explorer::show(&mut root, editor);
    let test_workspace = activity == activity::Activity::Test && !hardware;
    let transport_docked = test_workspace && model_visible;
    if test_workspace {
        crate::run_ui::live_controls::prepare(editor);
    }
    if design_overlays {
        crate::construction::cad_timeline::show(&mut root, editor);
    }
    if structure_visible {
        structure::sidebar(&mut root, editor);
    }
    header::simulation_context(&mut root, editor);
    let source_visible = source_editor::owns_workspace(editor, activity);
    if !source_visible
        && !develop::active(editor, activity)
        && editor.activity.panels.preview.is_some()
    {
        workspace::inspector(&mut root, editor, |_, _| {});
    }
    let design_toolbar = !source_visible
        && activity == activity::Activity::Design
        && (system::active(editor) || editor.document().is_some_and(|doc| doc.kind().is_world()));
    if setting_geometry {
        design_setting_geometry::toolbar(&mut root, editor);
    } else if !source_visible
        && !develop::active(editor, activity)
        && (!design_toolbar || editor.design_draft.is_some())
    {
        command_bar(&mut root, editor, activity, hardware);
    }
    if test_workspace {
        if transport_docked && root.available_height() >= 44. {
            viewport_transport(&mut root, editor);
        }
        if !maximized && (!dashboard::active(editor) || crate::scenario_ui::results_visible(editor))
        {
            test_tray::show(&mut root, editor);
        }
        if crate::scenario_ui::visual_active(editor) {
            crate::analysis_ui::panel(&mut root, editor);
        }
    }
    egui::CentralPanel::default()
        .frame(egui::Frame::NONE)
        .show(&mut root, |ui| {
            if !model_visible {
                editor.canvas = egui::Rect::from_min_size(ui.cursor().min, egui::Vec2::ZERO);
                let work_area = ui.available_rect_before_wrap();
                ctx.data_mut(|data| {
                    data.insert_temp(egui::Id::new("object-editor-canvas"), work_area);
                    data.insert_temp(egui::Id::new("viewport-panel-bottom-clearance"), 0_f32);
                });
                #[cfg(unix)]
                if hardware {
                    test_hardware::show(ui, editor);
                    return;
                }
                if source_visible {
                    source_editor::show(ui, editor);
                    develop::finish_frame(editor, ctx);
                    return;
                }
                if develop::active(editor, activity) {
                    develop::show(ui, editor);
                    develop::finish_frame(editor, ctx);
                    return;
                }
                widgets::surface::Surface::Chrome
                    .frame()
                    .inner_margin(egui::Margin::same(24))
                    .show(ui, |ui| {
                        ui.set_min_size(ui.available_size());
                        activity::content(ui, editor, activity);
                    });
                return;
            }
            if ui.available_height() < 44. {
                editor.canvas = egui::Rect::from_min_size(ui.cursor().min, egui::Vec2::ZERO);
                return;
            }
            let docked_properties = active_properties.filter(|route| Some(*route) != inspector);
            let model = ui::panels::reserve_properties(ui, docked_properties, |ui| {
                if has_model_viewport(editor) && !setting_geometry && design_toolbar {
                    system::design_toolbar(ui, editor);
                }
            });
            let board = test_workspace && dashboard::active(editor) && !maximized;
            let area = model;
            let model = if board { dashboard::simulation(ui, editor, model) } else { model };
            editor.canvas = model;
            let view_tools = simulation_tools::show(ui, editor);
            if test_workspace {
                let mut palette = if board {
                    area.with_min_y(area.top() + 37.)
                } else {
                    model
                };
                if board && !editor.activity.dashboard.commands_visible {
                    palette = egui::Rect::NOTHING;
                } else if view_tools.is_positive() && view_tools.left() < palette.left() + 64. {
                    if view_tools.height() > view_tools.width() {
                        palette.min.x = view_tools.right();
                    } else {
                        palette.min.y = view_tools.bottom();
                    }
                }
                crate::run_ui::live_controls::panel(ui, editor, palette);
                if !crate::scenario_ui::visual_active(editor) {
                    crate::analysis_ui::panel(ui, editor);
                }
            }
            if !model.is_positive() { return; }
            if !maximized
                && activity != activity::Activity::Test
                && editor.console
                && !ui::panels::layout(ctx, "console").detached
            {
                // The dock resize edge owns its full hit area; canvas picking
                // must not steal the upper half of that shared boundary.
                editor.canvas.max.y -= ui.style().interaction.resize_grab_radius_side + 1.;
            }
            let analysis_docked = crate::analysis_ui::beside_viewport(ctx, editor);
            ctx.data_mut(|d| d.insert_temp(egui::Id::new("object-editor-canvas"), editor.canvas));
            ctx.data_mut(|d| {
                d.insert_temp(
                    egui::Id::new("viewport-panel-bottom-clearance"),
                    if crate::run_ui::scene_visible(editor) { 76_f32 } else { 0. },
                )
            });
            {
                let toolbar_rect = viewport_toolbar_overlay(ui, editor, !transport_docked);
                let mut panel_rect = egui::Rect::NOTHING;
                if canvas_overlays {
                    let mut look_at_sketch = false;
                    let feature_task = crate::construction::feature_task_active(editor)
                        && editor.pending.is_none() && editor.recovery.is_none() && editor.error.is_none();
                    let sketch_panels = crate::construction::sketch::panels(editor);
                    let beside_orientation = matches!(
                        inspector,
                        Some(component_properties::ROUTE | "solid-editor")
                    );
                    let overlay = &mut editor.activity.design_overlay;
                    overlay.shown = if sketch_overlays {
                        sketch_panels
                    } else {
                        design_overlay::Panels {
                            browser: structure_visible,
                            palette: (inspector.is_some() && !overlay.inspector_folded) || feature_task,
                        }
                    };
                    let inspector_panel = if inspector == Some("scene-editor") {
                        ui::panels::WorkspacePanel::SceneInspector
                    } else {
                        ui::panels::WorkspacePanel::FitInspector { beside_orientation }
                    };
                    let panels = overlay.shown;
                    if !sketch_overlays && let Some(route) = inspector {
                        panel_rect = ui::panels::anchor_workspace_properties(
                            ctx, route, inspector_panel, editor.canvas, panels.palette,
                        ).unwrap_or(egui::Rect::NOTHING);
                    }
                    if feature_task {
                        panel_rect = crate::construction::feature_task(ui, editor);
                    } else if sketch_overlays && panels.palette {
                        let task = crate::construction::sketch::command_panel_title(editor);
                        let panel = ui::panels::WorkspacePanel::SketchPalette;
                        let area = editor.canvas.with_min_y(
                            editor.canvas.top().max(toolbar_rect.bottom()),
                        );
                        let (rect, look_at) = panel.show(
                            ctx, area, egui::Id::new(task.unwrap_or("sketch-palette-overlay")), ui.is_enabled(),
                            |ui| crate::construction::sketch::palette(ui, editor),
                        );
                        panel_rect = rect;
                        look_at_sketch = look_at;
                    }
                    if panel_rect.is_positive() {
                        ui::annotations::protect(ctx, panel_rect);
                    }
                    editor.activity.design_overlay.panel_rect = panel_rect;
                    if look_at_sketch {
                        crate::construction::sketch::frame_editing(editor);
                    }
                }
                let over_panel = ctx.input(|input| input.pointer.interact_pos()).is_some_and(|position| {
                    panel_rect.contains(position) || toolbar_rect.contains(position) || view_tools.contains(position) || (test_workspace && ctx.layer_id_at(position).is_some_and(|id|id.order>ui.layer_id().order))
                });
                let mut canvas_input = editor.canvas;
                if structure_visible {
                    canvas_input.min.x += ui.style().interaction.resize_grab_radius_side + 1.;
                }
                if analysis_docked {
                    // Leave the adjacent panel's resize handle interactive.
                    canvas_input.max.x -= ui.style().interaction.resize_grab_radius_side + 1.;
                }
                let response = ui.allocate_rect(canvas_input, egui::Sense::click_and_drag());
                let preparing = crate::construction::import_progress(ui, editor, editor.canvas)
                    || simulation_startup::show(ui, editor);
                if !preparing && crate::run_ui::scene_visible(editor) && crate::try_system::empty_world(editor) {
                    ui.scope_builder(
                        egui::UiBuilder::new()
                            .max_rect(editor.canvas.shrink(24.))
                            .layout(egui::Layout::centered_and_justified(
                                egui::Direction::TopDown,
                            )),
                        |ui| {
                            let help = if editor.run.state.mode == crate::run::Mode::Stopped {
                                "Use Play to run this System and inspect its programs."
                            } else {
                                "Open Run options → View run data to see this System’s programs and Host."
                            };
                            ui.vertical_centered(|ui| {
                                ui.strong("No physical geometry");
                                ui.weak(help);
                            });
                        },
                    );
                }

                if preparing {
                    editor.viewport_hover = None;
                } else if setting_geometry {
                    design_setting_geometry::frame(editor);
                    let blocked = widgets::orientation::show(ui, &mut editor.view, editor.canvas).blocks_pointer;
                    navigation::viewport_scroll(ui, editor, !blocked && !popup_owned_input);
                    if !blocked
                        && !popup_owned_input
                        && ui.is_enabled()
                        && ctx.input(|input| input.focused)
                        && !egui::Popup::is_any_open(ctx)
                    {
                        let (delta, mods) = ctx.input(|i| (i.pointer.delta(), i.modifiers));
                        navigation::drag(editor, &response, delta, mods);
                        design_setting_geometry::canvas(editor, &response, ctx);
                    }
                    design_setting_geometry::captions(ui, editor);
                } else if crate::construction::sketch::active(editor) {
                    let input_allowed = !popup_owned_input
                        && ui.is_enabled()
                        && ctx.input(|input| input.focused)
                        && !egui::Popup::is_any_open(ctx);
                    let over_navigation = !crate::construction::sketch::drawing_active(editor)
                        && viewport_tools::floating_navigation(ui, editor);
                    crate::construction::sketch::canvas(
                        ui, editor, &response, input_allowed && !over_navigation, over_panel,
                    );
                } else if crate::scenario_ui::visual_active(editor) {
                    let controls_blocked = viewport_tools::canvas_controls(ui, editor) || over_panel;
                    let markers_blocked = markers::show(
                        ui,
                        editor,
                        ui.is_enabled() && ctx.input(|i| i.focused),
                    );
                    navigation::viewport_scroll(
                        ui,
                        editor,
                        !controls_blocked && camera_popup_clear,
                    );
                    let input_allowed = !controls_blocked
                        && !markers_blocked
                        && !popup_owned_input
                        && ui.is_enabled()
                        && ctx.input(|input| input.focused)
                        && !egui::Popup::is_any_open(ctx);
                    editor.viewport_hover =
                        crate::viewport::selection::pointer(&response, input_allowed);
                    if input_allowed {
                        crate::scenario_ui::visual_canvas(editor, &response);
                    }
                    navigation::viewport_drag(
                        ui,
                        editor,
                        &response,
                        !controls_blocked && !markers_blocked && camera_popup_clear,
                    );
                    scene::labels(ui, editor);
                } else {
                    let measuring = crate::viewport::measurement::active(editor);
                    let sectioning = crate::viewport::section::active(editor);
                    let aligning = spatial::alignment_picking(editor);
                    let selecting_cad_geometry = crate::construction::cad_selection_label(editor).is_some()
                        || spatial::move_task_active(editor);
                    let picking_parent = crate::assembly_ui::placement_contact::task_active(editor);
                    let attaching_bodies = crate::assembly_ui::current_attachment::active(editor);
                    let attaching_surfaces = crate::assembly_ui::surface_attachment::active(editor);
                    let connecting_mounts = crate::assembly_ui::mount_connection::active(editor);
                    let editing_mount = crate::assembly_ui::mount::active(editor);
                    let capturing = measuring || sectioning || aligning || selecting_cad_geometry || picking_parent || attaching_bodies || attaching_surfaces || connecting_mounts || editing_mount;
                    let controls_blocked =
                        (workspace(editor) && viewport_tools::canvas_controls(ui, editor)) || over_panel;
                    let section_handle = sectioning && crate::viewport::section::handle(
                        ui,
                        editor,
                        !controls_blocked && !popup_owned_input && ui.is_enabled()
                            && !egui::Popup::is_any_open(ctx),
                    );
                    let markers_blocked = workspace(editor) && !sectioning
                        && markers::show(
                            ui,
                            editor,
                            !capturing && ui.is_enabled() && ctx.input(|i| i.focused),
                        );
                    if workspace(editor)
                        && !capturing
                        && ((!controls_blocked && !markers_blocked) || response.context_menu_opened())
                        && ui.is_enabled()
                        && !view_menu_owned_input
                        && !viewport_tools::view_menu_open(ctx)
                        && !crate::assembly_ui::picking_surfaces(editor)
                    {
                        if scene::active(editor) {
                            scene::canvas_context(&response, editor);
                        } else {
                            system::canvas_context(&response, editor);
                        }
                    }
                    let input_allowed = !controls_blocked
                        && !section_handle
                        && !markers_blocked
                        && !popup_owned_input
                        && ui.is_enabled()
                        && ctx.input(|i| i.focused)
                        && !egui::Popup::is_any_open(ctx);
                    let move_handles = spatial::move_task_active(editor) && !crate::construction::picking_cad_target(editor);
                    let spatial = (!capturing || move_handles) && spatial::canvas(ui, editor, input_allowed);
                    if measuring {
                        crate::viewport::measurement::indicators(ui, editor);
                    }
                    spatial::alignment_indicators(ui, editor);
                    let pick_profiles = input_allowed
                        && !capturing
                        && !spatial
                        && !crate::assembly_ui::picking_surfaces(editor);
                    let profile_pick = workspace(editor) && !sectioning
                        && crate::construction::sketch::paint_selected(
                            ui,
                            editor,
                            &response,
                            pick_profiles,
                        );
                    if workspace(editor) && !measuring && !sectioning {
                        attachment_inspection::show(ui, editor);
                        if !selecting_cad_geometry && !aligning && !scene::active(editor) {
                            system::viewport_feedback(ui, editor);
                        }
                    }
                    // The View menu owns picking and keyboard input while the exposed canvas
                    // still accepts camera gestures.
                    let camera_allowed = !controls_blocked && !section_handle && camera_popup_clear;
                    navigation::viewport_scroll(ui, editor, camera_allowed);
                    navigation::viewport_drag(ui, editor, &response, camera_allowed && !markers_blocked);
                    let cad_pick = crate::construction::cad_reference_input(ui, editor, &response, input_allowed);
                    if aligning {
                        spatial::alignment_input(ui, editor, &response, input_allowed);
                    }
                    if picking_parent {
                        crate::assembly_ui::placement_contact::viewport_input(editor, &response, input_allowed);
                    }
                    if attaching_bodies {
                        crate::assembly_ui::current_attachment::viewport_input(editor, &response, input_allowed);
                    }
                    if attaching_surfaces {
                        crate::assembly_ui::surface_attachment::viewport_input(editor, &response, input_allowed);
                    }
                    if connecting_mounts {
                        crate::assembly_ui::mount_connection::viewport_input(ui, editor, &response, input_allowed);
                    }
                    if editing_mount && input_allowed {
                        crate::assembly_ui::mount::viewport_input(ui, editor, &response);
                    }
                    let joint_editing = crate::construction::joint_reference::canvas(ui, editor, &response, input_allowed)
                        || crate::construction::joint_motion::canvas(ui, editor, input_allowed);
                    let primitive = crate::construction::primitive::canvas(ui, editor, &response, input_allowed)
                        || crate::construction::primitive::duplicate_canvas(ui, editor, input_allowed);
                    if !primitive && !joint_editing && input_allowed && (response.hovered() || response.dragged()) {
                        let mods = ctx.input(|i| i.modifiers);
                        if measuring {
                            crate::viewport::measurement::pick(editor, &response, ctx);
                        }
                        if sectioning {
                            crate::viewport::section::pick(editor, &response);
                        }
                        let grab = capturing || spatial || crate::run_ui::canvas(editor, &response, ctx);
                        let assembly = grab || crate::assembly_ui::canvas(editor, &response, ctx);
                        let construction = assembly
                            || cad_pick
                            || profile_pick
                            || crate::construction::canvas(editor, &response, ctx);
                        editor.viewport_hover = crate::viewport::selection::pointer(
                            &response,
                            !construction && !editor.edit_in_progress(),
                        );
                        if !construction
                            && response.clicked()
                            && !mods.alt
                            && !crate::ui::click_modifiers(ctx, &response).shift
                            && let Some(position) = response.interact_pointer_pos()
                            && crate::viewport::pick(editor, position).is_none()
                        {
                            if let Some(session) = &mut editor.session {
                                session.selection = None;
                            }
                            editor.construction.clear_selection();
                            if crate::run_ui::scene_visible(editor) {
                                editor.run.inspector.selection = None;
                                if crate::viewport::runtime(editor){crate::run_ui::close_inspection(editor);}
                            }
                            editor.revision += 1;
                            follow_selection(ctx, editor);
                        }
                        if !construction
                            && response.clicked()
                            && (!mods.alt || scene::active(editor))
                            && let Some(position) = response.interact_pointer_pos()
                            && let Some(hit) = crate::viewport::surface(editor, position)
                        {
                            let click_mods = crate::ui::click_modifiers(ctx, &response);
                            if crate::viewport::runtime(editor) {
                                crate::run_ui::select_body(editor,hit.body,click_mods.alt);
                                return;
                            }
                            let id=hit.id.clone();
                            let viewport_selection = (!click_mods.alt && !response.double_clicked())
                                .then(|| crate::construction::capture_viewport_selection(editor, hit, (!click_mods.shift).then_some(position)))
                                .flatten();
                            crate::construction::select(editor, id.clone(), click_mods.shift);
                            object_editor::selection_clicked(editor);
                            if response.double_clicked() && scene::active(editor) {
                                scene::open_selected(editor);
                            }
                            if response.double_clicked()
                                && let Some(doc) = editor.document()
                                && let Definition::Assembly(c) = doc.definition()
                                && c.solids.iter().any(|s| s.id == id)
                            {
                                restore_work_area_for_panel(editor, "transform-editor");
                                spatial::open_exact(editor);
                            }
                            follow_selection(ctx, editor);
                            if let Some(selection) = viewport_selection
                                && crate::construction::selected(editor, &id)
                            {
                                editor.construction.remember_viewport_selection(selection);
                            }
                        }
                    }
                    if workspace(editor) && scene::active(editor) {
                        scene::labels(ui, editor);
                    }
                }
            }
        });
    if crate::assembly_ui::reviewing_attachment(editor) {
        restore_work_area_for_panel(editor, "assembly-editor");
    }
    ui::panels::suppress_docked_properties(ctx, work_area_maximized(editor));
    object_editor::decorate_panel(ctx, editor);
    if activity != activity::Activity::Develop && !hardware {
        spatial::exact_window(ctx, editor);
        crate::construction::show(ctx, editor);
        crate::assembly_ui::show(ctx, editor);
        crate::mechanism_edit::show(ctx, editor);
    }
    component_properties::show(ctx, editor);
    crate::ui::material::show(ctx, editor);
    if activity == activity::Activity::Test
        && !hardware
        && !crate::scenario_ui::visual_active(editor)
    {
        crate::run_ui::show(ctx, editor);
    }
    crate::run_ui::camera_view::reconcile(
        ctx,
        editor,
        activity == activity::Activity::Test && !hardware,
    );
    if !hardware {
        crate::scenario_ui::show(ctx, editor);
    }
    crate::software_check::build::show_output(ctx, editor);
    crate::library_ui::show(ctx, editor);
    if activity != activity::Activity::Develop && !hardware {
        crate::scene_ui::show(ctx, editor);
    }
    crate::integration_ui::show(ctx, editor);
    crate::reuse_ui::show(ctx, editor);
    properties(ctx, editor);
    dialogs(ctx, editor);
    settings(ctx, editor);
    crate::code_editor::show(ctx, editor);
    object_editor::continue_removal(ctx, editor);
    object_editor::removal(ctx, editor);
    if search::active(editor) {
        search::show(ctx, editor);
    } else {
        keyboard(
            ctx,
            editor,
            text_owned_keyboard,
            focused_surface_owns_keyboard,
        );
    }
    crate::construction::sketch::history::record_frame(ctx, editor);
    ui::annotations::finish(ctx);
}
fn command_bar(
    root: &mut egui::Ui,
    editor: &mut Editor,
    activity: activity::Activity,
    hardware: bool,
) {
    let capture = activity == activity::Activity::Test && crate::scenario_ui::visual_active(editor);
    let model_tools = !hardware
        && activity != activity::Activity::Develop
        && !activity.needs_project_target(editor)
        && workspace(editor);
    egui::Panel::top("workbench-command-bar")
        .frame(
            widgets::surface::Surface::Canvas
                .frame()
                .inner_margin(egui::Margin::symmetric(8, if capture { 0 } else { 5 })),
        )
        .show(root, |ui| {
            if capture {
                crate::scenario_ui::header(ui, editor);
            } else if activity == activity::Activity::Design && editor.design_draft.is_some() {
                system::draft_bar(ui, editor);
            } else if model_tools {
                system::header(ui, editor);
            } else {
                ui.horizontal(|ui| {
                    source_conflict(ui, editor);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        header::workspace_actions(ui, editor);
                    });
                });
            }
        });
}

pub(crate) fn history_available(editor: &Editor, redo: bool) -> bool {
    if source_editor::visible(editor, activity::Activity::current(editor)) {
        return source_editor::history_available(editor, redo);
    }
    editor.editable()
        && !crate::scenario_ui::visual_active(editor)
        && if let Some(available) = crate::construction::sketch::history::available(editor, redo) {
            available
        } else if editor.has_active_editor_draft() {
            !redo
        } else {
            editor.session.as_ref().is_some_and(|session| {
                if redo {
                    session.has_redo()
                } else {
                    session.has_undo()
                }
            })
        }
}
fn history(editor: &mut Editor, redo: bool) {
    if source_editor::visible(editor, activity::Activity::current(editor)) {
        source_editor::history(editor, redo);
        return;
    }
    if crate::scenario_ui::visual_active(editor) {
        editor.fail("Return to setup before undoing authored source changes".into());
        return;
    }
    if let Some(available) = crate::construction::sketch::history::available(editor, redo) {
        if available && editor.editable() {
            crate::construction::sketch::history::step(editor, redo);
        }
        return;
    }
    if editor.has_active_editor_draft() {
        if !redo && let Err(error) = editor.discard_active_editor_draft() {
            editor.fail(error);
        }
        return;
    }
    if let Some(session) = &mut editor.session {
        let result = if redo { session.redo() } else { session.undo() };
        if let Err(e) = result {
            editor.fail(e);
        } else {
            if session
                .selection
                .as_ref()
                .is_some_and(|selection| editor.active.as_ref() != Some(&selection.source))
            {
                session.selection = None;
            }
            let result = editor.refresh().and_then(|_| {
                // Undo may remove any occurrence in the current breadcrumb.
                while !editor.occurrence.is_empty() && !editor.has_current_occurrence() {
                    if !editor.back() {
                        break;
                    }
                }
                editor.persist_recovery()
            });
            if let Err(error) = result {
                editor.fail(error);
            }
        }
    }
}
fn source_conflict(ui: &mut egui::Ui, editor: &mut Editor) {
    let Some(path) = editor.active.clone() else {
        return;
    };
    let Some(conflict) = editor
        .session
        .as_ref()
        .and_then(|s| s.files().get(&path))
        .and_then(|s| s.conflict.clone())
    else {
        return;
    };
    ui.menu_button(
        egui::RichText::new("Source conflict").color(theme::WARNING.color()),
        |ui| {
            ui.set_max_width(360.);
            ui.label(conflict);
            for (label, choice, enabled) in [
                ("Use Disk", crate::documents::ConflictChoice::UseDisk, true),
                (
                    "Keep Draft",
                    crate::documents::ConflictChoice::KeepDraft,
                    editor.editable(),
                ),
            ] {
                if ui.add_enabled(enabled, egui::Button::new(label)).clicked() {
                    if let Err(error) = editor
                        .session
                        .as_mut()
                        .unwrap()
                        .resolve_conflict(&path, choice)
                        .and_then(|_| editor.refresh())
                    {
                        editor.fail(error);
                    }
                    ui.close();
                }
            }
        },
    );
}
fn properties(ctx: &egui::Context, editor: &mut Editor) {
    if editor.welcome.busy()
        || (editor.native_modal.is_some()
            && editor.native_modal.as_deref() != Some("definition-editor"))
    {
        return;
    }
    if editor.pending.is_some()
        || editor.new_root.is_some()
        || editor.recovery.is_some()
        || editor.error.is_some()
    {
        return;
    }
    if !editor.properties {
        return;
    }
    let Some(doc) = editor.document() else {
        return;
    };
    let Some(path) = editor.active.clone() else {
        return;
    };
    let key = DraftKey {
        object: None,
        field: "name".into(),
    };
    let mut name = editor
        .session
        .as_ref()
        .and_then(|s| s.files().get(&path))
        .and_then(|s| s.drafts.get(&key))
        .cloned()
        .unwrap_or_else(|| doc.header().name.clone());
    let category_key = DraftKey {
        object: None,
        field: "category".into(),
    };
    let mut category = match doc.definition() {
        Definition::Assembly(system) => Some(
            editor.session.as_ref().unwrap().files()[&path]
                .drafts
                .get(&category_key)
                .cloned()
                .unwrap_or_else(|| system.category.clone()),
        ),
        _ => None,
    };
    let collision_key = DraftKey {
        object: None,
        field: "self_collision".into(),
    };
    let mut self_collision = match doc.definition() {
        Definition::Assembly(system) => Some(
            editor.session.as_ref().unwrap().files()[&path]
                .drafts
                .get(&collision_key)
                .map_or(
                    system.self_collision == crate::source::SelfCollision::Authored,
                    |value| value == "authored",
                ),
        ),
        _ => None,
    };
    let mut open = true;
    let editable = editor.editable();
    let mut close = false;
    widgets::dialog::task_window(ctx, format!("{} · Definition", doc.header().name))
        .route("definition-editor")
        .open(&mut open)
        .default_width(310.)
        .resizable(true)
        .show(ctx, |ui| {
            widgets::dialog::header(ui, Icon::definition(doc.kind()), &doc.header().name, "Source definition");
            let mut enter = false;
            widgets::dialog::body(ui, "definition-fields", |ui| {
                let response = ui
                    .add_enabled_ui(editable, |ui| {
                        widgets::text_field::labeled(ui, "Name", &mut name)
                    })
                    .inner;
                if response.changed()
                    && let Err(error) =
                        editor
                            .session
                            .as_mut()
                            .unwrap()
                            .set_draft(&path, key.clone(), name.clone())
                {
                    editor.fail(error);
                }
                enter = response.lost_focus()
                    && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
                if let Some(category) = &mut category {
                    let response = ui.add_enabled_ui(editable, |ui| widgets::text_field::labeled(ui, "Category", category)).inner;
                    if response.changed()
                        && let Err(error) = editor.session.as_mut().unwrap().set_draft(&path, category_key.clone(), category.clone())
                    {
                        editor.fail(error);
                    }
                }
                if let Some(collides) = &mut self_collision {
                    let changed = ui.add_enabled_ui(editable, |ui| {
                        widgets::choice_card::toggle(ui, collides, "Allow internal collision")
                            .on_hover_text("Uses the contact settings of Joints and Attachments. Turning this off suppresses contact between Solids within each instance of this System.")
                            .changed()
                    }).inner;
                    if changed && let Err(error) = editor.session.as_mut().unwrap().set_draft(
                        &path, collision_key.clone(), if *collides { "authored" } else { "off" }.into(),
                    ) {
                        editor.fail(error);
                    }
                }
                ui.add_space(12.);
                ui.collapsing("Source details", |ui| {
                    ui.add(egui::Label::new(path.display().to_string()).selectable(true));
                    if let Some(uid) = &doc.header().uid {
                        ui.weak(uid.to_string());
                    }
                });
            });
            let actions = ui::modal::actions(ui, "Apply", editable && !name.trim().is_empty());
            if actions.apply || (enter && editable && !name.trim().is_empty()) {
                let mut edits = vec![Edit::RenameRoot(name.clone())];
                if let Some(category) = &category {
                    edits.push(Edit::SetCategory(category.clone()));
                }
                if let (Some(collides), Definition::Assembly(system)) = (self_collision, doc.definition()) {
                    let policy = if collides { crate::source::SelfCollision::Authored } else { crate::source::SelfCollision::Off };
                    if policy != system.self_collision {
                        edits.push(Edit::SetSelfCollision(policy));
                    }
                }
                let result = editor.apply(&edits).and_then(|_| {
                    let session = editor.session.as_mut().unwrap();
                    session.clear_draft(&path, &key)?;
                    session.clear_draft(&path, &category_key)?;
                    session.clear_draft(&path, &collision_key)
                });
                match result {
                    Ok(()) => close = true,
                    Err(error) => editor.fail(error),
                }
            }
            if actions.cancel {
                let session = editor.session.as_mut().unwrap();
                let _ = session.clear_draft(&path, &key);
                let _ = session.clear_draft(&path, &category_key);
                let _ = session.clear_draft(&path, &collision_key);
                close = true;
            }
        });
    editor.properties = open && !close;
}
pub(crate) fn native_dialogs(
    ctx: &egui::Context,
    editor: &mut Editor,
    clipboard: &mut bevy_egui::EguiClipboard,
) {
    native_actions(ctx, editor, clipboard);
    dialogs(ctx, editor);
    welcome::native_dialogs(ctx, editor);
    settings(ctx, editor);
    crate::cache_ui::show(ctx, editor);
    if editor.pending.is_none() && editor.error.is_none() && editor.recovery.is_none() {
        if activity::Activity::current(editor) != activity::Activity::Develop
            && !activity::hardware_active(editor)
        {
            spatial::exact_window(ctx, editor);
            crate::construction::show(ctx, editor);
            crate::assembly_ui::show(ctx, editor);
            crate::mechanism_edit::show(ctx, editor);
            crate::scene_ui::show(ctx, editor);
        }
        crate::ui::material::show(ctx, editor);
        crate::integration_ui::show(ctx, editor);
        crate::reuse_ui::show(ctx, editor);
        crate::scenario_ui::show(ctx, editor);
        crate::library_ui::show(ctx, editor);
        crate::run_ui::native_tasks(ctx, editor);
        crate::software_check::build::show_output(ctx, editor);
        properties(ctx, editor);
    }
    crate::code_editor::show(ctx, editor);
}
pub(crate) fn cancel_native_dialog(editor: &mut Editor, id: &str) {
    match id {
        "cache-manager" => crate::cache_ui::cancel(editor),
        "transform-editor" => {
            spatial::cancel(editor);
        }
        "solid-editor" => {
            crate::construction::cancel(editor);
        }
        crate::construction::SOLID_EXPORT_ROUTE => crate::construction::cancel_solid_export(editor),
        "mechanism-editor" => {
            crate::mechanism_edit::cancel(editor);
        }
        "driver-delete" => crate::integration_ui::cancel_delete(editor),
        "integration-editor" | crate::integration_ui::BOM_ROUTE => {
            crate::integration_ui::dismiss(editor);
        }
        "driver-editor" => {
            crate::integration_ui::cancel(editor);
        }
        "assembly-editor" | crate::assembly_ui::PROJECT_COMPONENT_PICKER_ROUTE => {
            crate::assembly_ui::cancel(editor);
        }
        "source-editor" | "source-result" | "source-progress" => {
            crate::reuse_ui::cancel(editor);
        }
        "material-editor" => editor.materials = None,
        "scene-editor" | "placement-editor" | "scene-frame-editor" => {
            crate::scene_ui::cancel(editor);
        }
        crate::scenario_ui::TEST_CONFIGURATION_ROUTE => {
            crate::scenario_ui::cancel_native_task(editor, true)
        }
        crate::scenario_ui::TEST_RUNNER_ROUTE => {
            crate::scenario_ui::cancel_native_task(editor, false)
        }
        "system-library" | crate::library_ui::SCENE_PICKER_ROUTE => {
            crate::library_ui::cancel(editor)
        }
        "related-scenarios" => crate::scenario_ui::close_related(editor),
        "build-result" => editor.run.build_result_open = false,
        crate::software_check::build::OUTPUT_ROUTE => {
            crate::software_check::build::close_output(editor)
        }
        "definition-editor" => {
            if let (Some(session), Some(path)) = (&mut editor.session, &editor.active) {
                let _ = session.clear_draft(
                    path,
                    &DraftKey {
                        object: None,
                        field: "name".into(),
                    },
                );
            }
            editor.properties = false;
        }
        "new-root" => editor.new_root = None,
        "unsaved-root" => {
            editor.pending = None;
            editor.error = None;
        }
        "workbench-error" => editor.error = None,
        "settings" => crate::settings::cancel(editor),
        crate::project_settings::ROUTE => crate::project_settings::cancel(editor),
        crate::release::ui::ROUTE => crate::release::ui::cancel(editor),
        "code-editor" => crate::code_editor::cancel(editor),
        crate::assembly_ui::design::DISCARD_ROUTE => {
            crate::assembly_ui::design::dismiss_discard(editor)
        }
        "recover-root" => {
            editor.recovery = None;
            let _ = editor.execute(Intent::Close);
        }
        _ => welcome::cancel_native_dialog(editor, id),
    }
}
fn dialogs(ctx: &egui::Context, editor: &mut Editor) {
    if crate::assembly_ui::design::confirming_discard(editor) {
        crate::assembly_ui::design::show_discard(ctx, editor);
    } else if let Some(intent) = editor
        .pending
        .as_ref()
        .filter(|intent| crate::try_system::review_close(editor, intent))
    {
        let free_simulation = crate::try_system::free_simulation(editor);
        let (title, confirm) = match intent {
            Intent::Quit if free_simulation => ("Close setup and quit?", "Quit Studio"),
            Intent::Quit => ("Close preview and quit?", "Quit Studio"),
            Intent::Open(_) => ("Open another document?", "Open and close preview"),
            Intent::Untitled(_) | Intent::New { .. } => {
                ("Create another document?", "Create and close preview")
            }
            _ if free_simulation => ("Close setup?", "Close setup"),
            _ => ("Close preview?", "Close preview"),
        };
        let destination = match intent {
            Intent::Open(path) => Some(path.clone()),
            _ => None,
        };
        let context = if free_simulation {
            "Free simulation"
        } else {
            crate::try_system::PREVIEW_LABEL
        };
        widgets::dialog::show(ctx, "unsaved-root", context, |ui| {
            widgets::dialog::header(ui, Icon::Scene, title, context);
            crate::ui::modal::body(ui, "preview-confirmation-details", |ui| {
                if let Some(path) = &destination {
                    ui.strong(selection_name(path))
                        .on_hover_text(path.display().to_string());
                    if let Some(folder) = path.parent() {
                        ui.weak(folder.display().to_string());
                    }
                    ui.add_space(8.);
                }
                ui.label(if free_simulation {
                    "Closing the setup clears its placements and run data."
                } else {
                    "Closing the preview clears its temporary setup and run data."
                });
                ui.weak("Use Save as Scenario to keep the setup.");
                if let Some(error) = &editor.error {
                    ui.colored_label(theme::ERROR.color(), error);
                }
            });
            let actions = widgets::dialog::Footer {
                accept: confirm,
                enabled: true,
                dismiss: if free_simulation {
                    "Keep setup"
                } else {
                    "Keep preview"
                },
                remove: None,
            }
            .show(ui);
            if actions.accept {
                if let Err(error) = editor.continue_pending(false) {
                    editor.fail(error);
                    widgets::dialog::refit(ui.ctx());
                }
            } else if actions.dismiss {
                editor.pending = None;
                editor.error = None;
            }
        });
    } else if editor.pending.is_some() {
        widgets::dialog::show(ctx, "unsaved-root", "Unsaved changes", |ui| {
            let draft = editor.has_unapplied_editor_draft() || editor.welcome.busy();
            let owner = editor
                .document()
                .map(|doc| doc.header().name.clone())
                .unwrap_or_else(|| "Studio".into());
            widgets::dialog::header(ui, Icon::Save, "Save changes?", &owner);
            crate::ui::modal::body(ui, "source-confirmation-details", |ui| {
                if draft {
                    widgets::dialog::notice(
                        ui,
                        widgets::dialog::Tone::Warning,
                        "Unapplied edits",
                        "Save Source keeps applied changes. Return to editing to apply the open draft first.",
                    );
                } else {
                    ui.label(match editor.pending.as_ref() {
                        Some(Intent::Quit) => "Save changes before quitting Studio.",
                        Some(Intent::Close) => "Save changes before closing this definition.",
                        _ => "Save changes before leaving this definition.",
                    });
                }
                if editor.has_preview_return()
                    && editor
                        .pending
                        .as_ref()
                        .is_some_and(crate::try_system::leaves_preview)
                {
                    ui.weak("Leaving this definition also closes its retained simulation preview.");
                }
                if let Some(error) = &editor.error {
                    ui.colored_label(theme::ERROR.color(), error);
                }
            });
            let actions = widgets::dialog::Footer {
                accept: if draft {
                    "Save Source"
                } else if editor.quick_simulation() {
                    "Save as Scenario…"
                } else if editor.untitled() {
                    "Keep Draft"
                } else {
                    "Save"
                },
                enabled: true,
                dismiss: if draft { "Return to editing" } else { "Cancel" },
                remove: None,
            }
            .show_with_secondary(
                ui,
                Some(widgets::dialog::Secondary {
                    label: "Don't save",
                    enabled: true,
                }),
            );
            if actions.accept && editor.quick_simulation() && !draft {
                if let Some(intent) = editor.pending.take() {
                    editor
                        .begin_first_save(Some(crate::app::FirstSaveAction::FinishPending(intent)));
                }
            } else if actions.accept || actions.secondary {
                if let Err(error) = editor.continue_pending(actions.accept) {
                    editor.fail(error);
                    widgets::dialog::refit(ui.ctx());
                }
            } else if actions.dismiss {
                editor.pending = None;
                editor.error = None;
            }
        });
    } else if editor.scenario_save_prompt {
        let response =
            widgets::dialog::show(ctx, "save-and-simulate", "Save and open Scenario", |ui| {
                widgets::dialog::header(
                    ui,
                    Icon::Save,
                    "Save and open Scenario",
                    "The setup will reference this saved definition.",
                );
                let actions = widgets::dialog::Footer {
                    accept: "Save and open Scenario",
                    enabled: true,
                    dismiss: "Cancel",
                    remove: None,
                }
                .show(ui);
                if actions.accept {
                    editor.scenario_save_prompt = false;
                    match editor.save() {
                        Ok(()) => editor.new_scenario_from_active(),
                        Err(error) => editor.fail(error),
                    }
                } else if actions.dismiss {
                    editor.scenario_save_prompt = false;
                }
            });
        if response.should_close() {
            editor.scenario_save_prompt = false;
        }
    } else if let Some(new) = &mut editor.new_root {
        let mut intent = None;
        let mut cancel = false;
        let mut browse = false;
        let mut choose_primary = false;
        let project_scenario = new.scenario_project.is_some();
        let subject = if new.project {
            "Project"
        } else {
            new.kind.label()
        };
        let task_title = if new.first_save {
            format!("Save {subject}")
        } else {
            format!("New {subject}")
        };
        widgets::dialog::show(ctx, "new-root", &task_title, |ui| {
            let context = if new.first_save {
                match &new.after_save {
                    Some(crate::app::FirstSaveAction::OpenCode { .. }) => {
                        "Choose a permanent location to save before opening code"
                    }
                    Some(crate::app::FirstSaveAction::CreateScenario) => {
                        "Save this definition to a permanent location before creating its Scenario"
                    }
                    Some(crate::app::FirstSaveAction::Simulate) => {
                        "Save this definition to a permanent location before opening Simulate"
                    }
                    Some(crate::app::FirstSaveAction::FinishPending(_)) => {
                        "Choose a permanent location for this Scenario"
                    }
                    Some(crate::app::FirstSaveAction::CreateBehavior { .. }) => {
                        "Save the System to a permanent location before creating its Behavior"
                    }
                    None => "Choose a permanent location for this draft",
                }
            } else if let Some(project) = &new.scenario_project {
                project.name.as_str()
            } else {
                match new.kind {
                    Kind::Component => "Reusable hardware, geometry, and Driver",
                    Kind::System => "Compose Components into a System",
                    Kind::Scene => "Reusable simulation environment",
                    Kind::Scenario => {
                        "Create a test and its Scene. A standalone System is copied into the new package."
                    }
                    Kind::Behavior => "Reusable Rust logic",
                }
            };
            let icon = if new.project {
                Icon::Folder
            } else {
                Icon::definition(new.kind)
            };
            widgets::dialog::header(ui, icon, &task_title, context);
            let destination = crate::ui::modal::body(ui, "new-root-form", |ui| {
                if new.project {
                    let previous = new.kind;
                    let label = ui.label("Template");
                    ui.scope(|ui| {
                        ui.spacing_mut().item_spacing.x = 12.;
                        widgets::form::radio_options(
                            ui,
                            label.id,
                            &mut new.kind,
                            &[Kind::System, Kind::Component, Kind::Behavior]
                                .map(|kind| (kind, kind.label())),
                        );
                    });
                    if new.kind != previous {
                        new.error = None;
                    }
                }
                let field =
                    widgets::text_field::labeled(ui, &format!("{subject} name"), &mut new.name);
                if new.focus_name {
                    field.request_focus();
                    new.focus_name = false;
                }
                if field.changed() {
                    new.update_location();
                    widgets::dialog::refit(ctx);
                    new.error = None;
                }
                if new.kind == Kind::Scenario && !new.first_save {
                    ui.label("Primary System");
                    ui.horizontal_wrapped(|ui| {
                        let name = new.primary_name.as_deref().unwrap_or("No System selected");
                        let label = ui.strong(name);
                        if let Some(source) = &new.primary {
                            label.on_hover_text(source.display().to_string());
                        }
                        if !project_scenario {
                            choose_primary = widgets::action(
                                ui,
                                "Choose Component or System…",
                                widgets::Action::Ordinary,
                                editor.picker.is_none(),
                            )
                            .clicked();
                        }
                    });
                }
                if !new.project
                    && !project_scenario
                    && widgets::choice_card::toggle(ui, &mut new.create_folder, "Create folder")
                        .changed()
                {
                    new.update_location();
                    new.error = None;
                }
                if !project_scenario {
                    let label = ui.label(if new.create_folder {
                        "Parent folder"
                    } else {
                        "Destination folder"
                    });
                    let location = widgets::text_field::with_action(
                        ui,
                        &mut new.parent_location,
                        "Choose folder…",
                    );
                    let location_field = location.field.labelled_by(label.id);
                    if location_field.changed() {
                        new.custom_location = false;
                        new.update_location();
                        widgets::dialog::refit(ctx);
                        new.error = None;
                    }
                    browse = location.action.clicked();
                }
                let destination = new.destination();
                let preview = if new.name.trim().is_empty() && new.create_folder {
                    format!(
                        "{}/new-{}",
                        new.parent_location.trim_end_matches('/'),
                        subject.to_lowercase()
                    )
                } else {
                    new.location.clone()
                };
                let entry = if new.project {
                    "project.xml"
                } else {
                    new.kind.entry()
                };
                let path = std::path::Path::new(&preview).join(entry);
                widgets::destination::show(ui, &path, std::path::Path::new(&new.parent_location));
                if let Err(error) = &destination
                    && !new.name.trim().is_empty()
                {
                    ui.colored_label(theme::WARNING.color(), error);
                }
                if !project_scenario {
                    widgets::dialog::disclosure(
                        ui,
                        "Optional setup",
                        egui::Id::new("new-root-options"),
                        false,
                        |ui| {
                            widgets::form::stacked_choice(
                                ui,
                                "new-document-vcs",
                                "Version control metadata",
                                if new.git_metadata { "Git" } else { "None" },
                                |ui| {
                                    ui.selectable_value(&mut new.git_metadata, false, "None");
                                    ui.selectable_value(&mut new.git_metadata, true, "Git");
                                },
                            );
                            if new.git_metadata {
                                ui.weak(
                                    "Adds .gitignore and .gitattributes. Existing settings are kept.",
                                );
                            }
                            if !new.first_save && !new.project {
                                ui.add_space(theme::SECTION_GAP);
                                widgets::choice_card::toggle(ui, &mut new.edit_now, "Edit now");
                            }
                        },
                    );
                }
                if let Some(error) = &new.error {
                    ui.colored_label(theme::ERROR.color(), error);
                }
                destination
            });
            crate::ui::modal::footer(ui, |ui| {
                if widgets::action(
                    ui,
                    &format!(
                        "{} {subject}",
                        if new.first_save { "Save" } else { "Create" }
                    ),
                    widgets::Action::Primary,
                    destination.is_ok()
                        && (new.first_save || new.kind != Kind::Scenario || new.primary.is_some())
                        && widgets::numeric::form_valid(ctx),
                )
                .clicked()
                {
                    intent = Some(Intent::New {
                        kind: new.kind,
                        project: new.project,
                        directory: destination.unwrap(),
                        name: new.name.trim().into(),
                        create_folder: new.create_folder,
                        git_metadata: new.git_metadata,
                        edit_now: new.project || project_scenario || new.edit_now,
                    });
                }
                cancel = widgets::action(ui, "Cancel", widgets::Action::Ordinary, true).clicked();
            });
        });
        if let Some(intent) = intent {
            if editor.new_root.as_ref().is_some_and(|form| form.first_save) {
                let Intent::New {
                    directory,
                    name,
                    create_folder,
                    git_metadata,
                    ..
                } = intent
                else {
                    unreachable!()
                };
                let resume = editor
                    .new_root
                    .as_ref()
                    .and_then(|form| form.after_save.clone());
                match editor.first_save(&directory, name, create_folder, git_metadata) {
                    Ok(()) => {
                        editor.new_root = None;
                        widgets::dialog::close(ctx, "new-root");
                        match resume {
                            Some(crate::app::FirstSaveAction::CreateScenario) => {
                                editor.new_scenario_from_active();
                            }
                            Some(crate::app::FirstSaveAction::Simulate) => {
                                editor.switch_tab_simulation(crate::app::SimulationTarget::Resume);
                            }
                            Some(crate::app::FirstSaveAction::FinishPending(intent)) => {
                                editor.request(intent);
                            }
                            Some(crate::app::FirstSaveAction::CreateBehavior {
                                name,
                                open_code,
                            }) => {
                                select_develop_activity(editor);
                                if let Err(error) = editor.create_behavior(name, open_code) {
                                    editor.fail(error);
                                }
                            }
                            _ => {}
                        }
                    }
                    Err(error) => editor.new_root.as_mut().unwrap().error = Some(error),
                }
                return;
            }
            let edit_now = matches!(&intent, Intent::New { edit_now: true, .. });
            let references_active = editor.new_root.as_ref().is_some_and(|form| {
                form.kind == Kind::Scenario
                    && form.primary.is_some()
                    && form.primary == editor.active
            });
            if project_scenario || editor.dirty() && (edit_now || references_active) {
                editor.request(intent);
                if project_scenario && editor.pending.is_none() {
                    if let Some(error) = editor.error.take() {
                        if let Some(form) = &mut editor.new_root {
                            form.error = Some(error);
                        }
                    } else {
                        editor.new_root = None;
                        widgets::dialog::close(ctx, "new-root");
                    }
                }
            } else {
                match editor.execute(intent) {
                    Ok(()) => {
                        editor.new_root = None;
                        widgets::dialog::close(ctx, "new-root");
                    }
                    Err(error) => {
                        if let Some(form) = &mut editor.new_root {
                            form.error = Some(error);
                        }
                    }
                }
            }
        } else if cancel {
            editor.new_root = None;
            widgets::dialog::close(ctx, "new-root");
        } else if choose_primary {
            editor.picker(PickerPurpose::ScenarioSystem);
        } else if browse {
            editor.picker(PickerPurpose::NewLocation);
        }
    }
    if editor.recovery.is_some() && editor.pending.is_none() {
        widgets::dialog::show(ctx, "recover-root", "Recover unsaved changes?", |ui| {
            let owner = editor
                .document()
                .map(|doc| doc.header().name.clone())
                .unwrap_or_else(|| "Studio".into());
            widgets::dialog::header(ui, Icon::Undo, "Restore the previous session", &owner);
            ui.label("Recover source edits and field drafts. Studio will flag conflicts with changes on disk.");
            crate::ui::modal::footer(ui, |ui| {
                if widgets::action(ui, "Recover", widgets::Action::Primary, true).clicked()
                    && let Err(error) = editor.restore_recovery()
                {
                    editor.fail(error);
                }
                if ui.button("Discard Recovery").clicked()
                    && let Some(session) = &editor.session
                {
                    match Recovery::discard(session.recovery_key()) {
                        Ok(()) => editor.recovery = None,
                        Err(error) => editor.fail(error),
                    }
                }
            });
        });
    }
    if editor.pending.is_none()
        && let Some(error) = editor.error.clone()
    {
        let selection = editor.open_failure.clone();
        let opening = selection.is_some();
        let title = if opening {
            "Couldn’t open document"
        } else {
            "Action could not complete"
        };
        widgets::dialog::show(ctx, "workbench-error", title, |ui| {
            let owner = selection.as_deref().map(selection_name).unwrap_or_else(|| {
                editor
                    .document()
                    .map_or_else(|| "Studio".into(), |doc| doc.header().name.clone())
            });
            widgets::dialog::header(ui, Icon::Error, title, &owner);
            widgets::dialog::body(ui, "action-error", |ui| {
                ui.add(egui::Label::new(&error).selectable(true).wrap());
                if !opening {
                    crate::try_system::correction(ui, editor, &error);
                }
            });
            let actions = widgets::dialog::Footer {
                accept: if opening {
                    "Choose another file…"
                } else {
                    ""
                },
                enabled: editor.picker.is_none(),
                dismiss: if opening
                    && (crate::try_system::owns_session(editor) || editor.has_preview_return())
                {
                    "Keep preview"
                } else {
                    "Close"
                },
                remove: None,
            }
            .show(ui);
            if actions.accept {
                editor.picker(PickerPurpose::Open);
            } else if actions.dismiss {
                editor.error = None;
            }
        });
    }
}
fn selection_name(path: &std::path::Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}
fn settings(ctx: &egui::Context, editor: &mut Editor) {
    crate::settings::show(ctx, editor);
    crate::project_settings::show(ctx, editor);
    crate::release::ui::show(ctx, editor);
}
fn camera_shortcuts(ctx: &egui::Context, editor: &mut Editor) {
    // Camera navigation is also available in read-only test captures, after focused surfaces.
    if ctx.input_mut(|i| i.consume_key(egui::Modifiers::SHIFT, egui::Key::F)) {
        crate::viewport::fit_all(editor);
    } else if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::F)) {
        crate::viewport::fit(editor);
    }
}

fn can_open_selection_with_enter(editor: &Editor) -> bool {
    !crate::construction::cad_feature_editor_open(editor)
        && !editor.edit_in_progress_except_occurrence_inspection()
        && !spatial::has_draft(editor)
        && !crate::assembly_ui::selecting_placement_parent(editor)
}

fn keyboard(
    ctx: &egui::Context,
    editor: &mut Editor,
    text_owned_keyboard: bool,
    focused_surface_owns_keyboard: bool,
) {
    if design_setting_geometry::active(editor) {
        if !focused_surface_owns_keyboard && !egui::Popup::is_any_open(ctx) {
            if ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
                design_setting_geometry::finish(editor);
            } else {
                camera_shortcuts(ctx, editor);
            }
        }
        return;
    }
    if editor.project_settings.is_some()
        || editor.release.is_some()
        || crate::assembly_ui::design::confirming_discard(editor)
        || crate::construction::exporting_solid(editor)
    {
        return;
    }
    if crate::scenario_ui::visual_active(editor) {
        if !focused_surface_owns_keyboard
            && !ctx.egui_wants_keyboard_input()
            && !egui::Popup::is_any_open(ctx)
        {
            if has_model_viewport(editor) {
                camera_shortcuts(ctx, editor);
            }
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
                crate::scenario_ui::escape(editor);
            }
        }
        return;
    }
    if editor.welcome.busy()
        || (editor.native_modal.is_some()
            && editor.native_modal.as_deref() != Some("definition-editor"))
    {
        return;
    }
    if editor.pending.is_some()
        || editor.new_root.is_some()
        || editor.recovery.is_some()
        || editor.error.is_some()
    {
        if !ctx.egui_wants_keyboard_input()
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            if editor.error.is_some() {
                editor.error = None;
            } else if editor.pending.is_some() {
                editor.pending = None;
            } else if editor.new_root.is_some() {
                editor.new_root = None;
            }
        }
        return;
    }
    if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::S))
        && editor.can_save_work()
        && let Err(e) = editor.save_work()
    {
        editor.fail(e);
    }
    if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::O)) {
        editor.picker(PickerPurpose::Open);
    }
    // Egui logical matching ignores additional Shift; admit the specific shortcut first.
    // Buttons own keyboard navigation, but only text edits own local text Undo/Redo.
    if !ctx.text_edit_focused()
        && !egui::Popup::is_any_open(ctx)
        && !crate::scenario_ui::reserves_keyboard(editor)
    {
        if ctx.input_mut(|i| {
            i.consume_key(
                egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
                egui::Key::Z,
            )
        }) {
            history(editor, true);
        } else if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Z)) {
            history(editor, false);
        }
    }
    if editor.construction.placing.is_some() {
        return;
    }
    if !text_owned_keyboard
        && !ctx.text_edit_focused()
        && !egui::Popup::is_any_open(ctx)
        && crate::construction::sketch::drawing_active(editor)
        && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::D))
    {
        crate::construction::sketch::dimension_shortcut(ctx, editor);
        return;
    }
    if text_owned_keyboard || ctx.egui_wants_keyboard_input() {
        // A focused toolbar button still leaves the Design camera shortcuts available.
        if activity::design_active(editor)
            && has_model_viewport(editor)
            && !crate::construction::sketch::active(editor)
            && !ctx.text_edit_focused()
            && !egui::Popup::is_any_open(ctx)
            && !ui::modal::blocks_owner(editor)
        {
            camera_shortcuts(ctx, editor);
        }
        return;
    }
    if crate::construction::sketch::active(editor) {
        if crate::construction::sketch::picking_plane(editor) {
            camera_shortcuts(ctx, editor);
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            crate::construction::sketch::escape(editor);
        } else if crate::construction::sketch::can_finish_into_sweep(editor)
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::E))
        {
            crate::construction::sketch::finish_into_sweep(
                editor,
                crate::construction::sketch::SweepKind::Extrusion,
            );
        } else if crate::construction::sketch::operation_active(editor)
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::F))
        {
            crate::construction::sketch::frame_operation(editor);
        } else if crate::construction::sketch::drawing_active(editor)
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::F))
        {
            crate::construction::sketch::frame_editing(editor);
        } else if ctx.input_mut(|i| {
            i.consume_key(egui::Modifiers::NONE, egui::Key::Delete)
                || i.consume_key(egui::Modifiers::NONE, egui::Key::Backspace)
        }) {
            crate::construction::sketch::remove_picked_geometry(editor);
        } else {
            crate::construction::sketch::complete_sketch_tool(ctx, editor);
        }
        return;
    }
    if spatial::alignment_picking(editor) {
        camera_shortcuts(ctx, editor);
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            spatial::cancel(editor);
        }
        return;
    }
    if crate::construction::cad_selection_label(editor).is_some()
        || crate::construction::component_parameters_active(editor)
    {
        camera_shortcuts(ctx, editor);
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            crate::construction::cancel(editor);
        }
        return;
    }
    if has_model_viewport(editor)
        && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::F2))
        && let Some(id) = editor.selected().cloned()
    {
        object_editor::begin_rename(editor, &id);
        return;
    }
    if has_model_viewport(editor) {
        camera_shortcuts(ctx, editor);
    }
    if has_model_viewport(editor)
        && workspace(editor)
        && !crate::viewport::measurement::active(editor)
        && !crate::viewport::section::active(editor)
    {
        if !scene::active(editor) || scene::authoring_setup(editor) {
            spatial::shortcuts(ctx, editor);
        }
        if can_open_selection_with_enter(editor)
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter))
        {
            if scene::active(editor) {
                scene::open_selected(editor);
            } else {
                system::open_selected(editor);
            }
        }
        if ctx.input_mut(|i| {
            i.consume_key(egui::Modifiers::NONE, egui::Key::Delete)
                || i.consume_key(egui::Modifiers::NONE, egui::Key::Backspace)
        }) && editor.editable()
            && (!scene::active(editor) || scene::authoring_setup(editor))
            && let Some(id) = editor.selected().cloned()
            && editor.document().is_some_and(|doc| {
                doc.kind() != Kind::Scenario || doc.object_element(id.as_str()).is_some()
            })
            && let Err(error) = crate::assembly_ui::remove(editor, id)
        {
            editor.fail(error);
        }
    } else if activity::Activity::current(editor) == activity::Activity::Develop
        && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter))
        && let Some(id) = editor.selected().cloned()
        && let Some(doc) = editor.document()
        && let Some(child) = doc
            .definition()
            .children()
            .iter()
            .find(|c| c.id.as_str() == id.as_str())
        && let Err(error) = activity::open_occurrence(editor, &child.id)
    {
        editor.fail(error);
    }
    if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
        if editor.error.is_some() {
            editor.error = None;
        } else if editor.pending.is_some() {
            editor.pending = None;
        } else if editor.new_root.is_some() {
            editor.new_root = None;
        } else if crate::viewport::section::escape(editor)
            || crate::viewport::measurement::cancel(editor)
            || crate::assembly_ui::escape_placement(editor)
            || crate::construction::cancel(editor)
            || crate::mechanism_edit::cancel(editor)
            || spatial::cancel(editor)
            || crate::assembly_ui::cancel(editor)
            || crate::scene_ui::cancel(editor)
            || crate::integration_ui::dismiss(editor)
            || crate::reuse_ui::cancel(editor)
        {
        } else if editor.properties {
            editor.properties = false;
        } else if editor.settings {
            editor.settings = false;
        } else if editor.selected().is_some() {
            if let Some(session) = &mut editor.session {
                session.selection = None;
            }
            editor.construction.clear_selection();
            editor.revision = editor.revision.wrapping_add(1);
        } else if editor.design_draft.is_none() {
            editor.back();
        }
    }
}

pub(crate) fn native_actions(
    ctx: &egui::Context,
    editor: &mut Editor,
    clipboard: &mut bevy_egui::EguiClipboard,
) {
    for action in std::mem::take(&mut editor.native_actions) {
        // AppKit and Winit may both report the same accelerator. Route it once.
        let key = match action {
            UiAction::Undo | UiAction::Redo => egui::Key::Z,
            UiAction::SelectAll => egui::Key::A,
            UiAction::Copy => egui::Key::C,
            UiAction::Cut => egui::Key::X,
            UiAction::Paste => egui::Key::V,
        };
        ctx.input_mut(|input| input.events.retain(|event| !matches!(event,
            egui::Event::Key { key: event_key, modifiers, .. } if *event_key == key && modifiers.command
        )));
        // Read-only labels own selections too. Copy is valid without an editable field,
        // including labels inside dialogs; let egui route it to the selected text.
        if !ctx.text_edit_focused() && !matches!(action, UiAction::Copy) {
            if ui::modal::blocks_owner(editor) || egui::Popup::is_any_open(ctx) {
                continue;
            }
            match action {
                UiAction::Undo => history(editor, false),
                UiAction::Redo => history(editor, true),
                _ => {}
            }
            continue;
        }
        let event = match action {
            UiAction::Cut => egui::Event::Cut,
            UiAction::Copy => egui::Event::Copy,
            UiAction::Paste => {
                let Some(text) = clipboard.get_text() else {
                    continue;
                };
                egui::Event::Paste(text)
            }
            action => egui::Event::Key {
                key: if matches!(action, UiAction::SelectAll) {
                    egui::Key::A
                } else {
                    egui::Key::Z
                },
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: if matches!(action, UiAction::Redo) {
                    egui::Modifiers::COMMAND | egui::Modifiers::SHIFT
                } else {
                    egui::Modifiers::COMMAND
                },
            },
        };
        ctx.input_mut(|input| input.events.push(event));
    }
}

#[cfg(test)]
mod selection_qualification {
    use super::*;

    #[test]
    fn return_does_not_reopen_the_selected_object_while_editing_cad_features() {
        use crate::ui_qualification::{click, context, focus_text_input, frame};

        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("component.xml");
        let xml = r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae" name="CAD detail">
  <solid id="plate" label="Test plate" geometry="cad"><cad>
    <box id="stock" size="0.06 0.03 0.012"/>
    <hole id="bore" center="0 0" diameter="0.004" depth="through"/>
  </cad></solid>
  <primary body="plate"/>
</component>"#;
        std::fs::write(&path, xml).unwrap();
        let mut editor = Editor::testing(crate::documents::DocumentSession::open(&path).unwrap());
        let plate = ObjectId::new("plate").unwrap();
        editor.select(plate.clone());
        let ctx = context();
        click(&ctx, &mut editor, "Hole · bore");
        assert!(frame(&ctx, &mut editor, vec![]).contains_key("Diameter (mm)"));
        assert!(!crate::construction::has_draft(&editor));
        focus_text_input(&ctx, &mut editor, "4");
        frame(
            &ctx,
            &mut editor,
            vec![
                egui::Event::Key {
                    key: egui::Key::A,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::COMMAND,
                },
                egui::Event::Text("5".into()),
            ],
        );
        assert!(crate::construction::has_draft(&editor));
        let enter = |pressed| egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        ctx.memory_mut(|memory| {
            if let Some(id) = memory.focused() {
                memory.surrender_focus(id);
            }
        });
        assert!(!ctx.egui_wants_keyboard_input());
        frame(&ctx, &mut editor, vec![enter(true)]);
        let viewport_error = editor.error.take();
        frame(&ctx, &mut editor, vec![enter(false)]);

        let output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1440., 900.),
                )),
                focused: true,
                ..Default::default()
            },
            |ui| {
                show(
                    ui.ctx(),
                    &mut editor,
                    &mut bevy_egui::EguiClipboard::default(),
                )
            },
        );
        let (row, _) = output
            .platform_output
            .accesskit_update
            .as_ref()
            .unwrap()
            .nodes
            .iter()
            .find(|(_, node)| {
                node.role() == egui::accesskit::Role::Button && node.label() == Some("Test plate")
            })
            .expect("Test plate Structure row");
        let row = *row;
        output.drop_without_applying_deltas();
        frame(
            &ctx,
            &mut editor,
            vec![egui::Event::AccessKitActionRequest(
                egui::accesskit::ActionRequest {
                    action: egui::accesskit::Action::Focus,
                    target_tree: egui::accesskit::TreeId::ROOT,
                    target_node: row,
                    data: None,
                },
            )],
        );
        assert_eq!(
            ctx.memory(|memory| memory.focused().map(|id| id.accesskit_id())),
            Some(row),
            "The Structure row should have focus before testing Return."
        );
        frame(&ctx, &mut editor, vec![enter(true)]);
        assert!(
            viewport_error.is_none() && editor.error.is_none(),
            "Return should keep the CAD editor from opening a different task: viewport {viewport_error:?}, row {:?}",
            editor.error,
        );
        assert_eq!(crate::construction::editing(&editor), Some(&plate));
        assert!(frame(&ctx, &mut editor, vec![]).contains_key("Apply Dimensions"));
        assert!(crate::construction::has_draft(&editor));
        assert!(!editor.source_dirty());
        assert!(!editor.session.as_ref().unwrap().has_undo());
    }

    #[test]
    fn native_task_disables_owner_actions_and_does_not_undo_source_from_an_unfocused_field() {
        let dir = tempfile::tempdir().unwrap();
        let mut source = crate::documents::DocumentSession::create(
            dir.path(),
            Kind::System,
            phoxal::model::identity::DefinitionUid::from_bytes([49; 16]).unwrap(),
            "Original",
        )
        .unwrap();
        source.save().unwrap();
        let mut editor = Editor::testing(source);
        let entry = editor.session.as_ref().unwrap().entry.clone();
        editor
            .session
            .as_mut()
            .unwrap()
            .apply(&entry, &[Edit::RenameRoot("Changed".into())])
            .unwrap();
        editor.refresh().unwrap();
        editor.settings = true;
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        let mut clipboard = bevy_egui::EguiClipboard::default();
        editor.native_actions.push(UiAction::Undo);
        ctx.run_ui(egui::RawInput::default(), |_| {
            native_actions(&ctx, &mut editor, &mut clipboard)
        })
        .drop_without_applying_deltas();
        assert_eq!(editor.document().unwrap().header().name, "Changed");
        assert!(history_available(&editor, false));
        editor.execute(Intent::Close).unwrap();
        ctx.enable_accesskit();
        crate::ui::modal::begin(&ctx);
        let mut out = ctx.run_ui(egui::RawInput::default(), |_| {
            show(&ctx, &mut editor, &mut clipboard)
        });
        out.textures_delta.clear();
        let nodes = &out.platform_output.accesskit_update.as_ref().unwrap().nodes;
        for label in [
            "Settings",
            "New Document…",
            "Open Document…",
            "Find in Folder…",
        ] {
            let node = &nodes
                .iter()
                .find(|(_, n)| n.label() == Some(label))
                .unwrap()
                .1;
            assert!(node.is_disabled(), "owner action {label} must be disabled");
        }
        out.drop_without_applying_deltas();
    }
    #[test]
    fn shift_release_in_click_frame_preserves_two_solid_selection() {
        let temp = tempfile::tempdir().unwrap();
        let mut session = crate::documents::DocumentSession::create(
            temp.path(),
            Kind::Component,
            phoxal::model::identity::DefinitionUid::from_bytes([61; 16]).unwrap(),
            "Test",
        )
        .unwrap();
        let mut a = crate::construction::new_solid(crate::source::Geometry::Box([0.1; 3]));
        a.id = ObjectId::new("a").unwrap();
        let mut b = a.clone();
        b.id = ObjectId::new("b").unwrap();
        session
            .apply(
                &session.entry.clone(),
                &[Edit::AddSolid(a.clone()), Edit::AddSolid(b.clone())],
            )
            .unwrap();
        session.save().unwrap();
        let mut editor = Editor::testing(session);
        let ctx = egui::Context::default();
        let mut frame = |mut events: Vec<egui::Event>, modifiers| {
            events.push(egui::Event::ModifiersChanged(modifiers));
            let mut rectangles = Vec::new();
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(300., 300.),
                    )),
                    events,
                    ..Default::default()
                },
                |root| {
                    rectangles.push(system::object_row(root, &mut editor, &a.id, Icon::Solid).rect);
                    rectangles.push(system::object_row(root, &mut editor, &b.id, Icon::Solid).rect);
                    follow_selection(root.ctx(), &mut editor);
                },
            );
            output.textures_delta.clear();
            rectangles
        };
        let rectangles = frame(Vec::new(), egui::Modifiers::NONE);
        for (index, modifiers) in [(0, egui::Modifiers::NONE), (1, egui::Modifiers::SHIFT)] {
            let pos = rectangles[index].center();
            frame(
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers,
                    },
                ],
                modifiers,
            );
            frame(
                vec![egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers,
                }],
                egui::Modifiers::NONE,
            );
        }
        assert_eq!(editor.selected(), Some(&b.id));
        assert_eq!(
            editor.construction.additional,
            std::collections::BTreeSet::from([a.id.clone()])
        );
        assert!(crate::construction::editing(&editor).is_none());
        assert!(!editor.dirty(), "selection must not change authored source");
    }
}
