//! Read-only canonical Battery observations from the existing energy and docking boundaries.
use super::*;
use crate::ui::widgets::inspector::{caption, numeric_readout, readout};
use crate::{
    resources::{Consumer, Origin},
    run::{Observation, Prepared},
};

fn charge_summary(ui: &mut egui::Ui, prepared: &Prepared, obs: &Observation, origin: &Origin) {
    let model = &prepared.powered.plan.batteries[origin];
    let Some(stored) = obs.powered.batteries.get(origin).copied() else {
        return;
    };
    let fraction = (stored / model.capacity_j).clamp(0., 1.);
    let percent = fraction * 100.;
    let label = if (99.95..100.).contains(&percent) {
        ">99.9% charge".into()
    } else {
        format!("{percent:.1}% charge")
    };
    ui.add(egui::ProgressBar::new(fraction as f32).text(label));
    ui.weak(format!(
        "{:.2} / {:.2} Wh",
        stored / 3600.,
        model.capacity_j / 3600.
    ));
    if let Some(step) = obs.powered.battery_steps.get(origin) {
        numeric_readout(
            ui,
            "Power draw",
            step.consumed_j / (step.duration_ns as f64 / 1e9),
            "W",
        );
        if step.received_j > 0. {
            numeric_readout(
                ui,
                "Charging",
                step.received_j / (step.duration_ns as f64 / 1e9),
                "W",
            );
        } else if stored == 0. {
            readout(ui, "Battery", "Depleted", "");
        } else if let Some(seconds) = crate::run_observation::battery_time_remaining_s(stored, step)
        {
            let hours = seconds / 3600.;
            if hours >= 1. {
                numeric_readout(ui, "Estimated time left", hours, "h");
            } else {
                numeric_readout(ui, "Estimated time left", hours * 60., "min");
            }
            caption(ui, "Based on smoothed recent net draw.");
        }
    } else {
        caption(ui, "Awaiting first energy interval");
    }
}

pub(super) fn battery(
    ui: &mut egui::Ui,
    prepared: &crate::run::Prepared,
    obs: &crate::run::Observation,
    origin: &Origin,
    mode: Mode,
) {
    let plan = &prepared.powered.plan;
    let Some(model) = plan.batteries.get(origin) else {
        ui.colored_label(
            theme::WARNING.color(),
            "Battery unavailable in this capture",
        );
        return;
    };
    let name = resource_name(prepared, origin);
    ui.strong(if name.eq_ignore_ascii_case("Battery") {
        name
    } else {
        format!("{name} · Battery")
    });
    caption(ui, prepared.graph.scope_name(&origin.scope));
    charge_summary(ui, prepared, obs, origin);
    if let Some(body) = &model.body {
        let address = crate::assembly::Address {
            scope: origin.scope.clone(),
            object: body.clone(),
        };
        readout(ui, "Physical target", &object_name(prepared, &address), "");
    }
    let Some(stored) = obs.powered.batteries.get(origin).copied() else {
        ui.colored_label(theme::WARNING.color(), "No captured energy observation");
        return;
    };

    numeric_readout(ui, "Nominal voltage", model.voltage, "V");
    numeric_readout(ui, "Model output limit", model.maximum_w, "W");
    if mode == Mode::Faulted {
        ui.colored_label(
            theme::WARNING.color(),
            "Failed step · retained energy diagnostics",
        );
    }
    if let Some(step) = obs.powered.battery_steps.get(origin) {
        ui.collapsing("Consumption by System", |ui| {
            let mut loads = std::collections::BTreeMap::<_, (f64, f64)>::new();
            for (consumer, watts) in &step.load_w {
                match consumer {
                    Consumer::Physical(scope) => loads.entry(scope).or_default().0 += watts,
                    Consumer::Computing(board) => loads.entry(&board.scope).or_default().1 += watts,
                    _ => {}
                }
            }
            for (scope, (physical, computing)) in loads {
                ui.strong(prepared.graph.scope_name(scope));
                if physical > 0. {
                    numeric_readout(ui, "Motors, sensors and lights", physical, "W");
                }
                if computing > 0. {
                    numeric_readout(ui, "Computing", computing, "W");
                }
                if physical + computing == 0. {
                    caption(ui, "No draw this step");
                }
            }
        });
        ui.collapsing("Energy details", |ui| {
            let seconds = step.duration_ns as f64 / 1e9;
            numeric_readout(ui, "Stored energy", stored, "J");
            numeric_readout(ui, "Debited load energy", step.consumed_j, "J");
            numeric_readout(
                ui,
                "Net storage drain",
                (step.stored_before_j - stored) / seconds,
                "W",
            );
        });
    }
    ui.collapsing("Physical charging", |ui| {
        let mut count = 0;
        for occurrence in &prepared.root.occurrences {
            let Definition::Assembly(component) = prepared.root.definitions[&occurrence.source]
                .document
                .definition()
            else {
                continue;
            };
            for port in &component.charge_ports {
                let port_origin = Origin {
                    scope: occurrence.path.instances.clone(),
                    capability: port.id.clone(),
                };
                if plan.charging_storage.get(&port_origin) != Some(origin) {
                    continue;
                }
                count += 1;
                let address = crate::assembly::Address {
                    scope: port_origin.scope,
                    object: port.id.clone(),
                };
                ui.strong(format!(
                    "{} · {}",
                    object_name(prepared, &address),
                    if port.role == crate::source::ChargeRole::Source {
                        "Dock output"
                    } else {
                        "Dock input"
                    }
                ));
                caption(ui, address.to_string());
                if let Some(step) = obs.charging.get(&address) {
                    caption(ui, step.status);
                    if let Some(peer) = &step.peer {
                        readout(ui, "Physical peer", &peer.to_string(), "");
                    }
                    numeric_readout(
                        ui,
                        if port.role == crate::source::ChargeRole::Source {
                            "Drawn from storage"
                        } else {
                            "Received by storage"
                        },
                        if port.role == crate::source::ChargeRole::Source {
                            step.drawn_j
                        } else {
                            step.received_j
                        },
                        "J",
                    );
                    caption(
                        ui,
                        format!(
                            "Dock interval · {:.6} to {:.6} s",
                            step.started_at_ns as f64 / 1e9,
                            (step.started_at_ns + step.duration_ns) as f64 / 1e9
                        ),
                    );
                } else {
                    caption(ui, "Awaiting first docking interval");
                }
            }
        }
        if count == 0 {
            caption(ui, "No physical charging interface uses this Battery");
        }
    });
}
