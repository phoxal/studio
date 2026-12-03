//! The Signals inspector offers only series registered in the displayed trace.
use super::{captured_address, exact_entity, lane};
use crate::{
    analysis_ui::{MAX_PLOT_PINS, Pin, SignalKey},
    app::Editor,
    run::{Observation, Prepared},
    run_observation::{Signal, SignalGroup},
    run_ui::Selection,
    ui::{icons::Icon, widgets},
};
use bevy_egui::egui;
use std::collections::BTreeSet;

pub(in crate::run_ui) fn show(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    prepared: &Prepared,
    observation: &Observation,
    selection: &Selection,
) {
    let Some((entity, trace)) = exact_entity(selection).zip(observation.trace.as_ref()) else {
        return;
    };
    let button = widgets::button::chrome_menu(
        ui,
        Icon::Plus,
        "Add to Plot…",
        "Keep an observation in Charts while you inspect other objects.",
    );
    let lane = lane(editor);
    let mut chosen = None;
    widgets::submenu::popup(&button, |ui| {
        let current_frame = trace
            .recent
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .frames
            .back()
            .cloned();
        let keys: BTreeSet<_> = current_frame
            .iter()
            .flat_map(|frame| &frame.signals)
            .filter(|signal| signal.entity == entity && belongs_to_selection(selection, signal))
            .map(SignalKey::from)
            .collect();
        widgets::submenu::section(ui, "Captured observations");
        if keys.is_empty() {
            ui.weak("No samples for this object yet.");
            return;
        }
        let pins = editor
            .analysis
            .plot_pins(lane, &observation.identity)
            .items();
        let full = pins.len() == MAX_PLOT_PINS;
        if full {
            ui.weak("Remove a pinned observation to make room for another.");
        }
        egui::ScrollArea::vertical()
            .id_salt("plottable-observations")
            .max_height(284.)
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded)
            .show(ui, |ui| {
                for key in keys {
                    let pinned = pins.iter().any(|pin| pin.key == key);
                    if widgets::submenu::command(
                        ui,
                        if pinned { Icon::Check } else { Icon::Plus },
                        &key.label,
                        if pinned { "Pinned" } else { "" },
                        !full && !pinned,
                        if pinned {
                            "Already pinned to Charts"
                        } else {
                            &entity
                        },
                    ) {
                        chosen = Some(key);
                    }
                }
            });
    });
    if let Some(key) = chosen {
        let title = match selection {
            Selection::Solid(address) => observation.runtime_bodies.get(address).map_or_else(
                || prepared.object_name(address),
                |body| prepared.spawned_body_name(body),
            ),
            Selection::Host(origin) | Selection::Battery(origin) => {
                super::super::resource_name(prepared, origin)
            }
            _ => captured_address(selection)
                .map_or_else(|| entity.clone(), |address| prepared.object_name(address)),
        };
        if editor
            .analysis
            .plot_pins(lane, &observation.identity)
            .add(Pin { key, title })
            .is_ok_and(|added| added)
        {
            crate::workbench::show_test_charts(editor);
        }
    }
}

fn belongs_to_selection(selection: &Selection, signal: &Signal) -> bool {
    match selection {
        Selection::Encoder(_) => matches!(signal.group, SignalGroup::InputsAndOutputs),
        Selection::Actuation(_) => {
            matches!(signal.group, SignalGroup::Actuation) && !signal.label.starts_with("Brake ")
                || matches!(signal.group, SignalGroup::Motion)
                    && signal.label.starts_with("Requested speed ")
        }
        Selection::Brake(_) => {
            matches!(signal.group, SignalGroup::Actuation) && signal.label.starts_with("Brake ")
        }
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use phoxal::model::identity::{InstanceId, ObjectId};

    #[test]
    fn encoder_and_actuation_offer_their_own_series_at_the_same_joint_address() {
        let address = crate::assembly::Address {
            scope: vec![InstanceId::new("motor").unwrap()],
            object: ObjectId::new("shaft").unwrap(),
        };
        let series = |group, label: &str| Signal {
            entity: address.to_string(),
            group,
            label: label.into(),
            value: 0.,
            reading: None,
        };
        let encoder = Selection::Encoder(address.clone());
        let actuation = Selection::Actuation(address.clone());
        let brake = Selection::Brake(address.clone());
        let joint = Selection::Joint(address.clone());
        for (signal, expected) in [
            (
                series(SignalGroup::InputsAndOutputs, "Encoder velocity (rad/s)"),
                [true, false, false, true],
            ),
            (
                series(SignalGroup::Motion, "Requested speed (RPM)"),
                [false, true, false, true],
            ),
            (
                series(SignalGroup::Actuation, "Requested torque (N·m)"),
                [false, true, false, true],
            ),
            (
                series(SignalGroup::Actuation, "Brake torque (N·m)"),
                [false, false, true, true],
            ),
        ] {
            assert_eq!(
                [&encoder, &actuation, &brake, &joint]
                    .map(|selected| belongs_to_selection(selected, &signal)),
                expected,
                "{}",
                signal.label
            );
        }
    }
}
