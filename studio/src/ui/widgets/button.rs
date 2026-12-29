use super::*;
#[derive(Clone, Copy)]
pub enum Action {
    Toolbar,
    Ordinary,
    Primary,
    Dangerous,
}

pub(crate) fn selection_text(label: impl Into<String>) -> egui::RichText {
    egui::RichText::new(label).color(theme::TEXT.color())
}
fn action_colors(kind: Action, enabled: bool) -> (egui::Color32, egui::Color32) {
    if !enabled {
        return (theme::RAISED.color(), theme::DISABLED.color());
    }
    match kind {
        Action::Primary => (theme::ACCENT.color(), theme::CANVAS.color()),
        Action::Dangerous => (theme::DESTRUCTIVE.color(), theme::ERROR.color()),
        Action::Toolbar => (egui::Color32::TRANSPARENT, theme::TEXT.color()),
        Action::Ordinary => (theme::RAISED.color(), theme::TEXT.color()),
    }
}
/// All action variants share semantic colors and interaction states here.
fn action_style(ui: &mut egui::Ui, kind: Action, enabled: bool) -> egui::Color32 {
    let (fill, text) = action_colors(kind, enabled);
    let visuals = &mut ui.style_mut().visuals;
    visuals.widgets.inactive.weak_bg_fill = fill;
    visuals.widgets.inactive.bg_fill = fill;
    if matches!(kind, Action::Toolbar) {
        visuals.widgets.inactive.weak_bg_fill = egui::Color32::TRANSPARENT;
        visuals.widgets.inactive.bg_fill = egui::Color32::TRANSPARENT;
        visuals.widgets.inactive.bg_stroke = egui::Stroke::NONE;
        visuals.widgets.hovered.bg_stroke = egui::Stroke::NONE;
    }
    if matches!(kind, Action::Primary) && enabled {
        visuals.widgets.hovered.weak_bg_fill = fill;
        visuals.widgets.hovered.bg_fill = fill;
        visuals.widgets.hovered.bg_stroke = egui::Stroke::new(1., theme::TEXT.color());
        visuals.widgets.active.weak_bg_fill = fill;
        visuals.widgets.active.bg_fill = fill;
        visuals.widgets.active.bg_stroke = egui::Stroke::new(2., theme::CANVAS.color());
    }
    text
}
/// Catalog tile with a caller-painted preview and the standard focus contract.
pub fn status_link(
    ui: &mut egui::Ui,
    label: &str,
    color: egui::Color32,
    help: &str,
) -> egui::Response {
    let response = ui.add(
        egui::Button::new(egui::RichText::new(label).small().color(color))
            .frame(false)
            .truncate(),
    );
    let width = ui
        .painter()
        .layout_no_wrap(
            label.into(),
            egui::TextStyle::Small.resolve(ui.style()),
            color,
        )
        .size()
        .x;
    let help = if width > response.rect.width() - ui.spacing().button_padding.x * 2. {
        format!("{label}\n{help}")
    } else {
        help.into()
    };
    theme::focus(ui, &response);
    if theme::tooltips(ui.ctx()) && response.has_focus() {
        response.show_tooltip_text(&help);
    }
    response.on_hover_text(help)
}
/// Interface commands sit flush in chrome; form actions retain their raised treatment.
pub fn chrome_menu(ui: &mut egui::Ui, icon: Icon, label: &str, help: &str) -> egui::Response {
    let font = crate::ui::typography::semibold(13.);
    let text = ui
        .painter()
        .layout_no_wrap(label.into(), font, theme::TEXT.color());
    let size = egui::vec2(text.size().x + 64., 32.);
    let response = ui.add(
        egui::Button::new("")
            .min_size(size)
            .fill(egui::Color32::TRANSPARENT)
            .stroke(egui::Stroke::NONE)
            .corner_radius(3),
    );
    let expanded = egui::Popup::is_id_open(ui.ctx(), response.id.with("settings-menu"));
    if expanded || response.hovered() || response.has_focus() {
        ui.painter().rect_filled(
            response.rect,
            3.,
            if expanded {
                theme::SELECTED.color()
            } else {
                theme::HOVER.color()
            },
        );
    }
    let color = if expanded {
        theme::ACCENT.color()
    } else {
        theme::TEXT.color()
    };
    icons::paint(
        ui.painter(),
        response.rect.left_center() + egui::vec2(17., 0.),
        icon,
        color,
    );
    ui.painter().galley(
        response.rect.left_top() + egui::vec2(32., (32. - text.size().y) / 2.),
        text,
        color,
    );
    chevron(
        ui,
        response.rect.right_center() - egui::vec2(13., 0.),
        true,
        theme::SECONDARY.color(),
    );
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), label)
    });
    ui.ctx().accesskit_node_builder(response.id, |node| {
        node.set_has_popup(egui::accesskit::HasPopup::Menu);
        node.set_expanded(expanded);
    });
    theme::focus(ui, &response);
    response.on_hover_text(help)
}
/// Shared measurement for trailing actions and their flexible input siblings.
pub fn action_size(ui: &egui::Ui, label: &str) -> egui::Vec2 {
    let font = crate::ui::typography::semibold(egui::TextStyle::Button.resolve(ui.style()).size);
    let text = ui
        .painter()
        .layout_no_wrap(label.into(), font, theme::TEXT.color())
        .size();
    egui::vec2(
        text.x + 2. * theme::ACTION_PADDING.x,
        ui.spacing()
            .interact_size
            .y
            .max(theme::COMPACT_CONTROL_HEIGHT)
            .max(text.y + 2. * theme::ACTION_PADDING.y),
    )
}
/// Complete icon-and-label width for form rows with a flexible sibling field.
pub fn icon_action_size(ui: &egui::Ui, label: &str) -> egui::Vec2 {
    action_size(ui, label) + egui::vec2(24., 0.)
}

pub(crate) fn dropdown_action_size(ui: &egui::Ui, label: &str) -> egui::Vec2 {
    icon_action_size(ui, label) + egui::vec2(24., 0.)
}
pub fn action(ui: &mut egui::Ui, label: &str, kind: Action, enabled: bool) -> egui::Response {
    action_with_min_width(ui, label, kind, enabled, 0.)
}
pub fn action_with_min_width(
    ui: &mut egui::Ui,
    label: &str,
    kind: Action,
    enabled: bool,
    min_width: f32,
) -> egui::Response {
    action_with_sense(ui, label, kind, enabled, min_width, egui::Sense::click())
}

pub(crate) fn hold_action(
    ui: &mut egui::Ui,
    label: &str,
    kind: Action,
    enabled: bool,
    min_width: f32,
) -> egui::Response {
    // Capture the press past egui's click timeout without changing global input settings.
    action_with_sense(
        ui,
        label,
        kind,
        enabled,
        min_width,
        egui::Sense::click_and_drag(),
    )
}

fn action_with_sense(
    ui: &mut egui::Ui,
    label: &str,
    kind: Action,
    enabled: bool,
    min_width: f32,
    sense: egui::Sense,
) -> egui::Response {
    let font = crate::ui::typography::semibold(egui::TextStyle::Button.resolve(ui.style()).size);
    let size = action_size(ui, label);
    let desired = egui::vec2(min_width.max(size.x), size.y);
    let response = ui
        .allocate_ui_with_layout(
            desired,
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.spacing_mut().button_padding = theme::ACTION_PADDING;
                let text = action_style(ui, kind, enabled);
                ui.add_enabled(
                    enabled,
                    egui::Button::new(egui::RichText::new(label).color(text).font(font))
                        .sense(sense)
                        .stroke(egui::Stroke::NONE)
                        .wrap_mode(egui::TextWrapMode::Extend)
                        .min_size(egui::vec2(min_width.max(size.x), size.y)),
                )
            },
        )
        .inner;
    theme::focus(ui, &response);
    response
}
/// Stable icon control shared by Scene and independent test playback.
pub fn transport(
    ui: &mut egui::Ui,
    icon: Icon,
    label: &str,
    enabled: bool,
    active: bool,
    help: &str,
) -> bool {
    transport_response(ui, icon, label, enabled, active, help).clicked()
}

pub(crate) fn transport_response(
    ui: &mut egui::Ui,
    icon: Icon,
    label: &str,
    enabled: bool,
    active: bool,
    help: &str,
) -> egui::Response {
    let response = ui.add_enabled(
        enabled,
        egui::Button::new("")
            .min_size(egui::vec2(32., 32.))
            .fill(if active {
                theme::SELECTED.color()
            } else {
                egui::Color32::TRANSPARENT
            })
            .stroke(egui::Stroke::NONE)
            .corner_radius(8),
    );
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Button, enabled, active, label)
    });
    let color = if active {
        theme::ACCENT.color()
    } else if enabled {
        theme::TEXT.color()
    } else {
        theme::SECONDARY.color().gamma_multiply(0.4)
    };
    if icon == Icon::Stop {
        ui.painter().rect_stroke(
            egui::Rect::from_center_size(response.rect.center(), egui::vec2(12., 12.)),
            1.,
            egui::Stroke::new(1.6, color),
            egui::StrokeKind::Inside,
        );
    } else {
        icons::paint(ui.painter(), response.rect.center(), icon, color);
    }
    theme::focus(ui, &response);
    response.on_hover_text(help).on_disabled_hover_text(help)
}

pub(crate) const TOOLBAR_ICON_SIZE: f32 = 30.;

/// Compact desktop tool target with shared paint, naming and focus treatment.
pub fn toolbar_icon(
    ui: &mut egui::Ui,
    icon: Icon,
    label: &str,
    help: &str,
    selected: Option<bool>,
    enabled: bool,
) -> egui::Response {
    toolbar_glyph(
        ui,
        label,
        help,
        selected,
        enabled,
        egui::Vec2::splat(TOOLBAR_ICON_SIZE),
        |painter, center, color| icons::paint(painter, center, icon, color),
    )
}

pub(crate) fn toolbar_glyph(
    ui: &mut egui::Ui,
    label: &str,
    help: &str,
    selected: Option<bool>,
    enabled: bool,
    size: egui::Vec2,
    glyph: impl FnOnce(&egui::Painter, egui::Pos2, egui::Color32),
) -> egui::Response {
    let response = toolbar_glyph_button(ui, label, selected, enabled, size, glyph);
    if theme::tooltips(ui.ctx())
        && response.has_focus()
        && !response.clicked()
        && !egui::Popup::is_any_open(ui.ctx())
    {
        response.show_tooltip_text(help);
    }
    response.on_hover_text(help).on_disabled_hover_text(help)
}

pub(crate) fn toolbar_glyph_button(
    ui: &mut egui::Ui,
    label: &str,
    selected: Option<bool>,
    enabled: bool,
    size: egui::Vec2,
    glyph: impl FnOnce(&egui::Painter, egui::Pos2, egui::Color32),
) -> egui::Response {
    let response = ui
        .scope(|ui| {
            let v = &mut ui.style_mut().visuals;
            v.widgets.inactive.bg_stroke = egui::Stroke::NONE;
            v.widgets.inactive.weak_bg_fill = egui::Color32::TRANSPARENT;
            let mut button = egui::Button::new("").min_size(size);
            if let Some(selected) = selected {
                button = button.selected(selected);
            }
            ui.add_enabled(enabled, button)
        })
        .inner;
    response.widget_info(|| {
        if let Some(selected) = selected {
            egui::WidgetInfo::selected(egui::WidgetType::Button, enabled, selected, label)
        } else {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, label)
        }
    });
    glyph(
        ui.painter(),
        response.rect.center(),
        if !enabled {
            theme::DISABLED.color()
        } else if selected == Some(true) {
            theme::ACCENT.color()
        } else {
            theme::TEXT.color()
        },
    );
    theme::focus(ui, &response);
    response
}

/// Compact filter toggle with an icon, count and accessible label.
pub fn toolbar_count_width(ui: &egui::Ui, count: usize) -> f32 {
    let text = ui.painter().layout_no_wrap(
        count.to_string(),
        egui::TextStyle::Monospace.resolve(ui.style()),
        theme::TEXT.color(),
    );
    (20. + 6. + text.size().x + 16.).max(54.)
}

pub fn toolbar_count(
    ui: &mut egui::Ui,
    icon: Icon,
    label: &str,
    count: usize,
    selected: bool,
    color: egui::Color32,
) -> egui::Response {
    let glyph = ui.next_auto_id().with("filter-icon");
    let atoms = egui::Atoms::new((
        egui::Atom::custom(glyph, egui::vec2(20., 20.)),
        egui::RichText::new(count.to_string())
            .text_style(egui::TextStyle::Monospace)
            .monospace()
            .color(if selected {
                theme::TEXT.color()
            } else {
                theme::SECONDARY.color()
            }),
    ));
    let width = toolbar_count_width(ui, count);
    let button = ui
        .scope(|ui| {
            ui.spacing_mut().button_padding = egui::vec2(8., 4.);
            let visuals = &mut ui.style_mut().visuals;
            visuals.selection.bg_fill = theme::RAISED.color();
            visuals.selection.stroke = egui::Stroke::new(1., theme::TEXT.color());
            visuals.widgets.inactive.weak_bg_fill = theme::SURFACE.color();
            egui::Button::new(atoms)
                .selected(selected)
                .gap(6.)
                .min_size(egui::vec2(width, 30.))
                .atom_ui(ui)
        })
        .inner;
    if let Some(rect) = button.rect(glyph) {
        icons::paint(
            ui.painter(),
            rect.center(),
            icon,
            if selected {
                color
            } else {
                theme::SECONDARY.color()
            },
        );
    }
    let response = button.response;
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Button, ui.is_enabled(), selected, label)
    });
    theme::focus(ui, &response);
    let help = format!(
        "{label} · {count}\n{} these messages",
        if selected { "Hide" } else { "Show" }
    );
    if theme::tooltips(ui.ctx()) && response.has_focus() {
        response.show_tooltip_text(&help);
    }
    response.on_hover_text(help)
}

/// Icon menu trigger with the same target, focus and accessibility contract as toolbar tools.
pub fn toolbar_menu(
    ui: &mut egui::Ui,
    icon: Icon,
    label: &str,
    help: &str,
    enabled: bool,
    contents: impl FnOnce(&mut egui::Ui),
) -> egui::Response {
    let response = toolbar_icon(ui, icon, label, help, None, enabled);
    ui.ctx().accesskit_node_builder(response.id, |node| {
        node.set_has_popup(egui::accesskit::HasPopup::Menu)
    });
    super::submenu::popup(&response, contents);
    response
}

/// Labeled action with the same semantic states as ordinary form actions.
pub fn icon_action(
    ui: &mut egui::Ui,
    icon: Icon,
    label: &str,
    kind: Action,
    enabled: bool,
) -> egui::Response {
    icon_action_inner(ui, icon, label, kind, enabled, false)
}

/// A vertical action list uses one full-width target and left-aligned icon/text.
pub fn list_action(ui: &mut egui::Ui, icon: Icon, label: &str, enabled: bool) -> egui::Response {
    let width = ui.available_width();
    ui.scope(|ui| {
        action_style(ui, Action::Ordinary, enabled);
        let glyph = ui.next_auto_id().with("list-action-icon");
        let text = if enabled {
            theme::TEXT.color()
        } else {
            theme::DISABLED.color()
        };
        let output = ui
            .add_enabled_ui(enabled, |ui| {
                egui::Button::new(egui::Atoms::new((
                    egui::Atom::custom(glyph, egui::vec2(16., 16.)),
                    egui::RichText::new(label)
                        .font(crate::ui::typography::semibold(13.))
                        .color(text),
                )))
                .wrap_mode(egui::TextWrapMode::Extend)
                .gap(10.)
                .min_size(egui::vec2(width, 34.))
                .atom_ui(ui)
            })
            .inner;
        if let Some(rect) = output.rect(glyph) {
            icons::paint(ui.painter(), rect.center(), icon, text);
        }
        let response = output.response;
        response
            .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, label));
        theme::focus(ui, &response);
        response
    })
    .inner
}
/// A creation/menu trigger keeps its icon generic and makes expansion explicit.
pub fn dropdown_action(
    ui: &mut egui::Ui,
    icon: Icon,
    label: &str,
    kind: Action,
    enabled: bool,
) -> egui::Response {
    icon_action_inner(ui, icon, label, kind, enabled, true)
}
fn icon_action_inner(
    ui: &mut egui::Ui,
    icon: Icon,
    label: &str,
    kind: Action,
    enabled: bool,
    dropdown: bool,
) -> egui::Response {
    let glyph = ui.next_auto_id().with("action-icon");
    let text = action_colors(kind, enabled).1;
    let mut atoms = egui::Atoms::new((
        egui::Atom::custom(glyph, egui::vec2(16., 16.)),
        egui::RichText::new(label)
            .font(crate::ui::typography::semibold(
                egui::TextStyle::Button.resolve(ui.style()).size,
            ))
            .color(text),
    ));
    let full_width = ui.layout().horizontal_justify();
    let arrow = glyph.with("chevron");
    if full_width {
        atoms.push_right(egui::Atom::grow());
    }
    if dropdown {
        atoms.push_right(egui::Atom::custom(arrow, egui::vec2(16., 16.)));
    }
    // Reserve the complete labeled target before drawing atoms so horizontal wrapping
    // moves the whole button, rather than clipping its icon/text at the row edge.
    let target = if dropdown {
        dropdown_action_size(ui, label)
    } else {
        icon_action_size(ui, label)
    };
    let width = if full_width {
        ui.available_width()
    } else {
        target.x.min(ui.available_width().max(64.))
    };
    let height = ui.spacing().interact_size.y.max(theme::CONTROL_HEIGHT);
    let output = ui
        .allocate_ui_with_layout(
            egui::vec2(width, height),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                action_style(ui, kind, enabled);
                ui.add_enabled_ui(enabled, |ui| {
                    egui::Button::new(atoms)
                        .wrap_mode(egui::TextWrapMode::Truncate)
                        .gap(8.)
                        .min_size(egui::vec2(width, height))
                        .atom_ui(ui)
                })
                .inner
            },
        )
        .inner;
    if let Some(rect) = output.rect(glyph) {
        icons::paint(
            ui.painter(),
            rect.center(),
            icon,
            if enabled {
                text
            } else {
                theme::DISABLED.color()
            },
        );
    }
    if let Some(rect) = output.rect(arrow) {
        chevron(ui, rect.center(), true, text);
    }
    let response = output.response;
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, label));
    if dropdown {
        ui.ctx().accesskit_node_builder(response.id, |node| {
            node.set_has_popup(egui::accesskit::HasPopup::Menu)
        });
    }
    theme::focus(ui, &response);
    response
}

/// Shared object-row selection and optional user-tag decoration.
pub struct ItemState<'a> {
    pub available: bool,
    pub selected: bool,
    pub tags: &'a [super::tag::Tag<'a>],
    pub detail: Option<&'a str>,
    pub height: f32,
    pub trailing_width: f32,
}
/// Selected library entry retains the shared row's activation, focus and accessible label.
pub fn selected_item(
    ui: &mut egui::Ui,
    icon: Icon,
    title: &str,
    subtitle: &str,
    kind: &str,
    state: ItemState<'_>,
) -> egui::Response {
    let selected = state.selected;
    let response = item_inner(ui, icon, title, subtitle, kind, state, false);
    if selected {
        ui.painter().rect_stroke(
            response.rect,
            theme::CARD_RADIUS,
            egui::Stroke::new(1.5, theme::ACCENT.color()),
            egui::StrokeKind::Inside,
        );
        ui.painter().line_segment(
            [
                response.rect.left_top() + egui::vec2(2., 12.),
                response.rect.left_bottom() + egui::vec2(2., -12.),
            ],
            egui::Stroke::new(3., theme::ACCENT.color()),
        );
    }
    ui.ctx()
        .accesskit_node_builder(response.id, |node| node.set_selected(selected));
    response
}
/// Compact menu entry shares object-row typography and activation, with a trailing disclosure.
pub fn menu_item(ui: &mut egui::Ui, icon: Icon, title: &str, subtitle: &str) -> egui::Response {
    let response = item_inner(
        ui,
        icon,
        title,
        subtitle,
        "",
        ItemState {
            available: true,
            selected: false,
            tags: &[],
            detail: None,
            height: 64.,
            trailing_width: 0.,
        },
        true,
    );
    super::submenu::register_item(ui, &response, egui::accesskit::Role::MenuItem);
    response
}
fn item_inner(
    ui: &mut egui::Ui,
    icon: Icon,
    title: &str,
    subtitle: &str,
    kind: &str,
    state: ItemState<'_>,
    menu: bool,
) -> egui::Response {
    let available = state.available;
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), state.height),
        egui::Sense::hover(),
    );
    let mut hit_rect = rect;
    hit_rect.max.x -= state.trailing_width;
    let mut response = ui.interact(
        hit_rect,
        ui.next_auto_id().with("item-button"),
        egui::Sense::click(),
    );
    response.rect = rect;
    let active = response.hovered() || response.has_focus();
    ui.painter().rect(
        rect,
        theme::CARD_RADIUS,
        if active {
            theme::RAISED.color()
        } else if menu {
            egui::Color32::TRANSPARENT
        } else {
            theme::SURFACE.color()
        },
        egui::Stroke::new(
            if menu { 0. } else { 1. },
            if active {
                theme::BORDER.color()
            } else {
                theme::DIVIDER.color()
            },
        ),
        egui::StrokeKind::Inside,
    );
    let icon_center = egui::pos2(rect.left() + 30., rect.center().y);
    ui.painter().rect_filled(
        egui::Rect::from_center_size(icon_center, egui::vec2(36., 36.)),
        9.,
        theme::INPUT.color(),
    );
    icons::paint(
        ui.painter(),
        icon_center,
        icon,
        if available {
            theme::ACCENT.color()
        } else {
            theme::SECONDARY.color()
        },
    );
    let narrow = rect.width() < 420.;
    let trailing = if menu {
        36.
    } else if narrow || kind.is_empty() || state.detail.is_some() {
        20.
    } else {
        108.
    };
    let top_padding = if subtitle.is_empty() && state.detail.is_none() {
        (state.height - 18.) / 2.
    } else {
        (state.height - 64.) / 2. + if state.detail.is_some() { 5. } else { 9. }
    };
    let mut content = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(egui::Rect::from_min_max(
                rect.min + egui::vec2(60., top_padding),
                rect.max - egui::vec2(trailing + state.trailing_width, 10.),
            ))
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    content.spacing_mut().item_spacing.y = if state.detail.is_some() { 2. } else { 5. };
    let content_width = content.available_width();
    let title_font = crate::ui::typography::semibold(crate::ui::typography::ITEM_TITLE);
    let natural_title = content
        .painter()
        .layout_no_wrap(title.into(), title_font.clone(), theme::TEXT.color())
        .size()
        .x;
    let title_width = if state.tags.is_empty() {
        content_width
    } else {
        natural_title.min(content_width * 0.5)
    };
    let title_top = content.cursor().min.y;
    let title_left = content.cursor().min.x;
    content.allocate_ui_with_layout(
        egui::vec2(title_width, 18.),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.add(
                egui::Label::new(egui::RichText::new(title).font(title_font))
                    .selectable(false)
                    .truncate(),
            );
        },
    );
    if !state.tags.is_empty() {
        let separator_x = title_left + title_width + 8.;
        ui.painter().text(
            egui::pos2(separator_x, title_top + 9.),
            egui::Align2::LEFT_CENTER,
            "|",
            egui::FontId::proportional(12.),
            theme::SECONDARY.color(),
        );
        let tag_left = separator_x + 12.;
        let tag_width = (title_left + content_width - tag_left).max(0.);
        let mut tags = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(egui::Rect::from_min_size(
                    egui::pos2(tag_left, title_top - 1.),
                    egui::vec2(tag_width, 20.),
                ))
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        super::tag::summary(&mut tags, state.tags, tag_width);
    }
    if !subtitle.is_empty() {
        content.add(
            egui::Label::new(
                egui::RichText::new(subtitle)
                    .small()
                    .color(theme::SECONDARY.color()),
            )
            .selectable(false)
            .truncate(),
        );
    }
    if let Some(detail) = state.detail {
        content.add(
            egui::Label::new(egui::RichText::new(detail).small().weak())
                .selectable(false)
                .truncate(),
        );
    }
    if menu {
        chevron(
            ui,
            egui::pos2(rect.right() - 20., rect.center().y),
            false,
            theme::SECONDARY.color(),
        );
    }
    if !narrow && !kind.is_empty() && state.detail.is_none() {
        let mut trailing = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(egui::Rect::from_min_size(
                    egui::pos2(rect.right() - 100., rect.center().y - 13.),
                    egui::vec2(84., 26.),
                ))
                .layout(egui::Layout::right_to_left(egui::Align::Center)),
        );
        super::badge::show(&mut trailing, kind);
    }
    response.widget_info(|| {
        let mut label = title.to_owned();
        if !kind.is_empty() {
            label.push_str(&format!(" · {kind}"));
        }
        if !available {
            label.push_str(" · missing");
        }
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), label)
    });
    theme::focus(ui, &response);
    response
}

fn chevron(ui: &egui::Ui, center: egui::Pos2, down: bool, color: egui::Color32) {
    let points = if down {
        vec![
            center + egui::vec2(-4., -2.),
            center + egui::vec2(0., 2.),
            center + egui::vec2(4., -2.),
        ]
    } else {
        vec![
            center + egui::vec2(-2., -4.),
            center + egui::vec2(2., 0.),
            center + egui::vec2(-2., 4.),
        ]
    };
    ui.painter()
        .add(egui::Shape::line(points, egui::Stroke::new(1.6, color)));
}

/// Preferred external tools share a subtle hover fade and pressed displacement.
pub fn animated_icon_action(
    ui: &mut egui::Ui,
    icon: Icon,
    label: &str,
    enabled: bool,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(
        icon_action_size(ui, label),
        if enabled {
            egui::Sense::click()
        } else {
            egui::Sense::hover()
        },
    );
    let enabled = enabled && ui.is_enabled();
    let hover = ui.ctx().animate_bool_with_time(
        response.id.with("hover"),
        enabled && response.hovered(),
        theme::motion_time(ui.ctx(), 0.12),
    );
    let press = ui.ctx().animate_bool_with_time(
        response.id.with("press"),
        enabled && response.is_pointer_button_down_on(),
        theme::motion_time(ui.ctx(), 0.07),
    );
    let fill = egui::Color32::from(
        egui::Rgba::from(theme::RAISED.color()) * (1. - hover)
            + egui::Rgba::from(theme::HOVER.color()) * hover,
    );
    ui.painter().rect(
        rect,
        theme::FIELD_RADIUS,
        fill,
        egui::Stroke::new(
            1.,
            if hover > 0.01 {
                theme::BORDER.color()
            } else {
                egui::Color32::TRANSPARENT
            },
        ),
        egui::StrokeKind::Inside,
    );
    let color = if enabled {
        theme::TEXT.color()
    } else {
        theme::DISABLED.color()
    };
    let offset = egui::vec2(0., press);
    icons::paint(
        ui.painter(),
        rect.left_center() + egui::vec2(18., 0.) + offset,
        icon,
        color,
    );
    ui.painter().text(
        rect.left_center() + egui::vec2(34., 0.) + offset,
        egui::Align2::LEFT_CENTER,
        label,
        crate::ui::typography::semibold(egui::TextStyle::Button.resolve(ui.style()).size),
        color,
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, label));
    theme::focus(ui, &response);
    if enabled {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}

#[cfg(test)]
mod qualification {
    use super::*;
    #[test]
    fn recent_titles_stay_left_aligned_and_inline_tags_expand_with_available_space() {
        fn texts(shape: &egui::Shape, out: &mut Vec<(String, egui::Pos2)>) {
            match shape {
                egui::Shape::Text(t) => out.push((
                    t.galley.job.text.clone(),
                    t.pos + t.galley.rect.min.to_vec2(),
                )),
                egui::Shape::Vec(v) => v.iter().for_each(|s| texts(s, out)),
                _ => (),
            }
        }
        for width in [400., 680., 1100.] {
            let ctx = egui::Context::default();
            crate::ui::install(&ctx);
            ctx.enable_accesskit();
            let names = [
                "Robotics",
                "Learning",
                "Prototype",
                "Research",
                "Hardware",
                "Review",
            ];
            let tags: Vec<_> = names
                .iter()
                .enumerate()
                .map(|(i, name)| super::super::tag::Tag {
                    name,
                    color: i as u8,
                })
                .collect();
            let mut row = egui::Rect::NOTHING;
            let mut painted = Vec::new();
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(width, 200.),
                    )),
                    ..Default::default()
                },
                |ui| {
                    row = selected_item(
                        ui,
                        Icon::Box,
                        "Review arm",
                        "~/Robots/arm",
                        "Component",
                        ItemState {
                            available: true,
                            selected: false,
                            tags: &tags,
                            detail: None,
                            height: 64.,
                            trailing_width: 0.,
                        },
                    )
                    .rect;
                    selected_item(
                        ui,
                        Icon::Scene,
                        "Untagged scene",
                        "~/Robots/scene",
                        "Scene",
                        ItemState {
                            available: true,
                            selected: false,
                            tags: &[],
                            detail: None,
                            height: 64.,
                            trailing_width: 0.,
                        },
                    );
                },
            );
            output.textures_delta.clear();
            for shape in &output.shapes {
                texts(&shape.shape, &mut painted);
            }
            let title = painted.iter().find(|(t, _)| t == "Review arm").unwrap().1;
            let path = painted.iter().find(|(t, _)| t == "~/Robots/arm").unwrap().1;
            assert!(
                (title.x - path.x).abs() < 0.5,
                "{width}: {title:?} {path:?}"
            );
            assert!((title.x - row.left() - 60.).abs() < 0.5);
            let untagged = painted
                .iter()
                .find(|(t, _)| t == "Untagged scene")
                .unwrap()
                .1;
            assert!(
                (untagged.x - title.x).abs() < 0.5,
                "untagged title must share the leading edge"
            );
            assert!(painted.iter().any(|(t, p)| t == "|" && p.x > title.x));
            if width >= 680. {
                for tag in &names[..3] {
                    assert!(painted.iter().any(|(t, _)| t == tag), "{width}: {tag}");
                }
            }
            if width == 1100. {
                for tag in &names {
                    assert!(painted.iter().any(|(t, _)| t == tag));
                }
            } else if width == 400. {
                let nodes = &output
                    .platform_output
                    .accesskit_update
                    .as_ref()
                    .unwrap()
                    .nodes;
                assert!(nodes.iter().any(|(_, n)| {
                    n.label()
                        .or(n.value())
                        .is_some_and(|l| l.contains("more tags:") && l.contains("Review"))
                }));
            }
            output.drop_without_applying_deltas();
        }
    }
    #[test]
    fn wrapped_action_buttons_fit_the_visible_row_at_narrow_widths() {
        for width in [200., 260., 340., 424., 600.] {
            let ctx = egui::Context::default();
            crate::ui::typography::install(&ctx);
            let mut rectangles = vec![];
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(width, 400.),
                    )),
                    ..Default::default()
                },
                |root| {
                    crate::ui::theme::install(root.ctx());
                    egui::CentralPanel::default().show(root, |ui| {
                        let available = ui.max_rect();
                        ui.horizontal_wrapped(|ui| {
                            ui.label("Choose case");
                            super::choice_card::toggle(ui, &mut false, "Allow dependency updates");
                            for label in
                                ["Save & Run test", "New independent case…", "Inspect result"]
                            {
                                let rect = action(ui, label, Action::Primary, true).rect;
                                rectangles.push((rect, available));
                            }
                        });
                    });
                },
            );
            output.textures_delta.clear();
            for (button, available) in rectangles {
                assert!(
                    button.left() >= available.left() - 0.1
                        && button.right() <= available.right() + 0.1,
                    "{width}: {button:?} outside {available:?}"
                );
            }
        }
    }
}
