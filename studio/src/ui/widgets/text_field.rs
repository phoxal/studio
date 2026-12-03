//! Editable text uses an inset surface, distinct from actions and readouts.
use super::*;
pub struct TextField<'a>(egui::TextEdit<'a>);
pub(super) fn frame() -> egui::Frame {
    egui::Frame::new()
        .fill(theme::INPUT.color())
        .stroke(egui::Stroke::new(1., theme::BORDER.color()))
        .corner_radius(theme::FIELD_RADIUS)
        .inner_margin(egui::Margin::symmetric(6, 4))
}
pub fn singleline(value: &mut String) -> TextField<'_> {
    TextField(
        egui::TextEdit::singleline(value)
            .font(egui::TextStyle::Body)
            .frame(frame()),
    )
}
/// Full-width form field with a persistent, accessible label.
pub fn labeled(ui: &mut egui::Ui, label: &str, value: &mut String) -> egui::Response {
    labeled_with(ui, label, value, |edit| edit)
}

pub(crate) fn labeled_with(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut String,
    configure: impl FnOnce(egui::TextEdit<'_>) -> egui::TextEdit<'_>,
) -> egui::Response {
    let label = ui.label(label);
    ui.add_sized(
        [ui.available_width(), theme::CONTROL_HEIGHT],
        singleline(value)
            .configure(|edit| {
                edit.desired_width(f32::INFINITY)
                    .margin(egui::Margin::symmetric(8, 7))
            })
            .configure(configure),
    )
    .labelled_by(label.id)
}
/// Short identity fields can share one compact row without losing their persistent label.
pub fn inline(ui: &mut egui::Ui, label: &str, value: &mut String) -> egui::Response {
    ui.horizontal(|ui| {
        let label = ui.label(label);
        ui.add_sized(
            [ui.available_width(), theme::CONTROL_HEIGHT],
            singleline(value).configure(|edit| edit.desired_width(f32::INFINITY)),
        )
        .labelled_by(label.id)
    })
    .inner
}
/// Read-only inset text retains selection and the ordinary Copy shortcut.
pub fn read_only(ui: &mut egui::Ui, label: &str, value: &str) -> egui::Response {
    let label = ui.label(label);
    let mut text = value;
    ui.add_sized(
        [ui.available_width(), theme::CONTROL_HEIGHT],
        egui::TextEdit::singleline(&mut text)
            .vertical_align(egui::Align::Center)
            .frame(frame())
            .desired_width(f32::INFINITY)
            .margin(egui::Margin::symmetric(8, 7)),
    )
    .labelled_by(label.id)
}
pub struct FieldActionResponse {
    pub field: egui::Response,
    pub action: egui::Response,
}
/// Fill a form row: flexible input first, measured action flush to its trailing edge.
pub fn with_action(ui: &mut egui::Ui, value: &mut String, label: &str) -> FieldActionResponse {
    with_enabled_action(ui, value, label, true)
}
pub fn with_enabled_action(
    ui: &mut egui::Ui,
    value: &mut String,
    label: &str,
    enabled: bool,
) -> FieldActionResponse {
    ui.horizontal(|ui| {
        ui.spacing_mut().interact_size.y = theme::CONTROL_HEIGHT;
        let action_width = super::button::action_size(ui, label).x;
        let width = (ui.available_width() - action_width - ui.spacing().item_spacing.x).max(20.);
        let field = ui.add_sized(
            [width, theme::CONTROL_HEIGHT],
            singleline(value).configure(|edit| {
                edit.desired_width(f32::INFINITY)
                    .margin(egui::Margin::symmetric(8, 7))
            }),
        );
        let action = super::action(ui, label, super::Action::Ordinary, enabled);
        FieldActionResponse { field, action }
    })
    .inner
}
impl<'a> TextField<'a> {
    /// Customize content, sizing or identity while retaining the shared surface and focus.
    pub fn configure(
        self,
        configure: impl FnOnce(egui::TextEdit<'a>) -> egui::TextEdit<'a>,
    ) -> Self {
        Self(configure(self.0))
    }
}
impl egui::Widget for TextField<'_> {
    fn ui(self, ui: &mut egui::Ui) -> egui::Response {
        let response = ui.add(self.0.vertical_align(egui::Align::Center));
        if response.has_focus() {
            theme::focus_field(ui, response.rect, theme::FIELD_RADIUS);
        }
        response
    }
}

/// Search owns its icon and conditional clear action inside one inset field.
pub fn search(ui: &mut egui::Ui, value: &mut String, label: &str, hint: &str) -> egui::Response {
    search_at_height(ui, value, label, hint, 30.)
}

pub(crate) fn search_at_height(
    ui: &mut egui::Ui,
    value: &mut String,
    label: &str,
    hint: &str,
    height: f32,
) -> egui::Response {
    search_framed_at_height(
        ui,
        value,
        label,
        hint,
        egui::Frame::NONE
            .fill(theme::INPUT.color())
            .stroke(egui::Stroke::new(1., theme::BORDER.color()))
            .corner_radius(theme::FIELD_RADIUS)
            .inner_margin(egui::Margin::symmetric(8, 0)),
        height,
    )
}

pub fn search_framed(
    ui: &mut egui::Ui,
    value: &mut String,
    label: &str,
    hint: &str,
    frame: egui::Frame,
) -> egui::Response {
    search_framed_at_height(ui, value, label, hint, frame, 30.)
}

fn search_framed_at_height(
    ui: &mut egui::Ui,
    value: &mut String,
    label: &str,
    hint: &str,
    frame: egui::Frame,
    height: f32,
) -> egui::Response {
    let radius = frame.corner_radius;
    let frame = frame.show(ui, |ui| {
        ui.spacing_mut().interact_size.y = height;
        ui.horizontal(|ui| {
            let (icon, _) = ui.allocate_exact_size(egui::vec2(16., height), egui::Sense::hover());
            icons::paint(
                ui.painter(),
                icon.center(),
                Icon::Search,
                theme::SECONDARY.color(),
            );
            let show_clear = !value.is_empty();
            let clear_width = if !show_clear {
                0.
            } else {
                22. + ui.spacing().item_spacing.x
            };
            let width = (ui.available_width() - clear_width).max(12.);
            let mut response = ui.add_sized(
                [width, height],
                egui::TextEdit::singleline(value)
                    .font(egui::TextStyle::Body)
                    .frame(egui::Frame::NONE)
                    .margin(egui::vec2(0., 0.))
                    .vertical_align(egui::Align::Center)
                    .hint_text(hint)
                    .desired_width(f32::INFINITY),
            );
            response.widget_info(|| {
                egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, ui.is_enabled(), label)
            });
            if show_clear {
                let (rect, clear) =
                    ui.allocate_exact_size(egui::vec2(22., height), egui::Sense::click());
                icons::paint(
                    ui.painter(),
                    rect.center(),
                    Icon::Close,
                    if clear.hovered() {
                        theme::TEXT.color()
                    } else {
                        theme::SECONDARY.color()
                    },
                );
                clear.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::WidgetType::Button,
                        ui.is_enabled(),
                        "Clear search",
                    )
                });
                theme::focus(ui, &clear);
                if clear
                    .on_hover_text("Clear this search and show all results.")
                    .clicked()
                {
                    value.clear();
                    response.mark_changed();
                    response.request_focus();
                }
            }
            if response.has_focus()
                && !value.is_empty()
                && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
            {
                value.clear();
                response.mark_changed();
            }
            response
        })
        .inner
    });
    if frame.inner.has_focus() {
        theme::focus_field(ui, frame.response.rect, radius);
    }
    frame.inner
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn search_has_no_empty_clear_control_and_clears_within_its_own_field() {
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        ctx.enable_accesskit();
        let mut value = String::new();
        let render = |value: &mut String, events| {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(220., 180.),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    search(ui, value, "Find objects", "Find objects…");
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
            nodes
        };
        assert!(
            !render(&mut value, vec![])
                .iter()
                .any(|(_, n)| n.label() == Some("Clear search"))
        );
        value = "hinge".into();
        let nodes = render(&mut value, vec![]);
        let (id, node) = nodes
            .iter()
            .find(|(_, n)| n.label() == Some("Clear search"))
            .unwrap();
        assert!(
            node.bounds().unwrap().x1 <= 220.,
            "Clear stays inside the search field"
        );
        render(
            &mut value,
            vec![egui::Event::AccessKitActionRequest(
                egui::accesskit::ActionRequest {
                    action: egui::accesskit::Action::Click,
                    target_tree: egui::accesskit::TreeId::ROOT,
                    target_node: *id,
                    data: None,
                },
            )],
        );
        assert!(value.is_empty());
        assert!(
            !render(&mut value, vec![])
                .iter()
                .any(|(_, n)| n.label() == Some("Clear search"))
        );
    }
    #[test]
    fn text_and_placeholder_are_vertically_centered_in_shared_inputs() {
        fn text_center(shape: &egui::Shape, text: &str) -> Option<f32> {
            match shape {
                egui::Shape::Text(t) if t.galley.job.text == text => {
                    Some(t.pos.y + t.galley.rect.center().y)
                }
                egui::Shape::Vec(v) => v.iter().find_map(|s| text_center(s, text)),
                _ => None,
            }
        }
        for (value, hint) in [("", "Search here"), ("Typed value", "")] {
            for height in [32., 40., 48.] {
                let ctx = egui::Context::default();
                crate::ui::install(&ctx);
                let mut value = value.to_string();
                let mut field = egui::Rect::NOTHING;
                let output = ctx.run_ui(egui::RawInput::default(), |ui| {
                    field = ui
                        .add_sized(
                            [280., height],
                            singleline(&mut value).configure(|e| e.hint_text(hint)),
                        )
                        .rect;
                });
                let shown = if value.is_empty() { hint } else { &value };
                let center = output
                    .shapes
                    .iter()
                    .find_map(|s| text_center(&s.shape, shown))
                    .expect("input text painted");
                assert!(
                    (center - field.center().y).abs() <= 0.6,
                    "text center {center} versus field {field:?}"
                );
                output.drop_without_applying_deltas();
            }
        }
    }
}
