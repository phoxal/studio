//! Shared viewport dimension handles and exact-entry placement.

use bevy::math::DVec3;

use super::{Editor, egui, theme};

#[derive(Default)]
pub(in crate::construction) struct Drag {
    active: Option<PointerDrag>,
}

impl Drag {
    pub(in crate::construction) fn active(&self) -> bool {
        self.active.is_some()
    }
}

struct PointerDrag {
    last: egui::Pos2,
    value: f64,
    screen_direction: egui::Vec2,
    units_per_point: f64,
    moved: bool,
}

pub(in crate::construction) struct Handle {
    pub path: Vec<egui::Pos2>,
    pub anchor: egui::Pos2,
    pub direction: egui::Vec2,
    pub units_per_point: f64,
    pub angle: bool,
    pub arrow_follows_sign: bool,
}

pub(in crate::construction) struct Control<'a> {
    pub id: egui::Id,
    pub label: &'a str,
    pub value: f64,
    pub range: std::ops::RangeInclusive<f64>,
    pub enabled: bool,
}

impl Handle {
    pub(in crate::construction) fn show(
        &self,
        ui: &mut egui::Ui,
        editor: &Editor,
        bounds: egui::Rect,
        drag: &mut Drag,
        control: Control<'_>,
    ) -> (egui::Pos2, Option<f64>, bool) {
        let size = egui::vec2(34., 34.);
        let obstacles = control_obstacles(ui.ctx(), editor.canvas);
        let preferred = egui::Rect::from_center_size(self.anchor, size);
        let Some(rect) = clear_placement(bounds.expand2(size * 0.5), preferred, &obstacles) else {
            drag.active = None;
            return (self.anchor, None, false);
        };
        let anchor = rect.center();
        let Control {
            id,
            label,
            value,
            range,
            enabled,
        } = control;
        let response = egui::Area::new(id)
            .order(egui::Order::Middle)
            .fixed_pos(anchor - size / 2.)
            .constrain(false)
            .fade_in(false)
            .enabled(enabled)
            .sense(egui::Sense::hover())
            .show(ui.ctx(), |ui| {
                ui.allocate_exact_size(size, egui::Sense::click_and_drag())
                    .1
            })
            .inner;
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, response.enabled(), label)
        });
        let (press, pointer, down, fine) = ui.input(|input| {
            let press = input.events.iter().find_map(|event| match event {
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers,
                } if !modifiers.alt => Some(*pos),
                _ => None,
            });
            (
                press,
                input.pointer.interact_pos(),
                input.pointer.primary_down(),
                input.modifiers.shift,
            )
        });
        // Use the press position even when press, movement and release share one frame.
        let mut changed = None;
        if response.enabled()
            && let Some(last) = press
            && response.rect.contains(last)
            && ui.ctx().layer_id_at(last) == Some(response.layer_id)
        {
            drag.active = Some(PointerDrag {
                last,
                value,
                screen_direction: self.direction,
                units_per_point: self.units_per_point,
                moved: false,
            });
        }
        if enabled
            && let Some(drag) = &mut drag.active
            && let Some(pointer) = pointer
            && (drag.moved || pointer.distance(drag.last) >= 3.)
        {
            drag.moved = true;
            let sensitivity = if fine { 0.1 } else { 1. };
            let delta = f64::from((pointer - drag.last).dot(drag.screen_direction))
                * drag.units_per_point
                * sensitivity;
            drag.last = pointer;
            if delta != 0. {
                drag.value = (drag.value + delta).clamp(*range.start(), *range.end());
                changed = Some(drag.value);
                ui.ctx().request_repaint();
            }
        }
        if !enabled || !down {
            drag.active = None;
        }
        let painter = ui.painter_at(editor.canvas);
        let accent = if response.hovered() || drag.active.is_some() {
            theme::TEXT.color()
        } else {
            theme::ACCENT.color()
        };
        let stroke = egui::Stroke::new(1.7, accent);
        for edge in self.path.windows(2) {
            painter.line_segment([edge[0], edge[1]], stroke);
        }
        if self.anchor.distance(anchor) > 1. {
            painter.line_segment([self.anchor, anchor], stroke);
        }
        painter.circle_filled(anchor, 13., theme::VIEWPORT_SURFACE.color());
        painter.circle_stroke(anchor, 13., stroke);
        // The arrow shows the current direction while dragging still uses the positive axis.
        let dir = if self.arrow_follows_sign && value < 0. {
            -self.direction
        } else {
            self.direction
        };
        let wing = dir.rot90() * 4.;
        let tip = anchor + dir * 6.;
        let shoulder = anchor + dir;
        painter.line_segment([anchor - dir * 6., tip], stroke);
        painter.line_segment([shoulder + wing, tip], stroke);
        painter.line_segment([shoulder - wing, tip], stroke);
        let blocks = response.contains_pointer() || drag.active();
        crate::ui::annotations::protect(ui.ctx(), rect);
        response
            .on_hover_cursor(if self.angle {
                egui::CursorIcon::Grab
            } else if dir.y.abs() >= dir.x.abs() {
                egui::CursorIcon::ResizeVertical
            } else {
                egui::CursorIcon::ResizeHorizontal
            })
            .on_hover_text(format!("{label}. Hold Shift for fine adjustment."));
        (anchor, changed, blocks)
    }
}

pub(super) fn length_handle(
    ui: &mut egui::Ui,
    editor: &Editor,
    (origin, axis): (DVec3, DVec3),
    drag: &mut Drag,
    control: Control<'_>,
) -> (Option<egui::Pos2>, Option<f64>, bool) {
    let project = |point| crate::workbench::spatial::project(editor, point);
    let scale = (f64::from(editor.view.distance) * 0.08).max(1e-7);
    let tip = origin + axis * control.value;
    let Some(base) = project(origin) else {
        return (None, None, false);
    };
    let at = project(tip).unwrap_or(base);
    let tangent = project(tip + axis * scale).map_or(egui::Vec2::ZERO, |next| next - at);
    let points = tangent.length();
    let direction = if points > 3. {
        tangent / points
    } else {
        -egui::Vec2::Y
    };
    let tip = at + direction * 24.;
    let handle = Handle {
        path: vec![base, tip],
        anchor: tip,
        direction,
        units_per_point: scale / f64::from(points.max(8.)),
        angle: false,
        arrow_follows_sign: true,
    };
    let (anchor, value, blocking) =
        handle.show(ui, editor, editor.canvas.shrink(18.), drag, control);
    (Some(anchor), value, blocking)
}

pub(super) fn focus_exact(ui: &egui::Ui, id: egui::Id) {
    if ui.is_enabled()
        && !egui::Popup::is_any_open(ui.ctx())
        && (ui.memory(|memory| memory.has_focus(id)) || !ui.ctx().text_edit_focused())
        && take_dimension_tab(ui, true).is_some()
    {
        ui.memory_mut(|memory| {
            memory.move_focus(egui::FocusDirection::None);
            memory.request_focus(id);
        });
    }
}

pub(crate) fn cycle_dimensions(
    ui: &egui::Ui,
    fields: &[egui::Id],
    focused: Option<usize>,
    preferred: usize,
) {
    if !ui.is_enabled()
        || egui::Popup::is_any_open(ui.ctx())
        || (focused.is_none() && ui.ctx().text_edit_focused())
        || fields.is_empty()
    {
        return;
    }
    let Some(reverse) = take_dimension_tab(ui, true) else {
        return;
    };
    let next = match (focused, reverse) {
        (Some(index), true) => (index + fields.len() - 1) % fields.len(),
        (Some(index), false) => (index + 1) % fields.len(),
        (None, true) => (preferred + fields.len() - 1) % fields.len(),
        (None, false) => preferred,
    };
    ui.memory_mut(|memory| {
        memory.move_focus(egui::FocusDirection::None);
        memory.request_focus(fields[next]);
    });
}

pub(crate) fn take_dimension_tab(ui: &egui::Ui, allow_reverse: bool) -> Option<bool> {
    ui.input_mut(|input| {
        let (index, reverse) =
            input
                .events
                .iter()
                .enumerate()
                .find_map(|(index, event)| match event {
                    egui::Event::Key {
                        key: egui::Key::Tab,
                        pressed: true,
                        modifiers,
                        ..
                    } if modifiers.is_none() || (allow_reverse && modifiers.shift_only()) => {
                        Some((index, modifiers.shift))
                    }
                    _ => None,
                })?;
        input.events.remove(index);
        Some(reverse)
    })
}

pub(crate) fn lock_dimension_focus(ui: &egui::Ui, fields: &[egui::Id]) -> Option<usize> {
    ui.memory_mut(|memory| {
        let focused = memory.focused();
        let index = fields.iter().position(|id| Some(*id) == focused)?;
        memory.set_focus_lock_filter(
            fields[index],
            egui::EventFilter {
                tab: true,
                ..Default::default()
            },
        );
        Some(index)
    })
}

pub(crate) fn anchored(
    ui: &mut egui::Ui,
    editor: &Editor,
    id: &'static str,
    anchor: Option<egui::Pos2>,
    size: egui::Vec2,
    contents: impl FnOnce(&mut egui::Ui),
) -> egui::Rect {
    anchored_avoiding(ui, editor, id, anchor, size, &[], contents)
}

pub(crate) fn anchored_avoiding(
    ui: &mut egui::Ui,
    editor: &Editor,
    id: &'static str,
    anchor: Option<egui::Pos2>,
    size: egui::Vec2,
    clearance: &[egui::Rect],
    contents: impl FnOnce(&mut egui::Ui),
) -> egui::Rect {
    let bounds = editor.canvas.shrink(12.);
    if !bounds.is_positive() {
        return egui::Rect::NOTHING;
    }
    let clear = crate::workbench::design_overlay::frame_rect(editor).shrink(12.);
    let size = size.min(bounds.size());
    let at = anchor
        .map_or(
            clear.right_top() - egui::vec2(size.x + 100., -8.),
            |point| {
                let x = if point.x + 28. + size.x <= clear.max.x {
                    point.x + 28.
                } else {
                    point.x - 28. - size.x
                };
                egui::pos2(x, point.y - 24.)
            },
        )
        .clamp(clear.min, (clear.max - size).max(clear.min));
    let obstacles = control_obstacles(ui.ctx(), editor.canvas);
    let preferred = egui::Rect::from_min_size(at, size);
    let Some(rect) = place_card(bounds, preferred, obstacles, clearance) else {
        return egui::Rect::NOTHING;
    };
    let actual =
        crate::ui::panels::anchored(ui.ctx(), egui::Id::new(id), rect, ui.is_enabled(), contents);
    crate::ui::annotations::protect(ui.ctx(), actual);
    actual
}

fn place_card(
    bounds: egui::Rect,
    preferred: egui::Rect,
    mut obstacles: Vec<egui::Rect>,
    clearance: &[egui::Rect],
) -> Option<egui::Rect> {
    let required = obstacles.len();
    obstacles.extend(
        clearance
            .iter()
            .copied()
            .filter(|rect| rect.is_positive() && rect.intersects(bounds)),
    );
    // Drop the lowest-priority rectangle first when there is too little space.
    for count in (required..=obstacles.len()).rev() {
        if let Some(rect) = clear_placement(bounds, preferred, &obstacles[..count]) {
            return Some(rect);
        }
    }
    None
}

pub(super) fn control_obstacles(ctx: &egui::Context, canvas: egui::Rect) -> Vec<egui::Rect> {
    let mut bounds = crate::ui::annotations::overlay_bounds(ctx);
    bounds.push(crate::ui::widgets::orientation::bounds(canvas));
    bounds
}

pub(super) fn clear_placement(
    bounds: egui::Rect,
    preferred: egui::Rect,
    obstacles: &[egui::Rect],
) -> Option<egui::Rect> {
    if !bounds.is_positive()
        || preferred.width() > bounds.width()
        || preferred.height() > bounds.height()
    {
        return None;
    }
    let size = preferred.size();
    let goal = preferred.min.clamp(bounds.min, bounds.max - size);
    let obstacles: Vec<_> = obstacles
        .iter()
        .filter(|rect| rect.is_positive() && rect.intersects(bounds))
        .map(|rect| rect.expand(5.))
        .collect();
    let free = |rect: &egui::Rect| !obstacles.iter().any(|other| other.intersects(*rect));
    let preferred = egui::Rect::from_min_size(goal, size);
    if free(&preferred) {
        return Some(preferred);
    }
    // A nearest free origin lies at the preferred coordinate or along a blocking edge.
    let xs = std::iter::once(goal.x).chain(
        obstacles
            .iter()
            .flat_map(|rect| [rect.left() - size.x - 1., rect.right() + 1.]),
    );
    let ys = std::iter::once(goal.y).chain(
        obstacles
            .iter()
            .flat_map(|rect| [rect.top() - size.y - 1., rect.bottom() + 1.]),
    );
    xs.flat_map(|x| {
        ys.clone()
            .map(move |y| egui::Rect::from_min_size(egui::pos2(x, y), size))
    })
    .filter(|rect| bounds.contains_rect(*rect) && free(rect))
    .min_by(|a, b| a.min.distance_sq(goal).total_cmp(&b.min.distance_sq(goal)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn viewport_controls_stay_clickable_around_a_moved_dialog() {
        let bounds = egui::Rect::from_min_max(egui::pos2(12., 158.), egui::pos2(1268., 646.));
        let dialog = egui::Rect::from_min_size(egui::pos2(525., 355.), egui::vec2(332., 245.));
        let browser = egui::Rect::from_min_size(egui::pos2(10., 156.), egui::vec2(248., 388.));
        let navigation = egui::Rect::from_min_size(egui::pos2(466., 606.), egui::vec2(348., 40.));
        let mut obstacles = vec![dialog, browser, navigation];
        let handle = egui::Rect::from_center_size(egui::pos2(628., 430.), egui::Vec2::splat(34.));
        let placed_handle = clear_placement(bounds, handle, &obstacles).unwrap();
        assert!(bounds.contains_rect(placed_handle));
        assert!(
            obstacles
                .iter()
                .all(|other| !other.intersects(placed_handle))
        );
        obstacles.push(placed_handle);
        let field = egui::Rect::from_min_size(egui::pos2(656., 407.), egui::vec2(164., 75.));
        let placed_field = clear_placement(bounds, field, &obstacles).unwrap();
        assert!(bounds.contains_rect(placed_field));
        assert!(
            obstacles
                .iter()
                .all(|other| !other.intersects(placed_field))
        );
        assert_eq!(placed_field.size(), field.size());
    }

    #[test]
    fn pattern_card_clears_the_source_when_there_is_room() {
        let bounds = egui::Rect::from_min_max(egui::pos2(12., 158.), egui::pos2(1268., 646.));
        let panel = egui::Rect::from_min_max(egui::pos2(828., 159.), egui::pos2(1183., 570.));
        let handle = egui::Rect::from_center_size(egui::pos2(654., 405.), egui::Vec2::splat(34.));
        let card = egui::Rect::from_min_size(egui::pos2(409., 381.), egui::vec2(217., 82.));
        let source = egui::Rect::from_center_size(egui::pos2(585., 382.), egui::vec2(17., 9.));
        let solid = egui::Rect::from_min_max(egui::pos2(366., 319.), egui::pos2(617., 481.));
        let placed = place_card(bounds, card, vec![panel, handle], &[source, solid]).unwrap();
        assert!(bounds.contains_rect(placed));
        assert!(!placed.intersects(panel));
        assert!(!placed.intersects(handle));
        assert!(!placed.intersects(source));
        assert!(!placed.intersects(solid));
        assert!(
            !place_card(bounds, card, vec![panel, handle], &[source, bounds])
                .unwrap()
                .intersects(source)
        );
        assert_eq!(
            place_card(bounds, card, vec![panel, handle], &[bounds]),
            Some(card)
        );
    }
}
