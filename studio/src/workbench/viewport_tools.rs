//! Compact viewport presentation. Existing source, camera and Run owners execute every action.
use super::*;
use crate::viewport::modeling_context;

pub(super) fn canvas_controls(ui: &mut egui::Ui, editor: &mut Editor) -> bool {
    let over_navigation = floating_navigation(ui, editor);
    let before = editor.view.clone();
    let panel = super::design_overlay::task_rect(editor);
    let orientation =
        widgets::orientation::show_avoiding(ui, &mut editor.view, editor.canvas, panel);
    if orientation.preset_changed {
        crate::viewport::keep_pending_frame_after_view_preset(editor, &before);
    }
    super::remember_view(editor, before);
    if crate::viewport::measurement::active(editor) || crate::viewport::section::active(editor) {
        return orientation.blocks_pointer || over_navigation;
    }
    let welcome = if scene::active(editor) {
        scene::empty_definition(ui, editor)
    } else {
        system::empty_definition(ui, editor)
    };
    let guidance =
        !super::activity::design_active(editor) && system::construction_guidance(ui, editor);
    orientation.blocks_pointer || over_navigation || welcome || guidance
}

pub(super) fn getting_started(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    title: &str,
    description: &str,
    actions: impl FnOnce(&mut egui::Ui, &mut Editor),
) -> bool {
    let key = egui::Id::new(("viewport-getting-started-dismissed", &editor.active));
    if ui.ctx().data(|d| d.get_temp::<bool>(key)).unwrap_or(false) {
        return false;
    }
    let available = super::design_overlay::frame_rect(editor).shrink(24.);
    let size = available.size().min(egui::vec2(510., 200.));
    if size.x < 340. || size.y < 150. {
        return false;
    }
    let rect = egui::Rect::from_center_size(available.center(), size);
    let response = ui
        .scope_builder(
            egui::UiBuilder::new()
                .max_rect(rect)
                .layout(egui::Layout::top_down(egui::Align::Min)),
            |ui| {
                widgets::surface::Surface::Frosted.show(ui, |ui| {
                    ui.set_width(size.x - 48.);
                    if widgets::panel_header::show(ui, "", "Dismiss getting started", |ui| {
                        ui.label(
                            egui::RichText::new(title).font(crate::ui::typography::semibold(24.)),
                        );
                    }) {
                        ui.ctx().data_mut(|d| d.insert_temp(key, true));
                    }
                    ui.add_space(8.);
                    ui.weak(description);
                    ui.add_space(20.);
                    ui.horizontal_wrapped(|ui| actions(ui, editor));
                })
            },
        )
        .inner
        .response;
    crate::ui::frosted::region(ui, response.rect);
    response.contains_pointer()
}

pub(super) fn authoring(editor: &Editor) -> bool {
    !crate::scenario_ui::visual_active(editor)
        && (!scene::active(editor) || scene::authoring_setup(editor))
}

pub(super) fn create_sketch_button(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    style: widgets::Action,
    compact: bool,
) {
    const LABEL: &str = "Create Sketch";
    const HELP: &str = "Choose an origin plane or a planar face, then draw a profile.";
    let enabled = crate::construction::can_begin_sketch(editor);
    let button = if compact {
        widgets::button::toolbar_icon(ui, Icon::Sketch, LABEL, HELP, None, enabled)
    } else {
        widgets::button::icon_action(ui, Icon::Sketch, LABEL, style, enabled).on_hover_text(HELP)
    };
    if button
        .on_disabled_hover_text("Finish or cancel your current edit before creating a sketch.")
        .clicked()
    {
        crate::construction::begin_sketch(editor);
    }
}

pub(super) fn task_active(editor: &Editor) -> bool {
    crate::viewport::section::active(editor)
        || crate::viewport::measurement::active(editor)
        || crate::construction::feature_task_active(editor)
        || crate::construction::pending_import_label(editor).is_some()
        || editor.construction.placing.is_some()
        || spatial::placing(editor)
        || editor.construction.connect_pick.is_some()
        || crate::assembly_ui::surface_pick_guidance(editor).is_some()
}

pub(super) fn feature_tools(ui: &mut egui::Ui, editor: &mut Editor, compact: bool) {
    use crate::construction::{self, sketch};

    if sketch::operation_active(editor) {
        let ready = sketch::solid_preview(editor).is_some();
        let picking = sketch::picking_operation_profile(editor);
        let picking_axis = sketch::picking_operation_axis(editor);
        let crossing = sketch::operation_axis_crosses_profile(editor);
        let (label, help) = if picking {
            ("Frame Profiles", "Fit the available profiles in view (F).")
        } else if picking_axis {
            (
                "Frame Axes",
                "Fit the straight Sketch lines and profile in view (F).",
            )
        } else if crossing {
            (
                "Frame Profile",
                "Show the profile and revolution axis face-on (F).",
            )
        } else {
            ("Frame Preview", "Fit the current preview in view (F).")
        };
        let enabled = picking || picking_axis || crossing || ready;
        let button = if compact {
            widgets::button::toolbar_icon(ui, Icon::Focus, label, help, None, enabled)
        } else {
            widgets::button::icon_action(ui, Icon::Focus, label, widgets::Action::Ordinary, enabled)
                .on_hover_text(help)
        };
        if button.clicked() {
            sketch::frame_operation(editor);
        }
        if ready && !compact {
            ui.separator();
            ui.colored_label(theme::ACCENT.color(), "3D Preview");
        }
    } else if !compact && let Some(label) = construction::cad_selection_label(editor) {
        let response = ui.colored_label(theme::ACCENT.color(), label);
        if construction::adjusting_cad_edges(editor) {
            response.on_hover_text(
                "Drag the handle or press Tab for an exact size. Return applies the draft.",
            );
        }
    }
}

pub(super) fn show(ui: &mut egui::Ui, editor: &mut Editor) {
    if crate::construction::sketch::drawing_active(editor) {
        return;
    }
    let stack_references =
        crate::viewport::measurement::stack_clearance_references(editor, ui.available_width());
    let section_active = crate::viewport::section::active(editor);
    let width = ui.available_width();
    let height = if section_active {
        crate::viewport::section::toolbar_height(editor, width)
    } else if stack_references {
        61.
    } else if super::activity::design_active(editor) && super::system::active(editor) {
        super::cad_commands::TOOLBAR_HEIGHT + 4.
    } else {
        40.
    };
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), height),
        egui::Sense::hover(),
    );
    ui.painter().rect_filled(rect, 0., theme::SURFACE.color());
    ui.painter().hline(
        rect.x_range(),
        rect.bottom(),
        egui::Stroke::new(1., theme::DIVIDER.color()),
    );
    ui.scope_builder(
        egui::UiBuilder::new()
            .max_rect(rect.shrink2(egui::vec2(8., 4.)))
            .layout(if stack_references || section_active {
                egui::Layout::top_down(egui::Align::Min)
            } else {
                egui::Layout::left_to_right(egui::Align::Center)
            }),
        |ui| {
            if section_active {
                crate::viewport::section::toolbar(ui, editor, width);
                return;
            }
            if crate::construction::feature_task_active(editor) {
                feature_tools(ui, editor, false);
                return;
            }
            if spatial::placing(editor) {
                placement_toolbar(ui, editor);
                return;
            }
            if let Some(name) = crate::construction::pending_import_label(editor) {
                let assembly = crate::construction::placing_step_assembly(editor);
                let title = if assembly {
                    format!("Place {name} · Rigid STEP assembly")
                } else {
                    format!("Place {name}")
                };
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if widgets::action(ui, "Place", widgets::Action::Primary, true)
                        .on_hover_text(
                            "Place the preview (Enter), or click a position in the viewport.",
                        )
                        .clicked()
                    {
                        crate::construction::accept_placement(editor);
                    }
                    if widgets::action(ui, "Cancel", widgets::Action::Ordinary, true)
                        .on_hover_text("Cancel the import (Esc).")
                        .clicked()
                    {
                        crate::construction::cancel_placement(editor);
                    }
                    ui.add_sized(
                        egui::vec2(ui.available_width(), 30.),
                        egui::Label::new(title.as_str())
                            .halign(egui::Align::Min)
                            .truncate(),
                    )
                    .on_hover_text(if assembly {
                        "Place all supplier bodies together as one rigid Solid. You can add Mounts to the imported geometry."
                    } else {
                        &title
                    });
                });
                return;
            }
            if surface_picking_toolbar(ui, editor) {
                return;
            }
            if crate::viewport::measurement::toolbar(ui, editor, stack_references) {
                return;
            }
            world_tools(ui, editor);
        },
    );
}

pub(super) fn world_tools(ui: &mut egui::Ui, editor: &mut Editor) {
    let authoring = authoring(editor);
    let scenario_setup = editor
        .document()
        .is_some_and(|doc| doc.kind() == Kind::Scenario);
    let compact = ui.available_width() < 535.;
    let logical_try = crate::try_system::empty_world(editor);
    if !logical_try {
        if authoring && !scenario_setup {
            if editor.editable() && scene::active(editor) {
                let add = widgets::button::chrome_menu(
                    ui,
                    Icon::Plus,
                    if editor
                        .try_system
                        .as_ref()
                        .is_some_and(|setup| setup.environment.is_some())
                    {
                        "Add participant"
                    } else {
                        "Add to Scene"
                    },
                    "Add objects to this definition.",
                );
                widgets::submenu::popup(&add, |ui| scene::system_add(ui, editor));
                scene::assembly_command(ui, editor);
                super::free_simulation::placement_action(ui, editor);
            }
            if !super::activity::design_active(editor) {
                if compact {
                    transform_control(ui, editor, egui::RectAlign::BOTTOM_START);
                } else {
                    authoring_tools(ui, editor, egui::RectAlign::BOTTOM_START);
                }
            }
        } else if !authoring
            && crate::run_ui::scene_visible(editor)
            && !crate::scenario_ui::visual_active(editor)
        {
            scene::tools(ui, editor);
            ui.separator();
        }
    }
    if scene::active(editor) {
        super::design_overlay::inspector_control(ui, editor);
    }
    crate::viewport::system_camera::toolbar(ui, editor);
    if let Some(solid) = &editor.construction.placing {
        let guidance =
            crate::construction::placement_prompt(editor).unwrap_or(match solid.geometry {
                crate::source::Geometry::Imported { .. } => {
                    "Place imported Solid · Click or Enter · Esc to cancel"
                }
                crate::source::Geometry::Cad(_) => {
                    "Place CAD Solid · Click or Enter · Esc to cancel"
                }
                _ if scene::active(editor) => "Place Box · Click or Enter · Esc to cancel",
                _ => "Place Solid · Click or Enter · Esc to cancel",
            });
        ui.add_sized(
            egui::vec2(ui.available_width().max(0.), 30.),
            egui::Label::new(guidance).truncate(),
        )
        .on_hover_text(guidance);
    }
    if !authoring
        && !logical_try
        && crate::run_ui::scene_visible(editor)
        && !crate::scenario_ui::visual_active(editor)
    {
        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width().max(0.), 30.),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| scene::interaction_feedback(ui, editor),
        );
    }
}

fn placement_toolbar(ui: &mut egui::Ui, editor: &mut Editor) {
    let idle = !spatial::dragging(editor);
    let compact = ui.available_width() < 535.;
    let (_, (cancel, place)) = egui::containers::Sides::new()
        .height(32.)
        .spacing(12.)
        .shrink_left()
        .truncate()
        .show(
            ui,
            |ui| {
                let guidance = "Drag the handles to position the part, then choose Place.";
                ui.add(
                    egui::Label::new(if compact { "Place & attach" } else { guidance }).truncate(),
                )
                .on_hover_text(guidance);
            },
            |ui| {
                let cancel =
                    widgets::action(ui, "Cancel", widgets::Action::Ordinary, true).clicked();
                let place = widgets::action(ui, "Place", widgets::Action::Primary, idle)
                    .on_hover_text("Attach the part at the previewed placement. Enter.")
                    .clicked();
                frame_selection(ui, editor);
                (cancel, place)
            },
        );
    if cancel {
        spatial::cancel(editor);
    } else if place {
        spatial::finish_placement(editor);
    }
}

fn surface_picking_toolbar(ui: &mut egui::Ui, editor: &mut Editor) -> bool {
    if crate::construction::local_joint_picker(editor) {
        return false;
    }
    let repick = crate::assembly_ui::surface_pick_guidance(editor);
    let revising = repick.is_some();
    let guidance = repick.or_else(|| {
        let first = editor.construction.connect_pick.as_ref()?;
        Some(if first.is_some() {
            "2 of 2 · Pick a surface on another part".into()
        } else {
            "1 of 2 · Pick the first surface".into()
        })
    });
    let Some(guidance) = guidance else {
        return false;
    };
    let action = if revising { "Back to review" } else { "Cancel" };
    let (_, (back, list)) = egui::containers::Sides::new()
        .height(32.)
        .spacing(12.)
        .shrink_left()
        .truncate()
        .show(
            ui,
            |ui| {
                ui.add(egui::Label::new(&guidance).truncate())
                    .on_hover_text(&guidance)
            },
            |ui| {
                let back = widgets::action(ui, action, widgets::Action::Ordinary, true)
                    .on_hover_text(if revising {
                        "Return to the existing attachment draft. Esc."
                    } else {
                        "Cancel surface picking. Esc."
                    })
                    .clicked();
                let list = !revising
                    && editor
                        .document()
                        .is_some_and(|doc| !doc.definition().children().is_empty())
                    && widgets::action(ui, "Choose from list…", widgets::Action::Ordinary, true)
                        .on_hover_text("Choose the bodies and keep their current placement.")
                        .clicked();
                frame_selection(ui, editor);
                (back, list)
            },
        );
    if back && revising {
        crate::assembly_ui::cancel_surface_repick(editor);
    } else if back {
        crate::construction::cancel(editor);
    } else if list {
        editor.construction.connect_pick = None;
        crate::assembly_ui::named_connection(editor);
    }
    true
}

fn view_menu_key(ctx: &egui::Context) -> egui::Id {
    egui::Id::new(("viewport-view-menu", ctx.viewport_id()))
}

pub(super) fn view_menu_open(ctx: &egui::Context) -> bool {
    let key = view_menu_key(ctx);
    ctx.data(|data| data.get_temp::<egui::Id>(key))
        .is_some_and(|id| egui::Popup::is_id_open(ctx, id))
}

pub(super) fn floating_navigation(ui: &egui::Ui, editor: &mut Editor) -> bool {
    use ui::panels::{
        FULL_VIEWPORT_NAVIGATION_WIDTH, VIEWPORT_NAVIGATION_BOTTOM_MARGIN, VIEWPORT_NAVIGATION_ID,
        viewport_navigation_fits,
    };
    let bounds = editor.canvas;
    if !viewport_navigation_fits(bounds) {
        return false;
    }
    let pointer = ui.input(|input| input.pointer.interact_pos());
    let visible = crate::run_ui::dock_visible(ui.ctx(), editor);
    let response = egui::Area::new(egui::Id::new(VIEWPORT_NAVIGATION_ID))
        .order(egui::Order::Foreground)
        .fixed_pos(egui::pos2(
            bounds.center().x,
            bounds.bottom() - VIEWPORT_NAVIGATION_BOTTOM_MARGIN,
        ))
        .pivot(egui::Align2::CENTER_BOTTOM)
        .movable(false)
        .enabled(ui.is_enabled())
        .show(ui.ctx(), |ui| {
            widgets::surface::Surface::Floating
                .frame()
                .inner_margin(egui::Margin::symmetric(5, 3))
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.x = 2.;
                    ui.horizontal(|ui| {
                        if super::activity::design_active(editor) && authoring(editor) {
                            let enabled = editor.viewport_command_active()
                                || !task_active(editor)
                                    && !crate::construction::sketch::active(editor)
                                    && !editor.has_active_editor_draft();
                            ui.add_enabled_ui(enabled, |ui| {
                                if bounds.width() < FULL_VIEWPORT_NAVIGATION_WIDTH {
                                    transform_control(ui, editor, egui::RectAlign::TOP_START);
                                } else {
                                    authoring_tools(ui, editor, egui::RectAlign::TOP_START);
                                }
                            });
                            ui.separator();
                        }
                        if !visible
                            || if crate::viewport::runtime(editor) {
                                crate::run_ui::inspector(editor).selection.is_some()
                            } else {
                                editor.selected().is_some()
                            }
                        {
                            frame_selection(ui, editor);
                        }
                        if visible
                            && widgets::button::toolbar_icon(
                                ui,
                                Icon::Focus,
                                "Frame all",
                                "Fit all physical objects in the current viewport (Shift+F).",
                                None,
                                true,
                            )
                            .clicked()
                        {
                            crate::viewport::fit_all(editor);
                        }
                        camera_menus(ui, editor);
                        ui.separator();
                        super::header::work_area_control(ui, editor);
                        if modeling_context::available(editor)
                            && super::reference_toggle(
                                ui,
                                modeling_context::visible(editor),
                                true,
                                true,
                            )
                        {
                            toggle_assembly_reference(editor);
                        }
                    });
                });
        })
        .response;
    ui::annotations::protect(ui.ctx(), response.rect);
    pointer.is_some_and(|position| response.rect.contains(position))
}

fn camera_menus(ui: &mut egui::Ui, editor: &mut Editor) {
    let view = widgets::button::toolbar_icon(
        ui,
        Icon::View,
        "View",
        "Viewport guides, display and camera options.",
        None,
        true,
    );
    let key = view_menu_key(ui.ctx());
    ui.ctx()
        .data_mut(|data| data.insert_temp(key, widgets::submenu::popup_id(&view)));
    widgets::submenu::popup_invoked(&view, None, egui::RectAlign::TOP_END, |ui| {
        let above = view.rect.top() - ui.ctx().viewport_rect().top();
        let height = (above - ui.spacing().menu_margin.sum().y - theme::GAP).max(40.);
        ui.set_max_height(height);
        camera_settings(ui, editor);
        egui::ScrollArea::vertical()
            .max_height(ui.available_height())
            .auto_shrink([false, true])
            .show(ui, |ui| view_menu(ui, editor));
    });
    let mode = editor.preferences.navigation_input;
    let help = format!("Navigation input · {}. {}", mode.label(), mode.help());
    let navigation =
        widgets::button::toolbar_icon(ui, Icon::Navigation, "Navigate", &help, None, true);
    widgets::submenu::popup_above(&navigation, |ui| super::navigation::menu(ui, editor));
}

fn frame_selection(ui: &mut egui::Ui, editor: &mut Editor) {
    let (label, help) = if crate::construction::connecting(editor) {
        (
            "Frame both Solids",
            "Fit both Solids in the Joint review. F: both Solids · Shift+F: all objects.",
        )
    } else if crate::assembly_ui::picking_surfaces(editor) {
        (
            "Frame highlighted part",
            "Fit the highlighted part in view. F: highlighted part · Shift+F: all objects.",
        )
    } else {
        (
            "Frame selection",
            "Fit the selection in view, or all objects when nothing is selected. F: selection · Shift+F: all objects.",
        )
    };
    if widgets::button::toolbar_icon(ui, Icon::Locate, label, help, None, true).clicked() {
        crate::viewport::fit(editor);
    }
}

fn transform_control(ui: &mut egui::Ui, editor: &mut Editor, align: egui::RectAlign) {
    let button = widgets::button::toolbar_icon(
        ui,
        Icon::Transform,
        "Transform",
        "Selection mode, object manipulation, coordinate space and snapping.",
        Some(editor.spatial.transform_enabled),
        true,
    );
    widgets::submenu::popup_invoked(&button, None, align, |ui| {
        use widgets::submenu::command;
        if command(
            ui,
            Icon::Select,
            "Select only",
            "",
            true,
            "Select objects and open their properties.",
        ) {
            editor.cancel_viewport_command();
            spatial::select_only(editor);
        }
        if command(
            ui,
            Icon::Move,
            "Transform objects",
            "",
            true,
            "Drag a selected object's arrows, planes or rotation arcs.",
        ) {
            enable_transform(editor);
        }
        widgets::submenu::separator(ui);
        spatial::transform_menu(ui, editor);
    });
}

fn enable_transform(editor: &mut Editor) {
    editor.cancel_viewport_command();
    editor.spatial.transform_enabled = true;
    object_editor::prepare_transform_selection(editor);
}

fn authoring_tools(ui: &mut egui::Ui, editor: &mut Editor, align: egui::RectAlign) {
    if widgets::button::toolbar_icon(
        ui,
        Icon::Select,
        "Select only",
        "Select objects and open their properties.",
        Some(!editor.spatial.transform_enabled),
        true,
    )
    .clicked()
    {
        editor.cancel_viewport_command();
        spatial::select_only(editor);
    }
    if widgets::button::toolbar_icon(
        ui,
        Icon::Move,
        "Transform objects",
        "Drag a selected object's arrows, planes or rotation arcs. Connected bodies move together.",
        Some(editor.spatial.transform_enabled),
        true,
    )
    .clicked()
    {
        enable_transform(editor);
    }
    let menu = widgets::button::toolbar_icon(
        ui,
        Icon::Transform,
        "Transform",
        "Edit position and rotation, align objects, and set coordinate space and snapping.",
        None,
        true,
    );
    widgets::submenu::popup_invoked(&menu, None, align, |ui| spatial::transform_menu(ui, editor));
}

fn camera_settings(ui: &mut egui::Ui, editor: &mut Editor) {
    use widgets::submenu as menu;
    menu::section(ui, "Camera");
    if menu::choice(
        ui,
        Icon::View,
        "Perspective",
        !editor.view.orthographic,
        "Show perspective depth. Camera position and source stay unchanged.",
    ) {
        crate::viewport::set_camera_projection(editor, false);
    }
    if menu::choice(
        ui,
        Icon::Grid,
        "Orthographic",
        editor.view.orthographic,
        "Use a parallel projection for alignment and measurement.",
    ) {
        crate::viewport::set_camera_projection(editor, true);
    }
    if menu::action(
        ui,
        Icon::Focus,
        "Frame all",
        "Shift+F",
        "Fit all physical objects in the current viewport.",
    ) {
        crate::viewport::fit_all(editor);
    }
    menu::separator(ui);
}

fn view_menu(ui: &mut egui::Ui, editor: &mut Editor) {
    use widgets::submenu as menu;
    if super::activity::design_active(editor) {
        use crate::camera::CadDisplay;
        let modes = [
            (
                CadDisplay::ShadedWithEdges,
                "Shaded with Edges",
                "Show CAD boundaries and shaded faces.",
            ),
            (CadDisplay::Shaded, "Shaded", "Show shaded surfaces."),
            (
                CadDisplay::ColorByComponent,
                "Color by Component",
                "Distinguish Component occurrences without changing their Solid appearance.",
            ),
        ];
        menu::section(ui, "Display");
        for (mode, label, help) in modes {
            if menu::choice(
                ui,
                Icon::Solid,
                label,
                editor.view.cad_display == mode,
                help,
            ) {
                editor.view.cad_display = mode;
            }
        }
        if crate::viewport::section::available(editor)
            && menu::command(
                ui,
                Icon::Clearance,
                "Section Analysis",
                "",
                true,
                "Inspect the inside of this definition with a movable cutting plane.",
            )
        {
            crate::viewport::section::begin(editor);
        }
        menu::separator(ui);
    }
    if crate::viewport::measurement::available(editor)
        && menu::command(
            ui,
            Icon::PointDistance,
            "Measure Distance",
            "",
            !editor.edit_in_progress(),
            "Pick two surfaces to measure between points in the current Design frame.",
        )
    {
        crate::viewport::measurement::begin(editor);
    }
    menu::section(ui, "Guides");
    if super::scene::active(editor) || crate::scenario_ui::visual_active(editor) {
        menu::toggle(
            ui,
            Icon::View,
            "Show All Names",
            &mut editor.view.all_scene_names,
            "Show names for visible Scene objects. Turn off to show selected and hovered objects only.",
        );
    }
    if modeling_context::available(editor) {
        let mut visible = modeling_context::visible(editor);
        if menu::toggle(
            ui,
            Icon::View,
            "Assembly Reference",
            &mut visible,
            "Show neighboring assembly geometry as a read-only aid while editing this Component.",
        )
        .changed()
        {
            toggle_assembly_reference(editor);
        }
        if visible
            && menu::action(
                ui,
                Icon::Focus,
                "Frame Assembly Reference",
                "",
                "Fit neighboring assembly geometry in the current viewport.",
            )
        {
            crate::viewport::fit_assembly_reference(editor);
        }
    }
    if modeling_context::can_load_temporary(editor) {
        temporary_reference_menu(ui, editor);
    }
    let captured_ground = crate::viewport::captured_ground(editor);
    let mut grid = editor.view.grid_visible(captured_ground);
    if menu::toggle(
        ui,
        Icon::Grid,
        "Grid",
        &mut grid,
        "Show the reference grid.",
    )
    .changed()
    {
        editor.view.set_grid_visible(captured_ground, grid);
    }
    let mut axes = editor.view.axes_visible(captured_ground);
    if menu::toggle(
        ui,
        Icon::Transform,
        "World axes",
        &mut axes,
        "Show the world-axis references independently of the grid.",
    )
    .changed()
    {
        editor.view.set_axes_visible(captured_ground, axes);
    }
    menu::toggle(
        ui,
        Icon::Joint,
        "Joint markers",
        &mut editor.view.joint_markers,
        "Show Joint and attachment icons. Select or hover a Joint for its motion, axis and reference anchors.",
    );
    if super::activity::design_active(editor) && super::system::active(editor) {
        menu::toggle(
            ui,
            Icon::Connect,
            "Mount markers",
            &mut editor.view.mount_markers,
            "Show Mount frames accessible from this assembly or Component.",
        );
    }
    menu::toggle(
        ui,
        Icon::Focus,
        "Capability markers",
        &mut editor.view.capability_frames,
        "Show capability icons at their actual frames or whole-Solid origins, with selected charging regions and IMU axes. Indicator Light output remains visible.",
    );
    menu::toggle(
        ui,
        Icon::Solid,
        "Collision shapes",
        &mut editor.view.collisions,
        "Outline the qualified collision geometry used by physics, including imported convex approximations and compound parts.",
    );
    if super::attachment_inspection::available(editor) {
        menu::toggle(
            ui,
            Icon::Connect,
            "Attachment fit",
            &mut editor.view.attachment_fit,
            "Inspect contact, gaps and interference for each attached pair of Solids.",
        );
    }
    if editor.displayed_run().observation.is_some() {
        menu::toggle(
            ui,
            Icon::Solid,
            "Contact points",
            &mut editor.view.contact_marks,
            "Show the captured contact point and normal for each active collider pair.",
        );
        menu::toggle(
            ui,
            Icon::Focus,
            "Centers of mass",
            &mut editor.view.mass_centers,
            "Show the captured center of mass of each selected Solid.",
        );
    }
    restore_solid_visibility(ui, editor);
    if editor
        .document()
        .is_some_and(|doc| doc.definition().world().is_some())
    {
        menu::separator(ui);
        menu::section(ui, "Lighting");
        if menu::command(
            ui,
            Icon::Light,
            "World lighting…",
            "",
            crate::scene_ui::can_edit_lighting(editor),
            "Adjust the sun direction, illuminance, shadows and ambient light in the source that owns this environment.",
        ) {
            crate::scene_ui::open_lighting(editor);
        }
    }
}

pub(super) fn restore_solid_visibility(ui: &mut egui::Ui, editor: &mut Editor) {
    use super::solid_visibility as visibility;
    if visibility::restricted(editor)
        && widgets::submenu::action(
            ui,
            Icon::View,
            "Show All Solids",
            "",
            "Restore all Solids in this Design viewport.",
        )
    {
        visibility::show_all(editor);
    }
}

fn toggle_assembly_reference(editor: &mut Editor) {
    modeling_context::toggle(editor);
    if modeling_context::visible(editor)
        && editor.document().is_some_and(|doc| {
            matches!(doc.definition(), Definition::Assembly(assembly) if assembly.solids.is_empty())
        })
    {
        crate::viewport::fit_assembly_reference(editor);
    }
}

fn temporary_reference_menu(ui: &mut egui::Ui, editor: &mut Editor) {
    use widgets::submenu as menu;

    let busy = modeling_context::temporary_busy(editor);
    if menu::command(
        ui,
        Icon::Folder,
        if busy {
            "Loading Temporary Reference…"
        } else {
            "Load Temporary Reference…"
        },
        "",
        !busy,
        "Show a saved Component or System as a read-only modeling reference.",
    ) {
        modeling_context::choose_temporary(editor);
    }
    if busy
        && menu::command(
            ui,
            Icon::Close,
            "Cancel Reference Load",
            "",
            true,
            "Keep the references already displayed.",
        )
    {
        modeling_context::cancel_temporary_load(editor);
    }
    let entries = modeling_context::temporary_info(editor)
        .map(|(id, name, path)| (id, name.to_owned(), path.display().to_string()))
        .collect::<Vec<_>>();
    if entries.is_empty() {
        return;
    }
    if menu::command(
        ui,
        Icon::Focus,
        "Frame Temporary References",
        "",
        true,
        "Fit the displayed references in the viewport.",
    ) {
        crate::viewport::fit_temporary_references(editor);
    }
    menu::branch(
        ui,
        Icon::Clear,
        "Remove Temporary Reference",
        "",
        "Choose one reference to remove from the viewport.",
        |ui| {
            for (id, name, path) in &entries {
                if menu::command(ui, Icon::Clear, name, "", true, path) {
                    modeling_context::remove_temporary(editor, *id);
                }
            }
        },
    );
    if entries.len() > 1
        && menu::command(
            ui,
            Icon::Clear,
            "Clear Temporary References",
            "",
            true,
            "Discard every temporary reference and any pending load.",
        )
    {
        modeling_context::clear_temporary(editor);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn frame(
        ctx: &egui::Context,
        editor: &mut Editor,
        events: Vec<egui::Event>,
    ) -> BTreeMap<String, egui::accesskit::Rect> {
        frame_at_size(ctx, editor, egui::vec2(1440., 932.), events)
    }

    fn frame_at_size(
        ctx: &egui::Context,
        editor: &mut Editor,
        size: egui::Vec2,
        events: Vec<egui::Event>,
    ) -> BTreeMap<String, egui::accesskit::Rect> {
        let output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                focused: true,
                events,
                ..Default::default()
            },
            |ui| crate::workbench::show(ui.ctx(), editor, &mut bevy_egui::EguiClipboard::default()),
        );
        let nodes = output
            .platform_output
            .accesskit_update
            .as_ref()
            .unwrap()
            .nodes
            .iter()
            .flat_map(|(_, n)| {
                [n.label(), n.value()]
                    .into_iter()
                    .flatten()
                    .filter_map(|text| Some((text.to_owned(), n.bounds()?)))
            })
            .collect();
        output.drop_without_applying_deltas();
        nodes
    }
    fn click(ctx: &egui::Context, editor: &mut Editor, name: &str) {
        click_at_size(ctx, editor, egui::vec2(1440., 932.), name);
    }

    fn click_at_size(ctx: &egui::Context, editor: &mut Editor, size: egui::Vec2, name: &str) {
        frame_at_size(ctx, editor, size, vec![]);
        let nodes = frame_at_size(ctx, editor, size, vec![]);
        let rect = nodes
            .get(name)
            .unwrap_or_else(|| panic!("Missing {name}: {:?}", nodes.keys()));
        let pos = egui::pos2(
            ((rect.x0 + rect.x1) / 2.) as f32,
            ((rect.y0 + rect.y1) / 2.) as f32,
        );
        for pressed in [true, false] {
            frame_at_size(
                ctx,
                editor,
                size,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
    }
    fn key(key: egui::Key, modifiers: egui::Modifiers) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }
    }

    fn camera_drag(
        ctx: &egui::Context,
        editor: &mut Editor,
        start: egui::Pos2,
        button: egui::PointerButton,
    ) {
        let end = start + egui::vec2(60., 38.);
        let button_event = |pos, pressed| egui::Event::PointerButton {
            pos,
            button,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(ctx, editor, vec![egui::Event::PointerMoved(start)]);
        frame(ctx, editor, vec![button_event(start, true)]);
        frame(ctx, editor, vec![egui::Event::PointerMoved(end)]);
        frame(ctx, editor, vec![button_event(end, false)]);
    }
    #[test]
    fn surface_task_can_cancel_or_switch_to_attachment_at_current_positions() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("component.xml"), r#"<component schema="1" uid="uid://mmjljon26etxb7l5y4yhc2n7um" name="Part"><solid id="body" geometry="box" size="0.1 0.1 0.1"/><primary body="body"/></component>"#).unwrap();
        let path = dir.path().join("system.xml");
        std::fs::write(&path, r#"<system schema="1" uid="uid://fivcukrkfivcukrkfivcukrkfi" name="Assembly"><include id="base" ownership="owned" path="component.xml"/><include id="bracket" ownership="owned" path="component.xml" position="0.2 0 0"/><primary child="base"/></system>"#).unwrap();
        let mut editor = Editor::testing(crate::documents::DocumentSession::open(path).unwrap());
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        ctx.enable_accesskit();
        crate::construction::begin_connect(&mut editor);
        let controls = frame(&ctx, &mut editor, vec![]);
        assert!(controls.contains_key("Select fixed surface"));
        assert!(controls.contains_key("Select moving surface"));
        assert!(controls.contains_key("Navigate"));
        click(&ctx, &mut editor, "Cancel");
        assert!(!crate::assembly_ui::surface_attachment::active(&editor));

        crate::construction::begin_connect(&mut editor);
        click(&ctx, &mut editor, "Attach in place…");
        let controls = frame(&ctx, &mut editor, vec![]);
        assert!(controls.contains_key("Attach in place"));
        assert!(controls.contains_key("Parent body"));
        assert!(!crate::assembly_ui::surface_attachment::active(&editor));
        assert!(!editor.dirty());
    }

    #[test]
    fn view_settings_stay_open_across_multiple_changes_without_touching_source() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("component.xml");
        std::fs::write(&path, r#"<component schema="1" uid="uid://mmjljon26etxb7l5y4yhc2n7um"><solid id="body" geometry="box" size="0.1 0.1 0.1"/></component>"#).unwrap();
        let mut editor = Editor::testing(crate::documents::DocumentSession::open(path).unwrap());
        editor.select(ObjectId::new("body").unwrap());
        let source = editor.document().unwrap().digest();
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        ctx.enable_accesskit();
        click(&ctx, &mut editor, "View");
        click(&ctx, &mut editor, "Grid");
        assert!(
            egui::Popup::is_any_open(&ctx),
            "visibility toggles must not dismiss the menu"
        );
        click(&ctx, &mut editor, "World axes");
        assert!(!editor.view.grid && !editor.view.world_axes);
        assert!(!editor.view.mount_markers);
        click(&ctx, &mut editor, "Mount markers");
        assert!(editor.view.mount_markers);
        click(&ctx, &mut editor, "Collision shapes");
        assert!(editor.view.collisions);
        assert!(view_menu_open(&ctx));

        let clear = crate::workbench::design_overlay::frame_rect(&editor);
        let start = egui::pos2(clear.left() + 55., clear.center().y);
        let before = editor.view.clone();
        camera_drag(&ctx, &mut editor, start, egui::PointerButton::Secondary);
        assert_ne!(editor.view.yaw, before.yaw, "right drag should orbit");
        assert!(view_menu_open(&ctx));
        camera_drag(&ctx, &mut editor, start, egui::PointerButton::Middle);
        assert_ne!(editor.view.pivot, before.pivot, "middle drag should pan");
        assert!(view_menu_open(&ctx));
        frame(
            &ctx,
            &mut editor,
            vec![egui::Event::PointerMoved(start), egui::Event::Zoom(1.2)],
        );
        assert!(editor.view.distance < before.distance);
        assert!(view_menu_open(&ctx));
        frame(
            &ctx,
            &mut editor,
            vec![key(egui::Key::Escape, egui::Modifiers::NONE)],
        );
        assert!(!egui::Popup::is_any_open(&ctx));
        assert_eq!(
            editor.selected().unwrap().as_str(),
            "body",
            "menu Escape must not deselect the source object"
        );
        click(&ctx, &mut editor, "View");
        click(&ctx, &mut editor, "Frame all");
        assert!(view_menu_open(&ctx), "framing should keep the menu open");
        let compact = egui::vec2(1280., 720.);
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        ctx.enable_accesskit();
        click_at_size(&ctx, &mut editor, compact, "Console");
        click_at_size(&ctx, &mut editor, compact, "View");
        let nodes = frame_at_size(&ctx, &mut editor, compact, vec![]);
        assert!(view_menu_open(&ctx));
        let toolbar = nodes.get("View").unwrap();
        for label in ["Perspective", "Orthographic", "Frame all"] {
            let item = nodes.get(label).unwrap();
            assert!(item.y0 >= 0. && item.y1 <= toolbar.y0, "{label}: {item:?}");
        }
        let before = editor.view.clone();
        click_at_size(&ctx, &mut editor, compact, "Orthographic");
        assert!(editor.view.orthographic);
        assert_eq!(editor.view.pivot, before.pivot);
        assert_eq!(editor.view.distance, before.distance);
        assert!(view_menu_open(&ctx));
        click_at_size(&ctx, &mut editor, compact, "Perspective");
        assert!(!editor.view.orthographic);
        assert!(view_menu_open(&ctx));
        frame_at_size(
            &ctx,
            &mut editor,
            compact,
            vec![key(egui::Key::End, egui::Modifiers::NONE)],
        );
        let mut nodes = BTreeMap::new();
        for _ in 0..24 {
            nodes = frame_at_size(&ctx, &mut editor, compact, vec![]);
        }
        let toolbar = nodes.get("View").unwrap();
        let last = nodes.get("Collision shapes").unwrap();
        let camera = nodes.get("Perspective").unwrap();
        assert!(
            last.y0 > camera.y1 && last.y1 <= toolbar.y0,
            "keyboard focus should reveal the last item above View: {last:?}"
        );
        assert_eq!(editor.document().unwrap().digest(), source);
        assert!(!editor.dirty());
    }
    #[test]
    fn design_framing_shortcuts_keep_tall_geometry_above_the_focused_toolbar() {
        use crate::viewport;

        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("component.xml");
        std::fs::write(
            &source,
            r#"<component schema="1" uid="uid://mmjljon26etxb7l5y4yhc2n7um">
  <solid id="lower" geometry="box" size="0.01 0.01 0.01"/>
  <solid id="upper" geometry="box" size="0.01 0.01 0.01" position="0 0 0.16"/>
  <primary body="lower"/>
</component>"#,
        )
        .unwrap();
        let mut editor = Editor::testing(crate::documents::DocumentSession::open(source).unwrap());
        let selected = ObjectId::new("lower").unwrap();
        editor.select(selected.clone());
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        ctx.enable_accesskit();
        let size = egui::vec2(1280., 720.);
        click_at_size(&ctx, &mut editor, size, "Console");

        for orthographic in [false, true] {
            viewport::set_camera_projection(&mut editor, orthographic);
            click_at_size(&ctx, &mut editor, size, "Frame selection");
            let selection_view = editor.view.clone();
            click_at_size(&ctx, &mut editor, size, "View");
            frame_at_size(
                &ctx,
                &mut editor,
                size,
                vec![key(egui::Key::Escape, egui::Modifiers::NONE)],
            );
            assert!(!view_menu_open(&ctx));
            assert!(ctx.egui_wants_keyboard_input());

            let nodes = frame_at_size(
                &ctx,
                &mut editor,
                size,
                vec![key(egui::Key::F, egui::Modifiers::SHIFT)],
            );
            assert!(editor.view.distance > selection_view.distance);
            let toolbar_top = nodes["View"].y0 as f32;
            for body in viewport::bodies(&editor) {
                let (low, high) = viewport::body_bounds(&editor, &body).unwrap();
                for corner in viewport::body_corners(body.pose, low, high) {
                    let point = spatial::project(&editor, corner.as_dvec3()).unwrap();
                    assert!(editor.canvas.contains(point) && point.y < toolbar_top - 4.);
                }
            }
            frame_at_size(
                &ctx,
                &mut editor,
                size,
                vec![key(egui::Key::F, egui::Modifiers::NONE)],
            );
            assert!(editor.view == selection_view);
        }

        click_at_size(&ctx, &mut editor, size, "Search Component Browser");
        assert!(ctx.text_edit_focused());
        let frame_request = editor.frame_request;
        frame_at_size(
            &ctx,
            &mut editor,
            size,
            vec![key(egui::Key::F, egui::Modifiers::SHIFT)],
        );
        assert_eq!(editor.frame_request, frame_request);
        assert_eq!(editor.selected(), Some(&selected));
        assert!(!editor.dirty());
    }

    #[test]
    fn snap_submenu_retains_field_focus_and_owns_enter_and_escape_without_source_edits() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("component.xml");
        std::fs::write(&path, r#"<component schema="1" uid="uid://mmjljon26etxb7l5y4yhc2n7um"><solid id="body" geometry="box" size="0.1 0.1 0.1"/></component>"#).unwrap();
        let mut editor = Editor::testing(crate::documents::DocumentSession::open(path).unwrap());
        editor.select(ObjectId::new("body").unwrap());
        editor.preferences.translation_snap = 0.01;
        assert_eq!(crate::construction::length_display(&editor), ("mm", 0.001));
        let source = editor.document().unwrap().digest();
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        ctx.enable_accesskit();
        click(&ctx, &mut editor, "Transform");
        click(&ctx, &mut editor, "Snap increments");
        click(&ctx, &mut editor, "Translation snap");
        assert!(
            egui::Popup::is_any_open(&ctx),
            "clicking an editable preference must keep its submenu open"
        );
        assert!(ctx.text_edit_focused());
        frame(
            &ctx,
            &mut editor,
            vec![
                key(egui::Key::A, egui::Modifiers::COMMAND),
                egui::Event::Text("25".into()),
            ],
        );
        frame(
            &ctx,
            &mut editor,
            vec![key(egui::Key::Enter, egui::Modifiers::NONE)],
        );
        assert!((editor.preferences.translation_snap - 0.025).abs() < 1e-12);
        assert!(
            !crate::construction::has_draft(&editor),
            "Enter in a preference cannot open the selected Solid"
        );
        assert!(!spatial::has_draft(&editor));
        click(&ctx, &mut editor, "Translation snap");
        assert!(ctx.text_edit_focused());
        let invalid = frame(
            &ctx,
            &mut editor,
            vec![
                key(egui::Key::A, egui::Modifiers::COMMAND),
                egui::Event::Text("pi /".into()),
            ],
        );
        assert!(
            invalid.contains_key("pi /"),
            "unfinished text must remain in its field: {:?}",
            invalid.keys()
        );
        assert!((editor.preferences.translation_snap - 0.025).abs() < 1e-12);
        frame(
            &ctx,
            &mut editor,
            vec![key(egui::Key::Escape, egui::Modifiers::NONE)],
        );
        assert_eq!(editor.selected().unwrap().as_str(), "body");
        assert!((editor.preferences.translation_snap - 0.025).abs() < 1e-12);
        assert_eq!(editor.document().unwrap().digest(), source);
        assert!(!editor.dirty());
    }
}
