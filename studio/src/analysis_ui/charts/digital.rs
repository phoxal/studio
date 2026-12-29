//! Plot binary signals on separate tracks with the same time coordinates as the scalar charts.
use super::{
    Chart, Pos2, RangeInclusive, Series, StateLabels, Stroke, egui, series_readout, theme,
};

#[derive(Debug, PartialEq, Eq)]
struct Span {
    start: u64,
    end: u64,
    high: bool,
}

fn spans(series: &Series<'_>, steps: &[u64], time: &RangeInclusive<u64>) -> Vec<Span> {
    let first = steps
        .partition_point(|step| *step <= *time.start())
        .saturating_sub(1);
    let end = steps.partition_point(|step| *step <= *time.end());
    let mut point = series
        .points
        .partition_point(|point| point.time < steps[first]);
    let mut spans: Vec<Span> = Vec::new();
    for index in first..end {
        let step = steps[index];
        while series
            .points
            .get(point)
            .is_some_and(|point| point.time < step)
        {
            point += 1;
        }
        let Some(value) = series
            .points
            .get(point)
            .filter(|point| point.time == step)
            .and_then(super::Point::value)
        else {
            continue;
        };
        let start = step.max(*time.start());
        let end = steps
            .get(index + 1)
            .copied()
            .unwrap_or(*time.end())
            .min(*time.end());
        let high = value > 0.;
        if let Some(previous) = spans.last_mut()
            && previous.end == start
            && previous.high == high
        {
            previous.end = end;
        } else {
            spans.push(Span { start, end, high });
        }
    }
    spans
}

pub(super) fn draw_tracks(
    ui: &mut egui::Ui,
    chart: &Chart<'_>,
    states: StateLabels,
    bounds: (egui::Rect, egui::Rect),
    window: (&RangeInclusive<u64>, &[u64]),
    current: u64,
    x: impl Fn(u64) -> f32,
) {
    let (outer, plot) = bounds;
    let (time, steps) = window;
    let height = plot.height() / chart.series.len() as f32;
    let painter = ui.painter().with_clip_rect(outer);
    let font = egui::TextStyle::Small.resolve(ui.style());
    let pixel = 1. / ui.ctx().pixels_per_point();
    for (index, series) in chart.series.iter().enumerate() {
        let top = plot.top() + index as f32 * height;
        let rect = egui::Rect::from_min_max(
            Pos2::new(plot.left(), top),
            Pos2::new(plot.right(), top + height),
        )
        .shrink2(egui::vec2(0., 5.));
        let high = rect.center().y - 9.;
        let low = rect.center().y + 9.;
        let readout = egui::Rect::from_min_max(
            Pos2::new(outer.left(), rect.top()),
            Pos2::new(rect.left() - 8., rect.bottom()),
        );
        let mut labels = ui.new_child(
            egui::UiBuilder::new()
                .id_salt(("digital-track", index))
                .max_rect(readout)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        labels.set_clip_rect(readout.intersect(ui.clip_rect()));
        if !series.label.is_empty() {
            labels.label(series.label);
        }
        series_readout(&mut labels, series, current, Some(states), false);
        let axis = Stroke::new(1., theme::DIVIDER.color().gamma_multiply(0.6));
        for (y, state) in [(high, states.high), (low, states.low)] {
            painter.hline(rect.x_range(), y, axis);
            painter.text(
                Pos2::new(rect.right() + 5., y),
                egui::Align2::LEFT_CENTER,
                state,
                font.clone(),
                theme::SECONDARY.color(),
            );
        }
        let line = |high_state| if high_state { high } else { low };
        let track = painter.with_clip_rect(rect.expand2(egui::vec2(0., 2.)));
        for span in spans(series, steps, time) {
            let left = x(span.start);
            let right = x(span.end).max(left + pixel);
            // Keep a brief state visible when it falls below one pixel. The upper
            // and lower lines preserve both states without averaging them together.
            let y = line(span.high);
            track.rect_filled(
                egui::Rect::from_min_max(
                    Pos2::new(left.min(rect.right() - pixel), y - 1.),
                    Pos2::new(right.min(rect.right()), y + 1.),
                ),
                0.,
                series.color,
            );
        }
        if time.contains(&current)
            && let Some(value) = series.at(current).and_then(super::Point::value)
        {
            painter.circle_filled(
                Pos2::new(x(current), line(value > 0.)),
                4.,
                theme::CANVAS.color(),
            );
            painter.circle_filled(Pos2::new(x(current), line(value > 0.)), 3., series.color);
        }
        if index + 1 < chart.series.len() {
            painter.hline(
                outer.x_range(),
                top + height,
                Stroke::new(1., theme::DIVIDER.color().gamma_multiply(0.55)),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis_ui::charts::Point;
    use crate::run_observation::{Reading, Signal};
    use phoxal::physical::Validity;

    #[test]
    fn digital_spans_keep_pulses_and_gaps_at_exact_step_boundaries() {
        let samples = [
            (2, 1., None),
            (4, 0., None),
            (6, 1., None),
            (10, 1., Some(Validity::Expired)),
            (12, 0., None),
            (14, 1., None),
        ];
        let signals: Vec<_> = samples
            .iter()
            .map(|&(time_ns, value, validity)| Signal {
                entity: "light".into(),
                group: crate::run_observation::SignalGroup::Motion,

                label: "Light emitted (0 or 1)".into(),
                value,
                reading: validity.map(|validity| Reading { time_ns, validity }),
            })
            .collect();
        let steps = [0, 2, 4, 6, 8, 10, 12, 14];
        let series = Series {
            label: "Emitted",
            color: theme::ACCENT.color(),
            points: samples
                .iter()
                .zip(&signals)
                .map(|(&(time, _, _), signal)| Point {
                    frame: steps.binary_search(&time).unwrap(),
                    time,
                    value: signal.value,
                    reading: signal.reading.as_ref(),
                })
                .collect(),
        };
        let span = |start, end, high| Span { start, end, high };
        assert_eq!(
            spans(&series, &steps, &(3..=13)),
            [
                span(3, 4, true),
                span(4, 6, false),
                span(6, 8, true),
                span(12, 13, false)
            ]
        );
        let full = spans(&series, &steps, &(0..=14));
        assert_eq!(full.first(), Some(&span(2, 4, true)));
        assert_eq!(full.last(), Some(&span(14, 14, true)));
    }
}
