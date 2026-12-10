//! Shared selection cards, compact binary rows and whole-row multiple selection.
use super::*;

pub enum Artwork {
    None,
    Texture(egui::TextureHandle),
    Svg(&'static str, &'static [u8]),
    Icon(Icon),
}
pub struct ChoiceCard<'a> {
    pub title: &'a str,
    pub subtitle: &'a str,
    pub artwork: Artwork,
    pub selected: bool,
    pub enabled: bool,
}
impl ChoiceCard<'_> {
    pub fn show(self, ui: &mut egui::Ui) -> egui::Response {
        self.header(ui, true)
    }
    /// Settings belonging to a choice stay inside its selection surface.
    /// The contents remain mounted, so selecting a choice never resizes the window.
    pub fn show_with_content<R>(
        self,
        ui: &mut egui::Ui,
        contents: impl FnOnce(&mut egui::Ui) -> R,
    ) -> (egui::Response, R) {
        let selected = self.selected;
        surface::Surface::Card
            .frame()
            .inner_margin(0)
            .fill(if selected {
                theme::RAISED.color()
            } else {
                theme::SURFACE.color()
            })
            .stroke(egui::Stroke::new(
                1.,
                if selected {
                    theme::BORDER.color()
                } else {
                    theme::DIVIDER.color()
                },
            ))
            .show(ui, |ui| {
                let response = self.header(ui, false);
                let content = egui::Frame::NONE
                    .inner_margin(egui::Margin {
                        left: 20,
                        right: 20,
                        top: 0,
                        bottom: 18,
                    })
                    .show(ui, contents)
                    .inner;
                (response, content)
            })
            .inner
    }
    fn header(self, ui: &mut egui::Ui, framed: bool) -> egui::Response {
        let response = ui.add_enabled(
            self.enabled,
            egui::Button::new("")
                .min_size(egui::vec2(ui.available_width(), 76.))
                .fill(egui::Color32::TRANSPARENT)
                .stroke(egui::Stroke::NONE)
                .corner_radius(theme::CARD_RADIUS),
        );
        let (painter, offset) = selection_surface(
            ui,
            &response,
            self.selected,
            self.enabled && ui.is_enabled(),
            framed,
        );
        let rect = response.rect.translate(offset);
        paint_mark(
            &painter,
            rect.left_center() + egui::vec2(20., 0.),
            self.selected,
            true,
        );
        let logo = egui::Rect::from_center_size(
            rect.left_center() + egui::vec2(61., 0.),
            egui::Vec2::splat(40.),
        );
        let no_artwork = matches!(self.artwork, Artwork::None);
        match self.artwork {
            Artwork::None => (),
            Artwork::Texture(texture) => {
                let size = texture.size_vec2();
                let fitted = size * (40. / size.max_elem());
                painter.image(
                    texture.id(),
                    egui::Rect::from_center_size(logo.center(), fitted),
                    egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                    egui::Color32::WHITE,
                );
            }
            Artwork::Svg(name, bytes) => {
                // Preserve vendor artwork and aspect ratio, independently of the UI palette.
                let pixels = (40. * ui.ctx().pixels_per_point()).ceil() as u32;
                let id = egui::Id::new(("choice-artwork", name, pixels));
                let texture = ui
                    .ctx()
                    .data_mut(|d| d.get_temp::<egui::TextureHandle>(id))
                    .unwrap_or_else(|| {
                        let image = egui_extras::image::load_svg_bytes_with_size(
                            bytes,
                            egui::SizeHint::Height(pixels),
                            &Default::default(),
                        )
                        .expect("embedded editor artwork renders");
                        let texture =
                            ui.ctx()
                                .load_texture(name, image, egui::TextureOptions::LINEAR);
                        ui.ctx().data_mut(|d| d.insert_temp(id, texture.clone()));
                        texture
                    });
                painter.rect_filled(logo, 8., egui::Color32::WHITE);
                let size = texture.size_vec2();
                let fitted = size * (32. / size.max_elem());
                painter.image(
                    texture.id(),
                    egui::Rect::from_center_size(logo.center(), fitted),
                    egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                    egui::Color32::WHITE,
                );
            }
            Artwork::Icon(icon) => {
                icons::paint(&painter, logo.center(), icon, theme::SECONDARY.color())
            }
        }
        let text_left = rect.left() + if no_artwork { 38. } else { 93. };
        let width = (rect.right() - 14. - text_left).max(1.);
        for (text, font, color, y) in [
            (
                self.title,
                crate::ui::typography::semibold(15.),
                if self.enabled {
                    theme::TEXT.color()
                } else {
                    theme::SECONDARY.color()
                },
                rect.center().y - 20.,
            ),
            (
                self.subtitle,
                egui::FontId::proportional(13.),
                theme::SECONDARY.color(),
                rect.center().y + 4.,
            ),
        ] {
            let mut job = egui::text::LayoutJob::simple(text.into(), font, color, width);
            job.wrap.max_rows = 1;
            job.wrap.overflow_character = Some('…');
            let galley = painter.layout_job(job);
            painter.galley(egui::pos2(text_left, y), galley, color);
        }
        response.widget_info(|| {
            egui::WidgetInfo::selected(
                egui::WidgetType::RadioButton,
                self.enabled,
                self.selected,
                self.title,
            )
        });
        ui.ctx().accesskit_node_builder(response.id, |node| {
            node.set_description(self.subtitle);
        });
        theme::focus(ui, &response);
        response
    }
}

/// A whole-row choice with a leading control and optional trailing measurement.
pub struct SelectionRow<'a> {
    pub title: &'a str,
    pub subtitle: &'a str,
    pub detail: &'a str,
    pub icon: Option<Icon>,
    pub enabled: bool,
}
impl SelectionRow<'_> {
    pub fn show(self, ui: &mut egui::Ui, selected: &mut bool) -> egui::Response {
        self.render(ui, selected, false)
    }
    /// Single-choice lists retain radio accessibility while sharing selection artwork.
    pub fn select_value<T: PartialEq>(
        self,
        ui: &mut egui::Ui,
        current: &mut T,
        value: T,
    ) -> egui::Response {
        let mut selected = *current == value;
        let response = self.render(ui, &mut selected, true);
        if response.clicked() {
            *current = value;
        }
        response
    }
    fn render(self, ui: &mut egui::Ui, selected: &mut bool, single: bool) -> egui::Response {
        let enabled = self.enabled && ui.is_enabled();
        let mut response = ui.add_enabled(
            self.enabled,
            egui::Button::new("")
                .min_size(egui::vec2(
                    ui.available_width(),
                    if self.subtitle.is_empty() {
                        theme::CONTROL_HEIGHT
                    } else {
                        48.
                    },
                ))
                .fill(egui::Color32::TRANSPARENT)
                .stroke(egui::Stroke::NONE),
        );
        if response.clicked() && (!single || !*selected) {
            *selected = single || !*selected;
            response.mark_changed();
        }
        let (painter, offset) = selection_surface(ui, &response, false, enabled, false);
        let rect = response.rect.translate(offset);
        paint_mark(
            &painter,
            rect.left_center() + egui::vec2(11., 0.),
            *selected,
            single,
        );
        if let Some(icon) = self.icon {
            icons::paint(
                &painter,
                rect.left_center() + egui::vec2(36., 0.),
                icon,
                theme::SECONDARY.color(),
            );
        }
        let left = rect.left() + if self.icon.is_some() { 53. } else { 26. };
        let mut right = rect.right() - 8.;
        if !self.detail.is_empty() {
            let mut job = egui::text::LayoutJob::simple(
                self.detail.into(),
                egui::FontId::proportional(12.),
                theme::SECONDARY.color(),
                (rect.width() * 0.25).max(1.),
            );
            job.wrap.max_rows = 1;
            job.wrap.overflow_character = Some('…');
            let detail = painter.layout_job(job);
            painter.galley(
                egui::pos2(
                    right - detail.size().x,
                    rect.center().y - detail.size().y / 2.,
                ),
                detail.clone(),
                theme::SECONDARY.color(),
            );
            right -= detail.size().x + 12.;
        }
        let width = (right - left).max(1.);
        for (text, font, color, top) in [
            (
                self.title,
                crate::ui::typography::semibold(13.),
                theme::TEXT.color(),
                if self.subtitle.is_empty() {
                    rect.center().y - 8.
                } else {
                    rect.center().y - 16.
                },
            ),
            (
                self.subtitle,
                egui::FontId::proportional(12.),
                theme::SECONDARY.color(),
                rect.center().y + 3.,
            ),
        ] {
            let mut job = egui::text::LayoutJob::simple(text.into(), font, color, width);
            job.wrap.max_rows = 1;
            job.wrap.overflow_character = Some('…');
            painter.galley(egui::pos2(left, top), painter.layout_job(job), color);
        }
        response.widget_info(|| {
            egui::WidgetInfo::selected(
                if single {
                    egui::WidgetType::RadioButton
                } else {
                    egui::WidgetType::Checkbox
                },
                enabled,
                *selected,
                self.title,
            )
        });
        ui.ctx().accesskit_node_builder(response.id, |node| {
            if self.detail.is_empty() {
                if !self.subtitle.is_empty() {
                    node.set_description(self.subtitle);
                }
            } else if self.subtitle.is_empty() {
                node.set_description(self.detail);
            } else {
                node.set_description(format!("{} · {}", self.subtitle, self.detail));
            }
        });
        theme::focus(ui, &response);
        if enabled {
            response.on_hover_cursor(egui::CursorIcon::PointingHand)
        } else {
            response
        }
    }
}

fn selection_surface(
    ui: &egui::Ui,
    response: &egui::Response,
    selected: bool,
    enabled: bool,
    framed: bool,
) -> (egui::Painter, egui::Vec2) {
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
    let base = if !framed {
        egui::Color32::TRANSPARENT
    } else if selected {
        theme::RAISED.color()
    } else {
        theme::INPUT.color()
    };
    let fill = egui::Color32::from(
        egui::Rgba::from(base) * (1. - hover) + egui::Rgba::from(theme::HOVER.color()) * hover,
    );
    let rect = response.rect;
    let mut painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    if !enabled {
        painter.multiply_opacity(0.5);
    }
    painter.rect(
        rect,
        theme::BUTTON_RADIUS,
        fill,
        egui::Stroke::new(
            if framed { 1. } else { 0. },
            if selected || hover > 0.01 {
                theme::BORDER.color()
            } else {
                theme::DIVIDER.color()
            },
        ),
        egui::StrokeKind::Inside,
    );
    (painter, egui::vec2(0., press))
}

/// A compact checkbox for boolean fields in forms.
pub fn toggle(ui: &mut egui::Ui, value: &mut bool, label: impl AsRef<str>) -> egui::Response {
    SelectionRow {
        title: label.as_ref(),
        subtitle: "",
        detail: "",
        icon: None,
        enabled: true,
    }
    .show(ui, value)
}
pub(super) fn paint_check(painter: &egui::Painter, rect: egui::Rect, selected: bool) {
    paint_mark(painter, rect.center(), selected, false);
}

fn paint_mark(painter: &egui::Painter, center: egui::Pos2, selected: bool, radio: bool) {
    let border = egui::Stroke::new(
        1.,
        if selected {
            theme::SECONDARY.color()
        } else {
            theme::BORDER.color()
        },
    );
    if radio {
        painter.circle(center, 7.5, theme::INPUT.color(), border);
        if selected {
            painter.circle_filled(center, 3.4, theme::TEXT.color());
        }
        return;
    }
    painter.rect(
        egui::Rect::from_center_size(center, egui::Vec2::splat(16.)),
        3,
        theme::INPUT.color(),
        border,
        egui::StrokeKind::Inside,
    );
    if selected {
        painter.add(egui::Shape::line(
            vec![
                center + egui::vec2(-4., 0.),
                center + egui::vec2(-1., 3.),
                center + egui::vec2(4.5, -3.5),
            ],
            egui::Stroke::new(1.8, theme::TEXT.color()),
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_selection_rows_change_only_the_chosen_value_and_keep_radio_semantics() {
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        ctx.enable_accesskit();
        let mut current = 1;
        let draw = |current: &mut i32, events| {
            let output = ctx.run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |root| {
                    egui::CentralPanel::default().show(root, |ui| {
                        for (value, enabled) in [(1, true), (2, true), (3, false)] {
                            ui.push_id(value, |ui| {
                                let before = *current;
                                let response = SelectionRow {
                                    title: &format!("Resource {value}"),
                                    subtitle: "Compatible supply",
                                    detail: "",
                                    icon: Some(Icon::Battery),
                                    enabled,
                                }
                                .select_value(ui, current, value);
                                assert_eq!(response.changed(), before != *current);
                            });
                        }
                    });
                },
            );
            let nodes = output
                .platform_output
                .accesskit_update
                .as_ref()
                .unwrap()
                .nodes
                .clone();
            output.drop_without_applying_deltas();
            nodes
        };
        draw(&mut current, vec![]);
        let nodes = draw(&mut current, vec![]);
        for (label, expected) in [("Resource 2", 2), ("Resource 2", 2), ("Resource 3", 2)] {
            let (id, node) = nodes
                .iter()
                .find(|(_, n)| n.label() == Some(label))
                .unwrap();
            assert_eq!(node.role(), egui::accesskit::Role::RadioButton);
            draw(
                &mut current,
                vec![egui::Event::AccessKitActionRequest(
                    egui::accesskit::ActionRequest {
                        action: egui::accesskit::Action::Click,
                        target_tree: egui::accesskit::TreeId::ROOT,
                        target_node: *id,
                        data: None,
                    },
                )],
            );
            assert_eq!(current, expected);
        }
    }

    #[test]
    fn multiple_selection_rows_toggle_from_the_entire_row_and_keyboard_with_disabled_protection() {
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        let mut selected = false;
        let mut draw = |enabled, events| {
            let mut response = None;
            let output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(420., 160.),
                    )),
                    events,
                    ..Default::default()
                },
                |root| {
                    egui::CentralPanel::default().show(root, |ui| {
                        response = Some(
                            SelectionRow {
                                title: "Driver builds",
                                subtitle: "Compiled Drivers",
                                detail: "2.3 GB",
                                icon: Some(Icon::Driver),
                                enabled,
                            }
                            .show(ui, &mut selected),
                        );
                    });
                },
            );
            output.drop_without_applying_deltas();
            (selected, response.unwrap())
        };
        let (_, response) = draw(true, vec![]);
        let at = response.rect.left_center() + egui::vec2(80., 0.);
        let pointer = || {
            vec![
                egui::Event::PointerMoved(at),
                egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: Default::default(),
                },
                egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: Default::default(),
                },
            ]
        };
        assert!(draw(true, pointer()).0);
        assert!(draw(false, pointer()).0);
        draw(true, vec![]);
        ctx.memory_mut(|m| m.request_focus(response.id));
        assert!(
            !draw(
                true,
                vec![egui::Event::Key {
                    key: egui::Key::Space,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Default::default(),
                }]
            )
            .0
        );
    }

    #[test]
    fn whole_card_activates_by_pointer_and_keyboard_and_disabled_choices_do_not() {
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        let mut rect = egui::Rect::NOTHING;
        let mut id = egui::Id::NULL;
        let mut draw = |enabled, events| {
            let mut clicked = false;
            let output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(420., 160.),
                    )),
                    events,
                    ..Default::default()
                },
                |root| {
                    egui::CentralPanel::default().show(root, |ui| {
                        let response = ChoiceCard {
                            title: "Editor",
                            subtitle: "Installed",
                            artwork: Artwork::Icon(Icon::FileCode),
                            selected: true,
                            enabled,
                        }
                        .show(ui);
                        rect = response.rect;
                        id = response.id;
                        clicked = response.clicked();
                    });
                },
            );
            output.drop_without_applying_deltas();
            (clicked, rect, id)
        };
        let (_, rect, id) = draw(true, vec![]);
        let click = |at| {
            vec![
                egui::Event::PointerMoved(at),
                egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: Default::default(),
                },
                egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: Default::default(),
                },
            ]
        };
        assert!(draw(true, click(rect.right_center() - egui::vec2(12., 0.))).0);
        assert!(!draw(false, click(rect.center())).0);
        draw(true, vec![]);
        ctx.memory_mut(|m| m.request_focus(id));
        assert!(
            draw(
                true,
                vec![egui::Event::Key {
                    key: egui::Key::Space,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Default::default(),
                }]
            )
            .0
        );
    }
}
