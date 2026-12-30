mod digital;

use std::{collections::BTreeMap, ops::RangeInclusive};

use super::{Pin, SignalKey};
use bevy_egui::egui::{self, Align2, Color32, Pos2, Stroke};
use phoxal::physical::Validity;

use crate::run_observation::{Frame, Reading};
use crate::ui::{quantity::simulation_seconds, theme, widgets};

struct Point<'a> {
    frame: usize,
    time: u64,
    value: f64,
    reading: Option<&'a Reading>,
}

impl Point<'_> {
    fn value(&self) -> Option<f64> {
        self.reading
            .is_none_or(|reading| reading.validity == Validity::Fresh)
            .then_some(self.value)
            .filter(|value| value.is_finite())
    }
}

struct Series<'a> {
    label: &'a str,
    points: Vec<Point<'a>>,
    color: Color32,
}

impl Series<'_> {
    fn at(&self, time: u64) -> Option<&Point<'_>> {
        let index = self.points.partition_point(|point| point.time < time);
        self.points.get(index).filter(|point| point.time == time)
    }
}

struct Chart<'a> {
    title: &'a str,
    series: Vec<Series<'a>>,
    states: Option<StateLabels>,
    pin: Option<&'a Pin>,
}

#[derive(Clone, Copy)]
struct StateLabels {
    high: &'static str,
    low: &'static str,
}

impl StateLabels {
    const ON_OFF: Self = Self {
        high: "On",
        low: "Off",
    };

    fn for_signal(label: &str) -> Self {
        match label {
            "Contact reading" => Self {
                high: "Contact",
                low: "Clear",
            },
            _ => Self::ON_OFF,
        }
    }
}

const TWO_SECONDS: u64 = 2_000_000_000;
const TWO_HUNDRED_MS: u64 = 200_000_000;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Zoom {
    #[default]
    Overview,
    TwoSeconds,
    TwoHundredMs,
    HalfRange,
    Span(u64),
}

impl Zoom {
    fn span(self, duration: u64) -> u64 {
        match self {
            Self::Span(ns) => ns.min(duration),
            Self::Overview => duration,
            Self::TwoSeconds => TWO_SECONDS,
            Self::TwoHundredMs => TWO_HUNDRED_MS,
            Self::HalfRange => duration / 2,
        }
    }

    fn choices(duration: u64) -> impl Iterator<Item = Self> {
        [Self::TwoSeconds, Self::TwoHundredMs, Self::HalfRange]
            .into_iter()
            .filter(move |zoom| {
                if *zoom == Self::HalfRange && duration > TWO_HUNDRED_MS {
                    return false;
                }
                let span = zoom.span(duration);
                span > 0 && span < duration
            })
    }

    fn presentation(self, recent_only: bool) -> (&'static str, &'static str) {
        match self {
            Self::Span(_) => ("Custom", "Custom time span"),
            Self::Overview if recent_only => (
                "Recent range",
                "Show all steps still held in Studio’s recent capture.",
            ),
            Self::Overview => ("Full run", "Show the entire captured run."),
            Self::TwoSeconds => ("2 s", "Show two seconds around the latest sample."),
            Self::TwoHundredMs => ("200 ms", "Show 200 milliseconds around the latest sample."),
            Self::HalfRange => (
                "Half range",
                "Show half the captured time around the latest sample.",
            ),
        }
    }
}

#[derive(Clone, Default)]
pub(crate) struct TimelineWindow {
    zoom: Zoom,
    compact: bool,
    fit_values: bool,
    // A fractional offset retains small trackpad movements between frames.
    start: Option<f64>,
}

impl TimelineWindow {
    fn range(&self, start: u64, end: u64, current: u64) -> RangeInclusive<u64> {
        let duration = end - start;
        let span = self.zoom.span(duration);
        if span == 0 || span >= duration {
            return start..=end;
        }
        let last = duration - span;
        let left = self
            .start
            .map_or_else(
                || current.saturating_sub(span / 2).saturating_sub(start),
                |left| {
                    let offset = (left - start as f64).max(0.).round() as u64;
                    if offset >= last {
                        return last;
                    }
                    // Keep pointer motion fractional, but align the displayed window to
                    // readable time increments without losing the exact bounds of the live samples.
                    let resolution = (span / 200).clamp(1, 1_000_000);
                    let quantum = 10_u64.pow(resolution.ilog10());
                    (offset.saturating_add(quantum / 2) / quantum) * quantum
                },
            )
            .min(last)
            + start;
        left..=left + span
    }

    fn pan(&mut self, bounds: RangeInclusive<u64>, visible: RangeInclusive<u64>, pan: Pan) {
        let duration = bounds.end() - bounds.start();
        if duration <= 1 {
            return;
        }
        let visible_span = visible.end() - visible.start();
        let left = if visible_span == duration {
            // A full overview has no room to move. Enter detail around the gesture.
            self.zoom = Zoom::choices(duration).next().unwrap_or_default();
            *visible.start() as f64 + pan.anchor * (visible_span - self.zoom.span(duration)) as f64
        } else {
            self.start.unwrap_or(*visible.start() as f64)
        };
        self.start = Some({
            let lower = *bounds.start() as f64;
            let span = self.zoom.span(duration);
            let upper = (bounds.end() - span) as f64;
            (left.clamp(lower, upper) - pan.delta * span as f64).clamp(lower, upper)
        });
    }
}

struct Pan {
    anchor: f64,
    delta: f64,
}

pub(crate) fn signals<'a>(
    ui: &mut egui::Ui,
    frames: impl IntoIterator<Item = &'a Frame>,
    scope: &str,
    cursor: Option<u64>,
    large: bool,
    window: &mut TimelineWindow,
) {
    if scope.is_empty() {
        ui.weak("Select a Solid or capability to see its signals.");
        return;
    }
    let mut series = BTreeMap::<&str, Vec<Point<'_>>>::new();
    let mut step_times = Vec::new();
    let mut frames = frames.into_iter().peekable();
    let recent_only = frames
        .peek()
        .and_then(|frame| frame.step)
        .is_some_and(|step| step > 1);
    for (index, frame) in frames.enumerate() {
        step_times.push(frame.time_ns);
        for signal in frame.signals.iter().filter(|signal| signal.entity == scope) {
            series.entry(&signal.label).or_default().push(Point {
                frame: index,
                time: frame.time_ns,
                value: signal.value,
                reading: signal.reading.as_ref(),
            });
        }
    }
    if series.is_empty() {
        ui.weak("No signals were captured for this selection.");
        return;
    }
    let mut charts = Vec::new();
    for (title, requested, applied) in [
        (
            "Joint speed (RPM)",
            "Requested speed (RPM)",
            "Joint speed (RPM)",
        ),
        (
            "Joint speed (m/s)",
            "Requested speed (m/s)",
            "Joint speed (m/s)",
        ),
        (
            "Torque (N·m)",
            "Requested torque (N·m)",
            "Applied torque (N·m)",
        ),
        ("Force (N)", "Requested force (N)", "Applied force (N)"),
    ] {
        if let Some(a) = series.remove(requested) {
            let mut traces = vec![Series {
                label: "Requested",
                points: a,
                color: theme::WARNING.color(),
            }];
            if let Some(b) = series.remove(applied) {
                traces.push(Series {
                    label: if title.starts_with("Joint speed") {
                        "Physical"
                    } else {
                        "Applied"
                    },
                    points: b,
                    color: theme::ACCENT.color(),
                });
            }
            charts.push(Chart {
                title,
                series: traces,
                states: None,
                pin: None,
            });
        }
    }
    let light: Vec<_> = [
        (
            "Light requested (0 or 1)",
            "Requested",
            theme::WARNING.color(),
        ),
        ("Light emitted (0 or 1)", "Emitted", theme::ACCENT.color()),
    ]
    .into_iter()
    .filter_map(|(key, label, color)| {
        series.remove(key).map(|points| Series {
            label,
            points,
            color,
        })
    })
    .collect();
    if !light.is_empty() {
        charts.push(Chart {
            title: "Light state",
            series: light,
            states: Some(StateLabels::ON_OFF),
            pin: None,
        });
    }
    // Put the output most users compare to the input before auxiliary measurements.
    for label in [
        "Joint speed (RPM)",
        "Joint speed (rad/s)",
        "Joint speed (m/s)",
    ] {
        if let Some(points) = series.remove(label) {
            charts.insert(
                0,
                Chart {
                    title: label,
                    series: vec![Series {
                        label: "",
                        points,
                        color: theme::ACCENT.color(),
                    }],
                    states: None,
                    pin: None,
                },
            );
            break;
        }
    }
    charts.extend(series.into_iter().map(|(title, points)| {
        let binary = title.strip_suffix(" (0 or 1)");
        Chart {
            title: binary.unwrap_or(title),
            series: vec![Series {
                label: "",
                points,
                color: theme::ACCENT.color(),
            }],
            states: binary.map(StateLabels::for_signal),
            pin: None,
        }
    }));
    render_timeline(ui, &charts, &step_times, recent_only, cursor, large, window);
}

pub(crate) fn pinned<'a>(
    ui: &mut egui::Ui,
    frames: impl IntoIterator<Item = &'a Frame>,
    pins: &'a [Pin],
    window: &mut TimelineWindow,
) -> Option<SignalKey> {
    if pins.is_empty() {
        return None;
    }
    let indices: BTreeMap<_, _> = pins
        .iter()
        .enumerate()
        .map(|(index, pin)| {
            let key = &pin.key;
            ((key.entity.as_str(), key.group, key.label.as_str()), index)
        })
        .collect();
    let mut points: Vec<_> = (0..pins.len()).map(|_| Vec::new()).collect();
    let mut step_times = Vec::new();
    let mut frames = frames.into_iter().peekable();
    let recent_only = frames
        .peek()
        .and_then(|frame| frame.step)
        .is_some_and(|step| step > 1);
    for (index, frame) in frames.enumerate() {
        step_times.push(frame.time_ns);
        for signal in &frame.signals {
            let key = (signal.entity.as_str(), signal.group, signal.label.as_str());
            if let Some(&slot) = indices.get(&key) {
                points[slot].push(Point {
                    frame: index,
                    time: frame.time_ns,
                    value: signal.value,
                    reading: signal.reading.as_ref(),
                });
            }
        }
    }
    let charts: Vec<_> = pins
        .iter()
        .zip(points)
        .map(|(pin, points)| Chart {
            title: &pin.key.label,
            series: vec![Series {
                label: "",
                points,
                color: theme::ACCENT.color(),
            }],
            states: pin
                .key
                .label
                .strip_suffix(" (0 or 1)")
                .map(StateLabels::for_signal),
            pin: Some(pin),
        })
        .collect();
    render_timeline(ui, &charts, &step_times, recent_only, None, true, window)
}

/// Plot typed Controller readings against their publication clock. Missing
/// fields retain their frame gaps, including when a command changes variant.
pub(crate) fn controller_charts(
    ui: &mut egui::Ui,
    fields: &BTreeMap<String, Vec<(u64, f64)>>,
    times: &[u64],
) {
    if fields.is_empty() || times.is_empty() {
        return;
    }
    let labels: Vec<_> = fields
        .keys()
        .map(|name| crate::ui::controller::display_name(name))
        .collect();
    let charts: Vec<_> = fields
        .values()
        .zip(&labels)
        .enumerate()
        .map(|(index, (samples, title))| {
            let points = samples
                .iter()
                .map(|&(time, value)| Point {
                    frame: times.partition_point(|t| *t < time),
                    time,
                    value,
                    reading: None,
                })
                .collect();
            Chart {
                title,
                series: vec![Series {
                    label: "",
                    points,
                    color: [
                        theme::ACCENT.color(),
                        theme::SUCCESS.color(),
                        theme::WARNING.color(),
                    ][index % 3],
                }],
                states: None,
                pin: None,
            }
        })
        .collect();
    let key = ui.id().with(("port-window", labels.as_slice()));
    let mut window = ui.data_mut(|d| d.get_temp::<TimelineWindow>(key).unwrap_or_default());
    window.compact = true;
    render_timeline(ui, &charts, times, true, None, true, &mut window);
    ui.data_mut(|d| d.insert_temp(key, window));
}

fn render_timeline(
    ui: &mut egui::Ui,
    charts: &[Chart<'_>],
    step_times: &[u64],
    recent_only: bool,
    cursor: Option<u64>,
    large: bool,
    window: &mut TimelineWindow,
) -> Option<SignalKey> {
    let start = step_times.first().copied().unwrap_or(0);
    let end = step_times.last().copied().unwrap_or(start);
    let current = cursor.unwrap_or(end).clamp(start, end);
    let duration = end - start;
    if !matches!(window.zoom, Zoom::Overview | Zoom::Span(_))
        && !Zoom::choices(duration).any(|zoom| window.zoom == zoom)
    {
        let zoom = if window.zoom == Zoom::HalfRange && duration > TWO_HUNDRED_MS {
            Zoom::TwoHundredMs
        } else {
            Zoom::Overview
        };
        window.zoom = zoom;
        window.start = None;
    }
    let range_top = ui.min_rect().top();
    ui.horizontal_wrapped(|ui| {
        if step_times.is_empty() {
            return;
        }
        if duration <= 1 {
            ui.weak(Zoom::Overview.presentation(recent_only).0);
            return;
        }
        if window.compact {
            window.toolbar(ui, start..=end, current);
            return;
        }
        for zoom in std::iter::once(Zoom::Overview).chain(Zoom::choices(duration)) {
            let (label, help) = zoom.presentation(recent_only);
            if widgets::tabs::button(ui, window.zoom == zoom, label)
                .on_hover_text(help)
                .clicked()
            {
                window.zoom = zoom;
                window.start = None;
            }
        }
        if charts.iter().any(|chart| chart.states.is_none())
            && widgets::tabs::button(ui, window.fit_values, "Fit values")
                .on_hover_text("Fit numeric axes to the values in the visible time range.")
                .clicked()
        {
            window.fit_values = !window.fit_values;
        }
        if ui.available_rect_before_wrap().width() > 188. && ui.available_width() > 520. {
            window.navigation(ui, start, end, current);
        }
        if window.start.is_some() {
            if ui.button("Center on latest").clicked() {
                window.start = None;
            } else if !window.range(start, end, current).contains(&current) {
                ui.weak(format!(
                    "Latest sample {} s",
                    simulation_seconds(current, 3)
                ))
                .on_hover_text("The latest sample is outside the visible chart range.");
            }
        }
    });
    let columns = if ui.available_width() >= 552. { 2 } else { 1 };
    // Use viewport height and the height of the range controls. Both stay stable while scrolling.
    let card_space = large.then(|| CardSpace {
        available: ui.clip_rect().height() - (ui.cursor().top() - range_top),
        single_row: charts.len() <= columns,
    });
    let limits = window.range(start, end, current);
    let current = visible_sample(step_times, &limits, current);
    let mut interaction = None;
    let mut removed = None;
    let mut show = |ui: &mut egui::Ui, chart: &Chart<'_>| {
        let (pan, remove) = if let Some(pin) = chart.pin {
            ui.push_id((&pin.key.entity, pin.key.group, &pin.key.label), |ui| {
                draw(
                    ui,
                    chart,
                    &limits,
                    current,
                    step_times,
                    card_space,
                    window.fit_values,
                )
            })
            .inner
        } else {
            draw(
                ui,
                chart,
                &limits,
                current,
                step_times,
                card_space,
                window.fit_values,
            )
        };
        interaction = pan.or(interaction.take());
        if remove {
            removed = chart.pin.map(|pin| pin.key.clone());
        }
    };
    for (index, row) in charts.chunks(columns).enumerate() {
        if index > 0 {
            ui.add_space(8.);
        }
        if let [chart] = row {
            show(ui, chart);
        } else {
            ui.columns(2, |columns| {
                for (column, chart) in columns.iter_mut().zip(row) {
                    show(column, chart);
                }
            });
        }
    }
    if let Some(pan) = interaction {
        window.pan(start..=end, limits, pan);
        ui.ctx().request_repaint();
    }
    removed
}

fn value_text(value: f64) -> String {
    if value != 0. && (value.abs() < 0.001 || value.abs() >= 1_000_000.) {
        format!("{value:.3e}")
    } else {
        format!("{value:.3}")
    }
}

#[derive(Clone, Copy)]
struct CardSpace {
    available: f32,
    single_row: bool,
}

fn draw(
    ui: &mut egui::Ui,
    chart: &Chart<'_>,
    time: &RangeInclusive<u64>,
    current: u64,
    step_times: &[u64],
    card_space: Option<CardSpace>,
    fit_values: bool,
) -> (Option<Pan>, bool) {
    let margin = 8;
    let card_top = ui.cursor().top();
    let mut removed = false;
    let response = egui::Frame::new()
        .fill(theme::CANVAS.color())
        .stroke(Stroke::new(1., theme::DIVIDER.color()))
        .corner_radius(8)
        .inner_margin(egui::Margin::same(margin))
        .show(ui, |ui| {
            if let Some(pin) = chart.pin {
                let series = &chart.series[0];
                removed = pin_heading(
                    ui,
                    pin,
                    series,
                    chart.states,
                    step_times.last().map(|_| current),
                );
                let from = series
                    .points
                    .partition_point(|point| point.time < *time.start());
                let to = series
                    .points
                    .partition_point(|point| point.time <= *time.end());
                if !series.points[from..to]
                    .iter()
                    .any(|point| point.value().is_some())
                {
                    ui.weak("No usable samples in this time range.");
                    return None;
                }
            } else if let Some(states) = chart.states {
                ui.strong(chart.title).on_hover_text(format!(
                    "Upper line: {}. Lower line: {}. Gaps have no usable sample.",
                    states.high, states.low
                ));
            } else {
                ui.horizontal_wrapped(|ui| {
                    ui.strong(chart.title);
                    for series in &chart.series {
                        series_readout(ui, series, current, None, true);
                    }
                });
            }
            let available = card_space.map(|space| {
                let chrome = ui.cursor().top() - card_top + f32::from(margin) + 1.;
                (space, space.available - chrome)
            });
            let height = match (chart.states, available) {
                (Some(_), Some((space, height))) => {
                    let minimum = if chart.series.len() > 1 { 128. } else { 72. };
                    if space.single_row {
                        height.max(minimum)
                    } else {
                        height.clamp(minimum, 204.)
                    }
                }
                (Some(_), _) if chart.series.len() == 1 => 100.,
                (Some(_), _) => 158.,
                (None, Some((space, available))) => {
                    // A short tray still fits the complete plot and time labels.
                    let height = available.max(56.);
                    if space.single_row {
                        height
                    } else {
                        height.min(204.)
                    }
                }
                (None, None) => 158.,
            };
            draw_axes(ui, chart, time, current, step_times, height, fit_values)
        });
    (response.inner, removed)
}

fn pin_heading(
    ui: &mut egui::Ui,
    pin: &Pin,
    series: &Series<'_>,
    states: Option<StateLabels>,
    current: Option<u64>,
) -> bool {
    let point = current.and_then(|time| series.at(time));
    let value = if point
        .and_then(|point| point.reading)
        .is_some_and(|reading| reading.validity == Validity::Unavailable)
    {
        "Unavailable".into()
    } else {
        sample_text(point, states)
    };
    let sample = if let Some(point) = point {
        Some(match point.reading {
            Some(reading) if point.value().is_some() => {
                format!("Fresh · {} s", simulation_seconds(reading.time_ns, 6))
            }
            Some(reading) => format!("Sample at {} s", simulation_seconds(reading.time_ns, 6)),
            None => format!("At {} s", simulation_seconds(point.time, 6)),
        })
    } else {
        current.map(|time| format!("Frame {} s", simulation_seconds(time, 6)))
    };
    let width = ui.available_width();
    let detail_height = ui.text_style_height(&egui::TextStyle::Body)
        + ui.text_style_height(&egui::TextStyle::Small)
        + 1.;
    ui.allocate_ui_with_layout(
        egui::vec2(width, detail_height.max(30.)),
        egui::Layout::right_to_left(egui::Align::Center),
        |ui| {
            let action = format!("Remove Plot · {} · {}", pin.key.label, pin.key.entity);
            let removed = widgets::button::toolbar_icon(
                ui,
                crate::ui::icons::Icon::Close,
                &action,
                &format!("Remove this plot of {}", pin.key.entity),
                None,
                true,
            )
            .clicked();
            let detail_width = [&value, sample.as_ref().unwrap_or(&value)]
                .into_iter()
                .map(|text| {
                    ui.painter()
                        .layout_no_wrap(
                            text.clone(),
                            egui::TextStyle::Body.resolve(ui.style()),
                            theme::TEXT.color(),
                        )
                        .size()
                        .x
                })
                .fold(0., f32::max)
                .min(ui.available_width() * 0.45);
            ui.allocate_ui_with_layout(
                egui::vec2(detail_width, detail_height),
                egui::Layout::top_down(egui::Align::Max),
                |ui| {
                    ui.spacing_mut().item_spacing.y = 1.;
                    ui.add(egui::Label::new(egui::RichText::new(value).strong()).truncate());
                    if let Some(sample) = sample {
                        ui.add(
                            egui::Label::new(egui::RichText::new(&sample).small().weak())
                                .truncate(),
                        )
                        .on_hover_text(sample);
                    }
                },
            );
            ui.allocate_ui_with_layout(
                egui::vec2(ui.available_width(), detail_height),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.spacing_mut().item_spacing.y = 1.;
                    let title = format!("{} · {}", pin.key.label, pin.title);
                    ui.add(egui::Label::new(egui::RichText::new(&title).strong()).truncate())
                        .on_hover_text(title);
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(format!("Simulated · {}", pin.key.entity))
                                .small()
                                .weak(),
                        )
                        .truncate(),
                    )
                    .on_hover_text(&pin.key.entity);
                },
            );
            removed
        },
    )
    .inner
}

fn sample_text(point: Option<&Point<'_>>, states: Option<StateLabels>) -> String {
    match point.and_then(Point::value) {
        Some(value) => states.map_or_else(
            || value_text(value),
            |states| if value > 0. { states.high } else { states.low }.to_owned(),
        ),
        None => match point.and_then(|point| point.reading).map(|r| r.validity) {
            Some(Validity::Expired) => "Expired".into(),
            Some(Validity::Unpowered) => "Unpowered".into(),
            _ => "No sample".into(),
        },
    }
}

fn series_readout(
    ui: &mut egui::Ui,
    series: &Series<'_>,
    current: u64,
    states: Option<StateLabels>,
    include_name: bool,
) {
    let point = series.at(current);
    let value = sample_text(point, states);
    let text = if include_name && !series.label.is_empty() {
        format!("{}  {value}", series.label)
    } else {
        value
    };
    let response = ui.colored_label(series.color, text);
    if let Some(point) = point {
        let sampled = point.reading.map_or(point.time, |reading| reading.time_ns);
        response.on_hover_text(format!("Sample at {} s", simulation_seconds(sampled, 3)));
    }
}

fn draw_axes(
    ui: &mut egui::Ui,
    chart: &Chart<'_>,
    time: &RangeInclusive<u64>,
    current: u64,
    step_times: &[u64],
    height: f32,
    fit_values: bool,
) -> Option<Pan> {
    let (id, outer) = ui.allocate_space(egui::vec2(ui.available_width(), height));
    let painter = ui.painter().with_clip_rect(outer);
    let font = egui::TextStyle::Small.resolve(ui.style());
    let right = chart.states.map_or(30., |states| {
        [states.high, states.low]
            .into_iter()
            .map(|state| {
                painter
                    .layout_no_wrap(state.into(), font.clone(), theme::SECONDARY.color())
                    .size()
                    .x
                    + 8.
            })
            .fold(30., f32::max)
    });
    let rect = egui::Rect::from_min_max(
        outer.min + egui::vec2(if chart.states.is_some() { 92. } else { 53. }, 10.),
        outer.max - egui::vec2(right, 26.),
    );
    if !rect.is_positive() {
        return None;
    }
    let response = ui.interact(rect, id, egui::Sense::drag());
    let response = if response.dragged() {
        response.on_hover_and_drag_cursor(egui::CursorIcon::Grabbing)
    } else {
        response.on_hover_cursor(egui::CursorIcon::Grab)
    };
    ui.ctx().accesskit_node_builder(response.id, |node| {
        node.set_role(egui::accesskit::Role::Image);
        let label = chart.pin.map_or_else(
            || format!("{} chart", chart.title),
            |pin| format!("{} chart · {}", pin.key.label, pin.key.entity),
        );
        node.set_label(label);
        node.set_description(format!(
            "Visible time {} to {} seconds",
            simulation_seconds(*time.start(), 3),
            simulation_seconds(*time.end(), 3)
        ));
    });
    let duration = time.end() - time.start();
    let x = |ns: u64| {
        rect.left()
            + (ns.saturating_sub(*time.start()) as f64 / duration.max(1) as f64) as f32
                * rect.width()
    };
    let grid = Stroke::new(1., theme::DIVIDER.color().gamma_multiply(0.7));
    draw_time_axis(&painter, outer, rect, time, x, font.clone(), grid);
    if time.contains(&current) {
        painter.vline(
            x(current),
            rect.y_range(),
            Stroke::new(1., theme::TEXT.color()),
        );
    }
    if let Some(states) = chart.states {
        digital::draw_tracks(
            ui,
            chart,
            states,
            (outer, rect),
            (time, step_times),
            current,
            x,
        );
    } else {
        draw_numeric(&painter, chart, rect, (time, current), x, font, fit_values);
    }
    let fraction_at = |x: f32| f64::from(((x - rect.left()) / rect.width()).clamp(0., 1.));
    if let Some((start, end)) = pointer_drag(ui, &response) {
        return (duration > 1 && start != end).then(|| Pan {
            anchor: fraction_at(start),
            delta: f64::from((end - start) / rect.width()),
        });
    }
    let pointer = response
        .interact_pointer_pos()
        .or_else(|| response.hover_pos())?;
    let fraction = fraction_at(pointer.x);
    let time = *time.start() + (fraction * duration as f64).round() as u64;
    let index = step_times
        .partition_point(|step| *step <= time)
        .saturating_sub(1);
    let target = step_times[index];
    let hovering = response.hovered() && !response.is_pointer_button_down_on();
    let delta = if hovering {
        ui.input_mut(|input| {
            let scroll = input.smooth_scroll_delta();
            if scroll.x.abs() > scroll.y.abs() {
                input.smooth_scroll_delta = egui::Vec2::ZERO;
                scroll.x
            } else {
                0.
            }
        })
    } else {
        0.
    };
    if delta != 0. && duration > 1 {
        return Some(Pan {
            anchor: fraction_at(pointer.x),
            delta: f64::from(delta / rect.width()),
        });
    }
    if hovering {
        painter.vline(
            x(target),
            rect.y_range(),
            Stroke::new(1., theme::SECONDARY.color().gamma_multiply(0.65)),
        );
        egui::Tooltip::for_enabled(&response).gap(28.).show(|ui| {
            ui.strong(format!("{} s", simulation_seconds(target, 3)));
            ui.weak("Drag or scroll sideways to pan.");
            for series in &chart.series {
                series_readout(ui, series, target, chart.states, true);
            }
        });
    }
    None
}

fn numeric_bounds(chart: &Chart<'_>, time: &RangeInclusive<u64>, fit_values: bool) -> (f64, f64) {
    let origin = if fit_values {
        (f64::INFINITY, f64::NEG_INFINITY)
    } else {
        (0., 0.)
    };
    let (mut lo, mut hi) = chart
        .series
        .iter()
        .flat_map(|s| &s.points)
        .filter(|point| time.contains(&point.time))
        .filter_map(Point::value)
        .fold(origin, |(lo, hi), value| (lo.min(value), hi.max(value)));
    if lo > hi {
        (lo, hi) = (0., 0.);
    }
    if hi == lo {
        let half_range = (hi.abs() * 0.005).max(0.5);
        hi += half_range;
        lo -= half_range;
    }
    // Keep tick indices representable when curve changes are tiny relative to the baseline.
    let padding = ((hi - lo) * 0.08).max(hi.abs().max(lo.abs()) * 1e-8);
    (lo - padding, hi + padding)
}

fn draw_numeric(
    painter: &egui::Painter,
    chart: &Chart<'_>,
    rect: egui::Rect,
    interval: (&RangeInclusive<u64>, u64),
    x: impl Fn(u64) -> f32,
    font: egui::FontId,
    fit_values: bool,
) {
    let (time, current) = interval;
    let (lo, hi) = numeric_bounds(chart, time, fit_values);
    let extent = hi - lo;
    if !extent.is_finite() || extent < f64::MIN_POSITIVE {
        return;
    }
    let spacing = font.size + 3.;
    let divisions = (rect.height() / spacing).floor().clamp(1., 5.);
    let ticks = |divisions: f32| {
        let step = nice_interval((hi - lo) / f64::from(divisions));
        let first = (lo / step).ceil() as i64;
        let last = (hi / step).floor() as i64;
        (step, first, last)
    };
    let (interval, first, last) = ticks(divisions);
    let (interval, first, last, stride) = if first < last {
        (interval, first, last, 1)
    } else {
        // A single nice grid line gives no scale. Use two interior anchors across the plot.
        let (step, lower, upper) = ticks(4.);
        let coverage = (upper - lower) as f64 * step / extent;
        let (step, lower, upper) = if coverage * f64::from(rect.height()) >= f64::from(spacing) {
            (step, lower, upper)
        } else {
            ticks(32.)
        };
        (step, lower, upper, (upper - lower).max(1) as usize)
    };
    let y = |value: f64| rect.bottom() - ((value - lo) / extent) as f32 * rect.height();
    let grid = Stroke::new(1., theme::DIVIDER.color().gamma_multiply(0.7));
    for tick in (first..=last).step_by(stride) {
        let value = interval * tick as f64;
        let position = y(value);
        painter.hline(rect.x_range(), position, grid);
        let text = format_tick(value, interval);
        painter.text(
            Pos2::new(rect.left() - 7., position),
            Align2::RIGHT_CENTER,
            text,
            font.clone(),
            theme::SECONDARY.color(),
        );
    }
    let traces = painter.with_clip_rect(rect.expand(2.));
    for series in &chart.series {
        let mut line = Vec::<Pos2>::new();
        let finish = |line: &mut Vec<Pos2>| {
            if line.len() > 1 {
                traces.add(egui::Shape::line(
                    std::mem::take(line),
                    Stroke::new(
                        if series.label == "Requested" {
                            2.5
                        } else {
                            1.5
                        },
                        series.color,
                    ),
                ));
            } else if let Some(point) = line.pop() {
                traces.circle_filled(point, 2., series.color);
            }
        };
        let first = series
            .points
            .partition_point(|point| point.time < *time.start());
        let last = series
            .points
            .partition_point(|point| point.time <= *time.end());
        let mut previous_frame = None;
        for point in &series.points[first..last] {
            if previous_frame.is_some_and(|previous| previous + 1 != point.frame) {
                finish(&mut line);
            }
            previous_frame = Some(point.frame);
            if let Some(value) = point.value() {
                let position = Pos2::new(x(point.time), y(value));
                if let Some(previous) = line.last()
                    && previous.y != position.y
                {
                    line.push(Pos2::new(position.x, previous.y));
                }
                line.push(position);
            } else {
                finish(&mut line);
            }
        }
        finish(&mut line);
    }
    if time.contains(&current) {
        for series in &chart.series {
            if let Some(value) = series.at(current).and_then(Point::value) {
                painter.circle_filled(Pos2::new(x(current), y(value)), 3.5, series.color);
            }
        }
    }
}

fn time_ticks(range: &RangeInclusive<u64>, divisions: u64) -> Vec<u64> {
    let (start, end) = (*range.start(), *range.end());
    if start == end {
        return vec![start];
    }
    let target = (end - start).div_ceil(divisions);
    let magnitude = 10_u64.pow(target.ilog10());
    let interval = [1, 2, 5, 10]
        .into_iter()
        .filter_map(|factor| magnitude.checked_mul(factor))
        .find(|&interval| interval >= target)
        .unwrap_or(u64::MAX);
    let mut ticks = vec![start];
    let mut tick = start - start % interval;
    while let Some(next) = tick.checked_add(interval).filter(|&next| next < end) {
        ticks.push(next);
        tick = next;
    }
    ticks.push(end);
    ticks
}

fn draw_time_axis(
    painter: &egui::Painter,
    outer: egui::Rect,
    plot: egui::Rect,
    range: &RangeInclusive<u64>,
    x: impl Fn(u64) -> f32,
    font: egui::FontId,
    grid: Stroke,
) {
    let divisions = ((plot.width() / 64.) as u64 + 1).clamp(2, 7);
    let min_left = outer.left() + 1.;
    let labels: Vec<_> = time_ticks(range, divisions)
        .into_iter()
        .map(|ns| {
            let position = x(ns);
            let text = format!("{} s", simulation_seconds(ns, 0));
            let galley = painter.layout_no_wrap(text, font.clone(), theme::SECONDARY.color());
            let width = galley.size().x;
            let max_left = (outer.right() - width - 1.).max(min_left);
            let left = (position - width / 2.).clamp(min_left, max_left);
            (position, left, galley)
        })
        .collect();
    // Keep the exact range endpoints visible and omit interior labels that crowd them.
    let last = labels.len() - 1;
    let end_left = labels[last].1;
    let mut previous_right = f32::NEG_INFINITY;
    for (index, (position, left, galley)) in labels.into_iter().enumerate() {
        let right = left + galley.size().x;
        let has_space = left >= previous_right + 6. && (index == last || right + 6. <= end_left);
        if index == 0 || has_space {
            painter.vline(position, plot.y_range(), grid);
            painter.galley(
                Pos2::new(left, plot.bottom() + 7.),
                galley,
                theme::SECONDARY.color(),
            );
            previous_right = right;
        }
    }
}

#[derive(Clone, Copy, Default)]
struct ChartDrag {
    origin: f32,
    applied: Option<f32>,
}

/// Advance from the last applied pointer position, including when movement arrives on release.
fn pointer_drag(ui: &egui::Ui, response: &egui::Response) -> Option<(f32, f32)> {
    let id = response.id.with("chart-drag");
    let button = egui::PointerButton::Primary;
    let (press, release, active, pointer) = ui.input(|input| {
        let mut press = None;
        let mut release = None;
        for event in &input.events {
            if let egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                ..
            } = event
            {
                if *pressed {
                    press = Some(*pos);
                } else {
                    release = Some(*pos);
                }
            }
        }
        (
            press,
            release,
            input.focused
                && input.pointer.button_down(button)
                && !input.key_pressed(egui::Key::Escape),
            input.pointer.interact_pos(),
        )
    });
    let from_global = ui.ctx().layer_transform_from_global(response.layer_id);
    let local = |pos| from_global.map_or(pos, |transform| transform * pos);
    if let Some(press) = press {
        let accepts_press = response.enabled()
            && ui.ctx().layer_id_at(press) == Some(response.layer_id)
            && response.interact_rect.contains(local(press));
        ui.data_mut(|data| {
            if accepts_press {
                data.insert_temp(
                    id,
                    ChartDrag {
                        origin: local(press).x,
                        applied: None,
                    },
                );
            } else {
                data.remove::<ChartDrag>(id);
            }
        });
    }
    let continuing = active && release.is_none();
    let mut drag = ui.data_mut(|data| {
        if continuing {
            data.get_temp::<ChartDrag>(id)
        } else {
            data.remove_temp::<ChartDrag>(id)
        }
    })?;
    let end = local(release.or(if active { pointer } else { None })?).x;
    if drag.applied.is_none() && (end - drag.origin).abs() < 6. {
        return None;
    }
    let start = drag.applied.replace(end).unwrap_or(drag.origin);
    if continuing {
        ui.data_mut(|data| data.insert_temp(id, drag));
    }
    Some((start, end))
}

fn nice_interval(value: f64) -> f64 {
    let scale = 10_f64.powf(value.log10().floor());
    let unit = value / scale;
    [1., 2., 2.5, 5., 10.]
        .into_iter()
        .find(|v| *v >= unit)
        .unwrap_or(10.)
        * scale
}

fn format_tick(value: f64, interval: f64) -> String {
    if value == 0. {
        "0".into()
    } else if value.abs() >= 10_000. || (interval > 0. && interval < 0.001) {
        format!("{value:.1e}")
    } else {
        let exponent = interval.log10().floor() as i32;
        let scaled = interval / 10_f64.powi(exponent);
        let fractional = (scaled - scaled.round()).abs() > 1e-8;
        let decimals = (i32::from(fractional) - exponent).max(0) as usize;
        format!("{value:.decimals$}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::run_observation::{Signal, SignalGroup};

    #[test]
    fn pinned_charts_keep_exact_scopes_gaps_and_remove_identity() {
        let signal = |entity: &str, group, value, reading| Signal {
            entity: entity.into(),
            group,
            label: "Speed (m/s)".into(),
            value,
            reading,
        };
        let left = "robot/left/wheel";
        let right = "robot/right/wheel";
        let pins = [left, right].map(|entity| Pin {
            key: SignalKey::from(&signal(entity, SignalGroup::Motion, 0., None)),
            title: "Wheel".into(),
        });
        let frames = [
            vec![
                signal(left, SignalGroup::Motion, 1., None),
                signal(right, SignalGroup::Motion, 3., None),
            ],
            vec![signal(right, SignalGroup::Motion, 4., None)],
            vec![
                signal(left, SignalGroup::Motion, 2., None),
                signal(right, SignalGroup::Motion, 6., None),
            ],
            vec![
                signal(left, SignalGroup::Actuation, 900., None),
                signal(
                    right,
                    SignalGroup::Motion,
                    900.,
                    Some(Reading {
                        time_ns: 12_000_000_000,
                        validity: Validity::Expired,
                    }),
                ),
            ],
        ]
        .into_iter()
        .enumerate()
        .map(|(index, signals)| Frame {
            time_ns: index as u64 * 5_000_000_000,
            step: Some(index as u64 + 1),
            signals,
            ..Frame::default()
        })
        .collect::<Vec<_>>();
        for (width, visible) in [(748., 2), (390., 1)] {
            let ctx = egui::Context::default();
            crate::ui::install(&ctx);
            ctx.enable_accesskit();
            let screen = egui::Rect::from_min_size(Pos2::ZERO, egui::vec2(width, 142.));
            let mut window = TimelineWindow::default();
            let mut render = |events| {
                let mut removed = None;
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(screen),
                        focused: true,
                        events,
                        ..Default::default()
                    },
                    |ui| {
                        egui::ScrollArea::vertical()
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                removed = pinned(ui, &frames, &pins, &mut window);
                            });
                    },
                );
                output.textures_delta.clear();
                (output, removed)
            };
            let (output, removed) = render(vec![]);
            assert!(removed.is_none());
            let nodes = &output
                .platform_output
                .accesskit_update
                .as_ref()
                .unwrap()
                .nodes;
            let labels = nodes
                .iter()
                .filter_map(|(_, node)| node.label().or_else(|| node.value()))
                .collect::<Vec<_>>();
            for label in [
                "Simulated · robot/left/wheel",
                "Speed (m/s) chart · robot/left/wheel",
                "No sample",
            ] {
                assert!(labels.contains(&label), "Missing {label}: {labels:?}");
            }
            if visible == 2 {
                for label in [
                    "Simulated · robot/right/wheel",
                    "Speed (m/s) chart · robot/right/wheel",
                    "Expired",
                    "Sample at 12.000000 s",
                ] {
                    assert!(labels.contains(&label), "Missing {label}: {labels:?}");
                }
            }
            let pictures: Vec<_> = output
                .shapes
                .iter()
                .filter_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) => Some((
                        text.galley.job.text.as_str(),
                        egui::Rect::from_min_size(text.pos, text.galley.size()),
                        shape.clip_rect,
                    )),
                    _ => None,
                })
                .collect();
            for label in ["0 s", "15 s"] {
                let endpoints = pictures
                    .iter()
                    .filter(|(text, bounds, clip)| *text == label && clip.contains_rect(*bounds))
                    .count();
                assert_eq!(
                    endpoints, visible,
                    "{label} must fit on every first-row pin at width {width}: {pictures:?}"
                );
            }
            let isolated_points = output.shapes.iter().filter(|shape| matches!(&shape.shape,
                egui::Shape::Circle(circle) if circle.radius == 2. && circle.fill == theme::ACCENT.color()
            )).count();
            assert_eq!(
                isolated_points, 2,
                "no line connects the left points across an omitted frame"
            );
            let pin = &pins[visible - 1];
            let action = format!("Remove Plot · {} · {}", pin.key.label, pin.key.entity);
            let button = nodes
                .iter()
                .find_map(|(_, node)| {
                    (node.label() == Some(action.as_str()))
                        .then(|| node.bounds())
                        .flatten()
                })
                .unwrap();
            let position = egui::pos2(
                ((button.x0 + button.x1) / 2.) as f32,
                ((button.y0 + button.y1) / 2.) as f32,
            );
            assert!(
                screen.contains(position),
                "{action} must be in the first row"
            );
            output.drop_without_applying_deltas();
            let (output, _) = render(vec![egui::Event::PointerMoved(position)]);
            output.drop_without_applying_deltas();
            let pointer = |pressed| egui::Event::PointerButton {
                pos: position,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            let (output, _) = render(vec![pointer(true)]);
            output.drop_without_applying_deltas();
            let (output, removed) = render(vec![pointer(false)]);
            output.drop_without_applying_deltas();
            assert_eq!(removed.as_ref(), Some(&pin.key));
        }
    }

    #[test]
    fn requested_speed_chart_leaves_a_gap_when_the_motor_has_no_target() {
        let frames: Vec<_> = [Some(6.), Some(6.), None, Some(0.), Some(0.)]
            .into_iter()
            .enumerate()
            .map(|(index, target)| Frame {
                time_ns: index as u64 * 2_000_000,

                signals: target
                    .map(|value| Signal {
                        entity: "shaft".into(),
                        group: crate::run_observation::SignalGroup::Motion,

                        label: "Requested speed (RPM)".into(),
                        value,
                        reading: None,
                    })
                    .into_iter()
                    .collect(),
                ..Default::default()
            })
            .collect();
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        let output = ctx.run_ui(egui::RawInput::default(), |ui| {
            signals(
                ui,
                &frames,
                "shaft",
                Some(4_000_000),
                false,
                &mut TimelineWindow::default(),
            );
        });
        let lines: Vec<_> = output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Path(path)
                    if path.stroke.color
                        == egui::epaint::ColorMode::Solid(theme::WARNING.color()) =>
                {
                    Some(&path.points)
                }
                _ => None,
            })
            .collect();
        assert_eq!(lines.len(), 2, "each valid interval needs its own trace");
        assert!(lines[0].last().unwrap().x < lines[1][0].x);
        output.drop_without_applying_deltas();
    }

    #[test]
    fn requested_and_emitted_states_render_on_distinct_tracks_with_exact_readouts() {
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        let frames: Vec<_> = [0, 32_000_000, 40_000_000, 42_000_000, 1_000_000_000]
            .into_iter()
            .map(|time_ns| Frame {
                time_ns,

                signals: [
                    ("Light requested (0 or 1)", time_ns >= 32_000_000),
                    (
                        "Light emitted (0 or 1)",
                        time_ns >= 32_000_000 && time_ns != 40_000_000,
                    ),
                ]
                .map(|(label, on)| Signal {
                    entity: "light".into(),
                    group: crate::run_observation::SignalGroup::Motion,

                    label: label.into(),
                    value: f64::from(u8::from(on)),
                    reading: None,
                })
                .into(),
                ..Default::default()
            })
            .collect();
        for width in [320., 1000.] {
            let output = ctx.run_ui(egui::RawInput::default(), |ui| {
                ui.set_width(width);
                signals(
                    ui,
                    &frames,
                    "light",
                    Some(40_000_000),
                    width >= 800.,
                    &mut TimelineWindow::default(),
                );
            });
            let tracks = |color| {
                output
                    .shapes
                    .iter()
                    .filter_map(|shape| match &shape.shape {
                        egui::Shape::Rect(shape) if shape.fill == color => Some(shape.rect),
                        _ => None,
                    })
                    .collect::<Vec<_>>()
            };
            let requested = tracks(theme::WARNING.color());
            let emitted = tracks(theme::ACCENT.color());
            let labels: Vec<_> = output
                .shapes
                .iter()
                .filter_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) => Some(text.galley.job.text.clone()),
                    _ => None,
                })
                .collect();
            output.drop_without_applying_deltas();
            assert_eq!(requested.len(), 2);
            assert_eq!(emitted.len(), 4);
            assert!(requested.iter().all(|requested| {
                emitted
                    .iter()
                    .all(|emitted| requested.bottom() < emitted.top())
            }));
            let trace_width = requested.iter().map(|rect| rect.right()).fold(0., f32::max)
                - requested
                    .iter()
                    .map(|rect| rect.left())
                    .fold(f32::INFINITY, f32::min);
            assert!(
                trace_width > width - 150.,
                "A single chart should use the whole row at width {width}"
            );
            for name in ["Requested", "On", "Emitted", "Off"] {
                assert!(labels.iter().any(|label| label == name), "missing {name}");
            }
        }
    }

    #[test]
    fn axis_labels_preserve_fractional_intervals() {
        for (value, interval, expected) in [
            (0., 0.0001, "0"),
            (-0.25, 0.25, "-0.25"),
            (0.5, 0.25, "0.50"),
            (2.5, 2.5, "2.5"),
            (0.0025, 0.0025, "0.0025"),
            (0.02, 0.01, "0.02"),
            (250., 250., "250"),
            (0.00025, 0.00025, "2.5e-4"),
        ] {
            assert_eq!(format_tick(value, interval), expected);
        }
    }

    #[test]
    fn chart_overview_names_the_available_range_after_old_steps_are_evicted() {
        for (first_step, expected, absent) in [
            (1, "Full run", "Recent range"),
            (31_276, "Recent range", "Full run"),
        ] {
            let frames = (first_step..=43_275)
                .take(2)
                .map(|step| Frame {
                    time_ns: step * 2_000_000,
                    step: Some(step),

                    signals: vec![Signal {
                        entity: "wheel".into(),
                        group: crate::run_observation::SignalGroup::Motion,

                        label: "Speed".into(),
                        value: 0.,
                        reading: None,
                    }],
                    ..Default::default()
                })
                .collect::<Vec<_>>();
            let ctx = egui::Context::default();
            crate::ui::install(&ctx);
            ctx.enable_accesskit();
            let output = ctx.run_ui(egui::RawInput::default(), |ui| {
                signals(
                    ui,
                    &frames,
                    "wheel",
                    None,
                    false,
                    &mut TimelineWindow::default(),
                );
            });
            let nodes = &output
                .platform_output
                .accesskit_update
                .as_ref()
                .unwrap()
                .nodes;
            assert!(nodes.iter().any(|(_, node)| node.label() == Some(expected)));
            assert!(!nodes.iter().any(|(_, node)| node.label() == Some(absent)));
            output.drop_without_applying_deltas();
        }
    }

    #[test]
    fn chart_range_buttons_only_offer_zoom_that_shortens_the_capture() {
        for (duration, expected) in [
            (0, [false, false, false]),
            (80_000_000, [false, false, true]),
            (TWO_HUNDRED_MS, [false, false, true]),
            (600_000_000, [false, true, false]),
            (TWO_SECONDS, [false, true, false]),
            (15_000_000_000, [true, true, false]),
        ] {
            let start = 30_000_000;
            let end = start + duration;
            let frames = [start, end].map(|time_ns| Frame {
                time_ns,

                signals: vec![Signal {
                    entity: "wheel".into(),
                    group: crate::run_observation::SignalGroup::Motion,

                    label: "Speed".into(),
                    value: 0.,
                    reading: None,
                }],
                ..Frame::default()
            });
            let ctx = egui::Context::default();
            crate::ui::install(&ctx);
            ctx.enable_accesskit();
            let mut window = TimelineWindow {
                zoom: Zoom::TwoSeconds,
                start: Some(start as f64),
                ..TimelineWindow::default()
            };
            let output = ctx.run_ui(egui::RawInput::default(), |ui| {
                signals(ui, &frames, "wheel", Some(end), false, &mut window);
            });
            let nodes = &output
                .platform_output
                .accesskit_update
                .as_ref()
                .unwrap()
                .nodes;
            let has_label = |label| {
                nodes
                    .iter()
                    .any(|(_, node)| node.label().or_else(|| node.value()) == Some(label))
            };
            assert!(has_label("Full run"));
            assert_eq!(
                ["2 s", "200 ms", "Half range"].map(has_label),
                expected,
                "duration {duration}"
            );
            if duration <= TWO_SECONDS {
                assert!(window.zoom == Zoom::Overview);
                assert!(window.start.is_none());
                assert_eq!(window.range(start, end, end), start..=end);
            }
            output.drop_without_applying_deltas();
        }
    }

    #[test]
    fn time_ticks_keep_exact_boundaries_and_align_interior_lines_to_regular_intervals() {
        assert_eq!(
            time_ticks(&(0..=3_596_000_000), 4),
            [
                0,
                1_000_000_000,
                2_000_000_000,
                3_000_000_000,
                3_596_000_000
            ]
        );
        assert_eq!(time_ticks(&(9..=17), 4), [9, 10, 12, 14, 16, 17]);
        assert_eq!(time_ticks(&(17..=17), 4), [17]);
        assert_eq!(
            time_ticks(&(u64::MAX - 1..=u64::MAX), 4),
            [u64::MAX - 1, u64::MAX]
        );
    }

    #[test]
    fn compact_time_axis_fits_precise_range_labels_without_overlap() {
        let ctx = egui::Context::default();
        let outer = egui::Rect::from_min_size(Pos2::ZERO, egui::vec2(250., 80.));
        let plot = outer.shrink2(egui::vec2(40., 20.));
        let start = 10_000_000_000_003;
        let end = 10_000_200_000_001;
        let output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(outer),
                ..Default::default()
            },
            |ui| {
                draw_time_axis(
                    &ui.painter().with_clip_rect(outer),
                    outer,
                    plot,
                    &(start..=end),
                    |ns| plot.left() + (ns - start) as f32 / (end - start) as f32 * plot.width(),
                    egui::TextStyle::Small.resolve(ui.style()),
                    Stroke::new(1., theme::DIVIDER.color()),
                );
            },
        );
        let labels: Vec<_> = output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Text(text) => Some((
                    text.galley.job.text.as_str(),
                    egui::Rect::from_min_size(text.pos, text.galley.size()),
                )),
                _ => None,
            })
            .collect();
        assert_eq!(labels.first().unwrap().0, "10000.000000003 s");
        assert_eq!(labels.last().unwrap().0, "10000.200000001 s");
        assert!(labels.iter().all(|(_, rect)| outer.contains_rect(*rect)));
        assert!(
            labels
                .windows(2)
                .all(|pair| pair[0].1.right() < pair[1].1.left())
        );
        output.drop_without_applying_deltas();
    }

    #[test]
    fn fitted_numeric_bounds_show_small_changes_in_current_fresh_samples() {
        let samples = [90., 100., 99.913, 95.].map(|value| Signal {
            entity: "battery".into(),
            group: SignalGroup::InputsAndOutputs,
            label: "Stored energy (J)".into(),
            value,
            reading: None,
        });
        let mut samples = samples;
        samples[3].reading = Some(Reading {
            time_ns: 3,
            validity: Validity::Expired,
        });
        let chart = Chart {
            title: &samples[0].label,
            series: vec![Series {
                label: "",
                points: samples
                    .iter()
                    .enumerate()
                    .map(|(frame, signal)| Point {
                        frame,
                        time: frame as u64,
                        value: signal.value,
                        reading: signal.reading.as_ref(),
                    })
                    .collect(),
                color: theme::ACCENT.color(),
            }],
            states: None,
            pin: None,
        };
        let (lo, hi) = numeric_bounds(&chart, &(1..=3), true);
        assert!(99.8 < lo && lo < 99.913);
        assert!(100. < hi && hi < 100.1);
        let (baseline, _) = numeric_bounds(&chart, &(1..=3), false);
        assert!(baseline < 0.);
    }

    #[test]
    fn compact_numeric_axis_paints_separated_scale_labels() {
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        let signals = [0., 20.943].map(|value| Signal {
            entity: "arm".into(),
            group: crate::run_observation::SignalGroup::Motion,
            label: "Angular speed (rad/s)".into(),
            value,
            reading: None,
        });
        let chart = Chart {
            title: &signals[0].label,
            series: vec![Series {
                label: "",
                points: signals
                    .iter()
                    .enumerate()
                    .map(|(frame, signal)| Point {
                        frame,
                        time: frame as u64,
                        value: signal.value,
                        reading: signal.reading.as_ref(),
                    })
                    .collect(),
                color: theme::ACCENT.color(),
            }],
            states: None,
            pin: None,
        };
        let plot = egui::Rect::from_min_size(egui::pos2(65., 20.), egui::vec2(350., 22.));
        let output = ctx.run_ui(egui::RawInput::default(), |ui| {
            draw_numeric(
                ui.painter(),
                &chart,
                plot,
                (&(0..=1), 1),
                |sample| plot.left() + sample as f32 * plot.width(),
                egui::TextStyle::Small.resolve(ui.style()),
                false,
            );
        });
        let label = |value| {
            output.shapes.iter().find_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.job.text == value => {
                    let bounds = egui::Rect::from_min_size(text.pos, text.galley.size());
                    shape.clip_rect.contains_rect(bounds).then_some(bounds)
                }
                _ => None,
            })
        };
        let low = label("0").expect("zero scale reference");
        let high = label("20").expect("upper scale reference");
        assert!(high.bottom() + 2. <= low.top());
        output.drop_without_applying_deltas();
    }

    #[test]
    fn signal_panels_fit_the_first_complete_row_of_numeric_time_axes() {
        let frames = [0, 15_000_000_000].map(|time_ns| Frame {
            time_ns,

            signals: ["Speed", "Torque"]
                .map(|label| Signal {
                    entity: "wheel".into(),
                    group: crate::run_observation::SignalGroup::Motion,

                    label: label.into(),
                    value: time_ns as f64 / 1e9,
                    reading: None,
                })
                .into(),
            ..Frame::default()
        });
        // A 180-point Test tray reserves a 30-point tab strip and 8 points for insets.
        for (width, height, complete) in [
            (520., 142., 1),
            (700., 142., 2),
            (1010., 142., 2),
            (1010., 248., 2),
            (1010., 440., 2),
        ] {
            let ctx = egui::Context::default();
            crate::ui::install(&ctx);
            let mut scroll_overflow = 0.;
            let output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        Pos2::ZERO,
                        egui::vec2(width, height),
                    )),
                    ..Default::default()
                },
                |ui| {
                    let area = egui::ScrollArea::vertical()
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            signals(
                                ui,
                                &frames,
                                "wheel",
                                Some(0),
                                true,
                                &mut TimelineWindow::default(),
                            );
                        });
                    scroll_overflow = area.content_size.y - area.inner_rect.height().ceil();
                },
            );
            let endpoints = output
                .shapes
                .iter()
                .filter(|shape| {
                    matches!(&shape.shape, egui::Shape::Text(text)
                    if text.galley.job.text == "15 s"
                        && text.pos.y >= height - 40.
                        && shape.clip_rect.contains_rect(egui::Rect::from_min_size(
                            text.pos,
                            text.galley.size(),
                        )))
                })
                .count();
            output.drop_without_applying_deltas();
            assert_eq!(endpoints, complete, "chart area {width} × {height}");
            if complete == 1 {
                assert!(
                    scroll_overflow > 0.,
                    "the second row should remain scrollable"
                );
            } else {
                assert!(
                    scroll_overflow <= 0.,
                    "empty scroll range: {scroll_overflow}"
                );
            }
        }
    }

    #[test]
    fn chart_drag_and_scroll_share_time_window() {
        let frames: Vec<_> = (0..=30)
            .map(|step| Frame {
                time_ns: step * 500_000_000,

                signals: ["Speed", "Torque"]
                    .map(|label| Signal {
                        entity: "wheel".into(),
                        group: crate::run_observation::SignalGroup::Motion,

                        label: label.into(),
                        value: step as f64,
                        reading: None,
                    })
                    .into(),
                ..Frame::default()
            })
            .collect();
        for width in [360., 1050.] {
            let ctx = egui::Context::default();
            crate::ui::install(&ctx);
            ctx.enable_accesskit();
            let mut window = TimelineWindow::default();
            let mut frame = |events| {
                let output = ctx.run_ui(
                    egui::RawInput {
                        events,
                        focused: true,
                        screen_rect: Some(egui::Rect::from_min_size(
                            Pos2::ZERO,
                            egui::vec2(width, 640.),
                        )),
                        ..Default::default()
                    },
                    |ui| {
                        egui::CentralPanel::default().show(ui, |ui| {
                            egui::ScrollArea::vertical()
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    signals(ui, &frames, "wheel", Some(0), true, &mut window);
                                });
                        });
                    },
                );
                let plots: BTreeMap<_, _> = output
                    .platform_output
                    .accesskit_update
                    .as_ref()
                    .unwrap()
                    .nodes
                    .iter()
                    .filter_map(|(_, node)| {
                        let label = node.label()?;
                        if !label.ends_with(" chart") {
                            return None;
                        }
                        assert_eq!(node.role(), egui::accesskit::Role::Image);
                        assert!(!node.supports_action(egui::accesskit::Action::Click));
                        let rect = node.bounds()?;
                        Some((
                            label.to_owned(),
                            (
                                Pos2::new(
                                    ((rect.x0 + rect.x1) / 2.) as f32,
                                    ((rect.y0 + rect.y1) / 2.) as f32,
                                ),
                                node.description().unwrap().to_owned(),
                            ),
                        ))
                    })
                    .collect();
                output.drop_without_applying_deltas();
                (plots, window.range(0, 15_000_000_000, 0))
            };

            let click = |pos, pressed| egui::Event::PointerButton {
                pos,
                pressed,
                button: egui::PointerButton::Primary,
                modifiers: egui::Modifiers::NONE,
            };
            let wheel = |delta| egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta,
                phase: egui::TouchPhase::Move,
                modifiers: egui::Modifiers::NONE,
            };
            let (plots, overview) = frame(vec![]);
            let start = plots["Speed chart"].0;
            assert_eq!(overview, 0..=15_000_000_000);
            frame(vec![egui::Event::PointerMoved(start), click(start, true)]);
            let dragged = start - egui::vec2(30., 0.);
            let (_, while_dragged) = frame(vec![egui::Event::PointerMoved(dragged)]);
            let (_, panned) = frame(vec![click(dragged, false)]);
            assert_eq!(
                panned, while_dragged,
                "release without movement must not pan again"
            );
            assert_eq!(panned.end() - panned.start(), TWO_SECONDS);
            assert!(*panned.start() > 0);
            assert_eq!(panned.start() % 1_000_000, 0);

            let (plots, _) = frame(vec![]);
            assert_eq!(plots["Speed chart"].1, plots["Torque chart"].1);
            assert_ne!(
                plots["Speed chart"].1,
                "Visible time 0.000 to 15.000 seconds"
            );
            let other = plots["Torque chart"].0;
            let (_, vertical) = frame(vec![
                egui::Event::PointerMoved(other),
                wheel(egui::vec2(0., -6.)),
            ]);
            assert_eq!(vertical, panned);
            let (_, scrolled) = frame(vec![wheel(egui::vec2(6., 0.))]);
            assert!(scrolled.start() < panned.start());

            let (plots, range) = frame(vec![]);
            assert_eq!(plots["Speed chart"].1, plots["Torque chart"].1);
            let point = plots["Speed chart"].0;
            frame(vec![egui::Event::PointerMoved(point)]);
            frame(vec![click(point, true)]);
            let (_, unchanged) = frame(vec![click(point, false)]);
            assert_eq!(unchanged, range);

            let finish = point + egui::vec2(30., 0.);
            let (_, fast_pan) = frame(vec![
                click(point, true),
                egui::Event::PointerMoved(finish),
                click(finish, false),
            ]);
            assert!(fast_pan.start() < range.start(), "chart width {width}");
            frame(vec![egui::Event::PointerMoved(point), click(point, true)]);
            let (_, late_pan) = frame(vec![click(finish, false)]);
            assert!(late_pan.start() < fast_pan.start(), "chart width {width}");
        }
    }
}

fn visible_sample(times: &[u64], limits: &RangeInclusive<u64>, cursor: u64) -> u64 {
    let t = cursor.min(*limits.end());
    times
        .partition_point(|v| *v <= t)
        .checked_sub(1)
        .map(|i| times[i])
        .filter(|t| limits.contains(t))
        .unwrap_or(t)
}

impl TimelineWindow {
    fn zoom_by(&mut self, bounds: RangeInclusive<u64>, current: u64, closer: bool) {
        let (start, end) = (*bounds.start(), *bounds.end());
        let visible = self.range(start, end, current);
        let old = visible.end() - visible.start();
        let duration = end - start;
        let span = if closer {
            old / 2
        } else {
            old.saturating_mul(2)
        }
        .clamp(1, duration.max(1));
        if span >= duration {
            self.zoom = Zoom::Overview;
            self.start = None;
            return;
        }
        self.zoom = Zoom::Span(span);
        if self.start.is_some() {
            self.start = Some(
                (visible.start() + old / 2)
                    .saturating_sub(span / 2)
                    .clamp(start, end - span) as f64,
            );
        }
    }

    fn navigation(&mut self, ui: &mut egui::Ui, start: u64, end: u64, current: u64) {
        use crate::ui::icons::Icon;
        let limits = self.range(start, end, current);
        let span = limits.end() - limits.start();
        for (icon, label, delta, enabled) in [
            (
                Icon::Back,
                "Earlier samples",
                0.5,
                *limits.start() > start || span == end - start,
            ),
            (Icon::Forward, "Later samples", -0.5, *limits.end() < end),
        ] {
            if widgets::button::toolbar_icon(ui, icon, label, label, None, enabled && span > 1)
                .clicked()
            {
                self.pan(start..=end, limits.clone(), Pan { anchor: 1., delta });
            }
        }
        for (closer, label, help, enabled) in [
            (false, "−", "Zoom out", span < end - start),
            (true, "+", "Zoom in", span > 1),
        ] {
            if ui
                .add_enabled(
                    enabled,
                    egui::Button::new(label).min_size(egui::vec2(24., 22.)),
                )
                .on_hover_text(help)
                .clicked()
            {
                self.zoom_by(start..=end, current, closer);
            }
        }
    }

    pub(crate) fn toolbar(&mut self, ui: &mut egui::Ui, bounds: RangeInclusive<u64>, cursor: u64) {
        let (a, b) = (*bounds.start(), *bounds.end());
        self.navigation(ui, a, b, cursor);
        if ui.available_rect_before_wrap().width() > 275. {
            let span = self.zoom.span(b - a);
            ui.weak(format!("{} s", simulation_seconds(span, 3)));
        }
        if widgets::tabs::button(ui, self.zoom == Zoom::Overview, "All")
            .on_hover_text("Fit all available samples")
            .clicked()
        {
            self.start = None;
            self.zoom = Zoom::Overview;
        }
        if widgets::tabs::button(ui, self.start.is_none(), "Follow")
            .on_hover_text("Follow the current time")
            .clicked()
        {
            self.start = None;
        }
        if ui.available_rect_before_wrap().width() > 86.
            && widgets::tabs::button(ui, self.fit_values, "Fit values").clicked()
        {
            self.fit_values = !self.fit_values;
        }
    }

    pub(crate) fn track(
        &mut self,
        ui: &mut egui::Ui,
        track: &Track,
        bounds: RangeInclusive<u64>,
        cursor: u64,
    ) {
        let range = self.range(*bounds.start(), *bounds.end(), cursor);
        let current = visible_sample(&track.times, &range, cursor);
        let series = Series {
            label: "",
            color: theme::ACCENT.color(),
            points: track
                .samples
                .iter()
                .map(|&(frame, value)| Point {
                    frame,
                    time: track.times[frame],
                    value,
                    reading: None,
                })
                .collect(),
        };
        let states = track
            .title
            .strip_suffix(" (0 or 1)")
            .map(StateLabels::for_signal);
        let chart = Chart {
            title: &track.title,
            series: vec![series],
            states,
            pin: None,
        };
        let height = ui.available_height();
        if height < 52. || ui.available_width() < 138. {
            ui.weak("Enlarge to see the plot");
            return;
        }
        if let Some(pan) = draw_axes(
            ui,
            &chart,
            &range,
            current,
            &track.times,
            height,
            self.fit_values,
        ) {
            self.pan(bounds, range, pan);
            ui.ctx().request_repaint();
        }
    }

    pub(crate) fn readout(
        &self,
        track: &Track,
        bounds: RangeInclusive<u64>,
        cursor: u64,
    ) -> String {
        let range = self.range(*bounds.start(), *bounds.end(), cursor);
        let t = visible_sample(&track.times, &range, cursor);
        let i = track
            .samples
            .partition_point(|&(frame, _)| track.times[frame] < t);
        track
            .samples
            .get(i)
            .filter(|&&(frame, value)| {
                track.times[frame] == t && value.is_finite() && range.contains(&t)
            })
            .map_or_else(|| "No sample".into(), |&(_, value)| value_text(value))
    }
}

/// A missing or invalid reading creates a gap in a track, never a zero.
pub(crate) struct Track {
    pub title: String,
    pub times: std::sync::Arc<[u64]>,
    pub samples: Vec<(usize, f64)>,
}

#[cfg(test)]
#[test]
fn returning_from_a_test_keeps_the_room_zoom_until_reset() {
    use phoxal::model::identity::{ConfigurationDigest, ExecutionIdentity, RunGeneration, RunId};
    let capture = |id| ExecutionIdentity {
        run: RunId::new(id).unwrap(),
        configuration: ConfigurationDigest::capture(b"same layout"),
        generation: RunGeneration::INITIAL,
    };
    let room = capture("room");
    let test = capture("test");
    let mut simulation = crate::run_ui::Inspection::default();
    let mut checks = crate::run_ui::Inspection::default();
    simulation
        .plot
        .for_capture(&room)
        .window
        .zoom_by(0..=100, 100, true);
    assert_eq!(
        checks.plot.for_capture(&test).window.range(0, 100, 100),
        0..=100
    );
    assert_eq!(
        simulation.plot.for_capture(&room).window.range(0, 100, 100),
        50..=100
    );
    let next = ExecutionIdentity {
        generation: room.generation.successor().unwrap(),
        ..room
    };
    assert_eq!(
        simulation.plot.for_capture(&next).window.range(0, 100, 100),
        0..=100
    );
}

#[cfg(test)]
#[test]
fn shared_detail_follows_time_until_manually_panned() {
    let mut w = TimelineWindow::default();
    w.zoom_by(0..=100, 100, true);
    assert_eq!(w.range(0, 120, 120), 70..=120);
    w.pan(
        0..=120,
        70..=120,
        Pan {
            delta: 0.5,
            anchor: 1.,
        },
    );
    w.zoom_by(0..=120, 120, true);
    assert_eq!(w.range(0, 150, 150), 58..=83);
    assert_eq!(visible_sample(&[40, 60, 80, 100], &(58..=83), 150), 80);
    w.zoom_by(0..=100, 100, false);
    w.zoom_by(0..=100, 100, false);
    assert_eq!(w.range(0, 100, 100), 0..=100);
}
