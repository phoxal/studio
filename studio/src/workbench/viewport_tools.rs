//! Compact viewport presentation. Existing source, camera and Run owners execute every action.
use super::*;
use crate::viewport::modeling_context;

pub(super) fn canvas_controls(ui: &mut egui::Ui, editor: &mut Editor) -> bool {
    let orientation_canvas = if crate::assembly_ui::tentative_active(editor) {
        crate::ui::panels::component_placement_orientation(ui.ctx(), editor.canvas)
    } else {
        super::design_overlay::frame_rect(editor)
    };
    let orientation = if compact_cad_projection(ui)
        && crate::construction::cad_selection_label(editor).is_some()
    {
        widgets::orientation::show_axes(ui, &mut editor.view, orientation_canvas)
    } else {
        widgets::orientation::show(ui, &mut editor.view, orientation_canvas)
    };
    scale_bar(ui, editor, orientation_canvas);
    if crate::viewport::measurement::active(editor) || crate::viewport::section::active(editor) {
        return orientation;
    }
    let welcome = if scene::active(editor) {
        scene::empty_definition(ui, editor)
    } else {
        system::empty_definition(ui, editor)
    };
    let guidance = system::construction_guidance(ui, editor);
    orientation || welcome || guidance
}

fn scale_bar(ui: &mut egui::Ui, editor: &Editor, available: egui::Rect) {
    if editor
        .graph
        .as_ref()
        .is_none_or(|graph| graph.bodies.is_empty())
        || available.width() < 140.
        || available.height() < 90.
    {
        return;
    }
    let metres_per_point = f64::from(editor.view.distance * crate::camera::VERTICAL_FACTOR)
        / f64::from(editor.canvas.height());
    let target = metres_per_point * 80.;
    if !target.is_finite() || target <= 0. {
        return;
    }
    // Both camera projections share this scale at the orbit pivot.
    let decade = 10_f64.powf(target.log10().floor());
    let metres = [1., 2., 5., 10.]
        .into_iter()
        .map(|step| step * decade)
        .find(|step| *step >= target * 0.75)
        .unwrap_or(10. * decade);
    let width = (metres / metres_per_point) as f32;
    let label = crate::ui::quantity::display_length(ui.ctx(), metres);
    let ink = theme::SECONDARY.color();
    let galley = ui
        .painter()
        .layout_no_wrap(label.clone(), egui::FontId::proportional(11.), ink);
    let size = egui::vec2(width.max(galley.size().x) + 16., galley.size().y + 15.);
    let rect = egui::Rect::from_min_size(
        available.left_bottom() + egui::vec2(12., -size.y - 10.),
        size,
    );
    let response = ui.interact(rect, ui.id().with("viewport-scale"), egui::Sense::hover());
    response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Label,
            true,
            format!("Viewport scale: {label}"),
        )
    });
    let painter = ui.painter_at(editor.canvas);
    let center = rect.center().x;
    let y = rect.bottom() - 7.;
    crate::ui::annotations::paint(&painter, rect, || {
        painter.rect_filled(rect, 4., theme::VIEWPORT_SURFACE.color());
        painter.galley(
            egui::pos2(center - galley.size().x * 0.5, rect.top() + 2.),
            galley,
            ink,
        );
        let stroke = egui::Stroke::new(1., ink);
        let left = center - width * 0.5;
        let right = center + width * 0.5;
        painter.hline(left..=right, y, stroke);
        for x in [left, right] {
            painter.vline(x, (y - 2.)..=(y + 2.), stroke);
        }
    });
}

fn compact_cad_projection(ui: &egui::Ui) -> bool {
    ui.ctx().viewport_rect().width() < 1160.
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
            if crate::construction::sketch::operation_active(editor) {
                let ready = crate::construction::sketch::solid_preview(editor).is_some();
                let picking = crate::construction::sketch::picking_operation_profile(editor);
                let crossing = crate::construction::sketch::operation_axis_crosses_profile(editor);
                let (label, help) = if picking {
                    ("Frame Profiles", "Fit the available profiles in view (F).")
                } else if crossing {
                    (
                        "Frame Profile",
                        "Show the profile and revolution axis face-on (F).",
                    )
                } else {
                    ("Frame Preview", "Fit the current profile or preview in view (F).")
                };
                if widgets::button::icon_action(
                    ui,
                    Icon::Focus,
                    label,
                    widgets::Action::Ordinary,
                    true,
                )
                .on_hover_text(help)
                .clicked()
                {
                    crate::construction::sketch::frame_operation(editor);
                }
                camera_menus(ui, editor, false, ui.available_width() < 310.);
                if ready {
                    ui.separator();
                    ui.colored_label(theme::ACCENT.color(), "3D Preview");
                }
                return;
            }
            if let Some(label) = crate::construction::cad_selection_label(editor) {
                ui.colored_label(theme::ACCENT.color(), label);
                ui.separator();
                camera_menus(ui, editor, false, ui.available_width() < 310.);
                if compact_cad_projection(ui) {
                    widgets::orientation::projection_button(ui, &mut editor.view);
                }
                frame_selection(ui, editor);
                return;
            }
            if spatial::alignment_toolbar(ui, editor) {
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
            let authoring = authoring(editor);
            let scenario_setup = editor
                .document()
                .is_some_and(|doc| doc.kind() == Kind::Scenario);
            let compact = ui.available_width() < 535.;
            let logical_try = crate::try_system::empty_world(editor);
            let frame_all = crate::run_ui::dock_visible(ui.ctx(), editor);
            let frame_selection_visible = !frame_all
                || if crate::viewport::runtime(editor) {
                    crate::run_ui::inspector(editor).selection.is_some()
                } else {
                    editor.selected().is_some()
                };
            let trailing = if frame_selection_visible { 42. } else { 0. }
                + if frame_all {
                    30. + ui.spacing().item_spacing.x
                } else {
                    0.
                };
            if !logical_try {
                if authoring && !scenario_setup {
                    if editor.editable() && scene::active(editor) {
                        let add = widgets::button::chrome_menu(
                            ui,
                            Icon::Plus,
                            if editor.try_system.as_ref().is_some_and(|setup| setup.environment.is_some()) {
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
                    authoring_tools(ui, editor, compact);
                } else if !authoring
                    && crate::run_ui::scene_visible(editor)
                    && !crate::scenario_ui::visual_active(editor)
                {
                    scene::tools(ui, editor);
                    ui.separator();
                }
            }
            camera_menus(ui, editor, true, compact);
            if scene::active(editor) {
                super::design_overlay::inspector_control(ui, editor);
            }
            crate::viewport::robot_camera::toolbar(ui, editor);
            if let Some(solid) = &editor.construction.placing {
                let guidance = match solid.geometry {
                    crate::source::Geometry::Imported { .. } => {
                        "Place imported Solid · Click or Enter · Esc to cancel"
                    }
                    crate::source::Geometry::Cad(_) => {
                        "Place CAD Solid · Click or Enter · Esc to cancel"
                    }
                    _ if scene::active(editor) => "Place Box · Click or Enter · Esc to cancel",
                    _ => "Place Solid · Click or Enter · Esc to cancel",
                };
                ui.add_sized(
                    egui::vec2((ui.available_width() - trailing).max(0.), 30.),
                    egui::Label::new(guidance).truncate(),
                )
                .on_hover_text(guidance);
            }
            if !authoring
                && !logical_try
                && crate::run_ui::scene_visible(editor)
                && !crate::scenario_ui::visual_active(editor)
            {
                // Leave the camera menu and Frame target accessible at narrow widths.
                ui.allocate_ui_with_layout(
                    egui::vec2((ui.available_width() - trailing).max(0.), 30.),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| scene::interaction_feedback(ui, editor),
                );
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if frame_all
                    && widgets::button::toolbar_icon(
                        ui, Icon::Maximize, "Frame all",
                        "Fit all physical objects in the current viewport (Shift+F).", None, true,
                    ).clicked()
                {
                    crate::viewport::fit_all(editor);
                }
                if frame_selection_visible {
                    frame_selection(ui, editor);
                }
                if modeling_context::available(editor)
                    && super::reference_toggle(
                        ui,
                        modeling_context::visible(editor),
                        ui.available_width() < 150.,
                        true,
                    )
                {
                    toggle_assembly_reference(editor);
                }
            });
        },
    );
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
                ui.horizontal(|ui| camera_menus(ui, editor, true, compact));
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
    let compact = ui.available_width() < 685.;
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
                ui.horizontal(|ui| camera_menus(ui, editor, true, compact));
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

fn camera_menus(ui: &mut egui::Ui, editor: &mut Editor, show_view: bool, compact: bool) {
    if show_view {
        let view = widgets::button::chrome_menu(
            ui,
            Icon::View,
            "View",
            "Show viewport guides, collision shapes and camera options. These settings do not edit source or change simulation.",
        );
        let key = view_menu_key(ui.ctx());
        ui.ctx()
            .data_mut(|data| data.insert_temp(key, widgets::submenu::popup_id(&view)));
        widgets::submenu::popup(&view, |ui| {
            let bottom = ui.ctx().viewport_rect().bottom();
            let margin = ui.spacing().menu_margin.sum().y;
            let height = (bottom - view.rect.bottom() - margin - theme::GAP).max(40.);
            ui.set_max_height(height);
            egui::ScrollArea::vertical()
                .max_height(height)
                .auto_shrink([false, true])
                .show(ui, |ui| view_menu(ui, editor));
        });
    }
    let help = "Choose trackpad or mouse navigation. Two fingers pan, Shift + two fingers orbit, pinch zoom.";
    if compact {
        widgets::button::toolbar_menu(ui, Icon::Navigation, "Navigate", help, true, |ui| {
            super::navigation::menu(ui, editor)
        });
    } else {
        let navigation = widgets::button::chrome_menu(ui, Icon::Navigation, "Navigate", help);
        widgets::submenu::popup(&navigation, |ui| super::navigation::menu(ui, editor));
    }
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
    if widgets::button::toolbar_icon(ui, Icon::Focus, label, help, None, true).clicked() {
        crate::viewport::fit(editor);
    }
}

fn authoring_tools(ui: &mut egui::Ui, editor: &mut Editor, compact: bool) {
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
        spatial::select_only(editor);
    }
    if widgets::button::toolbar_icon(
        ui,
        Icon::Transform,
        "Transform objects",
        "Drag a selected object's arrows, planes or rotation arcs. Connected bodies move together.",
        Some(editor.spatial.transform_enabled),
        true,
    )
    .clicked()
    {
        spatial::cancel(editor);
        if spatial::connecting(editor) {
            crate::construction::cancel(editor);
        }
        editor.spatial.transform_enabled = true;
    }
    ui.separator();
    let help = "Edit Position and Rotation, align selected objects, and set coordinate space and snap increments.";
    if compact {
        widgets::button::toolbar_menu(ui, Icon::Transform, "Transform", help, true, |ui| {
            spatial::transform_menu(ui, editor)
        });
    } else {
        let transform = widgets::button::chrome_menu(ui, Icon::Transform, "Transform", help);
        widgets::submenu::popup(&transform, |ui| spatial::transform_menu(ui, editor));
    }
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
            (
                CadDisplay::ColorBySolid,
                "Color by Solid",
                "Distinguish individual Solids without editing their appearance.",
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
    menu::separator(ui);
    if editor
        .document()
        .is_some_and(|doc| doc.definition().world().is_some())
    {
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
        menu::separator(ui);
    }
    menu::section(ui, "Camera");
    menu::branch(
        ui,
        Icon::View,
        "Camera projection",
        if editor.view.orthographic {
            "Orthographic"
        } else {
            "Perspective"
        },
        "Choose perspective depth or a parallel orthographic view.",
        |ui| {
            if menu::choice(
                ui,
                Icon::View,
                "Perspective",
                !editor.view.orthographic,
                "Show perspective depth. Camera position and source stay unchanged.",
            ) {
                editor.view.orthographic = false;
            }
            if menu::choice(
                ui,
                Icon::Grid,
                "Orthographic",
                editor.view.orthographic,
                "Use a parallel projection for alignment and measurement.",
            ) {
                editor.view.orthographic = true;
            }
        },
    );
    if menu::action(
        ui,
        Icon::Focus,
        "Frame all",
        "Shift+F",
        "Fit all physical objects in the current viewport.",
    ) {
        crate::viewport::fit_all(editor);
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
    fn surface_toolbar_can_cancel_or_open_the_named_point_picker() {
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
        assert!(controls.contains_key("1 of 2 · Pick the first surface"));
        assert!(controls.contains_key("Navigate"));
        click(&ctx, &mut editor, "Cancel");
        assert!(!spatial::connecting(&editor));

        crate::construction::begin_connect(&mut editor);
        click(&ctx, &mut editor, "Choose from list…");
        let controls = frame(&ctx, &mut editor, vec![]);
        assert!(controls.contains_key("Connect bodies"));
        assert!(controls.contains_key("Review attachment"));
        assert!(!spatial::connecting(&editor));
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
        let start = egui::pos2(clear.right() - 150., clear.center().y);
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
        let compact = egui::vec2(1024., 672.);
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        ctx.enable_accesskit();
        click_at_size(&ctx, &mut editor, compact, "View");
        frame_at_size(&ctx, &mut editor, compact, vec![]);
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
        let last = nodes.get("Frame all").unwrap();
        assert!(
            last.y0 >= toolbar.y1 && last.y1 <= f64::from(compact.y),
            "keyboard focus should reveal the last item below View: {last:?}"
        );
        assert_eq!(editor.document().unwrap().digest(), source);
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
