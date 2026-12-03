//! Read-only execution details from the existing captured plan and observations.
use super::*;
use crate::powered::{Artifact, ArtifactProvenance};
use crate::resources::{Consumer, Origin};
use crate::ui::widgets::inspector::{caption, numeric_readout, readout};
use phoxal::model::identity::InstanceId;

pub(super) fn captured_application(ui: &mut egui::Ui, origin: &Origin, artifact: &Artifact) {
    let ArtifactProvenance {
        profile,
        rust_target,
    } = artifact.provenance;
    readout(ui, "Computing origin", &origin.to_string(), "");
    readout(ui, "Build profile", profile, "");
    readout(ui, "Rust target", rust_target, "");
    readout(
        ui,
        "Executable size",
        &crate::ui::quantity::file_size(artifact.executable_size as u64),
        "",
    );
}

fn status(
    prepared: &crate::run::Prepared,
    obs: &crate::run::Observation,
    origin: &Origin,
    mode: Mode,
) -> &'static str {
    if mode == Mode::Stopped {
        return "Finished Run";
    }
    if mode == Mode::Faulted {
        return "Run faulted · retained diagnostics";
    }
    if obs.powered.host_faults.contains_key(origin) {
        return "Host stopped";
    }
    let plan = &prepared.powered.plan;
    let consumer = Consumer::Computing(origin.clone());
    let powered = plan.has_external_power(&consumer)
        || plan
            .power
            .get(&consumer)
            .and_then(|supply| obs.powered.batteries.get(supply))
            .is_some_and(|joules| *joules > 0.);
    if !powered {
        "Unpowered"
    } else if mode == Mode::Paused {
        "Available · Paused"
    } else {
        "Available · Running"
    }
}

pub(super) fn driver(
    ui: &mut egui::Ui,
    prepared: &crate::run::Prepared,
    obs: &crate::run::Observation,
    scope: &[InstanceId],
    mode: Mode,
) {
    ui.strong(format!("{} · Driver", prepared.graph.scope_name(scope)));
    let Some((origin, artifact, index, slot)) =
        prepared
            .powered
            .hosts
            .iter()
            .find_map(|(origin, artifact)| {
                artifact
                    .slots
                    .iter()
                    .enumerate()
                    .find(|(_, slot)| slot.driver.scope == scope)
                    .map(|(index, slot)| (origin, artifact, index, slot))
            })
    else {
        ui.colored_label(
            theme::WARNING.color(),
            "No Driver application in this capture",
        );
        return;
    };
    if let Some(source) = prepared.root.definitions.get(&slot.driver.source) {
        caption(
            ui,
            format!("{:?} Driver · captured Run", source.document.kind()),
        );
    }
    readout(
        ui,
        "Occurrence",
        &scope
            .iter()
            .map(|id| id.as_str())
            .collect::<Vec<_>>()
            .join("/"),
        "",
    );
    let availability = if obs.powered.power_retired_drivers.contains(scope) {
        "Retired after physical power loss"
    } else {
        status(prepared, obs, origin, mode)
    };
    readout(ui, "Execution availability", availability, "");
    readout(
        ui,
        "Computing",
        &format!(
            "{} / {}",
            prepared.graph.scope_name(&origin.scope),
            origin.capability
        ),
        "",
    );
    readout(ui, "Driver slot", &index.to_string(), "");
    readout(
        ui,
        "Callback period",
        &slot.driver.configuration.tick_ns.to_string(),
        "ns",
    );
    readout(
        ui,
        "Memory reservation",
        &slot.driver.configuration.memory_bytes.to_string(),
        "B",
    );
    readout(
        ui,
        "Callback fuel",
        &slot.driver.configuration.fuel_per_callback.to_string(),
        "instructions",
    );
    caption(
        ui,
        "Limits are captured reservations, not measured CPU or memory use.",
    );
    ui.collapsing("Driver diagnostics", |ui| {
        for query in &slot.metadata.queries {
            ui.label(format!(
                "Query · {} ({})",
                query.id.rsplit("::").next().unwrap_or(&query.id),
                query.unit
            ));
        }
        for event in &slot.metadata.events {
            ui.label(format!(
                "Event · {}",
                event.id.rsplit("::").next().unwrap_or(&event.id)
            ));
        }
        if slot.metadata.queries.is_empty() && slot.metadata.events.is_empty() {
            ui.weak("No Driver queries or events");
        }
    });
    ui.collapsing("Driver events", |ui| {
        let mut events = obs
            .powered
            .events
            .iter()
            .filter(|event| event.scope == scope)
            .rev()
            .take(32)
            .peekable();
        if events.peek().is_none() {
            ui.weak("No retained events for this Driver");
        }
        for event in events {
            ui.label(format!(
                "{:.6} s · {}",
                event.available_at_ns as f64 / 1e9,
                event.event.id
            ));
        }
        if obs.powered.dropped_events > 0 {
            ui.weak(format!(
                "{} older events dropped from this Run",
                obs.powered.dropped_events
            ));
        }
    });
    ui.collapsing("Captured source", |ui| {
        ui.monospace(slot.driver.source.display().to_string());
        ui.monospace(&slot.driver.configuration.manifest);
        captured_application(ui, origin, artifact);
    });
}

pub(super) fn host(
    ui: &mut egui::Ui,
    prepared: &crate::run::Prepared,
    obs: &crate::run::Observation,
    origin: &Origin,
    mode: Mode,
) {
    let name = resource_name(prepared, origin);
    ui.strong(if prepared.powered.hosts.contains_key(origin) {
        format!("{name} · Virtual Host")
    } else {
        name
    });
    caption(ui, prepared.graph.scope_name(&origin.scope));
    let Some(model) = prepared.powered.plan.computing.get(origin) else {
        ui.colored_label(
            theme::WARNING.color(),
            "Computing is unavailable in this capture",
        );
        return;
    };
    if let Some(body) = &model.body {
        let address = crate::assembly::Address {
            scope: origin.scope.clone(),
            object: body.clone(),
        };
        readout(ui, "Physical target", &object_name(prepared, &address), "");
    }
    readout(ui, "Board Profile", &model.profile, "");
    let plan = &prepared.powered.plan;
    let consumer = Consumer::Computing(origin.clone());
    if let Some(supply) = plan.power.get(&consumer) {
        readout(
            ui,
            "Battery",
            &format!(
                "{} / {}",
                prepared.graph.scope_name(&supply.scope),
                supply.capability
            ),
            "",
        );
    } else if plan.has_external_power(&consumer) {
        readout(ui, "Supply", "External simulation power", "");
    } else {
        readout(ui, "Supply", "No assigned supply", "");
    }
    let Some(artifact) = prepared.powered.hosts.get(origin) else {
        readout(ui, "Execution availability", "No captured application", "");
        caption(ui, "No captured program uses this Computing.");
        return;
    };
    readout(
        ui,
        "Execution availability",
        status(prepared, obs, origin, mode),
        "",
    );
    readout(ui, "Program slots", &artifact.slots.len().to_string(), "");
    ui.collapsing("Captured application", |ui| {
        captured_application(ui, origin, artifact);
    });
    readout(
        ui,
        "Memory reserved",
        &prepared
            .powered
            .plan
            .used_memory
            .get(origin)
            .copied()
            .unwrap_or(0)
            .to_string(),
        "B",
    );
    readout(
        ui,
        "Memory limit",
        &artifact.profile.memory_bytes.to_string(),
        "B",
    );
    numeric_readout(ui, "Idle power", artifact.profile.idle_w, "W");
    if let Some(step) = obs.powered.computing.get(origin) {
        ui.separator();
        caption(
            ui,
            format!(
                "Last Host interval · {:.6} to {:.6} s",
                step.started_at_ns as f64 / 1e9,
                (step.started_at_ns + step.duration_ns) as f64 / 1e9
            ),
        );
        readout(ui, "Callbacks", &step.callbacks.to_string(), "");
        readout(
            ui,
            "Fuel reserved",
            &step.reserved_fuel.to_string(),
            "instructions",
        );
        numeric_readout(ui, "Activity estimate", step.activity_j, "J");
    } else {
        caption(ui, "Awaiting the first Host activity boundary");
    }
    ui.collapsing("Captured execution limits",|ui| {
        readout(ui,"Callback fuel limit",&artifact.profile.maximum_callback_fuel.to_string(),"instructions");
        readout(ui,"Per-step fuel limit",&artifact.profile.maximum_tick_fuel.to_string(),"instructions");
        readout(ui,"Callbacks per step",&artifact.profile.maximum_callbacks_per_tick.to_string(),"");
        readout(ui,"Stack limit",&artifact.profile.stack_bytes.to_string(),"B");
        caption(ui,"Virtual Board limits and conservative energy estimates; no CPU or electrical emulation.");
    });
    ui.collapsing("Assigned programs", |ui| {
        for (index, slot) in artifact.slots.iter().enumerate() {
            if let Some(program) = prepared.powered.plan.programs.get(&slot.driver.scope) {
                ui.label(format!("{} · {}", program.id, program.kind.name()));
            } else {
                ui.label(format!(
                    "{} · Driver",
                    prepared.graph.scope_name(&slot.driver.scope)
                ));
            }
            ui.weak(format!(
                "{} · slot {index}",
                slot.driver
                    .scope
                    .iter()
                    .map(|id| id.as_str())
                    .collect::<Vec<_>>()
                    .join("/")
            ));
            ui.weak(
                if obs
                    .powered
                    .power_retired_drivers
                    .contains(&slot.driver.scope)
                {
                    "Retired after physical power loss"
                } else {
                    status(prepared, obs, origin, mode)
                },
            );
        }
    });
}
