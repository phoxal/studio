//! Scrolled hierarchy context follows the visible branch, independently of selection.
use super::*;

const HEIGHT: f32 = 30.;
#[derive(Clone)]
struct Branch {
    id: egui::Id,
    name: String,
    icon: Icon,
    header: egui::Rect,
    body: egui::Rect,
}
fn active_key() -> egui::Id {
    egui::Id::new("active-tree-scroll")
}
/// Use the same scroll owner for every hierarchy that supplies branch context.
pub fn scroll<R>(
    ui: &mut egui::Ui,
    salt: impl std::hash::Hash + std::fmt::Debug,
    contents: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::scroll_area::ScrollAreaOutput<R> {
    let key = ui.make_persistent_id(("tree-context", &salt));
    let previous = ui.ctx().data_mut(|d| {
        let previous = d.get_temp::<egui::Id>(active_key());
        d.insert_temp(active_key(), key);
        d.insert_temp(key, Vec::<Branch>::new());
        previous
    });
    let result = egui::ScrollArea::vertical().id_salt(salt).show(ui, |ui| {
        let inner = contents(ui);
        let branches = ui
            .ctx()
            .data_mut(|d| d.remove_temp::<Vec<Branch>>(key))
            .unwrap_or_default();
        breadcrumb(ui, &branches);
        inner
    });
    ui.ctx().data_mut(|d| {
        d.remove::<egui::Id>(active_key());
        if let Some(previous) = previous {
            d.insert_temp(active_key(), previous);
        }
    });
    result
}
/// Register the actual expanded span, so closed or replaced owners leave no stale breadcrumb.
pub fn remember_branch(
    ui: &egui::Ui,
    name: &str,
    icon: Icon,
    header: &egui::Response,
    body: Option<egui::Rect>,
) {
    if let Some(body) = body {
        ui.ctx().data_mut(|d| {
            if let Some(key) = d.get_temp::<egui::Id>(active_key()) {
                d.get_temp_mut_or_default::<Vec<Branch>>(key).push(Branch {
                    id: header.id,
                    name: name.into(),
                    icon,
                    header: header.rect,
                    body,
                });
            }
        });
    }
}
fn breadcrumb(ui: &mut egui::Ui, branches: &[Branch]) {
    let viewport = ui.clip_rect().intersect(ui.max_rect());
    let mut path = branches
        .iter()
        .filter(|branch| {
            branch.header.bottom() < viewport.top()
                && branch.body.bottom() > viewport.top() + HEIGHT
        })
        .collect::<Vec<_>>();
    path.sort_by(|a, b| a.header.top().total_cmp(&b.header.top()));
    if path.is_empty() {
        return;
    }
    let rect = egui::Rect::from_min_size(viewport.min, egui::vec2(viewport.width(), HEIGHT));
    let full_path = path
        .iter()
        .map(|b| b.name.as_str())
        .collect::<Vec<_>>()
        .join(" › ");
    // Deep captured hierarchies retain readable nearby owners instead of shrinking every ancestor.
    let hidden = path.len().saturating_sub(3);
    path.drain(..hidden);
    let prefix = if hidden > 0 { 18. } else { 0. };
    let mut bar = ui.new_child(
        egui::UiBuilder::new()
            .id_salt("tree-breadcrumb")
            .max_rect(rect)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    bar.set_clip_rect(rect);
    // Paint above the scrolling rows and own the entire strip, including separators.
    let background = bar.interact(rect, bar.id(), egui::Sense::click());
    background.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Label,
            bar.is_enabled(),
            format!("Structure context: {full_path}"),
        )
    });
    bar.painter().rect_filled(rect, 0, theme::SURFACE.color());
    bar.painter().line_segment(
        [rect.left_bottom(), rect.right_bottom()],
        egui::Stroke::new(1., theme::DIVIDER.color()),
    );
    let font = crate::ui::typography::semibold(12.);
    let available = (rect.width() - 8. - prefix - 10. * (path.len() - 1) as f32).max(0.);
    let ideal = path
        .iter()
        .map(|branch| {
            32. + bar
                .painter()
                .layout_no_wrap(branch.name.clone(), font.clone(), theme::TEXT.color())
                .size()
                .x
        })
        .collect::<Vec<_>>();
    let total = ideal.iter().sum::<f32>();
    if hidden > 0 {
        bar.painter().text(
            rect.left_center() + egui::vec2(10., 0.),
            egui::Align2::CENTER_CENTER,
            "…",
            font.clone(),
            theme::SECONDARY.color(),
        );
    }
    let mut x = rect.left() + 4. + prefix;
    for (index, branch) in path.iter().enumerate() {
        let width = if total <= available {
            ideal[index]
        } else {
            available * ideal[index] / total
        };
        let slot = egui::Rect::from_min_size(egui::pos2(x, rect.top()), egui::vec2(width, HEIGHT));
        let response = bar.interact(slot, branch.id.with("breadcrumb"), egui::Sense::click());
        response.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::WidgetType::Button,
                bar.is_enabled(),
                format!("Scroll to {}", branch.name),
            )
        });
        if response.hovered() {
            bar.painter()
                .rect_filled(slot.shrink2(egui::vec2(0., 3.)), 3, theme::RAISED.color());
        }
        let color = if index == 0 && path.len() > 1 {
            theme::SECONDARY.color()
        } else {
            theme::TEXT.color()
        };
        icons::paint(
            bar.painter(),
            egui::pos2(slot.left() + 11., slot.center().y),
            branch.icon,
            theme::SECONDARY.color(),
        );
        let mut job = egui::text::LayoutJob::simple(
            branch.name.clone(),
            font.clone(),
            color,
            (width - 28.).max(1.),
        );
        job.wrap.max_rows = 1;
        job.wrap.overflow_character = Some('…');
        let galley = bar.painter().layout_job(job);
        bar.painter().with_clip_rect(slot).galley(
            egui::pos2(slot.left() + 23., slot.center().y - galley.size().y / 2.),
            galley,
            color,
        );
        theme::focus(&bar, &response);
        if response
            .on_hover_text(format!(
                "{full_path}\nScroll back to {}. Selection and unapplied edits stay unchanged.",
                branch.name
            ))
            .clicked()
        {
            ui.scroll_to_rect(branch.header.expand(2.), Some(egui::Align::Min));
        }
        x += width;
        if index + 1 < path.len() {
            bar.painter().text(
                egui::pos2(x + 5., rect.center().y),
                egui::Align2::CENTER_CENTER,
                "›",
                font.clone(),
                theme::SECONDARY.color(),
            );
            x += 10.;
        }
    }
}
