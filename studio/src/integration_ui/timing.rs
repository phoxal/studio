//! Human-readable diagnostics for authored timing in the selected simulation context.
use crate::{
    app::Editor,
    construction::Fields,
    resources::SamplingTiming,
    source::{Environment, Kind},
    ui::{quantity, theme, widgets},
};
use bevy_egui::egui;

#[derive(Clone, Copy, Debug)]
pub(crate) struct Context {
    pub(crate) step_ns: u64,
    world: &'static str,
}

impl Context {
    pub(crate) fn for_editor(editor: &Editor) -> Self {
        let Some(root) = &editor.resolved else {
            return Self::default_preview();
        };
        root.world
            .as_ref()
            .map_or_else(Self::default_preview, |world| Self {
                step_ns: world.environment.step_ns,
                world: if crate::try_system::owns_session(editor) {
                    "the simulation preview"
                } else if root.root().kind() == Kind::Scenario {
                    "Scenario"
                } else {
                    "Scene"
                },
            })
    }

    fn default_preview() -> Self {
        Self {
            step_ns: Environment::DEFAULT_SCENE_STEP_NS,
            world: "the simulation preview",
        }
    }

    pub(crate) fn period_problem(self, period_ns: u64) -> Option<String> {
        let timing = SamplingTiming {
            period_ns,
            delay_ns: None,
            step_ns: self.step_ns,
        };
        (!timing.period_aligned()).then(|| {
            format!(
                "Sample period is {}. Use a positive multiple of the {} physics step in {}.",
                display_ms(period_ns),
                display_ms(self.step_ns),
                self.world
            )
        })
    }

    pub(crate) fn delay_problem(self, delay_ns: u64) -> Option<String> {
        let timing = SamplingTiming {
            period_ns: self.step_ns,
            delay_ns: Some(delay_ns),
            step_ns: self.step_ns,
        };
        (!timing.delay_aligned()).then(|| {
            format!(
                "Delivery delay is {}. Use whole {} physics steps in {}.",
                display_ms(delay_ns),
                display_ms(self.step_ns),
                self.world,
            )
        })
    }

    pub(crate) fn rule(self) -> String {
        format!(
            "{} physics step in {}. Use whole steps for sampling and delivery. A delivery delay can be zero.",
            display_ms(self.step_ns),
            self.world
        )
    }
}

fn display_ms(ns: u64) -> String {
    format!("{}\u{a0}ms", quantity::milliseconds(ns))
}

pub(crate) fn values(ui: &mut egui::Ui, timing: SamplingTiming) {
    for (label, value) in mismatches(timing) {
        ui.label(format!("{label} is {}.", display_ms(value)));
    }
}

fn mismatches(timing: SamplingTiming) -> impl Iterator<Item = (&'static str, u64)> {
    [
        (!timing.period_aligned()).then_some(("Sample period", timing.period_ns)),
        timing
            .delay_ns
            .filter(|_| !timing.delay_aligned())
            .map(|delay| ("Delivery delay", delay)),
    ]
    .into_iter()
    .flatten()
}

pub(crate) fn mismatch_summary(timing: SamplingTiming) -> String {
    mismatches(timing)
        .map(|(label, value)| format!("{label} {}", display_ms(value)))
        .collect::<Vec<_>>()
        .join(" · ")
}

fn nearest_multiple(value: u64, step: u64, min: u64, max: u64) -> Option<u64> {
    if step == 0 || min > max || ((min..=max).contains(&value) && value.is_multiple_of(step)) {
        return None;
    }
    let first = min.div_ceil(step);
    let last = max / step;
    if first > last {
        return None;
    }
    let remainder = value % step;
    let rounded = value / step + u64::from(remainder >= step - remainder);
    let suggested = rounded.clamp(first, last) * step;
    // The timing field uses millisecond decimal entry. Offer only values it can retain exactly.
    let displayed_ms = quantity::milliseconds(suggested).parse::<f64>().ok()?;
    ((displayed_ms * 1_000_000.).round() as u64 == suggested).then_some(suggested)
}

pub(crate) fn sample_fields(
    ui: &mut egui::Ui,
    fields: &mut Fields,
    [period, maximum_age]: [&str; 2],
    period_ns: &mut u64,
    maximum_age_ns: &mut u64,
    delay_ns: u64,
    context: Context,
) -> bool {
    *period_ns = fields.duration_ms(ui, period, "Sample period", *period_ns, false);
    *maximum_age_ns = fields.duration_ms(
        ui,
        maximum_age,
        "Maximum sample age",
        *maximum_age_ns,
        false,
    );
    if let Some(message) = context.period_problem(*period_ns) {
        ui.colored_label(theme::WARNING.color(), message);
        // A shorter period must still keep the pending measurement queue below 32 periods.
        let minimum_period = delay_ns / 32 + 1;
        if let Some(suggestion) =
            nearest_multiple(*period_ns, context.step_ns, minimum_period, *maximum_age_ns)
        {
            if suggest(ui, fields, period, "sample period", suggestion) {
                *period_ns = suggestion;
            }
        } else if *maximum_age_ns < context.step_ns {
            ui.weak("Increase the maximum sample age to at least one physics step to use a compatible period.");
        }
    }
    if *maximum_age_ns < *period_ns {
        ui.colored_label(
            theme::ERROR.color(),
            "Maximum sample age must be at least one sample period.",
        );
    }
    *period_ns > 0 && *maximum_age_ns >= *period_ns
}

pub(crate) fn delivery_delay(
    ui: &mut egui::Ui,
    fields: &mut Fields,
    key: &str,
    delay_ns: u64,
    period_ns: u64,
    age_ns: u64,
    context: Context,
) -> u64 {
    let delay = fields.duration_ms(ui, key, "Delivery delay", delay_ns, true);
    if let Some(message) = context.delay_problem(delay) {
        ui.colored_label(theme::WARNING.color(), message);
        if period_ns > 0
            && age_ns > 0
            && let Some(suggestion) =
                nearest_multiple(delay, context.step_ns, 0, delay_limit(period_ns, age_ns))
            && suggest(ui, fields, key, "delivery delay", suggestion)
        {
            return suggestion;
        }
    }
    delay
}

fn delay_limit(period_ns: u64, age_ns: u64) -> u64 {
    (age_ns - 1).min(period_ns.checked_mul(32).map_or(u64::MAX, |end| end - 1))
}

fn suggest(ui: &mut egui::Ui, fields: &mut Fields, key: &str, field: &str, value: u64) -> bool {
    let label = format!("Set {field} to {}", display_ms(value));
    if widgets::action(ui, &label, widgets::Action::Ordinary, true).clicked() {
        fields.suggest_duration_ms(key, value);
        ui.ctx().request_repaint();
        return true;
    }
    false
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Focus {
    Period,
    DeliveryDelay,
}

#[derive(Clone, Copy)]
pub(crate) struct Review {
    pub context: Context,
    pub focus: Option<Focus>,
}

impl Review {
    pub fn new(context: Context, timing: SamplingTiming) -> Self {
        Self {
            context: Context {
                step_ns: timing.step_ns,
                ..context
            },
            focus: Some(if timing.period_aligned() {
                Focus::DeliveryDelay
            } else {
                Focus::Period
            }),
        }
    }

    pub fn take_focus(&mut self, ui: &egui::Ui) -> Option<Focus> {
        // A repair opened from transport can render once before the next frame reserves its dock.
        if self.focus.is_some() && !crate::ui::panels::properties_body_settled(ui) {
            ui.ctx().request_repaint();
            return None;
        }
        self.focus.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timing_suggestions_respect_grid_and_existing_limits() {
        let ms = 1_000_000;
        assert_eq!(nearest_multiple(3 * ms, 2 * ms, 1, 8 * ms), Some(4 * ms));
        assert_eq!(nearest_multiple(3 * ms, 2 * ms, 1, 3 * ms), Some(2 * ms));
        assert_eq!(nearest_multiple(3 * ms, 4 * ms, 1, 3 * ms), None);
        assert_eq!(nearest_multiple(ms, 4 * ms, 0, 3 * ms), Some(0));
        assert_eq!(nearest_multiple(3 * ms, 4 * ms, 0, 7 * ms), Some(4 * ms));
        assert_eq!(nearest_multiple(4 * ms, 4 * ms, 0, 7 * ms), None);
        assert_eq!(nearest_multiple(4 * ms, 0, 0, 7 * ms), None);
        assert_eq!(nearest_multiple(500_001, 500_000, 1, ms), Some(500_000));
        assert_eq!(nearest_multiple(u64::MAX, 2, 1, u64::MAX), None);
        assert_eq!(delay_limit(ms, 40 * ms), 32 * ms - 1);
        assert_eq!(delay_limit(ms, 3 * ms), 3 * ms - 1);
        assert_eq!(delay_limit(u64::MAX, u64::MAX), u64::MAX - 1);
    }
}
