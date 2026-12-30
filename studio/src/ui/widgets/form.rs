//! Aligned setting/property rows with persistent labels and supporting text.
use super::*;

/// Fill the current form column and keep long choice names from widening it.
pub fn combo(
    ui: &mut egui::Ui,
    id: impl egui::AsIdSalt,
    selected: &str,
    contents: impl FnOnce(&mut egui::Ui),
) -> egui::Response {
    combo_with_wrap(ui, id, selected, egui::TextWrapMode::Truncate, contents)
}

/// Keep long choice names readable without widening the form or its menu.
pub(crate) fn wrapping_combo(
    ui: &mut egui::Ui,
    id: impl egui::AsIdSalt,
    selected: &str,
    contents: impl FnOnce(&mut egui::Ui),
) -> egui::Response {
    combo_with_wrap(ui, id, selected, egui::TextWrapMode::Wrap, |ui| {
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
        contents(ui);
    })
}

fn combo_with_wrap(
    ui: &mut egui::Ui,
    id: impl egui::AsIdSalt,
    selected: &str,
    wrap: egui::TextWrapMode,
    contents: impl FnOnce(&mut egui::Ui),
) -> egui::Response {
    let width = ui.available_width();
    let trigger = ui.make_persistent_id(egui::IdSalt::new(&id));
    let was_open = egui::ComboBox::is_open(ui.ctx(), trigger);
    let pending_focus = trigger.with("pending-choice-focus");
    let response = egui::ComboBox::from_id_salt(id)
        .selected_text(selected)
        .wrap_mode(wrap)
        .width(width)
        .show_ui(ui, |ui| {
            if !was_open {
                ui.ctx()
                    .data_mut(|data| data.insert_temp(pending_focus, false));
            }
            super::submenu::begin_focus_items(ui);
            contents(ui);
            super::submenu::focus_items(ui, pending_focus);
        })
        .response;
    debug_assert_eq!(trigger, response.id);
    let open = egui::ComboBox::is_open(ui.ctx(), response.id);
    if was_open
        && !open
        && ui.input(|input| {
            [egui::Key::Escape, egui::Key::Enter, egui::Key::Space]
                .into_iter()
                .any(|key| input.key_pressed(key))
        })
    {
        response.request_focus();
    }
    // Escape closes the popup without also surrendering keyboard focus.
    ui.memory_mut(|memory| {
        memory.set_focus_lock_filter(
            response.id,
            egui::EventFilter {
                escape: open,
                ..Default::default()
            },
        );
    });
    if wrap == egui::TextWrapMode::Wrap {
        return response;
    }
    let text_width = ui
        .painter()
        .layout_no_wrap(
            selected.into(),
            egui::TextStyle::Button.resolve(ui.style()),
            theme::TEXT.color(),
        )
        .size()
        .x;
    if text_width > width - 36. {
        response.on_hover_text(selected)
    } else {
        response
    }
}

/// Close a choice menu after pointer, keyboard, or accessibility activation.
pub(crate) fn menu_choice<T: PartialEq>(
    ui: &mut egui::Ui,
    value: &mut T,
    option: T,
    label: &str,
) -> egui::Response {
    let response = ui.selectable_value(value, option, button::selection_text(label));
    super::submenu::track_focus_item(ui, &response);
    theme::focus(ui, &response);
    if response.clicked() {
        ui.close();
    }
    response
}

/// A persistent form choice with a visible boundary in both selection states.
pub(crate) fn toggle_choice(ui: &mut egui::Ui, label: &str, selected: bool) -> egui::Response {
    let response = ui.add(
        egui::Button::selectable(selected, label)
            .frame_when_inactive(true)
            .stroke(egui::Stroke::new(1., theme::BORDER.color()))
            .min_size(egui::vec2(36., theme::CONTROL_HEIGHT)),
    );
    theme::focus(ui, &response);
    response
}

/// Place the control in a common value column, or below its label on narrow forms.
pub fn control_row<R>(
    ui: &mut egui::Ui,
    label: &str,
    control: impl FnOnce(&mut egui::Ui, egui::Id) -> R,
) -> R {
    if ui.available_width() >= 300. {
        let label_width = (ui.available_width() * 0.38).clamp(112., 152.);
        control_column(ui, label, label_width, control)
    } else {
        let label = ui.label(label);
        control(ui, label.id)
    }
}

pub(super) fn control_column<R>(
    ui: &mut egui::Ui,
    label: &str,
    label_width: f32,
    control: impl FnOnce(&mut egui::Ui, egui::Id) -> R,
) -> R {
    ui.horizontal_top(|ui| {
        let label = ui
            .allocate_ui_with_layout(
                egui::vec2(label_width, theme::CONTROL_HEIGHT),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.set_min_width(label_width);
                    ui.add(egui::Label::new(label).wrap())
                },
            )
            .inner;
        ui.vertical(|ui| control(ui, label.id)).inner
    })
    .inner
}

/// A persistent name and bounded choice control share one accessible relationship.
pub fn choice(
    ui: &mut egui::Ui,
    id: impl egui::AsIdSalt,
    label: &str,
    selected: &str,
    contents: impl FnOnce(&mut egui::Ui),
) -> egui::Response {
    control_row(ui, label, |ui, label_id| {
        combo(ui, id, selected, contents).labelled_by(label_id)
    })
}

/// A full-width dropdown for forms whose fields have labels above them.
pub fn stacked_choice(
    ui: &mut egui::Ui,
    id: impl egui::AsIdSalt,
    label: &str,
    selected: &str,
    contents: impl FnOnce(&mut egui::Ui),
) -> egui::Response {
    let label = ui.label(label);
    combo(ui, id, selected, contents).labelled_by(label.id)
}

/// A short, visible single-selection list with shared keyboard navigation.
pub fn radio_options<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    label: egui::Id,
    value: &mut T,
    options: &[(T, &str)],
) {
    ui.horizontal_wrapped(|ui| {
        ui.ctx().accesskit_node_builder(ui.unique_id(), |node| {
            node.set_role(egui::accesskit::Role::RadioGroup);
            node.set_labelled_by(vec![egui::accesskit::NodeId(label.value())]);
        });
        let responses: Vec<_> = options
            .iter()
            .map(|(option, title)| {
                let response = ui.radio_value(value, *option, *title);
                ui.memory_mut(|memory| {
                    memory.set_focus_lock_filter(
                        response.id,
                        egui::EventFilter {
                            horizontal_arrows: true,
                            vertical_arrows: true,
                            ..Default::default()
                        },
                    );
                });
                theme::focus(ui, &response);
                response
            })
            .collect();
        if let Some(index) = responses.iter().position(egui::Response::has_focus) {
            let next = ui.input_mut(|input| {
                let mut pressed = |key| input.consume_key(egui::Modifiers::NONE, key);
                if pressed(egui::Key::ArrowLeft) || pressed(egui::Key::ArrowUp) {
                    Some((index + options.len() - 1) % options.len())
                } else if pressed(egui::Key::ArrowRight) || pressed(egui::Key::ArrowDown) {
                    Some((index + 1) % options.len())
                } else {
                    None
                }
            });
            if let Some(next) = next {
                *value = options[next].0;
                responses[next].request_focus();
            }
        }
    });
}
/// A persistent section label and a small information cue share one help target.
pub fn help_heading(ui: &mut egui::Ui, label: &str, help: &str) -> egui::Response {
    ui.horizontal(|ui| {
        let title = ui.strong(label).on_hover_text(help);
        let (rect, response) = ui.allocate_exact_size(egui::vec2(16., 16.), egui::Sense::hover());
        icons::paint(
            ui.painter(),
            rect.center(),
            Icon::Info,
            theme::SECONDARY.color(),
        );
        response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, help));
        response.on_hover_text(help);
        title
    })
    .inner
}
pub fn row<R>(
    ui: &mut egui::Ui,
    label: &str,
    help: &str,
    control: impl FnOnce(&mut egui::Ui, egui::Id) -> R,
) -> R {
    let inner = control_row(ui, label, |ui, id| {
        let result = control(ui, id);
        if !help.is_empty() {
            ui.add(
                egui::Label::new(
                    egui::RichText::new(help)
                        .small()
                        .color(theme::SECONDARY.color()),
                )
                .wrap(),
            );
        }
        result
    });
    ui.add_space(12.);
    inner
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn activating_a_filter_choice_closes_the_popup() {
        use egui::accesskit::{Action, ActionRequest, NodeId, TreeId};

        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        ctx.enable_accesskit();
        let mut choice = false;
        let mut frame = |events| {
            let mut trigger = egui::Id::NULL;
            let output = ctx.run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| {
                    trigger = combo(ui, "severity-test", "All levels", |ui| {
                        menu_choice(ui, &mut choice, true, "Error");
                    })
                    .id;
                },
            );
            let error = output
                .platform_output
                .accesskit_update
                .as_ref()
                .unwrap()
                .nodes
                .iter()
                .find(|(_, node)| node.label() == Some("Error"))
                .map(|(id, _)| *id);
            output.drop_without_applying_deltas();
            (trigger, error)
        };
        let action = |target_node| {
            egui::Event::AccessKitActionRequest(ActionRequest {
                action: Action::Click,
                target_tree: TreeId::ROOT,
                target_node,
                data: None,
            })
        };
        let (trigger, _) = frame(vec![]);
        let (_, error) = frame(vec![action(NodeId(trigger.value()))]);
        assert!(egui::ComboBox::is_open(&ctx, trigger));
        frame(vec![action(error.unwrap())]);
        assert!(choice);
        assert!(!egui::ComboBox::is_open(&ctx, trigger));
    }

    #[test]
    fn a_form_choice_keeps_arrow_keys_and_activation_inside_the_popup() {
        let ctx = egui::Context::default();
        let mut selected = "X axis";
        let mut draw = |key: Option<egui::Key>| {
            let mut trigger = egui::Id::NULL;
            ctx.run_ui(
                egui::RawInput {
                    focused: true,
                    events: key
                        .into_iter()
                        .map(|key| egui::Event::Key {
                            key,
                            physical_key: None,
                            pressed: true,
                            repeat: false,
                            modifiers: egui::Modifiers::NONE,
                        })
                        .collect(),
                    ..Default::default()
                },
                |ui| {
                    let _ = ui.button("Earlier toolbar control");
                    trigger = stacked_choice(ui, "axis", "Axis reference", selected, |ui| {
                        for label in ["X axis", "Y axis", "World · Vertical"] {
                            menu_choice(ui, &mut selected, label, label);
                        }
                    })
                    .id;
                },
            )
            .drop_without_applying_deltas();
            (trigger, selected)
        };
        let (trigger, _) = draw(None::<egui::Key>);
        ctx.memory_mut(|memory| memory.request_focus(trigger));
        draw(Some(egui::Key::Space));
        draw(None);
        let first = ctx.memory(|memory| memory.focused());
        assert!(first.is_some() && first != Some(trigger));
        draw(Some(egui::Key::ArrowDown));
        let second = ctx.memory(|memory| memory.focused());
        assert!(second.is_some() && second != first && second != Some(trigger));
        draw(Some(egui::Key::End));
        let (_, selected) = draw(Some(egui::Key::Enter));
        assert_eq!(selected, "World · Vertical");
        assert!(!egui::ComboBox::is_open(&ctx, trigger));
        assert_eq!(ctx.memory(|memory| memory.focused()), Some(trigger));
    }

    #[test]
    fn escape_closes_a_choice_and_keeps_keyboard_focus_on_the_trigger() {
        let ctx = egui::Context::default();
        let frame = |key: Option<egui::Key>, focus| {
            let mut state = None;
            ctx.run_ui(
                egui::RawInput {
                    events: key
                        .into_iter()
                        .map(|key| egui::Event::Key {
                            key,
                            physical_key: None,
                            pressed: true,
                            repeat: false,
                            modifiers: egui::Modifiers::NONE,
                        })
                        .collect(),
                    ..Default::default()
                },
                |ui| {
                    let response = combo(ui, "version-control", "None", |ui| {
                        ui.label("Git");
                    });
                    if focus {
                        response.request_focus();
                    }
                    state = Some((
                        egui::ComboBox::is_open(&ctx, response.id),
                        response.has_focus(),
                    ));
                },
            )
            .drop_without_applying_deltas();
            state.unwrap()
        };
        assert_eq!(frame(None, true), (false, true));
        assert_eq!(frame(Some(egui::Key::Space), false), (true, true));
        assert_eq!(frame(Some(egui::Key::Escape), false), (false, true));
    }

    #[test]
    fn long_feature_names_wrap_in_the_control_and_its_menu() {
        let ctx = egui::Context::default();
        let width = 246.;
        let short = "Hole · Bore 01";
        let long = "Hole · Left mounting bracket top flange assembly bore 02 · Suppressed";
        let frame = |value, open, focus| {
            let mut trigger = egui::Rect::NOTHING;
            let mut rows = Vec::new();
            ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(width + 16., 480.),
                    )),
                    events: if open {
                        vec![egui::Event::Key {
                            key: egui::Key::Space,
                            physical_key: None,
                            pressed: true,
                            repeat: false,
                            modifiers: egui::Modifiers::NONE,
                        }]
                    } else {
                        Vec::new()
                    },
                    ..Default::default()
                },
                |ui| {
                    ui.set_width(width);
                    let response = wrapping_combo(ui, "features", value, |ui| {
                        for label in [short, long] {
                            rows.push(ui.selectable_label(false, label).rect);
                        }
                    });
                    trigger = response.rect;
                    if focus {
                        response.request_focus();
                    }
                },
            )
            .drop_without_applying_deltas();
            (trigger, rows)
        };
        let (short_trigger, _) = frame(short, false, true);
        let (long_trigger, rows) = frame(long, true, false);
        let [short_row, long_row] = rows.as_slice() else {
            panic!("expected two menu rows, got {rows:?}");
        };
        assert!(long_trigger.height() > short_trigger.height());
        assert!(long_row.height() > short_row.height());
        assert!(long_trigger.width() <= width + 1.);
        assert!(long_row.width() <= width + 1.);
    }

    #[test]
    fn text_choices_and_quantities_share_both_edges_at_wide_and_narrow_widths() {
        for width in [245., 375., 620.] {
            let ctx = egui::Context::default();
            crate::ui::install(&ctx);
            ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(width + 16., 550.),
                    )),
                    ..Default::default()
                },
                |ui| {
                    ui.set_width(width);
                    let left = ui.cursor().left();
                    let mut name = "Blue LED bench".to_owned();
                    let mut number = 52.;
                    let text = control_row(ui, "Name", |ui, _| {
                        ui.add_sized(
                            [ui.available_width(), theme::CONTROL_HEIGHT],
                            text_field::singleline(&mut name),
                        )
                    });
                    let choice = choice(
                        ui,
                        "alignment-test",
                        "Long selection",
                        "An exposed interface name that is too long for the narrow form",
                        |_| {},
                    );
                    for unit in ["", "°", "cd/m²", "lx"] {
                        let field = super::super::Quantity::new(&mut number)
                            .label(unit)
                            .unit(unit)
                            .row(ui);
                        for (name, rect) in [("dropdown", choice.rect), ("quantity", field.rect)] {
                            assert!(
                                (rect.left() - text.rect.left()).abs() < 0.1
                                    && (rect.right() - text.rect.right()).abs() < 0.1
                                    && (rect.right() - left - width).abs() < 0.1,
                                "{width} {name} ({unit}): {rect:?} versus {:?}",
                                text.rect,
                            );
                        }
                    }
                },
            )
            .drop_without_applying_deltas();
        }
    }

    #[test]
    fn compact_choices_align_controls_and_stack_at_narrow_widths() {
        for width in [260., 334.] {
            let ctx = egui::Context::default();
            crate::ui::install(&ctx);
            let mut starts = Vec::new();
            ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(width + 16., 400.),
                    )),
                    ..Default::default()
                },
                |ui| {
                    ui.set_width(width);
                    let left = ui.cursor().left();
                    for label in ["Role", "Supporting Solid", "Battery"] {
                        let response = choice(ui, label, label, "Housing", |_| {});
                        starts.push(response.rect.left());
                        assert!(response.rect.right() <= left + width + 0.1);
                    }
                    if width >= 300. {
                        assert!(starts[0] > left + 110.);
                    } else {
                        assert!((starts[0] - left).abs() < 0.1);
                    }
                },
            )
            .drop_without_applying_deltas();
            assert!(
                starts.iter().all(|x| (x - starts[0]).abs() < 0.1),
                "{width}: {starts:?}"
            );
        }
    }
    #[test]
    fn settings_rows_keep_one_control_column_for_short_and_long_labels() {
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        let mut starts = Vec::new();
        ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(650., 500.),
                )),
                ..Default::default()
            },
            |ui| {
                for label in ["Pan speed", "Invert horizontal orbit", "Zoom speed"] {
                    let mut text = "Value".to_string();
                    starts.push(row(ui, label, "Help", |ui, label| {
                        ui.add(text_field::singleline(&mut text))
                            .labelled_by(label)
                            .rect
                            .left()
                    }));
                }
            },
        )
        .drop_without_applying_deltas();
        assert!(
            starts.iter().all(|x| (x - starts[0]).abs() < 0.1),
            "{starts:?}"
        );
    }
}
