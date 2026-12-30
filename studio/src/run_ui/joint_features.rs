//! Independent physical Joint features, observed without granting command authority.
use super::*;
use crate::{
    assembly::Address,
    ui::widgets::inspector::{caption, numeric_readout, readout},
};
use crate::{resources::Consumer, source::JointKind};

fn interval(ui: &mut egui::Ui, start: u64, duration: u64, mode: Mode) {
    caption(
        ui,
        format!(
            "{} · {:.6} to {:.6} s",
            if mode == Mode::Faulted {
                "Last attempted interval"
            } else {
                "Last physical interval"
            },
            start as f64 / 1e9,
            (start + duration) as f64 / 1e9
        ),
    );
}

fn signal_details(
    ui: &mut egui::Ui,
    prepared: &crate::run::Prepared,
    id: &Address,
    feature: &str,
    period: Option<(u64, u64)>,
    mode: Mode,
) {
    let details = |ui: &mut egui::Ui| {
        caption(ui, id.to_string());
        if let Some((start, duration)) = period {
            interval(ui, start, duration, mode);
        }
    };
    if prepared.allows_direct() && mode != Mode::Faulted {
        ui.collapsing("Signal details", details);
    } else {
        ui.strong(format!("{} · {feature}", object_name(prepared, id)));
        details(ui);
    }
}

pub(super) fn actuation(
    ui: &mut egui::Ui,
    prepared: &crate::run::Prepared,
    obs: &crate::run::Observation,
    id: &Address,
    mode: Mode,
) {
    signal_details(
        ui,
        prepared,
        id,
        "Actuation",
        obs.actuation
            .get(id)
            .map(|step| (step.started_at_ns, step.duration_ns)),
        mode,
    );
    let Some(joint) = prepared
        .graph
        .constraints
        .iter()
        .find(|c| &c.address == id)
        .and_then(|c| c.joint.as_ref())
    else {
        ui.colored_label(theme::WARNING.color(), "Joint unavailable in this capture");
        return;
    };
    let tuned = obs.tuning.joint(id, joint);
    let joint = tuned.as_ref().unwrap_or(joint);
    let Some(model) = &joint.actuation else {
        ui.colored_label(
            theme::WARNING.color(),
            "Actuation unavailable in this capture",
        );
        return;
    };
    let (effort, speed) = if joint.kind == JointKind::Linear {
        ("N", "m/s")
    } else {
        ("N m", "rad/s")
    };
    if let Some(step) = obs.actuation.get(id) {
        use crate::run::ActuationLimit;
        use phoxal::driver::MotorMode;
        match step.target {
            Some((MotorMode::Velocity, target)) => {
                numeric_readout(ui, "Velocity target", target, speed);
                if let Some(actual) = obs.joint_velocities.get(id) {
                    numeric_readout(ui, "Actual velocity", *actual, speed);
                }
            }
            Some((MotorMode::Position, target)) => {
                let coordinate = if joint.kind == JointKind::Linear {
                    "m"
                } else {
                    "rad"
                };
                numeric_readout(ui, "Position target", target, coordinate);
                if let Some(actual) = obs.coordinates.get(id) {
                    numeric_readout(ui, "Actual position", *actual, coordinate);
                }
            }
            None => {
                caption(ui, "No active target");
            }
            Some((MotorMode::Effort, _)) => {}
        }
        numeric_readout(ui, "Requested effort", step.requested_effort, effort);
        if model.response.is_some() {
            numeric_readout(ui, "Motor response effort", step.modeled_effort, effort);
        }
        numeric_readout(ui, "Applied effort", step.applied_effort, effort);
        if let Some(limit) = step.limit {
            readout(
                ui,
                "Limiting factor",
                match limit {
                    ActuationLimit::Effort => "Maximum effort",
                    ActuationLimit::MotorResponse => "Motor response",
                    ActuationLimit::Speed => "Maximum speed",
                    ActuationLimit::Power => "Available power",
                },
                "",
            );
        }
        numeric_readout(ui, "Motor work", step.work_j, "J");
        if model.stall_loss_w > 0. || model.response.as_ref().is_some_and(|r| r.efficiency < 1.) {
            numeric_readout(ui, "Energy above idle", step.electrical_j, "J");
        }
    } else {
        caption(ui, "Awaiting first Actuation interval");
    }
    let plan = &prepared.powered.plan;
    let consumer = Consumer::Physical(id.scope.clone());
    let supply = plan.power.get(&consumer);
    readout(
        ui,
        if matches!(mode, Mode::Stopped | Mode::Faulted) {
            "Captured power"
        } else {
            "Power availability"
        },
        if plan.has_external_power(&consumer) {
            "External simulation power"
        } else if supply
            .and_then(|battery| obs.powered.batteries.get(battery))
            .is_some_and(|j| *j > 0.)
        {
            "Power available"
        } else {
            "Unpowered"
        },
        "",
    );
    if let Some(supply) = supply {
        readout(ui, "Battery", &supply.to_string(), "");
    }
    ui.separator();
    numeric_readout(ui, "Maximum effort", model.maximum_effort, effort);
    numeric_readout(ui, "Maximum speed", model.maximum_speed, speed);
    numeric_readout(ui, "Idle demand", model.idle_w, "W");
    numeric_readout(ui, "Maximum demand", model.maximum_w, "W");
    if model.stall_loss_w > 0. {
        numeric_readout(ui, "Extra power at stall", model.stall_loss_w, "W");
    }
    if let Some(response) = &model.response {
        numeric_readout(
            ui,
            "Joint-side stall effort",
            response.joint_stall_effort(),
            effort,
        );
        numeric_readout(
            ui,
            "Joint-side no-load speed",
            response.joint_no_load_speed(),
            speed,
        );
        if let Some([rated_speed, rated_effort]) = response.rated_point {
            numeric_readout(
                ui,
                "Joint-side rated effort",
                rated_effort * response.gear_ratio * response.efficiency,
                effort,
            );
            numeric_readout(
                ui,
                "Joint-side rated speed",
                rated_speed / response.gear_ratio,
                speed,
            );
        }
    }
    caption(
        ui,
        "The motor model, available power and command duration limit applied effort.",
    );
}

pub(super) fn brake(
    ui: &mut egui::Ui,
    prepared: &crate::run::Prepared,
    obs: &crate::run::Observation,
    id: &Address,
    mode: Mode,
) {
    signal_details(
        ui,
        prepared,
        id,
        "Brake",
        obs.brakes
            .get(id)
            .map(|step| (step.started_at_ns, step.duration_ns)),
        mode,
    );
    let Some(joint) = prepared
        .graph
        .constraints
        .iter()
        .find(|c| &c.address == id)
        .and_then(|c| c.joint.as_ref())
    else {
        ui.colored_label(theme::WARNING.color(), "Joint unavailable in this capture");
        return;
    };
    let tuned = obs.tuning.joint(id, joint);
    let joint = tuned.as_ref().unwrap_or(joint);
    let Some(model) = &joint.brake else {
        ui.colored_label(theme::WARNING.color(), "Brake unavailable in this capture");
        return;
    };
    let (effort, damping) = if joint.kind == JointKind::Linear {
        ("N", "N s/m")
    } else {
        ("N m", "N m s/rad")
    };
    readout(ui, "Operating mode", "Passive · independent of power", "");
    if let Some(step) = obs.brakes.get(id) {
        numeric_readout(ui, "Applied resistance", step.applied_effort, effort);
        numeric_readout(ui, "Dissipated work", step.dissipated_j, "J");
    } else {
        caption(ui, "Awaiting first Brake interval");
    }
    numeric_readout(ui, "Viscous damping", model.damping, damping);
    numeric_readout(ui, "Maximum resistance", model.maximum_effort, effort);
    caption(
        ui,
        "This passive brake resists motion even without power. It cannot lock a position.",
    );
}
