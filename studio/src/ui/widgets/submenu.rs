//! Shared transient settings menus: persistent choices, explicit commands and one visual recipe.
use super::*;
use egui::containers::menu::{MenuConfig, SubMenu};

const WIDTH: f32 = 280.;
const ROW_HEIGHT: f32 = 34.;

fn style(style: &mut egui::Style) {
    egui::containers::menu::menu_style(style);
    style.spacing.item_spacing = egui::vec2(6., 2.);
    style.spacing.menu_margin = egui::Margin::same(8);
    style.visuals.window_fill = theme::SURFACE.color();
    style.visuals.menu_corner_radius = egui::CornerRadius::same(10);
    style.visuals.window_stroke = egui::Stroke::new(1., theme::DIVIDER.color());
    style.visuals.popup_shadow = egui::epaint::Shadow {
        offset: [0, 6],
        blur: 24,
        spread: 0,
        color: egui::Color32::from_black_alpha(110),
    };
}
fn config() -> MenuConfig {
    MenuConfig::new()
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .style(style)
}
fn prepare(ui: &mut egui::Ui) {
    ui.set_width(WIDTH.min(ui.ctx().viewport_rect().width() - 40.));
}

/// Settings stay open through pointer/keyboard changes. Commands opt into closing explicitly.
pub fn popup(response: &egui::Response, contents: impl FnOnce(&mut egui::Ui)) {
    popup_owned(
        response,
        None,
        None,
        egui::RectAlign::BOTTOM_START,
        contents,
    );
}

/// Keep bottom-panel choices clear of the status bar and the window edge.
pub(crate) fn popup_above(response: &egui::Response, contents: impl FnOnce(&mut egui::Ui)) {
    popup_owned(response, None, None, egui::RectAlign::TOP_START, contents);
}

pub(crate) fn popup_invoked(
    response: &egui::Response,
    invoker: Option<egui::Id>,
    align: egui::RectAlign,
    contents: impl FnOnce(&mut egui::Ui),
) {
    popup_owned(response, None, invoker, align, contents);
}
/// Long-lived surfaces can retain menu state across changes to their child UI identities.
pub fn popup_open(
    response: &egui::Response,
    open: &mut bool,
    contents: impl FnOnce(&mut egui::Ui),
) {
    if response.clicked() {
        *open = !*open;
    }
    let id = popup_id(response);
    if *open && !egui::Popup::is_id_open(&response.ctx, id) {
        egui::Popup::open_id(&response.ctx, id);
    }
    popup_owned(
        response,
        Some(open),
        None,
        egui::RectAlign::BOTTOM_START,
        contents,
    );
    if !*open {
        egui::Popup::close_id(&response.ctx, id);
    }
}

pub(crate) fn popup_id(response: &egui::Response) -> egui::Id {
    response.id.with("settings-menu")
}

fn popup_owned(
    response: &egui::Response,
    mut open: Option<&mut bool>,
    invoker: Option<egui::Id>,
    align: egui::RectAlign,
    contents: impl FnOnce(&mut egui::Ui),
) {
    let id = popup_id(response);
    let focus_key = id.with("pending-menu-focus");
    let invoker_key = id.with("menu-invoker");
    if let Some(invoker) = invoker {
        // An explicit launch takes focus from the form that opened the menu.
        response
            .ctx
            .memory_mut(|memory| memory.request_focus(invoker));
        response.ctx.data_mut(|data| {
            data.insert_temp(invoker_key, Some(invoker));
            data.insert_temp(focus_key, false);
        });
    } else if response.clicked() {
        response
            .ctx
            .data_mut(|data| data.remove_temp::<Option<egui::Id>>(invoker_key));
    }
    let direction = response
        .has_focus()
        .then(|| {
            response.ctx.input_mut(|i| {
                if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown) {
                    Some(false)
                } else if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp) {
                    Some(true)
                } else {
                    None
                }
            })
        })
        .flatten();
    if let Some(last) = direction {
        if let Some(open) = open.as_deref_mut() {
            *open = true;
        }
        egui::Popup::open_id(&response.ctx, id);
        response.ctx.data_mut(|d| d.insert_temp(focus_key, last));
    } else if response.clicked() {
        response.ctx.data_mut(|d| d.insert_temp(focus_key, false));
    }
    let label = response
        .ctx
        .accesskit_node_builder(response.id, |node| {
            node.label().unwrap_or("Options").to_owned()
        })
        .unwrap_or_else(|| "Options".into());
    let popup = egui::Popup::menu(response)
        .align(align)
        .id(id)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .style(style)
        .info(
            egui::UiStackInfo::new(egui::UiKind::Menu)
                .with_tag_value(MenuConfig::MENU_CONFIG_TAG, config()),
        );
    let popup = if let Some(open) = open {
        popup.open_bool(open)
    } else if invoker.is_some() {
        popup.open_memory(egui::SetOpenCommand::Bool(true))
    } else {
        popup
    };
    let shown = popup.show(|ui| {
        prepare(ui);
        begin_focus_items(ui);
        contents(ui);
        focus_items(ui, focus_key);
    });
    let expanded = shown
        .as_ref()
        .is_some_and(|shown| !shown.response.should_close());
    response.ctx.accesskit_node_builder(response.id, |node| {
        node.set_has_popup(egui::accesskit::HasPopup::Menu);
        node.set_expanded(expanded);
        if expanded {
            node.set_controls(vec![id.accesskit_id()]);
        } else {
            node.clear_controls();
        }
    });
    if let Some(shown) = shown {
        crate::ui::annotations::protect(&response.ctx, shown.response.rect);
        response.ctx.accesskit_node_builder(id, |node| {
            node.set_role(egui::accesskit::Role::Menu);
            node.set_label(format!("{label} menu"));
        });
        if shown.response.should_close() {
            let return_to = response
                .ctx
                .data_mut(|data| data.remove_temp::<Option<egui::Id>>(invoker_key))
                .flatten();
            if response
                .ctx
                .input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
            {
                response
                    .ctx
                    .memory_mut(|memory| memory.request_focus(return_to.unwrap_or(response.id)));
            }
        }
    }
}

fn focus_items_key(ui: &egui::Ui) -> egui::Id {
    egui::Id::new(("menu-focus-items", ui.layer_id()))
}

pub(super) fn begin_focus_items(ui: &egui::Ui) {
    ui.ctx()
        .data_mut(|data| data.insert_temp(focus_items_key(ui), Vec::<egui::Id>::new()));
}

pub(super) fn focus_items(ui: &egui::Ui, pending_focus: egui::Id) {
    if ui.is_sizing_pass() || ui.ctx().text_edit_focused() {
        return;
    }
    let items_key = focus_items_key(ui);
    let items = ui
        .ctx()
        .data(|data| data.get_temp::<Vec<egui::Id>>(items_key))
        .unwrap_or_default();
    if items.is_empty() {
        return;
    }
    let pending = ui
        .ctx()
        .data_mut(|data| data.remove_temp::<bool>(pending_focus));
    let focused = ui.memory(|memory| memory.focused());
    let filter = egui::EventFilter {
        vertical_arrows: true,
        tab: true,
        ..Default::default()
    };
    let current = items.iter().position(|id| Some(*id) == focused);
    if let Some(current) = current {
        ui.memory_mut(|memory| memory.set_focus_lock_filter(items[current], filter));
    }
    let next = if let Some(last) = pending {
        Some(if last { items.len() - 1 } else { 0 })
    } else if let Some(current) = current {
        ui.input_mut(|input| {
            if input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown)
                || input.consume_key(egui::Modifiers::NONE, egui::Key::Tab)
            {
                Some((current + 1) % items.len())
            } else if input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp)
                || input.consume_key(egui::Modifiers::SHIFT, egui::Key::Tab)
            {
                Some((current + items.len() - 1) % items.len())
            } else if input.consume_key(egui::Modifiers::NONE, egui::Key::Home) {
                Some(0)
            } else if input.consume_key(egui::Modifiers::NONE, egui::Key::End) {
                Some(items.len() - 1)
            } else {
                None
            }
        })
    } else {
        None
    };
    if let Some(next) = next {
        let id = items[next];
        ui.ctx()
            .data_mut(|data| data.insert_temp(items_key.with("reveal"), id));
        ui.ctx().request_repaint();
        ui.memory_mut(|memory| {
            // egui only locks keys after a full frame of focus. A second arrow
            // can otherwise also move focus to a widget underneath this popup.
            memory.move_focus(egui::FocusDirection::None);
            memory.request_focus(id);
            memory.set_focus_lock_filter(id, filter);
        });
    }
}

pub fn register_item(ui: &egui::Ui, response: &egui::Response, role: egui::accesskit::Role) {
    ui.ctx()
        .accesskit_node_builder(response.id, |node| node.set_role(role));
    track_focus_item(ui, response);
}

pub(super) fn track_focus_item(ui: &egui::Ui, response: &egui::Response) {
    if response.enabled() {
        let key = focus_items_key(ui);
        let reveal = ui.ctx().data_mut(|data| {
            if data.get_temp::<egui::Id>(key.with("reveal")) != Some(response.id) {
                return false;
            }
            data.remove::<egui::Id>(key.with("reveal"));
            true
        });
        if reveal && !ui.clip_rect().contains_rect(response.rect) {
            response.scroll_to_me(None);
        }
        ui.ctx().data_mut(|d| {
            d.get_temp_mut_or_default::<Vec<egui::Id>>(key)
                .push(response.id);
        });
    }
}

/// Style an existing context menu without changing its owner or action dispatch.
pub fn content(ui: &mut egui::Ui, contents: impl FnOnce(&mut egui::Ui)) {
    style(ui.style_mut());
    prepare(ui);
    contents(ui);
}

pub fn section(ui: &mut egui::Ui, title: &str) {
    ui.add_space(4.);
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 24.), egui::Sense::hover());
    response
        .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, ui.is_enabled(), title));
    ui.painter().text(
        rect.left_center() + egui::vec2(10., 0.),
        egui::Align2::LEFT_CENTER,
        title,
        crate::ui::typography::semibold(12.),
        theme::SECONDARY.color(),
    );
}
pub fn separator(ui: &mut egui::Ui) {
    ui.add_space(5.);
    ui.separator();
    ui.add_space(5.);
}

#[derive(Clone, Copy)]
enum Mark<'a> {
    Toggle(bool),
    Choice(bool),
    Branch(&'a str),
    Shortcut(&'a str),
}
fn row(
    ui: &mut egui::Ui,
    icon: Icon,
    label: &str,
    mark: Mark<'_>,
    enabled: bool,
) -> egui::Response {
    row_with_glyph(ui, label, mark, enabled, |painter, center, color| {
        icons::paint(painter, center, icon, color);
    })
}

fn row_with_glyph(
    ui: &mut egui::Ui,
    label: &str,
    mark: Mark<'_>,
    enabled: bool,
    glyph: impl FnOnce(&egui::Painter, egui::Pos2, egui::Color32),
) -> egui::Response {
    let response = ui.add_enabled(
        enabled,
        egui::Button::new("")
            .min_size(egui::vec2(ui.available_width(), ROW_HEIGHT))
            .frame(false),
    );
    if response.clicked_by(egui::PointerButton::Primary) {
        response.request_focus();
    }
    let rect = response.rect;
    let enabled = ui.is_enabled() && enabled;
    let color = if enabled {
        theme::TEXT.color()
    } else {
        theme::SECONDARY.color().gamma_multiply(0.65)
    };
    if response.hovered() || response.has_focus() {
        ui.painter().rect_filled(rect, 6., theme::HOVER.color());
    }
    glyph(
        ui.painter(),
        rect.left_center() + egui::vec2(16., 0.),
        if enabled {
            theme::SECONDARY.color()
        } else {
            color
        },
    );
    let mut right = rect.right() - 10.;
    match mark {
        Mark::Toggle(value) => {
            let track = egui::Rect::from_center_size(
                egui::pos2(right - 14., rect.center().y),
                egui::vec2(28., 16.),
            );
            let mut painter = ui.painter().clone();
            if !enabled {
                painter.multiply_opacity(0.5);
            }
            super::choice_card::paint_check(
                &painter,
                egui::Rect::from_center_size(
                    track.right_center() - egui::vec2(10., 0.),
                    egui::Vec2::splat(18.),
                ),
                value,
            );
            right -= 38.;
        }
        Mark::Choice(selected) => {
            if selected {
                icons::paint(
                    ui.painter(),
                    egui::pos2(right - 8., rect.center().y),
                    Icon::Check,
                    theme::ACCENT.color(),
                );
            }
            right -= 26.;
        }
        Mark::Branch(value) => {
            let p = egui::pos2(right - 4., rect.center().y);
            ui.painter().line(
                vec![
                    p + egui::vec2(-2., -4.),
                    p + egui::vec2(2., 0.),
                    p + egui::vec2(-2., 4.),
                ],
                egui::Stroke::new(1.5, theme::SECONDARY.color()),
            );
            right -= 18.;
            if !value.is_empty() {
                let text = ui.painter().layout_no_wrap(
                    value.into(),
                    egui::FontId::proportional(12.),
                    theme::SECONDARY.color(),
                );
                ui.painter().galley(
                    egui::pos2(right - text.size().x, rect.center().y - text.size().y / 2.),
                    text.clone(),
                    theme::SECONDARY.color(),
                );
                right -= text.size().x + 10.;
            }
        }
        Mark::Shortcut(shortcut) => {
            if !shortcut.is_empty() {
                let text = ui.painter().layout_no_wrap(
                    shortcut.into(),
                    egui::FontId::proportional(12.),
                    theme::SECONDARY.color(),
                );
                ui.painter().galley(
                    egui::pos2(right - text.size().x, rect.center().y - text.size().y / 2.),
                    text.clone(),
                    color,
                );
                right -= text.size().x + 10.;
            }
        }
    }
    let label_rect = egui::Rect::from_min_max(
        rect.min + egui::vec2(36., 0.),
        egui::pos2(right, rect.bottom()),
    );
    let mut text = egui::text::LayoutJob::simple(
        label.into(),
        egui::FontId::proportional(13.),
        color,
        label_rect.width().max(0.),
    );
    text.wrap.max_rows = 1;
    text.wrap.break_anywhere = true;
    let galley = ui.painter().layout_job(text);
    let clipped = galley.elided;
    ui.painter()
        .with_clip_rect(ui.clip_rect().intersect(label_rect))
        .galley(
            label_rect.left_center() - egui::vec2(0., galley.size().y / 2.),
            galley,
            color,
        );
    response.widget_info(|| match mark {
        Mark::Toggle(value) => {
            egui::WidgetInfo::selected(egui::WidgetType::Checkbox, enabled, value, label)
        }
        Mark::Choice(value) => {
            egui::WidgetInfo::selected(egui::WidgetType::RadioButton, enabled, value, label)
        }
        _ => egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, label),
    });
    register_item(
        ui,
        &response,
        match mark {
            Mark::Toggle(_) => egui::accesskit::Role::MenuItemCheckBox,
            Mark::Choice(_) => egui::accesskit::Role::MenuItemRadio,
            _ => egui::accesskit::Role::MenuItem,
        },
    );
    theme::focus(ui, &response);
    if clipped {
        response.on_hover_text(label).on_disabled_hover_text(label)
    } else {
        response
    }
}
fn help(response: egui::Response, help: &str) -> egui::Response {
    response
        .ctx
        .accesskit_node_builder(response.id, |node| node.set_description(help));
    response.on_hover_text(help).on_disabled_hover_text(help)
}

pub fn toggle(
    ui: &mut egui::Ui,
    icon: Icon,
    label: &str,
    value: &mut bool,
    description: &str,
) -> egui::Response {
    let mut response = row(ui, icon, label, Mark::Toggle(*value), true);
    if response.clicked() {
        *value = !*value;
        response.mark_changed();
    }
    help(response, description)
}
pub fn choice(
    ui: &mut egui::Ui,
    icon: Icon,
    label: &str,
    selected: bool,
    description: &str,
) -> bool {
    help(
        row(ui, icon, label, Mark::Choice(selected), true),
        description,
    )
    .clicked()
}

pub(crate) fn action(
    ui: &mut egui::Ui,
    icon: Icon,
    label: &str,
    shortcut: &str,
    description: &str,
) -> bool {
    help(
        row(ui, icon, label, Mark::Shortcut(shortcut), true),
        description,
    )
    .clicked()
}

pub fn command(
    ui: &mut egui::Ui,
    icon: Icon,
    label: &str,
    shortcut: &str,
    enabled: bool,
    description: &str,
) -> bool {
    command_with_glyph(
        ui,
        label,
        shortcut,
        enabled,
        description,
        |painter, center, color| {
            icons::paint(painter, center, icon, color);
        },
    )
}

pub(crate) fn command_with_glyph(
    ui: &mut egui::Ui,
    label: &str,
    shortcut: &str,
    enabled: bool,
    description: &str,
    glyph: impl FnOnce(&egui::Painter, egui::Pos2, egui::Color32),
) -> bool {
    let clicked = help(
        row_with_glyph(ui, label, Mark::Shortcut(shortcut), enabled, glyph),
        description,
    )
    .clicked();
    if clicked {
        ui.close();
    }
    clicked
}
pub fn branch(
    ui: &mut egui::Ui,
    icon: Icon,
    label: &str,
    value: &str,
    description: &str,
    contents: impl FnOnce(&mut egui::Ui),
) {
    branch_with_glyph(
        ui,
        label,
        value,
        description,
        |painter, center, color| icons::paint(painter, center, icon, color),
        contents,
    );
}

pub(crate) fn branch_with_glyph(
    ui: &mut egui::Ui,
    label: &str,
    value: &str,
    description: &str,
    glyph: impl FnOnce(&egui::Painter, egui::Pos2, egui::Color32),
    contents: impl FnOnce(&mut egui::Ui),
) {
    let response = help(
        row_with_glyph(ui, label, Mark::Branch(value), true, glyph),
        description,
    );
    ui.ctx().accesskit_node_builder(response.id, |node| {
        node.set_has_popup(egui::accesskit::HasPopup::Menu)
    });
    ui.scope(|ui| {
        style(ui.style_mut());
        SubMenu::new().config(config()).show(ui, &response, |ui| {
            prepare(ui);
            contents(ui);
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_menu_labels_elide_visually_and_keep_the_complete_accessible_name() {
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        ctx.enable_accesskit();
        let name = "Component · Collector chassis with camera mounting datum";
        let output = ctx.run_ui(egui::RawInput::default(), |ui| {
            ui.allocate_ui(egui::vec2(200., ROW_HEIGHT), |ui| {
                ui.set_width(200.);
                choice(
                    ui,
                    Icon::definition(crate::source::Kind::Component),
                    name,
                    true,
                    "Currently open.",
                );
            });
        });
        assert!(output.shapes.iter().any(|shape| matches!(
            &shape.shape, egui::Shape::Text(text) if text.galley.elided
        )));
        assert!(
            output
                .platform_output
                .accesskit_update
                .as_ref()
                .unwrap()
                .nodes
                .iter()
                .any(|(_, node)| node.label() == Some(name))
        );
        output.drop_without_applying_deltas();
    }

    #[test]
    fn menus_expose_semantics_and_support_arrow_entry_navigation_and_escape_return() {
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        ctx.enable_accesskit();
        let mut trigger = egui::Id::NULL;
        let mut items = Vec::new();
        let mut draw = |events| {
            let out = ctx.run_ui(
                egui::RawInput {
                    focused: true,
                    events,
                    ..Default::default()
                },
                |ui| {
                    let response =
                        button::chrome_menu(ui, Icon::Grid, "View", "Viewport visibility");
                    trigger = response.id;
                    popup(&response, |ui| {
                        items.clear();
                        for label in ["First", "Second"] {
                            let r = row(ui, Icon::Grid, label, Mark::Toggle(false), true);
                            items.push(r.id);
                        }
                    });
                },
            );
            let nodes = out
                .platform_output
                .accesskit_update
                .as_ref()
                .unwrap()
                .nodes
                .clone();
            out.drop_without_applying_deltas();
            (trigger, items.clone(), nodes)
        };
        let key = |key| {
            vec![egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }]
        };
        let (trigger, _, _) = draw(vec![]);
        ctx.memory_mut(|m| m.request_focus(trigger));
        draw(key(egui::Key::ArrowDown));
        let (_, items, nodes) = draw(vec![]);
        assert_eq!(ctx.memory(|m| m.focused()), Some(items[0]));
        assert!(nodes.iter().any(
            |(_, n)| n.role() == egui::accesskit::Role::Menu && n.label() == Some("View menu")
        ));
        assert!(
            nodes
                .iter()
                .any(|(_, n)| n.role() == egui::accesskit::Role::MenuItemCheckBox
                    && n.label() == Some("First"))
        );
        draw(key(egui::Key::ArrowDown));
        assert_eq!(ctx.memory(|m| m.focused()), Some(items[1]));
        draw(key(egui::Key::Home));
        assert_eq!(ctx.memory(|m| m.focused()), Some(items[0]));
        draw(key(egui::Key::Escape));
        assert!(!egui::Popup::is_any_open(&ctx));
        assert_eq!(ctx.memory(|m| m.focused()), Some(trigger));
    }
    #[test]
    fn explicit_menu_invocation_takes_focus_from_a_form_field() {
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        let mut seed = "4, 7".to_owned();
        let mut draw = |invoke: bool, events| {
            let mut targets = (egui::Id::NULL, egui::Id::NULL, None);
            ctx.run_ui(
                egui::RawInput {
                    focused: true,
                    events,
                    ..Default::default()
                },
                |ui| {
                    targets.0 = ui.text_edit_singleline(&mut seed).id;
                    let anchor = ui.button("Setup needed");
                    targets.1 = ui.button("Run in Background").id;
                    popup_invoked(
                        &anchor,
                        invoke.then_some(targets.1),
                        egui::RectAlign::TOP_START,
                        |ui| {
                            let repair = ui.button("Review Switch");
                            register_item(ui, &repair, egui::accesskit::Role::MenuItem);
                            targets.2 = Some(repair.id);
                        },
                    );
                },
            )
            .drop_without_applying_deltas();
            targets
        };
        let (seed, invoker, _) = draw(false, vec![]);
        ctx.memory_mut(|m| m.request_focus(seed));
        assert!(ctx.text_edit_focused());
        draw(true, vec![]);
        let (_, _, repair) = draw(false, vec![]);
        assert!(repair.is_some());
        assert_eq!(ctx.memory(|m| m.focused()), repair);
        draw(
            false,
            vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(!egui::Popup::is_any_open(&ctx));
        assert_eq!(ctx.memory(|m| m.focused()), Some(invoker));
    }

    #[test]
    fn settings_rows_support_keyboard_focus_consistent_targets_and_outside_dismissal() {
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        let mut value = true;
        let mut trigger = egui::Rect::NOTHING;
        let mut grid = None;
        let mut other = egui::Rect::NOTHING;
        let mut draw = |events| {
            ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(640., 480.),
                    )),
                    focused: true,
                    events,
                    ..Default::default()
                },
                |ui| {
                    let button = ui.button("Open settings");
                    trigger = button.rect;
                    popup(&button, |ui| {
                        let response =
                            toggle(ui, Icon::Grid, "Grid", &mut value, "Show the ground grid.");
                        grid = Some((response.id, response.rect));
                        let row = row(
                            ui,
                            Icon::Solid,
                            "Collision shapes",
                            Mark::Toggle(false),
                            true,
                        );
                        other = row.rect;
                    });
                },
            )
            .drop_without_applying_deltas();
            (value, trigger, grid, other)
        };
        let (_, rect, _, _) = draw(vec![]);
        let pointer = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        for pressed in [true, false] {
            draw(vec![
                egui::Event::PointerMoved(rect.center()),
                pointer(rect.center(), pressed),
            ]);
        }
        let (_, _, grid, other) = draw(vec![]);
        let (id, grid) = grid.unwrap();
        assert_eq!(grid.size(), other.size());
        assert_eq!(grid.height(), ROW_HEIGHT);
        ctx.memory_mut(|m| m.request_focus(id));
        let (value, _, _, _) = draw(vec![egui::Event::Key {
            key: egui::Key::Space,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }]);
        assert!(
            !value,
            "Space must activate the focused full-width switch row"
        );
        assert!(egui::Popup::is_any_open(&ctx));
        let outside = egui::pos2(600., 450.);
        for pressed in [true, false] {
            draw(vec![
                egui::Event::PointerMoved(outside),
                pointer(outside, pressed),
            ]);
        }
        assert!(!egui::Popup::is_any_open(&ctx));
    }
}
