//! Shared numeric chrome: the unit stays visible and only the number is edited.
use super::*;

/// Scalar form values use the same draft, scrub and expression field as authored properties.
/// The caller's value changes only on commit or a completed gesture.
pub struct Quantity<'a> {
    get: Box<dyn Fn() -> String + 'a>,
    set: Box<dyn FnMut(&str) -> bool + 'a>,
    fits: Box<dyn Fn(&str) -> bool + 'a>,
    unit: &'a str,
    label: &'a str,
    step: f64,
    range: Option<std::ops::RangeInclusive<f64>>,
    integer: bool,
}
#[derive(Clone, Default)]
struct Draft {
    text: String,
    baseline: String,
    error: Option<String>,
}
impl<'a> Quantity<'a> {
    pub fn new<T: egui::emath::Numeric + std::fmt::Display + std::str::FromStr>(
        value: &'a mut T,
    ) -> Self {
        let cell = std::cell::RefCell::new(value);
        let shared = std::rc::Rc::new(cell);
        let getter = shared.clone();
        Self {
            get: Box::new(move || getter.borrow().to_string()),
            fits: Box::new(|text| {
                text.parse::<T>()
                    .is_ok_and(|value| value.to_f64().is_finite())
            }),
            set: Box::new(move |text| match text.parse::<T>() {
                Ok(parsed) => {
                    **shared.borrow_mut() = parsed;
                    true
                }
                Err(_) => false,
            }),
            unit: "",
            label: "Value",
            step: if T::INTEGRAL { 1. } else { 0.01 },
            range: None,
            integer: T::INTEGRAL,
        }
    }
    pub fn label(mut self, label: &'a str) -> Self {
        self.label = label;
        self
    }
    pub fn unit(mut self, unit: &'a str) -> Self {
        self.unit = unit.trim();
        self
    }
    pub fn speed(mut self, speed: f64) -> Self {
        self.step = speed;
        self
    }
    pub fn range<T: egui::emath::Numeric>(mut self, range: std::ops::RangeInclusive<T>) -> Self {
        self.range = Some(range.start().to_f64()..=range.end().to_f64());
        self
    }
    pub fn row(self, ui: &mut egui::Ui) -> egui::Response {
        super::form::control_row(ui, self.label, |ui, label| ui.add(self).labelled_by(label))
    }

    pub fn row_with_label_width(
        self,
        ui: &mut egui::Ui,
        label_width: Option<f32>,
    ) -> egui::Response {
        match label_width {
            Some(width) => super::form::control_column(ui, self.label, width, |ui, label| {
                ui.add(self).labelled_by(label)
            }),
            None => self.row(ui),
        }
    }
}
impl egui::Widget for Quantity<'_> {
    fn ui(mut self, ui: &mut egui::Ui) -> egui::Response {
        let (unit, factor) = crate::ui::quantity::preferred(ui.ctx(), self.unit, 1.);
        self.unit = unit;
        if factor != 1. {
            let get = self.get;
            let mut set = self.set;
            let fits = self.fits;
            self.get = Box::new(move || {
                get()
                    .parse::<f64>()
                    .map(|v| (v / factor).to_string())
                    .unwrap_or_default()
            });
            self.set = Box::new(move |text| {
                text.parse::<f64>()
                    .is_ok_and(|v| set(&(v * factor).to_string()))
            });
            self.fits = Box::new(move |text| {
                text.parse::<f64>()
                    .is_ok_and(|v| fits(&(v * factor).to_string()))
            });
            self.range = self
                .range
                .map(|range| (*range.start() / factor)..=(*range.end() / factor));
        }
        let id = ui.next_auto_id();
        let initial = (self.get)();
        let mut draft = ui
            .ctx()
            .data(|data| data.get_temp::<Draft>(id.with("draft")))
            .unwrap_or_else(|| Draft {
                text: initial.clone(),
                baseline: initial.clone(),
                error: None,
            });
        if draft.baseline != initial {
            draft = Draft {
                text: initial.clone(),
                baseline: initial.clone(),
                error: None,
            };
        }
        let mut spec = super::numeric::Spec::new(self.unit, self.step);
        spec.show_unit = true;
        spec.integer = self.integer;
        spec.precision = if self.integer {
            0
        } else {
            ui.ctx()
                .data(|data| data.get_temp::<usize>(egui::Id::new("display-decimals")))
                .unwrap_or(2)
        };
        spec.hard_range = self.range;
        let width = ui.available_width();
        let mut changed = false;
        let response = ui
            .vertical(|ui| {
                let edit =
                    super::numeric::show(ui, id, self.label, None, &mut draft.text, &spec, width);
                let field = edit.response.expect("Numeric input response");
                let parsed = spec.parse(&draft.text);
                if edit.cancel {
                    draft.text = initial.clone();
                    draft.error = None;
                } else {
                    let canonical = parsed.and_then(|parsed| {
                        let exact_integer = self.integer
                            && (draft.text.trim().parse::<u128>().is_ok()
                                || draft.text.trim().parse::<i128>().is_ok());
                        let text = if exact_integer {
                            draft.text.trim().to_owned()
                        } else {
                            parsed.to_string()
                        };
                        if (self.fits)(&text) {
                            Ok(text)
                        } else {
                            Err("Value is outside this number type's range".into())
                        }
                    });
                    draft.error = canonical.as_ref().err().cloned();
                    if (edit.apply || field.lost_focus())
                        && let Ok(text) = canonical
                        && (self.set)(&text)
                    {
                        let next = (self.get)();
                        changed = next != initial;
                        draft.text = next.clone();
                        draft.baseline = next;
                        draft.error = None;
                    }
                }
                if let Some(error) = &draft.error {
                    if ui.is_enabled() {
                        super::numeric::invalidate_form(ui.ctx());
                    }
                    ui.add(
                        egui::Label::new(egui::RichText::new(error).color(theme::ERROR.color()))
                            .wrap(),
                    );
                }
                field
            })
            .inner;
        let previous = ui
            .ctx()
            .data(|data| data.get_temp::<Draft>(id.with("draft")))
            .and_then(|draft| draft.error);
        if draft.error != previous
            && let Some(error) = &draft.error
        {
            tracing::warn!(target:"phoxal_studio::editor",%error,"Invalid numeric form value");
        }
        ui.ctx()
            .data_mut(|data| data.insert_temp(id.with("draft"), draft));
        let mut response = response;
        response.flags.set(egui::response::Flags::CHANGED, changed);
        response.context_menu(|ui| {
            if ui.button("Copy exact value").clicked() {
                ui.ctx().copy_text((self.get)());
                ui.close();
            }
        });
        response
    }
}

/// One inset field, shared by drag scalars and exact authored TextEdit drafts.
/// The numeric response retains its identity, focus, drag and changed flags.
pub(super) fn field(
    ui: &mut egui::Ui,
    unit: &str,
    width: Option<f32>,
    numeric_width: f32,
    numeric: impl FnOnce(&mut egui::Ui, f32) -> egui::Response,
) -> egui::Response {
    let font = unit_font(ui);
    let unit_width = if unit.is_empty() {
        0.
    } else {
        ui.painter()
            .layout_no_wrap(unit.into(), font.clone(), theme::SECONDARY.color())
            .size()
            .x
    };
    let gap = if unit.is_empty() { 0. } else { 4. };
    let height = ui.spacing().interact_size.y.max(26.);
    let width = width
        .unwrap_or(numeric_width.max(48.) + unit_width + gap + 12.)
        .min(ui.available_width())
        .max(24.);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::hover());
    ui.painter()
        .rect_filled(rect, theme::FIELD_RADIUS, theme::INPUT.color());
    ui.painter().rect_stroke(
        rect,
        theme::FIELD_RADIUS,
        egui::Stroke::new(1., theme::BORDER.color()),
        egui::StrokeKind::Inside,
    );
    let content = rect.shrink2(egui::vec2(6., 3.));
    let numeric_rect = egui::Rect::from_min_max(
        content.min,
        egui::pos2(
            (content.right() - unit_width - gap).max(content.left() + 4.),
            content.bottom(),
        ),
    );
    let mut response = ui
        .scope_builder(
            egui::UiBuilder::new()
                .max_rect(numeric_rect)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
            |ui| {
                ui.set_clip_rect(ui.clip_rect().intersect(numeric_rect));
                ui.spacing_mut().button_padding = egui::Vec2::ZERO;
                ui.spacing_mut().interact_size = numeric_rect.size();
                ui.style_mut().drag_value_text_style = egui::TextStyle::Body;
                let visuals = ui.visuals_mut();
                visuals.text_edit_bg_color = Some(egui::Color32::TRANSPARENT);
                visuals.selection.stroke = egui::Stroke::new(0., theme::TEXT.color());
                for widget in [
                    &mut visuals.widgets.inactive,
                    &mut visuals.widgets.hovered,
                    &mut visuals.widgets.active,
                ] {
                    widget.bg_fill = egui::Color32::TRANSPARENT;
                    widget.weak_bg_fill = egui::Color32::TRANSPARENT;
                    widget.bg_stroke = egui::Stroke::NONE;
                }
                numeric(ui, numeric_rect.width())
            },
        )
        .inner;
    if !unit.is_empty() {
        let unit_rect = egui::Rect::from_min_max(
            egui::pos2(content.right() - unit_width, content.top()),
            content.max,
        );
        let label = ui.put(
            unit_rect,
            egui::Label::new(
                egui::RichText::new(unit)
                    .font(font)
                    .color(theme::SECONDARY.color()),
            )
            .selectable(false)
            .sense(egui::Sense::CLICK),
        );
        if label.clicked() {
            response.request_focus();
        }
    }
    response.rect = rect;
    if response.has_focus() {
        theme::focus_field(ui, rect, theme::FIELD_RADIUS);
    }
    response
}

/// Unit typography and preferred sizing are shared by property rows and viewport capsules.
pub(super) fn unit_font(ui: &egui::Ui) -> egui::FontId {
    let body = egui::TextStyle::Body.resolve(ui.style());
    egui::FontId::new(body.size * 0.75, body.family)
}
#[cfg(test)]
mod tests {
    use super::*;
    fn key(key: egui::Key, modifiers: egui::Modifiers) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }
    }
    fn frame<T: egui::emath::Numeric + std::fmt::Display + std::str::FromStr>(
        ctx: &egui::Context,
        value: &mut T,
        events: Vec<egui::Event>,
    ) -> (egui::Id, bool, bool) {
        let mut result = None;
        ctx.run_ui(
            egui::RawInput {
                focused: true,
                events,
                ..Default::default()
            },
            |ui| {
                super::super::numeric::form_scope(ui, |ui| {
                    let response = ui.add(Quantity::new(value).unit("m"));
                    let enabled = super::super::numeric::form_valid(ctx);
                    let action =
                        super::super::action(ui, "Create", super::super::Action::Primary, enabled);
                    result = Some((response.id, response.changed(), action.enabled()));
                });
            },
        )
        .drop_without_applying_deltas();
        result.unwrap()
    }
    fn replace(text: &str) -> Vec<egui::Event> {
        vec![
            key(egui::Key::A, egui::Modifiers::COMMAND),
            egui::Event::Text(text.into()),
        ]
    }
    #[test]
    fn form_number_drafts_validate_before_submit_and_commit_only_complete_values() {
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        let mut value = 2.5f64;
        let (id, _, _) = frame(&ctx, &mut value, vec![]);
        ctx.memory_mut(|memory| memory.request_focus(id));
        frame(&ctx, &mut value, vec![]);
        let (_, changed, enabled) = frame(&ctx, &mut value, replace("9.81 / 2"));
        assert!(enabled);
        assert!(!changed);
        assert_eq!(value, 2.5, "Typing cannot change the form's numeric value");
        let (_, changed, _) = frame(
            &ctx,
            &mut value,
            vec![key(egui::Key::Enter, egui::Modifiers::NONE)],
        );
        assert!(changed);
        assert_eq!(value, 4.905);
        assert!(
            !ctx.input(|input| input.key_pressed(egui::Key::Enter)),
            "numeric commit must not also trigger root navigation"
        );
        ctx.memory_mut(|memory| memory.request_focus(id));
        frame(&ctx, &mut value, vec![]);
        let (_, _, enabled) = frame(&ctx, &mut value, replace("1 / 0"));
        assert!(
            !enabled,
            "An invalid draft must disable submission immediately"
        );
        frame(
            &ctx,
            &mut value,
            vec![key(egui::Key::Enter, egui::Modifiers::NONE)],
        );
        assert_eq!(value, 4.905);
        let (_, _, enabled) = frame(
            &ctx,
            &mut value,
            vec![key(egui::Key::Escape, egui::Modifiers::NONE)],
        );
        assert!(enabled);
        assert_eq!(value, 4.905);
        assert!(
            !ctx.input(|input| input.key_pressed(egui::Key::Escape)),
            "cancelling a field must not also close its containing form"
        );
        ctx.memory_mut(|memory| memory.surrender_focus(id));
        frame(&ctx, &mut value, vec![]);
        assert_eq!(
            value, 4.905,
            "Inactive display formatting must preserve precision"
        );
    }
    #[test]
    fn integer_form_preserves_large_exact_values_and_keeps_overflow_invalid() {
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        let mut value = 1u64;
        let (id, _, _) = frame(&ctx, &mut value, vec![]);
        ctx.memory_mut(|memory| memory.request_focus(id));
        frame(&ctx, &mut value, vec![]);
        frame(&ctx, &mut value, replace("18446744073709551615"));
        frame(
            &ctx,
            &mut value,
            vec![key(egui::Key::Enter, egui::Modifiers::NONE)],
        );
        assert_eq!(value, u64::MAX);
        ctx.memory_mut(|memory| memory.request_focus(id));
        frame(&ctx, &mut value, vec![]);
        assert!(!frame(&ctx, &mut value, replace("18446744073709551616")).2);
        assert!(!frame(&ctx, &mut value, vec![]).2);
        assert_eq!(value, u64::MAX);
    }
}
