//! Actions at the point of selection. The browser remains the detailed editor.
use super::*;
use spatial::pointer::{self, Gesture};

const HEIGHT: f32 = 40.;
const ITEM: f32 = 30.;

pub(super) fn pick(editor: &mut Editor, response: &egui::Response) {
    let Some(at) = response.interact_pointer_pos() else {
        return;
    };
    let ctx = &response.ctx;
    let mods = ui::click_modifiers(ctx, response);
    if mods.alt && !scene::active(editor) {
        return;
    }
    let Some(hit) = crate::viewport::surface(editor, at) else {
        if mods.alt || mods.shift {
            return;
        }
        if let Some(session) = &mut editor.session {
            session.selection = None;
        }
        editor.construction.clear_selection();
        if crate::run_ui::scene_visible(editor) {
            editor.run.inspector.selection = None;
            if crate::viewport::runtime(editor) {
                crate::run_ui::close_inspection(editor);
            }
        }
        editor.revision += 1;
        follow_selection(ctx, editor);
        return;
    };
    if crate::viewport::runtime(editor) {
        crate::run_ui::select_body(editor, hit.body, mods.alt);
        if response.double_clicked() {
            crate::run_ui::open_inspection(editor);
        }
        return;
    }

    let id = hit.id.clone();
    let double = response.double_clicked();
    let surface = (!mods.alt && !double)
        .then(|| crate::construction::capture_viewport_selection(editor, hit))
        .flatten();
    let direct = pointer::enabled(editor);
    crate::construction::select(editor, id.clone(), mods.shift);
    if direct {
        object_editor::keep_on_canvas(editor);
    } else {
        object_editor::selection_clicked(editor);
    }
    if double {
        if scene::active(editor) {
            scene::open_selected(editor);
        } else if editor.document().is_some_and(|doc| {
            matches!(doc.definition(),
            Definition::Assembly(c) if c.solids.iter().any(|s| s.id == id))
        }) {
            restore_work_area_for_panel(editor, "transform-editor");
            spatial::open_exact(editor);
        } else if direct {
            system::open_selected(editor);
        }
    }
    follow_selection(ctx, editor);
    if let Some(selection) = surface
        && crate::construction::selected(editor, &id)
    {
        editor.construction.remember_viewport_selection(selection);
    }
}

pub(super) fn design(ui: &mut egui::Ui, editor: &mut Editor) {
    if !pointer::enabled(editor) {
        return;
    }
    let Some(id) = editor.selected().cloned() else {
        return;
    };
    let Some(doc) = editor.document() else { return };
    let name = doc.object_name(&id);
    let bounds = crate::viewport::bodies(editor)
        .iter()
        .filter(|body| crate::construction::selected(editor, &body.selection))
        .filter_map(|body| crate::viewport::projected_bounds(editor, body))
        .reduce(egui::Rect::union);
    if let Some(bounds) = bounds {
        let mut placed = ui::annotations::obstacles(ui.ctx());
        placed.push(widgets::orientation::bounds(editor.canvas).expand(8.));
        show(ui, editor, &id, &name, bounds, &placed);
    }
}

pub(super) fn show(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    id: &ObjectId,
    name: &str,
    bounds: egui::Rect,
    placed: &[egui::Rect],
) -> Option<egui::Rect> {
    if editor.selected() != Some(id)
        || !pointer::enabled(editor)
        || properties_route(editor).is_some()
    {
        return None;
    }
    let mut available = editor.canvas.shrink(12.);
    available.max.y -= 50.;
    if available.width() < 254. || available.height() < HEIGHT || !bounds.intersects(available) {
        return None;
    }
    let single = editor.construction.additional.is_empty();
    let room = scene::active(editor);
    let can_copy = single && system::duplicate_available(editor, id);
    let mounted = !room && pointer::mounted(editor, id);
    let compact = available.width() < 404.;
    let copy = can_copy && !compact;
    let edit = single && !compact;
    let drag_width = if compact { ITEM } else { 63. };
    let count = usize::from(edit) + usize::from(copy) + 2;
    let fixed = 10. + 2. * drag_width + ITEM * count as f32 + 2. * (count + 2) as f32 + 9.;
    let name = if single {
        name.into()
    } else {
        format!("{} selected", 1 + editor.construction.additional.len())
    };
    let label = egui::WidgetText::from(
        egui::RichText::new(&name)
            .font(ui::typography::semibold(13.))
            .color(theme::ACCENT.color()),
    )
    .into_galley(
        ui,
        Some(egui::TextWrapMode::Truncate),
        (available.width() - fixed - 14.).clamp(55., 136.),
        egui::TextStyle::Body,
    );
    let name_width = label.size().x + 14.;
    let size = egui::vec2(fixed + name_width, HEIGHT);
    let rect = ui::annotations::position(bounds, available, size, placed, true)?;
    ui::annotations::protect(ui.ctx(), rect);
    let inner = rect.shrink(5.);
    ui.scope_builder(
        egui::UiBuilder::new()
            .id_salt(("object-tools", &editor.active, id))
            .max_rect(inner)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
        |ui| {
            ui.spacing_mut().item_spacing.x = 2.;
            ui.set_clip_rect(ui.clip_rect().intersect(editor.canvas));
            ui.interact(rect, ui.id().with("bar"), egui::Sense::click_and_drag());
            ui.painter()
                .add(widgets::surface::Surface::Viewport.frame().paint(rect));
            let focus = ui.allocate_response(egui::vec2(name_width, ITEM), egui::Sense::click());
            focus.widget_info(|| {
                egui::WidgetInfo::labeled(
                    egui::WidgetType::Button,
                    true,
                    format!("Frame {name} in the viewport"),
                )
            });
            if focus.hovered() {
                ui.painter()
                    .rect_filled(focus.rect, 6, theme::SELECTED.color());
            }
            ui.painter().galley(
                focus.rect.center() - label.size() * 0.5,
                label,
                theme::ACCENT.color(),
            );
            theme::focus(ui, &focus);
            if focus
                .on_hover_text(format!("{name}\nFit the selection in view."))
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
            {
                crate::viewport::fit(editor);
            }
            let (_, divider) = ui.allocate_space(egui::vec2(7., 18.));
            ui.painter().vline(
                divider.center().x,
                divider.y_range(),
                egui::Stroke::new(1., theme::DIVIDER.color()),
            );
            scrub(ui, editor, Gesture::Lift, drag_width, mounted);
            scrub(ui, editor, Gesture::Turn, drag_width, mounted);
            if widgets::button::toolbar_icon(
                ui,
                Icon::Transform,
                "Exact placement",
                "Move and rotate with handles or enter exact values.",
                None,
                true,
            )
            .clicked()
            {
                spatial::open_exact(editor);
            }
            if copy
                && widgets::button::toolbar_icon(
                    ui,
                    Icon::Duplicate,
                    "Duplicate selection",
                    if room {
                        "Add a copy beside this object. Both use the same definition."
                    } else {
                        "Duplicate this part and adjust its position."
                    },
                    None,
                    true,
                )
                .clicked()
            {
                duplicate(editor, id);
            }
            if edit
                && widgets::button::toolbar_icon(
                    ui,
                    Icon::Design,
                    "Edit selected part",
                    "Open the part to edit its design or properties.",
                    None,
                    true,
                )
                .clicked()
            {
                if room {
                    scene::open_selected(editor);
                } else {
                    system::open_selected(editor);
                }
            }
            let more = widgets::button::toolbar_icon(
                ui,
                Icon::More,
                "Object actions",
                "More actions for the selection.",
                None,
                true,
            );
            widgets::submenu::popup(&more, |ui| {
                if room {
                    scene::object_actions(ui, editor, id)
                } else {
                    system::object_actions(ui, editor, id)
                }
            });
        },
    );
    Some(rect)
}

fn scrub(ui: &mut egui::Ui, editor: &mut Editor, gesture: Gesture, width: f32, mounted: bool) {
    let lift = matches!(gesture, Gesture::Lift);
    let (label, help, cursor) = if lift {
        (
            if mounted { "Offset" } else { "Lift" },
            if mounted {
                "Drag up to move away from the base, down to move closer. Click for exact placement."
            } else {
                "Drag up or down to change height. Click for exact placement."
            },
            egui::CursorIcon::ResizeVertical,
        )
    } else {
        (
            "Turn",
            if mounted {
                "Drag left or right to turn around the part’s local Z axis. Click for exact placement."
            } else {
                "Drag left or right to turn about Z. Click for exact placement."
            },
            egui::CursorIcon::ResizeHorizontal,
        )
    };
    let r = ui.allocate_response(egui::vec2(width, ITEM), egui::Sense::click_and_drag());
    r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label));
    let color = if r.hovered() || r.is_pointer_button_down_on() {
        theme::ACCENT.color()
    } else {
        theme::TEXT.color()
    };
    let painter = ui.painter();
    painter.rect_filled(
        r.rect,
        6,
        if r.hovered() {
            theme::SELECTED.color()
        } else {
            theme::RAISED.color()
        },
    );
    let center = r.rect.left_center() + egui::vec2(15., 0.);
    if lift {
        let stroke = egui::Stroke::new(1.5, color);
        painter.vline(center.x, center.y - 7. ..=center.y + 7., stroke);
        for sign in [-1., 1.] {
            for dx in [-4., 4.] {
                painter.line_segment(
                    [
                        center + egui::vec2(0., sign * 7.),
                        center + egui::vec2(dx, sign * 3.),
                    ],
                    stroke,
                );
            }
        }
    } else {
        ui::icons::paint(painter, center, Icon::Rotate, color);
    }
    if width > ITEM {
        painter.text(
            center + egui::vec2(12., 0.),
            egui::Align2::LEFT_CENTER,
            label,
            ui::typography::semibold(12.),
            color,
        );
    }
    theme::focus(ui, &r);
    if r.drag_started_by(egui::PointerButton::Primary)
        && let Some(origin) = ui.input(|input| input.pointer.press_origin())
    {
        pointer::start(editor, origin, gesture);
    } else if r.clicked() {
        spatial::open_exact(editor);
    }
    r.on_hover_cursor(cursor).on_hover_text(help);
}

pub(super) fn duplicate(editor: &mut Editor, id: &ObjectId) {
    if let Some(doc) = editor.document()
        && let Definition::Assembly(component) = doc.definition()
        && let Some(solid) = component.solids.iter().find(|s| &s.id == id)
    {
        crate::construction::duplicate_and_move(
            editor,
            solid.clone(),
            format!("{} copy", doc.object_name(id)),
        );
    } else if let Err(error) = system::duplicate(editor, id) {
        editor.fail(error);
    }
}
