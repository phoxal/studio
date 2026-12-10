//! Charts for the selected object in the displayed capture.

mod picker;

pub(super) use picker::show as add_to_plot;

use super::{Selection, inspection::capture, inspector};
use crate::{
    analysis_ui::{self, PlotLane},
    app::Editor,
    run::Prepared,
    ui::theme,
};
use bevy_egui::egui;

pub(crate) fn available(editor: &Editor) -> bool {
    capture(editor).is_some_and(|(_, observation)| observation.trace.is_some())
}

pub(crate) fn tray(ui: &mut egui::Ui, editor: &mut Editor) {
    ui.spacing_mut().scroll = theme::solid_scroll_style();
    egui::ScrollArea::vertical()
        .id_salt("test-charts-scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| display(ui, editor, true));
}

pub(super) fn show(ui: &mut egui::Ui, editor: &mut Editor) {
    display(ui, editor, false);
}

fn display(ui: &mut egui::Ui, editor: &mut Editor, show_pins: bool) {
    let Some((prepared, observation)) = capture(editor) else {
        ui.weak("Start a simulation or test to see Charts.");
        return;
    };
    let Some(trace) = &observation.trace else {
        ui.weak("This capture has no chart signals.");
        return;
    };
    let entity = inspector(editor)
        .selection
        .as_ref()
        .map(|selection| signal_entity(selection, prepared));
    let identity = observation.identity.clone();
    let frames = trace
        .recent
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .frames
        .clone();
    if show_pins {
        let lane = lane(editor);
        let pins = editor.analysis.plot_pins(lane, &identity).items().to_vec();
        if !pins.is_empty() {
            if let Some(key) = analysis_ui::pinned_charts(
                ui,
                frames.iter().map(AsRef::as_ref),
                &pins,
                editor.analysis.chart_window(&identity),
            ) {
                editor.analysis.plot_pins(lane, &identity).remove(&key);
            }
            return;
        }
    }
    let Some(entity) = entity else {
        ui.weak(
            "Select a captured object in the Scene Browser or in the viewport to see its Charts.",
        );
        return;
    };
    analysis_ui::signals(
        ui,
        frames.iter().map(AsRef::as_ref),
        &entity,
        None,
        true,
        editor.analysis.chart_window(&identity),
    );
}

fn lane(editor: &Editor) -> PlotLane {
    if crate::scenario_ui::visual_active(editor) {
        PlotLane::Scenario
    } else {
        PlotLane::Free
    }
}

fn exact_entity(selection: &Selection) -> Option<String> {
    match selection {
        Selection::Host(origin) | Selection::Battery(origin) => Some(origin.to_string()),
        _ => captured_address(selection).map(ToString::to_string),
    }
}

fn captured_address(selection: &Selection) -> Option<&crate::assembly::Address> {
    match selection {
        Selection::Solid(address)
        | Selection::Joint(address)
        | Selection::Actuation(address)
        | Selection::Encoder(address)
        | Selection::Brake(address)
        | Selection::ContactSensor(address)
        | Selection::Imu(address)
        | Selection::ChargePort(address)
        | Selection::Light(address) => Some(address),
        _ => None,
    }
}

fn signal_entity(selection: &Selection, prepared: &Prepared) -> String {
    if let Selection::Occurrence(scope) = selection {
        return prepared
            .graph
            .bodies
            .keys()
            .find(|id| id.scope.starts_with(scope))
            .map(ToString::to_string)
            .unwrap_or_default();
    }
    exact_entity(selection).unwrap_or_default()
}

pub(super) fn capability(
    ui: &mut egui::Ui,
    observation: &crate::run::Observation,
    address: &crate::assembly::Address,
    selection: &Selection,
) {
    let Some(trace) = &observation.trace else {
        return;
    };
    let patterns: [&[&str]; 2] = match selection {
        Selection::Joint(_) => [&["Joint angle", "Joint position"], &["Joint speed"]],
        Selection::Actuation(_) => [&["Joint speed"], &["Applied torque", "Applied force"]],
        Selection::Encoder(_) => [&["Encoder reading"], &["Joint angle", "Joint position"]],
        Selection::Brake(_) => [&["Brake torque", "Brake force"], &["Joint speed"]],
        Selection::Light(_) => [&["Emitted intensity"], &["Light power"]],
        _ => return,
    };
    let entity = address.to_string();
    let mut series = patterns.map(|_| (String::new(), Vec::new()));
    {
        let recent = trace
            .recent
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let since = observation.time_ns.saturating_sub(6_000_000_000);
        let mut next = 0;
        for frame in recent
            .frames
            .iter()
            .skip(recent.frames.partition_point(|frame| frame.time_ns < since))
        {
            if frame.step.is_none() || (frame.time_ns < next && frame.time_ns < observation.time_ns)
            {
                continue;
            }
            next = frame.time_ns.saturating_add(32_000_000);
            for signal in frame
                .signals
                .iter()
                .filter(|signal| signal.entity == entity)
            {
                for (prefixes, (label, points)) in patterns.iter().zip(&mut series) {
                    if prefixes
                        .iter()
                        .any(|prefix| signal.label.starts_with(prefix))
                        && signal.reading.as_ref().is_none_or(|reading| {
                            reading.validity == phoxal::physical::Validity::Fresh
                        })
                    {
                        if label.is_empty() {
                            label.clone_from(&signal.label);
                        }
                        points.push((frame.time_ns, signal.value));
                    }
                }
            }
        }
    }
    if series.iter().all(|(_, points)| points.is_empty()) {
        return;
    }
    ui.columns(2, |columns| {
        for (column, (label, points)) in columns.iter_mut().zip(&series) {
            crate::ui::controller::trend(column, label, points);
        }
    });
    ui.separator();
}
