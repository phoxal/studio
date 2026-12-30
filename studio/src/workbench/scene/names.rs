//! Name overlays for the scene visible in the viewport.
use super::*;
use std::collections::BTreeMap;

const HEIGHT: f32 = 24.;

struct Tag {
    name: String,
    bounds: egui::Rect,
    selected: bool,
    interactive: bool,
}

pub(super) fn show(ui: &mut egui::Ui, editor: &mut Editor) {
    let mut available = editor.canvas.shrink(12.);
    available.min.y += ui::annotations::TOP_CAPTION_HEIGHT;
    available.max.y -= 32.;
    if available.width() < 180. || available.height() < 80. {
        return;
    }

    let visual_test = crate::scenario_ui::visual_active(editor);
    let runtime = crate::viewport::runtime(editor);
    let selected_scope = runtime
        .then(|| {
            crate::run_ui::inspector(editor)
                .selection
                .as_ref()?
                .scope()
                .first()
        })
        .flatten();
    let hover = editor
        .viewport_hover
        .filter(|_| !editor.run.grab_tool || visual_test);
    if !editor.view.all_scene_names
        && hover.is_none()
        && selected_scope.is_none()
        && (visual_test || editor.selected().is_none())
    {
        return;
    }

    let capture = editor.displayed_capture();
    let Some((root, graph)) = (if runtime {
        capture.map(|(prepared, _)| (&prepared.root, Some(&prepared.graph)))
    } else {
        editor
            .resolved
            .as_ref()
            .map(|root| (root, editor.graph.as_ref()))
    }) else {
        return;
    };
    let Some(scene) = root.scene_document() else {
        return;
    };
    let authored: BTreeMap<_, _> = std::iter::once(scene)
        .chain((root.root().kind() == Kind::Scenario).then(|| root.root()))
        .flat_map(|doc| {
            doc.definition()
                .children()
                .iter()
                .map(move |child| (child.id.as_str(), doc))
        })
        .collect();
    let bodies = crate::viewport::bodies(editor);
    let hovered = hover.and_then(|point| crate::viewport::surface_among(editor, point, &bodies));
    let mut tags = BTreeMap::<ObjectId, Tag>::new();
    let loose = hovered
        .as_ref()
        .is_some_and(|hit| crate::run_ui::loose(editor, &hit.body));
    if loose || hovered.is_some() && spatial::pointer::enabled(editor) {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
    }
    for body in bodies {
        let id = &body.selection;
        let selected =
            (selected_scope.is_none() && !visual_test && crate::construction::selected(editor, id))
                || selected_scope.is_some_and(|scope| scope.as_str() == id.as_str());
        let hovered = hovered.as_ref().is_some_and(|hit| &hit.id == id);
        if !(editor.view.all_scene_names || selected || hovered) {
            continue;
        }
        let Some(bounds) = crate::viewport::projected_bounds(editor, &body) else {
            continue;
        };
        if let Some(tag) = tags.get_mut(id) {
            tag.bounds = tag.bounds.union(bounds);
            continue;
        }
        let (mut name, authored) = if let Some(doc) = authored.get(id.as_str()) {
            (super::object_name(doc, graph, id), true)
        } else if let Some((prepared, observation)) = capture
            && let Some(body) = observation.runtime_bodies.get(&body.address)
        {
            (
                format!(
                    "{} · Copy {}",
                    prepared.spawned_body_name(body),
                    body.occurrence_number
                ),
                false,
            )
        } else {
            continue;
        };
        if hovered && !selected && !editor.view.all_scene_names && spatial::pointer::enabled(editor)
        {
            name.push_str(" · Drag to move");
        } else if hovered && loose && !selected && !editor.view.all_scene_names {
            name.push_str(" · Drag to pull");
        }
        tags.insert(
            id.clone(),
            Tag {
                name,
                bounds,
                selected,
                interactive: authored && (editor.view.all_scene_names || selected),
            },
        );
    }
    let mut tags: Vec<_> = tags.into_iter().collect();
    tags.sort_by_key(|(id, tag)| {
        (
            !tag.selected,
            !hovered.as_ref().is_some_and(|hit| &hit.id == id),
        )
    });
    let mut placed = ui::annotations::obstacles(ui.ctx());
    placed.push(widgets::orientation::bounds(editor.canvas).expand(8.));
    for (id, tag) in tags {
        if !tag.bounds.intersects(available) {
            continue;
        }
        if tag.selected
            && runtime
            && !visual_test
            && !matches!(
                crate::run_ui::inspector(editor).selection,
                None | Some(crate::run_ui::Selection::Occurrence(_))
            )
            && let Some(rect) =
                crate::run_ui::picked_tools(ui, editor, &tag.name, tag.bounds, &placed)
        {
            placed.push(rect);
            continue;
        }
        if tag.selected && !runtime {
            if spatial::dragging(editor) {
                continue;
            }
            if let Some(rect) = object_tools::show(ui, editor, &id, &tag.name, tag.bounds, &placed)
            {
                placed.push(rect);
                continue;
            }
        }
        let font = ui::typography::semibold(12.);
        let color = if tag.selected {
            theme::ACCENT.color()
        } else {
            theme::TEXT.color()
        };
        let galley = egui::WidgetText::from(egui::RichText::new(&tag.name).font(font).color(color))
            .into_galley(
                ui,
                Some(egui::TextWrapMode::Truncate),
                (available.width() - 16.).min(204.),
                egui::TextStyle::Body,
            );
        let width = galley.size().x + 16.;
        let focused = tag.selected || hovered.as_ref().is_some_and(|hit| hit.id == id);
        let Some(rect) = ui::annotations::position(
            tag.bounds,
            available,
            egui::vec2(width.min(available.width()), HEIGHT),
            &placed,
            focused,
        ) else {
            continue;
        };
        placed.push(rect);
        let painter = ui.painter().clone();
        let response = ui::annotations::paint(&painter, rect, || {
            let response = tag.interactive.then(|| {
                let response = ui.interact(
                    rect,
                    ui.id().with(("scene-name", &id)),
                    egui::Sense::click(),
                );
                response.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::WidgetType::Button,
                        true,
                        format!("Select {} in the viewport", tag.name),
                    )
                });
                response
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text(&tag.name)
            });
            painter.rect(
                rect,
                4,
                theme::SURFACE.color(),
                egui::Stroke::new(
                    1.,
                    if tag.selected {
                        theme::ACCENT.color()
                    } else {
                        theme::DIVIDER.color()
                    },
                ),
                egui::StrokeKind::Inside,
            );
            painter.galley(rect.center() - galley.size() * 0.5, galley, color);
            response
        });
        if let Some(response) = response
            && response.clicked()
        {
            if visual_test {
                let scope = phoxal::model::identity::InstanceId::new(id.as_str()).unwrap();
                crate::run_ui::inspector_mut(editor).selection =
                    Some(crate::run_ui::Selection::Occurrence(vec![scope]));
                crate::run_ui::open_inspection(editor);
                editor.revision = editor.revision.wrapping_add(1);
            } else {
                crate::construction::select(
                    editor,
                    id,
                    ui::click_modifiers(ui.ctx(), &response).shift,
                );
                if spatial::pointer::enabled(editor) {
                    object_editor::keep_on_canvas(editor);
                }
                if response.double_clicked() {
                    open_selected(editor);
                }
            }
        }
    }
}
