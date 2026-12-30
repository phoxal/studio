//! Room placement previews and the first actions on an empty floor.
use super::*;
use crate::{
    scene_ui::{self, RoomPart, RoomPlacement},
    ui::annotations,
};
use bevy::math::DVec3;
fn dismissed(editor: &Editor) -> egui::Id {
    egui::Id::new(("empty-room", &editor.active))
}

fn empty(editor: &Editor) -> bool {
    editor
        .document()
        .is_some_and(|doc| doc.definition().children().is_empty())
        && editor
            .resolved
            .as_ref()
            .is_some_and(|root| root.occurrences.iter().all(|o| o.path.instances.is_empty()))
}

pub(in crate::workbench) fn welcome(ctx: &egui::Context, editor: &Editor) -> bool {
    empty(editor) && !ctx.data(|d| d.get_temp::<bool>(dismissed(editor)).unwrap_or_default())
}

pub(in crate::workbench) fn empty_card(ui: &mut egui::Ui, editor: &mut Editor) -> bool {
    if !scene_ui::can_add_part(editor)
        || !welcome(ui.ctx(), editor)
        || editor.canvas.width() < 330.
        || editor.canvas.height() < 243.
    {
        return false;
    }
    let rect = egui::Rect::from_min_size(
        editor.canvas.min + egui::vec2(16., 16.),
        egui::vec2(288., 204.),
    );
    let key = dismissed(editor);
    let response = ui.interact(rect, key.with("surface"), egui::Sense::click_and_drag());
    ui.painter().add(
        widgets::surface::Surface::Viewport
            .frame()
            .inner_margin(0.)
            .paint(rect),
    );
    annotations::protect(ui.ctx(), rect);
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .id_salt(key)
            .max_rect(rect.shrink(14.)),
    );
    let ui = &mut child;
    ui.spacing_mut().item_spacing.y = 6.;
    if widgets::panel_header::show(ui, "", "Dismiss getting started", |ui| {
        ui.label(egui::RichText::new("Add your first object").font(ui::typography::semibold(18.)));
    }) {
        ui.data_mut(|d| d.insert_temp(key, true));
    }
    ui.small("Drag to the floor or click for a preview.");
    crate::workbench::shelf::first_parts(ui, editor);
    ui.horizontal(|ui| {
        if widgets::button::status_link(ui,"Import GLB…",theme::ACCENT.color(),"Preview a chassis or room object from a GLB mesh. You can also drop a file on the room.").clicked(){
            crate::construction::begin_import(editor);
        }
        ui.separator();
        if widgets::button::status_link(
            ui,
            "Browse Library…",
            theme::ACCENT.color(),
            "Choose a part or robot from the Library.",
        )
        .clicked()
        {
            crate::library_ui::open(editor, crate::library_ui::Mode::AddToRoom);
        }
    });
    response.contains_pointer()
        || ui.input(|i| i.pointer.interact_pos().is_some_and(|p| rect.contains(p)))
}

fn has_floor(editor: &Editor) -> bool {
    editor
        .resolved
        .as_ref()
        .and_then(|r| r.world.as_ref())
        .is_some_and(|w| w.environment.ground)
}

pub(in crate::workbench) fn placement_toolbar(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    mut part: RoomPlacement,
) {
    let (unit, factor) = crate::construction::length_display(editor);
    let floor = has_floor(editor);
    let width = ui.available_width();
    let mesh = crate::construction::mesh::active(editor);
    let ready = crate::construction::mesh::ready(editor);
    if mesh {
        let was_chassis = part.chassis;
        ui.selectable_value(&mut part.chassis, true, "Chassis")
            .on_hover_text("Start a robot with this mesh. Place it to add motors or sensors.");
        ui.selectable_value(&mut part.chassis, false, "Object")
            .on_hover_text("Place the mesh as an independent object in the room.");
        if was_chassis != part.chassis {
            editor.construction.room_part = Some(part);
            if let Some(solid) = editor.construction.placing.as_mut() {
                let clearance = solid.pose.position[2] - part.base();
                if (clearance - if was_chassis { 0.07 } else { 0. }).abs() < 1e-10 {
                    solid.pose.position[2] = part.base() + if part.chassis { 0.07 } else { 0. };
                }
            }
            editor.revision = editor.revision.wrapping_add(1);
        }
        ui.separator();
    } else if width >= 555. {
        ui.strong(if part.chassis {
            RoomPart::Chassis.label()
        } else {
            RoomPart::Box.label()
        });
        ui.separator();
    }
    let Some(solid) = editor.construction.placing.as_mut() else {
        return;
    };
    let base = part.base();
    let mut height = ((solid.pose.position[2] - base) / factor).max(0.);
    let label = if floor {
        "Height above floor"
    } else {
        "Height above Z 0"
    };
    if ui.available_width() > if mesh { 490. } else { 420. } {
        ui.label(if floor { "Floor gap" } else { "Height" });
    }
    let field = ui.add_sized(
        egui::vec2(104., 28.),
        egui::DragValue::new(&mut height)
            .speed(0.002 / factor)
            .max_decimals(if unit == "mm" { 2 } else { 5 })
            .range(0. ..=(phoxal::scenario::RuntimePose::MAX_POSITION_M - base) / factor)
            .suffix(format!(" {unit}"))
            .update_while_editing(false),
    );
    ui.ctx()
        .accesskit_node_builder(field.id, |node| node.set_label(label));
    let changed = field.changed();
    field.on_hover_text("Drag to adjust the gap under the part, or click to type a height.");
    let reset = (!mesh || ui.available_width() > 280.)
        && widgets::action(
            ui,
            if floor { "On floor" } else { "At Z 0" },
            widgets::Action::Ordinary,
            height > 0.,
        )
        .on_hover_text("Lower the part until its base reaches Z 0.")
        .clicked();
    if reset || changed {
        solid.pose.position[2] = if reset { base } else { base + height * factor };
        editor.revision = editor.revision.wrapping_add(1);
    }
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        if mesh
            && widgets::action(ui, "Place", widgets::Action::Primary, ready)
                .on_hover_text("Copy the mesh into this room. You can also click in the viewport.")
                .clicked()
        {
            crate::construction::accept_placement(editor);
            return;
        }
        if widgets::action(ui, "Cancel", widgets::Action::Ordinary, true)
            .on_hover_text(
                "Discard this preview. You can also right-click the room or press Escape.",
            )
            .clicked()
        {
            crate::construction::cancel_placement(editor);
        }
        if ui.available_width() > 135. {
            ui.weak(if !ready {
                "Confirm the hull first"
            } else if mesh {
                "Click in the room to place"
            } else if ui.available_width() > 254. {
                "Click to place  ·  Right-click to cancel"
            } else {
                "Click to place"
            });
        }
    });
}

pub(super) fn placement_guide(ui: &egui::Ui, editor: &Editor, part: RoomPlacement) {
    let Some(solid) = editor.construction.placing.as_ref() else {
        return;
    };
    let [x, y, z] = part.position(solid);
    let [w, d, h] = part.size;
    let height = z - h * 0.5;
    let p = ui.painter().with_clip_rect(editor.canvas);
    let color = theme::ACCENT.color();
    if height > 1e-6 {
        let corners = [[1., 1.], [-1., 1.], [-1., -1.], [1., -1.]]
            .map(|[a, b]| DVec3::new(x + a * w * 0.5, y + b * d * 0.5, 0.));
        let [Some(a), Some(b), Some(c), Some(d)] = corners.map(|v| spatial::project(editor, v))
        else {
            return;
        };
        p.add(egui::Shape::convex_polygon(
            vec![a, b, c, d],
            color.gamma_multiply(0.12),
            egui::Stroke::new(1.3, color),
        ));
        for (corner, start) in corners.into_iter().zip([a, b, c, d]) {
            if let Some(end) = spatial::project(editor, corner + DVec3::Z * height) {
                p.extend(egui::Shape::dashed_line(
                    &[start, end],
                    egui::Stroke::new(1., color),
                    4.,
                    4.,
                ));
            }
        }
    }
    if let Some(at) = ui
        .ctx()
        .pointer_hover_pos()
        .filter(|pos| editor.canvas.contains(*pos) && !annotations::covered(ui.ctx(), *pos))
        && ui.ctx().layer_id_at(at) == Some(ui.layer_id())
    {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
        let (unit, factor) = crate::construction::length_display(editor);
        let [x, y, z] = [x, y, height].map(|v| ui::quantity::compact_trimmed(v / factor, 3));
        let hint = match spatial::placement_step(editor, ui.input(|i| i.modifiers)) {
            Some(step) => format!(
                "Snap · {} · Shift for finer steps",
                ui::quantity::display_length(ui.ctx(), step)
            ),
            None => format!("Free placement · Hold {} to snap", spatial::snap_key()),
        };
        let base = if has_floor(editor) { "Gap" } else { "Height" };
        annotations::feedback(
            ui,
            editor.canvas,
            at,
            &format!("X {x}   Y {y}   {base} {z} {unit}"),
            &hint,
        );
    }
}

pub(in crate::workbench) fn drop_on_floor(
    ui: &egui::Ui,
    editor: &mut Editor,
    part: RoomPart,
    pos: egui::Pos2,
    mods: egui::Modifiers,
    released: bool,
) {
    let floor = crate::construction::point_on_grid(editor, pos, 0., mods);
    let Some(xy) = floor.filter(|_| crate::viewport::surface(editor, pos).is_none()) else {
        ui.ctx().set_cursor_icon(egui::CursorIcon::NotAllowed);
        annotations::feedback(
            ui,
            editor.canvas,
            pos,
            "Choose open floor",
            "Release here to cancel",
        );
        return;
    };
    if released {
        place(editor, part, xy);
    } else {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        footprint(ui, editor, part, xy);
        let (unit, factor) = crate::construction::length_display(editor);
        let [x, y] = xy.map(|v| ui::quantity::compact_trimmed(v / factor, 3));
        annotations::feedback(
            ui,
            editor.canvas,
            pos,
            &format!("{} · X {x}   Y {y} {unit}", part.label()),
            "Release to place · Esc to cancel",
        );
    }
}

pub(super) fn place(editor: &mut Editor, part: RoomPart, xy: [f64; 2]) {
    if let Err(error) = part.place_at(editor, xy) {
        editor.fail(error);
    }
}

fn footprint(ui: &egui::Ui, editor: &Editor, part: RoomPart, [x, y]: [f64; 2]) {
    let [w, d, h] = part.size();
    let z = part.floor_height() - h * 0.5;
    let painter = ui.painter().with_clip_rect(editor.canvas);
    let stroke = egui::Stroke::new(1.7, theme::ACCENT.color());
    let mut previous = None;
    for level in [z, z + h] {
        let corners = [[1., 1.], [-1., 1.], [-1., -1.], [1., -1.]].map(|[a, b]| {
            spatial::project(editor, DVec3::new(x + a * w * 0.5, y + b * d * 0.5, level))
        });
        let [Some(a), Some(b), Some(c), Some(d)] = corners else {
            return;
        };
        let points = [a, b, c, d];
        if let Some(bottom) = previous {
            for (p, q) in points.into_iter().zip(bottom) {
                painter.line_segment([p, q], stroke);
            }
        }
        painter.add(egui::Shape::convex_polygon(
            points.into(),
            theme::ACCENT.color().gamma_multiply(0.18),
            stroke,
        ));
        previous = Some(points);
    }
}
