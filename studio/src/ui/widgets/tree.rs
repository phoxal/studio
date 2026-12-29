//! One row recipe for scene trees and other hierarchical navigation.
use super::*;
mod context;
pub use context::{remember_branch, scroll};

/// Branches with a disclosure control and an icon need both the disclosure
/// gutter and a nesting step before the first child.
pub(crate) fn children(
    ui: &mut egui::Ui,
    id: impl egui::AsIdSalt,
    contents: impl FnOnce(&mut egui::Ui),
) {
    let mut bounds = ui.available_rect_before_wrap();
    bounds.min.x += 36.;
    let body = ui.scope_builder(
        egui::UiBuilder::new().id_salt(id).max_rect(bounds),
        contents,
    );
    if body.response.rect.height() > 0. {
        ui.painter().vline(
            bounds.left() - 6.,
            body.response.rect.y_range(),
            egui::Stroke::new(1., theme::DIVIDER.color()),
        );
    }
}

/// Keep disclosure independent from inspection and creation.
pub(crate) fn disclosure(ui: &mut egui::Ui, title: &str, expanded: Option<bool>) -> bool {
    let Some(open) = expanded else {
        ui.add_space(18.);
        return false;
    };
    let toggle = ui.add(
        egui::Button::new("")
            .min_size(egui::vec2(18., 28.))
            .frame(false),
    );
    paint_chevron(ui.painter(), toggle.rect.center(), open);
    let label = format!("{} {title}", if open { "Collapse" } else { "Expand" });
    toggle.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::CollapsingHeader, toggle.enabled(), &label)
    });
    ui.ctx()
        .accesskit_node_builder(toggle.id, |node| node.set_expanded(open));
    toggle.on_hover_text(label).clicked()
}

pub(crate) fn branch(
    ui: &mut egui::Ui,
    icon: Icon,
    title: &str,
    detail: &str,
    selected: bool,
    can_add: bool,
) -> egui::Response {
    let width = ui.available_width() - if can_add { 32. } else { 0. };
    ui.allocate_ui_with_layout(
        egui::vec2(width.max(0.), 28.),
        egui::Layout::top_down(egui::Align::Min),
        |ui| {
            TreeRow {
                label: title,
                icon,
                icon_color: theme::SECONDARY.color(),
                selected,
                muted: false,
            }
            .show_with_detail(ui, detail, None)
        },
    )
    .inner
}

pub(crate) fn add(ui: &mut egui::Ui, title: &str, enabled: bool) -> egui::Response {
    let label = format!("Add to {title}");
    button::toolbar_icon(ui, Icon::Plus, &label, &label, None, enabled)
}

pub struct TreeRow<'a> {
    pub label: &'a str,
    pub icon: Icon,
    pub icon_color: egui::Color32,
    pub selected: bool,
    pub muted: bool,
}
pub struct RowResponse {
    pub response: egui::Response,
    pub name_rect: egui::Rect,
}

#[derive(Clone, Copy)]
enum RowKind {
    Select,
    Wrap { editing: bool },
    Edit,
    Action { menu: bool },
}

impl TreeRow<'_> {
    pub fn show(self, ui: &mut egui::Ui) -> egui::Response {
        self.show_with_detail(ui, "", None)
    }
    pub fn show_wrapped(self, ui: &mut egui::Ui) -> egui::Response {
        self.editable_wrapped(ui, "", false).response
    }
    pub fn editable_wrapped(self, ui: &mut egui::Ui, detail: &str, editing: bool) -> RowResponse {
        self.show_inner(ui, detail, "", None, RowKind::Wrap { editing })
    }
    /// Optional type metadata and a state glyph share the same navigation-row geometry.
    pub fn show_with_detail(
        self,
        ui: &mut egui::Ui,
        detail: &str,
        trailing: Option<Icon>,
    ) -> egui::Response {
        self.show_inner(ui, detail, "", trailing, RowKind::Select)
            .response
    }
    /// A sidebar command uses tree geometry with a button role and disclosure glyph.
    pub fn action(self, ui: &mut egui::Ui, detail: &str, menu: bool) -> egui::Response {
        self.show_inner(ui, detail, "", None, RowKind::Action { menu })
            .response
    }
    /// Detail fits beside the name when space allows. A subtitle explicitly reserves a second line.
    pub fn editable(
        self,
        ui: &mut egui::Ui,
        detail: &str,
        subtitle: &str,
        editing: bool,
    ) -> RowResponse {
        self.show_inner(
            ui,
            detail,
            subtitle,
            None,
            if editing {
                RowKind::Edit
            } else {
                RowKind::Select
            },
        )
    }
    fn show_inner(
        self,
        ui: &mut egui::Ui,
        detail: &str,
        subtitle: &str,
        trailing: Option<Icon>,
        kind: RowKind,
    ) -> RowResponse {
        let editing = matches!(kind, RowKind::Edit | RowKind::Wrap { editing: true });
        let has_subtitle = !subtitle.is_empty();
        let name_color = if self.muted {
            theme::SECONDARY.color()
        } else {
            theme::TEXT.color()
        };
        let selected_font =
            egui::FontId::new(13., egui::TextStyle::Heading.resolve(ui.style()).family);
        let regular_font = egui::FontId::proportional(13.);
        let name_font = if self.selected {
            selected_font.clone()
        } else {
            regular_font.clone()
        };
        let width = ui.available_width();
        let detail_font = egui::FontId::proportional(11.);
        let detail_galley = (!detail.is_empty()).then(|| {
            ui.painter().layout_no_wrap(
                detail.into(),
                detail_font.clone(),
                theme::SECONDARY.color(),
            )
        });
        let glyph_width = match kind {
            RowKind::Action { .. } => 20.,
            _ if trailing.is_some() => 22.,
            _ => 0.,
        };
        let name_width = (width - 28. - 8. - glyph_width).max(0.);
        // Check both faces so selection and rename preserve the same space for the name.
        let name_fits = |name_width: f32| {
            [&regular_font, &selected_font].into_iter().all(|font| {
                ui.painter()
                    .layout_no_wrap(self.label.into(), font.clone(), name_color)
                    .size()
                    .x
                    <= name_width
            })
        };
        let inline_detail =
            detail_galley.filter(|detail| name_fits(name_width - detail.size().x - 10.));
        let hidden_detail = !detail.is_empty() && inline_detail.is_none();
        let wrapped = matches!(kind, RowKind::Wrap { .. }) && !name_fits(name_width);
        let height = if has_subtitle || wrapped { 44. } else { 26. };
        let (rect, response) = ui.allocate_exact_size(
            egui::vec2(width, height),
            if editing {
                egui::Sense::hover()
            } else {
                egui::Sense::click()
            },
        );
        let painter = ui.painter().with_clip_rect(ui.clip_rect().intersect(rect));
        if self.selected {
            painter.rect_filled(rect, 6, theme::TREE_SELECTION.color());
            painter.rect_stroke(
                rect,
                6,
                egui::Stroke::new(1., theme::ACCENT.color().gamma_multiply(0.24)),
                egui::StrokeKind::Inside,
            );
        } else if response.hovered() {
            painter.rect_filled(rect, 6, theme::RAISED.color());
        }

        let icon_color = if let Icon::Document(kind) = self.icon {
            theme::document(kind).color()
        } else if self.selected {
            theme::ACCENT.color()
        } else {
            self.icon_color
        };
        icons::paint(
            &painter,
            egui::pos2(
                rect.left() + 14.,
                if has_subtitle {
                    rect.top() + 13.
                } else {
                    rect.center().y
                },
            ),
            self.icon,
            icon_color,
        );
        let glyph_right = rect.right() - 8.;
        let content_right = glyph_right - glyph_width;
        if let RowKind::Action { menu } = kind {
            let center = egui::pos2(glyph_right - 5., rect.center().y);
            let points = if menu {
                [
                    egui::vec2(-3.5, -1.5),
                    egui::vec2(0., 2.),
                    egui::vec2(3.5, -1.5),
                ]
            } else {
                [
                    egui::vec2(-1.5, -3.5),
                    egui::vec2(2., 0.),
                    egui::vec2(-1.5, 3.5),
                ]
            };
            painter.add(egui::Shape::line(
                points.map(|point| center + point).to_vec(),
                egui::Stroke::new(1.4, theme::SECONDARY.color()),
            ));
        } else if let Some(icon) = trailing {
            icons::paint(
                &painter,
                egui::pos2(glyph_right - 8., rect.center().y),
                icon,
                theme::SECONDARY.color(),
            );
        }
        let name_y = if has_subtitle || wrapped {
            rect.top() + 4.
        } else {
            rect.center().y - 10.
        };
        let mut right = content_right;
        if let Some(detail) = inline_detail {
            right -= detail.size().x;
            painter.galley(
                egui::pos2(right, name_y + 10. - detail.size().y * 0.5),
                detail,
                theme::SECONDARY.color(),
            );
            right -= 10.;
        }
        let left = rect.left() + 28.;
        let name_rect = egui::Rect::from_min_max(
            egui::pos2(left, name_y),
            egui::pos2(right.max(left), name_y + if wrapped { 36. } else { 20. }),
        );
        let clipped_name = !editing
            && row_text(
                &painter,
                name_rect,
                self.label,
                name_font,
                name_color,
                if wrapped { 2 } else { 1 },
            );
        let clipped_subtitle = has_subtitle
            && row_text(
                &painter,
                egui::Rect::from_min_max(
                    egui::pos2(rect.left() + 8., name_y + 17.),
                    egui::pos2(content_right.max(left), name_y + 37.),
                ),
                subtitle,
                detail_font,
                theme::SECONDARY.color(),
                1,
            );
        response.widget_info(|| match kind {
            RowKind::Action { .. } => {
                egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), self.label)
            }
            _ => egui::WidgetInfo::selected(
                egui::WidgetType::SelectableLabel,
                ui.is_enabled(),
                self.selected,
                self.label,
            ),
        });
        let description = match (detail.is_empty(), has_subtitle) {
            (false, true) => std::borrow::Cow::Owned(format!("{detail}\n{subtitle}")),
            (_, true) => std::borrow::Cow::Borrowed(subtitle),
            (_, false) => std::borrow::Cow::Borrowed(detail),
        };
        if !description.is_empty() {
            ui.ctx().accesskit_node_builder(response.id, |node| {
                node.set_description(description.as_ref())
            });
        }
        if !editing {
            theme::focus(ui, &response);
        }
        let response = if !editing && (clipped_name || clipped_subtitle || hidden_detail) {
            response.on_hover_text(if !description.is_empty() {
                format!("{}\n{description}", self.label)
            } else {
                self.label.to_owned()
            })
        } else {
            response
        };
        RowResponse {
            response,
            name_rect,
        }
    }
}

pub(crate) fn matches(query: &str, text: &str) -> bool {
    if query.is_empty() {
        return true;
    }
    let text = text.to_lowercase();
    query.split_whitespace().all(|word| text.contains(word))
}

const FILTER: &str = "browser-filter-terms";

/// Reserve the summary before scrolling so it stays visible as results change.
pub(crate) fn results(ui: &mut egui::Ui, query: &str, render: impl FnOnce(&mut egui::Ui) -> usize) {
    if query.is_empty() {
        render(ui);
        return;
    }
    let (rect, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 22.), egui::Sense::hover());
    ui.data_mut(|d| d.insert_temp(egui::Id::new(FILTER), query.to_owned()));
    let count = render(ui);
    ui.data_mut(|d| d.remove::<String>(egui::Id::new(FILTER)));
    let mut summary = ui.new_child(egui::UiBuilder::new().max_rect(rect));
    if count == 0 {
        summary.label("No matching objects");
        summary.weak("Try a shorter name or clear the search.");
    } else {
        summary.weak(format!(
            "{count} {}",
            if count == 1 { "result" } else { "results" }
        ));
    }
}

pub(crate) fn highlighted(text: &str, query: &str, ui: &egui::Ui) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::simple(
        text.into(),
        egui::FontId::proportional(13.),
        theme::TEXT.color(),
        ui.available_width(),
    );
    highlight(&mut job, query);
    job
}

fn highlight(job: &mut egui::text::LayoutJob, query: &str) {
    let lower = job.text.to_lowercase();
    if lower.len() != job.text.len() || query.is_empty() {
        return;
    }
    let mut spans = query
        .split_whitespace()
        .flat_map(|term| lower.match_indices(term).map(|(i, t)| i..i + t.len()))
        .collect::<Vec<_>>();
    spans.sort_by_key(|r| r.start);
    let Some(base) = job.sections.first().cloned() else {
        return;
    };
    let mut start = 0;
    for range in spans {
        if range.start < start || job.text.get(range.clone()).is_none() {
            continue;
        }
        if start == 0 {
            job.sections.clear();
        }
        if range.start > start {
            job.sections.push(egui::text::LayoutSection {
                byte_range: egui::text::ByteIndex(start)..egui::text::ByteIndex(range.start),
                ..base.clone()
            });
        }
        start = range.end;
        let mut mark = base.clone();
        mark.byte_range = egui::text::ByteIndex(range.start)..egui::text::ByteIndex(range.end);
        mark.format.background = theme::ACCENT.color().gamma_multiply(0.23);
        job.sections.push(mark);
    }
    if start > 0 && start < job.text.len() {
        job.sections.push(egui::text::LayoutSection {
            byte_range: egui::text::ByteIndex(start)..egui::text::ByteIndex(job.text.len()),
            ..base
        });
    }
}

fn row_text(
    painter: &egui::Painter,
    rect: egui::Rect,
    text: &str,
    font: egui::FontId,
    color: egui::Color32,
    rows: usize,
) -> bool {
    let mut job = egui::text::LayoutJob::simple(text.into(), font, color, rect.width());
    if let Some(query) = painter
        .ctx()
        .data(|d| d.get_temp::<String>(egui::Id::new(FILTER)))
    {
        highlight(&mut job, &query);
    }
    job.wrap.max_rows = rows;
    job.wrap.overflow_character = Some('…');
    job.wrap.break_anywhere = rows == 1;
    let galley = painter.layout_job(job);
    let clipped = galley.elided;
    painter
        .with_clip_rect(painter.clip_rect().intersect(rect))
        .galley(
            egui::pos2(rect.left(), rect.center().y - galley.size().y * 0.5),
            galley,
            color,
        );
    clipped
}

/// Flat tree-name editing does not inherit form-field padding or resize the row.
pub fn edit_name(
    ui: &mut egui::Ui,
    rect: egui::Rect,
    id: egui::Id,
    name: &mut String,
    error: bool,
) -> egui::Response {
    let response = ui.put(
        rect,
        egui::TextEdit::singleline(name)
            .id(id)
            .font(egui::FontId::proportional(13.))
            .vertical_align(egui::Align::Center)
            .margin(egui::vec2(3., 0.))
            .desired_width(rect.width())
            .frame(
                egui::Frame::NONE
                    .fill(theme::INPUT.color())
                    .corner_radius(2),
            ),
    );
    ui.painter().line_segment(
        [rect.left_bottom(), rect.right_bottom()],
        egui::Stroke::new(
            1.,
            if error {
                theme::ERROR.color()
            } else {
                theme::ACCENT.color()
            },
        ),
    );
    response
}
pub fn select_name(response: &egui::Response, name: &str) {
    response.request_focus();
    if let Some(mut state) = egui::text_edit::TextEditState::load(&response.ctx, response.id) {
        state
            .cursor
            .set_char_range(Some(egui::text::CCursorRange::two(
                egui::text::CCursor::new(0),
                egui::text::CCursor::new(name.chars().count()),
            )));
        state.store(&response.ctx, response.id);
    }
}

/// A section heading can disclose a body or label an empty collection.
pub fn section_heading(
    ui: &mut egui::Ui,
    title: &str,
    count: Option<usize>,
    expanded: Option<bool>,
    width: f32,
) -> egui::Response {
    let sense = if expanded.is_some() {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 26.), sense);
    if let Some(expanded) = expanded {
        if response.hovered() {
            ui.painter().rect_filled(rect, 6, theme::RAISED.color());
        }
        paint_chevron(
            ui.painter(),
            rect.left_center() + egui::vec2(10., 0.),
            expanded,
        );
    }
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    let text = painter.layout_no_wrap(
        title.into(),
        crate::ui::typography::semibold(12.),
        theme::TEXT.color(),
    );
    let left = rect.left() + 22.;
    let count_x = left + text.size().x + 10.;
    painter.galley(
        egui::pos2(left, rect.center().y - text.size().y * 0.5),
        text,
        theme::TEXT.color(),
    );
    if let Some(count) = count {
        painter.text(
            egui::pos2(count_x, rect.center().y),
            egui::Align2::LEFT_CENTER,
            count,
            egui::FontId::proportional(11.),
            theme::SECONDARY.color(),
        );
    }
    response.widget_info(|| {
        let kind = if expanded.is_some() {
            egui::WidgetType::CollapsingHeader
        } else {
            egui::WidgetType::Label
        };
        egui::WidgetInfo::labeled(kind, ui.is_enabled(), title)
    });
    ui.ctx().accesskit_node_builder(response.id, |node| {
        if let Some(expanded) = expanded {
            node.set_expanded(expanded);
        }
        if let Some(count) = count {
            node.set_description(format!(
                "{count} {}",
                if count == 1 { "item" } else { "items" }
            ));
        }
    });
    theme::focus(ui, &response);
    response
}

pub(crate) fn paint_chevron(painter: &egui::Painter, center: egui::Pos2, expanded: bool) {
    let points = if expanded {
        [
            egui::vec2(-3.5, -1.5),
            egui::vec2(0., 2.),
            egui::vec2(3.5, -1.5),
        ]
    } else {
        [
            egui::vec2(-1.5, -3.5),
            egui::vec2(2., 0.),
            egui::vec2(-1.5, 3.5),
        ]
    };
    painter.add(egui::Shape::line(
        points.map(|offset| center + offset).to_vec(),
        egui::Stroke::new(1.4, theme::SECONDARY.color()),
    ));
}

/// Object selection and expansion remain separate targets within an indented branch.
pub fn branch_header<R>(
    ui: &mut egui::Ui,
    state: &mut egui::collapsing_header::CollapsingState,
    label: &str,
    contents: impl FnOnce(&mut egui::Ui, bool) -> R,
) -> egui::InnerResponse<R> {
    ui.horizontal(|ui| {
        let spacing = ui.spacing().item_spacing.x;
        ui.spacing_mut().item_spacing.x = 0.;
        let toggle = state.show_toggle_button(ui, |ui, openness, response| {
            paint_chevron(ui.painter(), response.rect.center(), openness >= 0.5);
        });
        ui.spacing_mut().item_spacing.x = spacing;
        toggle.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::CollapsingHeader, ui.is_enabled(), label)
        });
        ui.ctx()
            .accesskit_node_builder(toggle.id, |node| node.set_expanded(state.is_open()));
        theme::focus(ui, &toggle);
        contents(ui, state.is_open())
    })
}

pub fn group_label(ui: &mut egui::Ui, title: &str, icon: Icon, count: usize) -> egui::Response {
    ui.set_min_height(28.);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(16., 18.), egui::Sense::hover());
    icons::paint(ui.painter(), rect.center(), icon, theme::SECONDARY.color());
    let response = ui.add(
        egui::Button::new(
            egui::RichText::new(title)
                .font(crate::ui::typography::semibold(12.))
                .color(theme::SECONDARY.color()),
        )
        .frame(false),
    );
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), title)
    });
    ui.label(
        egui::RichText::new(count.to_string())
            .small()
            .color(theme::SECONDARY.color()),
    );
    theme::focus(ui, &response);
    response
}

/// A compact, named capability affordance beside its owning Joint.
pub fn feature_icon(ui: &mut egui::Ui, icon: Icon, label: &str, selected: bool) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(22., 26.), egui::Sense::click());
    if selected || response.hovered() {
        ui.painter().rect_filled(
            rect.shrink2(egui::vec2(0., 3.)),
            4,
            if selected {
                theme::SELECTED.color()
            } else {
                theme::RAISED.color()
            },
        );
    }
    icons::paint(
        ui.painter(),
        rect.center(),
        icon,
        if selected {
            theme::ACCENT.color()
        } else {
            theme::SECONDARY.color()
        },
    );
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), label)
    });
    theme::focus(ui, &response);
    response.on_hover_text(label)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tree_keeps_identity_readable_beside_metadata_at_compact_widths() {
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        ctx.enable_accesskit();
        let mut compact_name = None;
        for (width, selected, editing) in [
            (320., false, false),
            (202., false, false),
            (202., true, false),
            (202., true, true),
        ] {
            let name = "Restart review System";
            let mut rect = egui::Rect::NOTHING;
            let mut name_rect = egui::Rect::NOTHING;
            let output = ctx.run_ui(egui::RawInput::default(), |ui| {
                ui.set_width(width);
                let row = TreeRow {
                    label: name,
                    icon: Icon::System,
                    icon_color: theme::SECONDARY.color(),
                    selected,
                    muted: false,
                }
                .editable(ui, "Primary", "", editing);
                rect = row.response.rect;
                name_rect = row.name_rect;
            });
            let text = |label| {
                output.shapes.iter().find_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) if text.galley.job.text == label => Some(text),
                    _ => None,
                })
            };
            assert_eq!(rect.height(), 26.);
            assert_eq!(name_rect.height(), 20.);
            if !editing {
                let title = text(name).unwrap();
                assert!(!title.galley.elided);
                assert_eq!(title.galley.rows.len(), 1);
                if width == 320. {
                    let detail = text("Primary").unwrap();
                    assert!(rect.contains_rect(egui::Rect::from_min_size(
                        detail.pos,
                        detail.galley.size(),
                    )));
                    assert!(detail.pos.x >= title.pos.x + title.galley.size().x);
                    assert_eq!(
                        detail.pos.y + detail.galley.size().y * 0.5,
                        title.pos.y + title.galley.size().y * 0.5,
                    );
                }
            }
            if width == 202. {
                assert!(text("Primary").is_none());
                assert_eq!(name_rect, *compact_name.get_or_insert(name_rect));
            }
            assert!(
                output
                    .platform_output
                    .accesskit_update
                    .as_ref()
                    .unwrap()
                    .nodes
                    .iter()
                    .any(|(_, node)| node.label() == Some(name)
                        && node.description() == Some("Primary")),
                "The underlying name and metadata remain accessible"
            );
            output.drop_without_applying_deltas();
        }
    }

    #[test]
    fn inline_detail_checks_both_name_faces_before_reserving_space() {
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        ctx.style_mut_of(ctx.theme(), |style| {
            style
                .text_styles
                .get_mut(&egui::TextStyle::Heading)
                .unwrap()
                .family = egui::FontFamily::Monospace;
        });
        let title = "5 mm diffused blue LED";
        for selected in [false, true] {
            let mut rect = egui::Rect::NOTHING;
            let output = ctx.run_ui(egui::RawInput::default(), |ui| {
                let painter = ui.painter();
                let regular = egui::FontId::proportional(13.);
                let selected_font = egui::TextStyle::Heading.resolve(ui.style()).family;
                let measure = |text: &str, font| {
                    painter
                        .layout_no_wrap(text.to_owned(), font, theme::TEXT.color())
                        .size()
                        .x
                };
                let regular_width = measure(title, regular);
                let selected_width = measure(title, egui::FontId::new(13., selected_font));
                assert!(regular_width < selected_width);
                let name_width = (regular_width + selected_width) * 0.5;
                let detail_width = measure("Solid", egui::FontId::proportional(11.));
                ui.set_width(name_width + detail_width + 46.);
                rect = TreeRow {
                    label: title,
                    icon: Icon::Solid,
                    icon_color: theme::SECONDARY.color(),
                    selected,
                    muted: false,
                }
                .show_with_detail(ui, "Solid", None)
                .rect;
            });
            assert!(!output.shapes.iter().any(|shape| matches!(
                &shape.shape, egui::Shape::Text(text) if text.galley.job.text == "Solid"
            )));
            assert_eq!(rect.height(), 26.);
            output.drop_without_applying_deltas();
        }
    }

    #[test]
    fn explicit_relationship_subtitle_retains_its_second_line_during_rename() {
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        ctx.enable_accesskit();
        let name = "Fixed attachment";
        let subtitle = "Upper arm body ↔ Chassis bracket";
        let mut original_name_rect = None;
        for editing in [false, true] {
            let mut rect = egui::Rect::NOTHING;
            let output = ctx.run_ui(egui::RawInput::default(), |ui| {
                ui.set_width(260.);
                let row = TreeRow {
                    label: name,
                    icon: Icon::Connect,
                    icon_color: theme::SECONDARY.color(),
                    selected: true,
                    muted: false,
                }
                .editable(ui, "", subtitle, editing);
                rect = row.response.rect;
                assert_eq!(
                    row.name_rect,
                    *original_name_rect.get_or_insert(row.name_rect)
                );
            });
            assert_eq!(rect.height(), 44.);
            let line = output
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) if text.galley.job.text == subtitle => Some(text),
                    _ => None,
                })
                .unwrap();
            assert!(line.pos.y > rect.center().y);
            assert!(!line.galley.elided);
            assert!(
                output
                    .platform_output
                    .accesskit_update
                    .as_ref()
                    .unwrap()
                    .nodes
                    .iter()
                    .any(|(_, node)| node.label() == Some(name)
                        && node.description() == Some(subtitle)),
            );
            output.drop_without_applying_deltas();
        }
    }

    #[test]
    fn tree_hover_help_exposes_clipped_names_and_hidden_metadata() {
        for (name, detail, expected) in [
            ("Housing", "", false),
            (
                "Housing with a deliberately long descriptive identity",
                "",
                true,
            ),
            (
                "Housing",
                "Detailed metadata too long to display inline",
                true,
            ),
        ] {
            let ctx = egui::Context::default();
            crate::ui::install(&ctx);
            ctx.enable_accesskit();
            ctx.style_mut_of(ctx.theme(), |style| style.interaction.tooltip_delay = 0.);
            let mut pointer = None;
            let label = if detail.is_empty() {
                name.to_owned()
            } else {
                format!("{name}\n{detail}")
            };
            let mut found = false;
            for tick in 0..6 {
                let output = ctx.run_ui(
                    egui::RawInput {
                        focused: true,
                        time: Some(f64::from(tick)),
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(500., 300.),
                        )),
                        events: pointer.map(egui::Event::PointerMoved).into_iter().collect(),
                        ..Default::default()
                    },
                    |ui| {
                        ui.set_width(200.);
                        let response = TreeRow {
                            label: name,
                            icon: Icon::Solid,
                            icon_color: theme::SECONDARY.color(),
                            selected: false,
                            muted: false,
                        }
                        .show_with_detail(ui, detail, None);
                        pointer = Some(response.rect.center());
                    },
                );
                let count = output.shapes.iter().filter(|shape| matches!(&shape.shape, egui::Shape::Text(text) if text.galley.job.text == label)).count();
                found = count > usize::from(detail.is_empty());
                assert!(
                    output
                        .platform_output
                        .accesskit_update
                        .as_ref()
                        .unwrap()
                        .nodes
                        .iter()
                        .any(|(_, node)| node.label() == Some(name)
                            && (detail.is_empty() || node.description() == Some(detail))),
                    "Full identity must stay accessible"
                );
                output.drop_without_applying_deltas();
            }
            assert_eq!(found, expected, "{label}");
        }
    }
}
