//! One exact-entry and scrub interaction for authored quantities and live controls.
use super::*;
use std::ops::RangeInclusive;
#[derive(Clone)]
pub struct Spec<'a> {
    pub unit: &'a str,
    pub show_unit: bool,
    pub step: f64,
    pub scrub_points_per_step: f64,
    pub precision: usize,
    pub trim_trailing_zeros: bool,
    pub(crate) round_coordinate: bool,
    pub integer: bool,
    pub hard_range: Option<RangeInclusive<f64>>,
    pub soft_range: Option<RangeInclusive<f64>>,
    pub default: Option<f64>,
}
impl<'a> Spec<'a> {
    pub fn new(unit: &'a str, step: f64) -> Self {
        Self {
            unit,
            show_unit: false,
            step,
            scrub_points_per_step: 1.,
            precision: 2,
            trim_trailing_zeros: false,
            round_coordinate: false,
            integer: false,
            hard_range: None,
            soft_range: None,
            default: None,
        }
    }
    pub(crate) fn for_geometry(ctx: &egui::Context, unit: &'a str, step: f64) -> Self {
        let mut spec = Self::new(unit, step);
        if let Some(decimals) = crate::ui::quantity::geometry_decimals(ctx, unit) {
            spec.precision = decimals;
            spec.trim_trailing_zeros = true;
        }
        spec
    }
    pub fn parse(&self, text: &str) -> Result<f64, String> {
        let value = crate::ui::quantity::parse(text, self.unit)?;
        if self.integer && value.fract() != 0. {
            return Err("Enter a whole number".into());
        }
        if let Some(range) = &self.hard_range
            && !range.contains(&value)
        {
            if value <= 0. && *range.start() == f64::MIN_POSITIVE {
                return Err("Use a positive value".into());
            }
            return Err(self.range_help().unwrap());
        }
        Ok(value)
    }
    fn display(&self, value: f64) -> String {
        use crate::ui::quantity;
        if self.round_coordinate {
            quantity::coordinate(value, self.precision)
        } else if self.trim_trailing_zeros {
            quantity::compact_trimmed(value, self.precision)
        } else {
            quantity::compact(value, self.precision)
        }
    }
    fn range_help(&self) -> Option<String> {
        let range = self.hard_range.as_ref()?;
        let upper = crate::ui::quantity::compact(*range.end(), 2);
        let suffix = if self.unit.is_empty() {
            String::new()
        } else {
            format!(" {}", crate::ui::quantity::symbol(self.unit))
        };
        Some(
            if *range.start() == f64::from_bits(1) && *range.end() == f64::MAX {
                "Use a positive value".into()
            } else if *range.start() == f64::MIN_POSITIVE {
                match self.unit {
                    "rad" if *range.end() == std::f64::consts::TAU => {
                        "Use an angle above zero and up to 2π radians".into()
                    }
                    "deg" if *range.end() == 360. => {
                        "Use an angle above zero and up to 360°".into()
                    }
                    _ => format!("Use a positive value up to {upper}{suffix}"),
                }
            } else {
                format!(
                    "Range {} to {}{suffix}",
                    crate::ui::quantity::compact(*range.start(), 2).trim_end_matches(".00"),
                    upper.trim_end_matches(".00")
                )
            },
        )
    }
}
#[derive(Default)]
pub struct Edit {
    pub response: Option<egui::Response>,
    pub changed: bool,
    pub focused: Option<egui::Id>,
    pub started: bool,
    pub apply: bool,
    pub cancel: bool,
    pub dragging: bool,
    pub drag_started: bool,
    pub drag_stopped: bool,
}
impl Edit {
    pub fn merge(&mut self, other: Self) {
        self.response = other.response.or(self.response.take());
        self.changed |= other.changed;
        self.focused = other.focused.or(self.focused);
        self.started |= other.started;
        self.apply |= other.apply;
        self.cancel |= other.cancel;
        self.dragging |= other.dragging;
        self.drag_started |= other.drag_started;
        self.drag_stopped |= other.drag_stopped;
    }
}
#[derive(Clone, Default)]
struct Scrub {
    original: String,
    delta: f64,
    last_x: f32,
    moved: bool,
}

fn scrub_handle(
    ui: &mut egui::Ui,
    response: &egui::Response,
    key: egui::Id,
    text: &mut String,
    spec: &Spec<'_>,
    edit: &mut Edit,
) {
    let (press, pointer, down, fine, escape) = ui.input(|input| {
        // A quick drag can deliver the press, motion and release in the same frame.
        let press = input.events.iter().find_map(|event| match event {
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                ..
            } => Some(*pos),
            _ => None,
        });
        (
            press,
            input.pointer.interact_pos(),
            input.pointer.primary_down(),
            input.modifiers.shift && !spec.integer,
            input.key_pressed(egui::Key::Escape) || !input.focused,
        )
    });
    let start = press.filter(|point| {
        response.enabled()
            && response.interact_rect.contains(*point)
            && ui.ctx().layer_id_at(*point) == Some(response.layer_id)
    });
    let scrub = ui.ctx().data_mut(|data| data.remove_temp::<Scrub>(key));
    let Some(mut scrub) = start
        .map(|point| Scrub {
            original: text.clone(),
            last_x: point.x,
            ..Default::default()
        })
        .or(scrub)
    else {
        return;
    };
    if escape || !response.enabled() {
        if scrub.moved {
            *text = scrub.original;
            ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
            edit.cancel = true;
        }
        return;
    }
    if let Some(point) = pointer {
        let delta = point.x - scrub.last_x;
        if delta != 0. && (scrub.moved || delta.abs() >= 3.) {
            edit.started = !scrub.moved;
            edit.drag_started = !scrub.moved;
            scrub.moved = true;
            scrub.last_x = point.x;
            let sensitivity = if fine { 0.1 } else { 1. };
            scrub.delta += f64::from(delta) * spec.step * sensitivity / spec.scrub_points_per_step;
            if let Ok(initial) = spec.parse(&scrub.original) {
                let mut value = initial + scrub.delta;
                if spec.integer {
                    value = value.round();
                }
                if let Some(range) = &spec.hard_range {
                    value = value.clamp(*range.start(), *range.end());
                }
                if value.is_finite() {
                    *text = value.to_string();
                    edit.changed = true;
                }
            }
        }
    }
    if down {
        edit.dragging = scrub.moved;
        ui.ctx().data_mut(|data| data.insert_temp(key, scrub));
    } else {
        edit.drag_stopped = scrub.moved;
        edit.apply = scrub.moved;
    }
}

pub fn show(
    ui: &mut egui::Ui,
    id: egui::Id,
    label: &str,
    axis: Option<(&str, egui::Color32)>,
    text: &mut String,
    spec: &Spec<'_>,
    width: f32,
) -> Edit {
    let mut edit = Edit::default();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x=4.;
        let reset_width=if spec.default.is_some_and(|default|spec.parse(text).is_ok_and(|value|value!=default)) {ui.spacing().interact_size.y.max(30.)+4.}else{0.};
        let field_width = width - reset_width;
        let unit = if spec.show_unit { crate::ui::quantity::symbol(spec.unit) } else { "" };
        let mut original = String::new();
        let mut shown = String::new();
        let response = quantity::field(ui, unit, Some(field_width), field_width, |ui, _| {
            ui.spacing_mut().item_spacing.x = 4.;
            ui.spacing_mut().interact_size.x = 0.;
            let handle_width = axis.map_or(16., |(name, _)| ui.painter().layout_no_wrap(name.into(), egui::FontId::proportional(12.), theme::SECONDARY.color()).size().x.max(16.));
            let (_,rect)=ui.allocate_space(egui::vec2(handle_width, ui.spacing().interact_size.y));
            let drag=ui.interact(rect,id.with("scrub-handle"),egui::Sense::click_and_drag());
            if let Some((axis,color))=axis {ui.painter().text(rect.center(),egui::Align2::CENTER_CENTER,axis,egui::FontId::proportional(12.),color);}else {
                for x in [-2.,2.] {for y in [-4.,0.,4.] {ui.painter().circle_filled(rect.center()+egui::vec2(x,y),1.,theme::SECONDARY.color());}}
            }
            let drag=drag.on_hover_cursor(egui::CursorIcon::ResizeHorizontal).on_hover_text(format!("Drag {label} horizontally to adjust. Hold Shift for fine control. Click the number for exact entry or expressions."));
            drag.widget_info(||egui::WidgetInfo::labeled(egui::WidgetType::Button,ui.is_enabled(),format!("Scrub {label}")));
            scrub_handle(ui, &drag, id.with("scrub"), text, spec, &mut edit);
            original.clone_from(text);
            let focused=ui.memory(|memory|memory.has_focus(id));
            let plain=text.trim().parse::<f64>().ok().filter(|value|value.is_finite());
            shown=if focused {text.clone()}else{plain.map(|value|spec.display(value)).unwrap_or_else(||text.clone())};
            ui.add(
                egui::TextEdit::singleline(&mut shown)
                    .vertical_align(egui::Align::Center)
                    .id(id)
                    .frame(egui::Frame::NONE)
                    .desired_width(ui.available_width())
                    .margin(egui::Margin::ZERO),
            )
        });
        response.widget_info(||egui::WidgetInfo::labeled(egui::WidgetType::TextEdit,ui.is_enabled(),label));
        let mut help = Vec::new();
        if !spec.unit.is_empty() {help.push(crate::ui::quantity::symbol(spec.unit).to_owned());}
        if spec.hard_range.as_ref().is_some_and(|range| *range.start()==f64::MIN_POSITIVE && *range.end()==1e12) {
            help.push("Use a positive value".into());
        } else if let Some(range)=spec.range_help() {
            help.push(range);
        }
        help.push(format!("Enter applies the value. Escape cancels. Up and Down adjust by {}. Hold Shift for finer changes.",spec.step));
        ui.ctx().accesskit_node_builder(response.id,|node|node.set_description(help.join(". ")));
        if response.changed() {*text=shown;edit.changed=true;}else{*text=original;}
        if response.has_focus() || response.lost_focus() {
            edit.focused=Some(response.id);
            edit.apply|=ui.input_mut(|input|input.consume_key(egui::Modifiers::NONE,egui::Key::Enter));
            edit.cancel|=ui.input_mut(|input|input.consume_key(egui::Modifiers::NONE,egui::Key::Escape));
            let delta=ui.input_mut(|input|if input.consume_key(egui::Modifiers::NONE,egui::Key::ArrowUp){spec.step}else if input.consume_key(egui::Modifiers::NONE,egui::Key::ArrowDown){-spec.step}else{0.});
            if delta!=0. && let Ok(value)=spec.parse(text) {
                let value=value+delta;
                if spec.hard_range.as_ref().is_none_or(|range|range.contains(&value)) {*text=value.to_string();edit.changed=true;}
            }
        }
        edit.started|=response.gained_focus();
        edit.response=Some(response.clone());
        if spec.parse(text).is_err() {ui.painter().rect_stroke(response.rect,theme::FIELD_RADIUS,egui::Stroke::new(1.,theme::ERROR.color()),egui::StrokeKind::Inside);}
        if let Some(default)=spec.default && spec.parse(text).is_ok_and(|value|value!=default) && button::toolbar_icon(ui,Icon::Reset,"Reset value","Reset to the default value",None,true).clicked() {*text=default.to_string();edit.changed=true;edit.apply=true;}
    });
    if let Some(range) = &spec.soft_range {
        let original = text.clone();
        let mut value = spec.parse(text).unwrap_or(*range.start());
        let response = ui
            .scope(|ui| {
                ui.spacing_mut().slider_width = ui.available_width();
                ui.add(
                    egui::Slider::new(&mut value, range.clone())
                        .show_value(false)
                        .clamping(egui::SliderClamping::Never),
                )
            })
            .inner;
        response.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::WidgetType::Slider,
                ui.is_enabled(),
                format!("{label} range"),
            )
        });
        let key = id.with("slider-scrub");
        if response.drag_started() {
            ui.ctx().data_mut(|data| {
                data.insert_temp(
                    key,
                    Scrub {
                        original: original.clone(),
                        ..Default::default()
                    },
                );
                data.insert_temp(egui::Id::new("numeric-scrubbing"), true);
            });
        }
        let cancel = ui.input(|input| input.key_pressed(egui::Key::Escape) || !input.focused)
            && ui.ctx().data(|data| data.get_temp::<Scrub>(key)).is_some();
        if cancel {
            ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
            if let Some(scrub) = ui.ctx().data_mut(|data| data.remove_temp::<Scrub>(key)) {
                *text = scrub.original;
            }
            edit.cancel = true;
            edit.apply = false;
            edit.dragging = false;
            ui.ctx()
                .data_mut(|data| data.insert_temp(egui::Id::new("numeric-scrubbing"), false));
        } else {
            if response.changed() {
                *text = value.to_string();
                edit.changed = true;
            }
            edit.started |= response.drag_started();
            edit.drag_started |= response.drag_started();
            edit.dragging |= response.dragged();
            edit.drag_stopped |= response.drag_stopped();
            if response.drag_stopped() {
                edit.apply |= ui
                    .ctx()
                    .data_mut(|data| data.remove_temp::<Scrub>(key))
                    .is_some();
                ui.ctx()
                    .data_mut(|data| data.insert_temp(egui::Id::new("numeric-scrubbing"), false));
            } else {
                edit.apply |= response.changed() && !response.dragged();
            }
        }
        ui.horizontal(|ui| {
            ui.small(format!("{}{}", range.start(), spec.unit));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.small(format!("{}{}", range.end(), spec.unit));
            });
        });
    }
    edit
}

#[derive(Clone, Default)]
struct FormValidation {
    valid: bool,
}
pub(crate) fn form_scope<R>(ui: &mut egui::Ui, contents: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let key = egui::Id::new("numeric-form-validation");
    let previous = ui
        .ctx()
        .data_mut(|data| data.remove_temp::<FormValidation>(key));
    ui.ctx()
        .data_mut(|data| data.insert_temp(key, FormValidation { valid: true }));
    let result = contents(ui);
    ui.ctx().data_mut(|data| {
        data.remove_temp::<FormValidation>(key);
        if let Some(previous) = previous {
            data.insert_temp(key, previous);
        }
    });
    result
}
pub(crate) fn form_valid(ctx: &egui::Context) -> bool {
    ctx.data(|data| data.get_temp::<FormValidation>(egui::Id::new("numeric-form-validation")))
        .is_none_or(|state| state.valid)
}
pub(crate) fn invalidate_form(ctx: &egui::Context) {
    let key = egui::Id::new("numeric-form-validation");
    ctx.data_mut(|data| {
        if data.get_temp::<FormValidation>(key).is_some() {
            data.insert_temp(key, FormValidation { valid: false });
        }
    });
}
