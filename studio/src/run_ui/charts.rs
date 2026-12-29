//! Charts for the selected object in the displayed capture.

mod picker;

pub(super) use picker::show as add_to_plot;

use super::{Selection, inspection::capture, inspector};
use crate::{
    analysis_ui::{self, PlotLane},
    app::Editor,
    run::Prepared,
    ui::{icons::Icon, theme, widgets},
};
use bevy_egui::egui;

pub(crate) fn available(editor: &Editor) -> bool {
    capture(editor).is_some_and(|(_, observation)| observation.trace.is_some())
}

#[derive(Clone)]
struct Source {
    identity: phoxal::model::identity::ExecutionIdentity,
    selection: Option<Selection>,
    entity: String,
}

pub(crate) fn title(prepared: &Prepared, entity: &str) -> String {
    let Ok(address) = entity.parse::<crate::assembly::Address>() else {
        return entity.into();
    };
    let name = prepared.object_name(&address);
    let Some(scope) = prepared.graph.named_scope(&address.scope) else {
        return name;
    };
    let parent = scope.rsplit(" / ").next().unwrap_or(scope);
    format!("{name} · {parent}")
}

pub(crate) fn picker(ui: &mut egui::Ui, editor: &mut Editor) -> Option<String> {
    let (_, obs) = capture(editor)?;
    let identity = obs.identity.clone();
    let frame = obs
        .trace
        .as_ref()?
        .recent
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .frames
        .iter()
        .rev()
        .find(|f| !f.signals.is_empty())?
        .clone();
    let lane = lane(editor);
    let pins = editor.analysis.plot_pins(lane, &identity).items().len();
    if pins > 0 {
        ui.weak(format!("{pins} pinned"));
        return None;
    }
    let (prepared, _) = capture(editor)?;
    let selection = inspector(editor).selection.clone();
    let key = ui.ctx().viewport_id().0.with("simulation-chart-source");
    let mut entity = ui
        .data(|d| d.get_temp::<Source>(key))
        .filter(|s| s.identity == identity && s.selection == selection)
        .map(|s| s.entity)
        .or_else(|| {
            selection
                .as_ref()
                .map(|s| signal_entity(s, prepared))
                .filter(|s| !s.is_empty())
        })
        .unwrap_or_else(|| {
            frame
                .signals
                .iter()
                .find(|s| {
                    s.label.starts_with("Joint speed") || s.label.starts_with("Light emitted")
                })
                .unwrap_or(&frame.signals[0])
                .entity
                .clone()
        });
    let text = title(prepared, &entity);
    let picker = widgets::button::dropdown_action(
        ui,
        Icon::Experiment,
        &text,
        widgets::Action::Toolbar,
        true,
    )
    .on_hover_text(&entity);
    widgets::submenu::popup_above(&picker, |ui| {
        widgets::submenu::section(ui, "Chart source");
        let choices: std::collections::BTreeSet<_> =
            frame.signals.iter().map(|s| &s.entity).collect();
        egui::ScrollArea::vertical()
            .max_height(280.)
            .show(ui, |ui| {
                for candidate in choices {
                    if widgets::submenu::choice(
                        ui,
                        Icon::Experiment,
                        &title(prepared, candidate),
                        candidate == &entity,
                        candidate,
                    ) {
                        entity = candidate.clone();
                        ui.close();
                    }
                }
            });
    });
    ui.data_mut(|d| {
        d.insert_temp(
            key,
            Source {
                identity,
                selection,
                entity: entity.clone(),
            },
        )
    });
    Some(entity)
}

pub(crate) fn tray(ui: &mut egui::Ui, editor: &mut Editor, entity: Option<String>) {
    ui.spacing_mut().scroll = theme::solid_scroll_style();
    egui::ScrollArea::vertical()
        .id_salt(("test-charts-scroll", &entity))
        .auto_shrink([false, false])
        .show(ui, |ui| display(ui, editor, true, entity));
}

pub(super) fn show(ui: &mut egui::Ui, editor: &mut Editor) {
    display(ui, editor, false, None);
}

fn display(ui: &mut egui::Ui, editor: &mut Editor, show_pins: bool, entity: Option<String>) {
    let Some((prepared, observation)) = capture(editor) else {
        ui.weak("Start a simulation or test to see Charts.");
        return;
    };
    let Some(trace) = &observation.trace else {
        ui.weak("This capture has no chart signals.");
        return;
    };
    let entity = entity.or_else(|| {
        inspector(editor)
            .selection
            .as_ref()
            .map(|selection| signal_entity(selection, prepared))
    });
    let identity = observation.identity.clone();
    let mut frames = trace
        .recent
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .frames
        .clone();
    frames.retain(|f| f.time_ns <= observation.time_ns);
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
        ui.weak("Waiting for simulation signals…");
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
