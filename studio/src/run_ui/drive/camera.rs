//! One live or replayed onboard image follows the controlled robot.
use super::{Address, Editor, InstanceId, Panel, egui, theme};
use crate::{run_ui::camera_view, viewport::optics::Lens};
use std::sync::Arc;

pub(super) fn show(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    subject: &InstanceId,
    views: &[Arc<Lens>],
    bottom: f32,
) -> bool {
    if !crate::viewport::runtime(editor)
        || editor.run.views_open
        || editor.run.preparing
        || editor.run.state.resetting
    {
        return false;
    }
    if views.is_empty() {
        return false;
    }
    let key = egui::Id::new((
        "onboard-camera",
        ui.ctx().viewport_id(),
        editor.active.as_ref(),
        subject,
    ));
    let Some(panel) = Panel::camera(ui, key.with("panel"), editor.canvas, bottom) else {
        return false;
    };
    let selected = ui.data_mut(|d| d.get_temp::<Address>(key));
    let mut index = views
        .iter()
        .position(|v| Some(&v.address) == selected.as_ref())
        .unwrap_or_default();
    let guide_key = key.with("field-of-view");
    let mut guide = ui.data(|d| d.get_temp::<bool>(guide_key).unwrap_or_default());
    let mut child = panel.show(ui, "camera preview", |ui| {
        crate::device_model::lens_picker(ui, key, views, &mut index, &mut guide)
    });
    ui.data_mut(|d| d.insert_temp(guide_key, guide));
    if guide && !panel.folded {
        editor.run.inspector.lens = Some(views[index].clone());
    }
    let ui = &mut child;
    let sensor = &views[index].address;
    if Some(sensor) != selected.as_ref() {
        ui.data_mut(|d| d.insert_temp(key, sensor.clone()));
    }
    if panel.folded {
        return panel.blocks(ui);
    }
    let width = ui.available_width();
    let height = (ui.available_height() - 22.).max(40.);
    let well = egui::Rect::from_min_size(ui.next_widget_position(), egui::vec2(width, height));
    ui.painter()
        .rect_filled(well, theme::BUTTON_RADIUS, theme::CANVAS.color());
    let frame = ui.allocate_ui_with_layout(
        egui::vec2(width, height),
        egui::Layout::top_down(egui::Align::Center),
        |ui| camera_view::preview(ui, editor, sensor),
    );
    let expand = ui
        .interact(
            frame.response.rect,
            key.with("expand"),
            egui::Sense::click(),
        )
        .on_hover_cursor(egui::CursorIcon::ZoomIn);
    expand.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Open camera"));
    if let Some(preview) = frame.inner {
        ui.horizontal_centered(|ui| preview.status(ui));
    }
    if expand.clicked()
        && let Some((_, observation)) = editor.displayed_capture()
    {
        let capture = observation.identity.clone();
        camera_view::open(editor, &capture, sensor);
    }
    panel.blocks(ui)
}
