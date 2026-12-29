//! Joint-owned capability tabs and run-local physical controls.

use super::*;
use crate::{
    assembly::Address,
    run::{
        Observation, Prepared,
        live_inspector::{Direct, Setting},
    },
    source::JointKind,
};
use std::time::{Duration, Instant};

pub(super) fn selection_header(ui: &mut egui::Ui, editor: &mut Editor, prepared: &Prepared) {
    let Some(selection) = inspector(editor).selection.as_ref() else {
        return;
    };
    let body = match selection {
        Selection::Solid(address) => Some(address.clone()),
        Selection::Light(address) => prepared
            .graph
            .assembly(&address.scope)
            .and_then(|a| a.lights.iter().find(|l| l.id == address.object))
            .map(|light| Address {
                scope: address.scope.clone(),
                object: light.body.clone(),
            }),
        _ => None,
    };
    if let Some(body) = body {
        let options = body_controls(&prepared.graph, &body);
        if options.len() > 1 {
            ui.weak(format!(
                "{} · Select a control",
                object_name(prepared, &body)
            ));
            let mut next = None;
            ui.horizontal_wrapped(|ui| {
                for option in options {
                    if let Selection::Light(id) | Selection::Actuation(id) = &option
                        && widgets::tabs::button(
                            ui,
                            &option == selection,
                            &object_name(prepared, id),
                        )
                        .clicked()
                    {
                        next = Some(option);
                    }
                }
            });
            if let Some(next) = next {
                inspect_marker(editor, next);
            }
            return;
        }
    }
    let (address, active) = match selection {
        Selection::Joint(address) => (address, "Overview"),
        Selection::Actuation(address) => (address, "Actuator"),
        Selection::Encoder(address) => (address, "Encoder"),
        Selection::Brake(address) => (address, "Brake"),
        Selection::Light(address) => {
            ui.weak("Indicator light");
            ui.heading(object_name(prepared, address));
            return;
        }
        _ => return,
    };
    let Some(joint) = prepared
        .graph
        .constraints
        .iter()
        .find(|c| &c.address == address)
        .and_then(|c| c.joint.as_ref())
    else {
        return;
    };
    ui.horizontal_wrapped(|ui| {
        ui.weak(format!("{} ›", prepared.graph.scope_name(&address.scope)));
        ui.strong(object_name(prepared, address));
    });
    let mut next = None;
    ui.horizontal_wrapped(|ui| {
        for (label, selection) in [
            ("Overview", Some(Selection::Joint(address.clone()))),
            (
                "Actuator",
                joint
                    .actuation
                    .as_ref()
                    .map(|_| Selection::Actuation(address.clone())),
            ),
            (
                "Encoder",
                joint
                    .encoder
                    .as_ref()
                    .map(|_| Selection::Encoder(address.clone())),
            ),
            (
                "Brake",
                joint
                    .brake
                    .as_ref()
                    .map(|_| Selection::Brake(address.clone())),
            ),
        ] {
            if let Some(selection) = selection
                && widgets::tabs::button(ui, label == active, label).clicked()
            {
                next = Some(selection);
            }
        }
    });
    if let Some(next) = next {
        inspector_mut(editor).selection = Some(next);
        editor.revision = editor.revision.wrapping_add(1);
    }
}

/// Returns whether the hold control already shows the current light output.
pub(super) fn show(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    prepared: &Prepared,
    observation: &Observation,
    selection: &Selection,
    interactive: bool,
) -> bool {
    use Setting::*;
    let (address, fields): (&Address, &[(Setting, &str, &str)]) = match selection {
        Selection::Joint(address) => (
            address,
            &[(Damping, "Viscous damping", ""), (Friction, "Friction", "")],
        ),
        Selection::Actuation(address) => (
            address,
            &[
                (MaximumEffort, "Maximum effort", ""),
                (MaximumSpeed, "Speed limit", ""),
                (VelocityGain, "Velocity gain", ""),
            ],
        ),
        Selection::Encoder(address) => (
            address,
            &[
                (EncoderPeriod, "Sampling period", "ms"),
                (EncoderResolution, "Resolution", ""),
            ],
        ),
        Selection::Brake(address) => (
            address,
            &[
                (BrakeDamping, "Brake damping", ""),
                (BrakeEffort, "Maximum brake effort", ""),
            ],
        ),
        Selection::Light(address) => (
            address,
            &[
                (LightIntensity, "Peak intensity", "cd"),
                (LightPower, "Power draw", "W"),
            ],
        ),
        _ => return false,
    };
    let can_control = interactive
        && !editor.run.replay.active()
        && matches!(editor.run.state.mode, Mode::Running | Mode::Paused)
        && !editor.run.state.resetting
        && !editor.run.preparing;
    let direct_available = prepared.allows_direct() && !prepared.devices_only;
    if can_control
        && !prepared.devices_only
        && !direct_available
        && matches!(selection, Selection::Light(_) | Selection::Actuation(_))
    {
        ui.weak("Program active · Use Devices → Try manually.");
    }
    let light_control = can_control && direct_available && matches!(selection, Selection::Light(_));
    if light_control {
        direct_command(
            ui,
            editor,
            observation,
            address,
            (Direct::Illuminate, "Hold to illuminate"),
        );
    }

    if can_control {
        let joint = prepared
            .graph
            .constraints
            .iter()
            .find(|c| &c.address == address)
            .and_then(|c| c.joint.as_ref());
        let light = prepared
            .graph
            .assembly(&address.scope)
            .and_then(|a| a.lights.iter().find(|light| light.id == address.object));
        let rotational = joint.is_some_and(|joint| joint.kind == JointKind::Rotational);
        let effort = if rotational { "N·m" } else { "N" };
        let speed = if rotational { "rad/s" } else { "m/s" };
        let direct = if direct_available && matches!(selection, Selection::Actuation(_)) {
            joint
                .and_then(|joint| joint.actuation.as_ref())
                .map(|model| {
                    let (setting, default, unit) = if model.servo.is_some() {
                        (MaximumSpeed, model.maximum_speed, speed)
                    } else {
                        (MaximumEffort, model.maximum_effort, effort)
                    };
                    let limit = observation.tuning.get(address, setting, default);
                    let key = ui.id().with(("direct-command-value", address));
                    let mut value = ui
                        .data_mut(|data| data.get_temp::<f64>(key))
                        .unwrap_or(limit * 0.25)
                        .clamp(-limit, limit);
                    widgets::form::control_row(
                        ui,
                        if model.servo.is_some() {
                            "Target speed"
                        } else {
                            "Target effort"
                        },
                        |ui, id| {
                            ui.add(
                                egui::DragValue::new(&mut value)
                                    .range(-limit..=limit)
                                    .speed(limit * 0.015)
                                    .suffix(format!(" {unit}")),
                            )
                            .labelled_by(id);
                        },
                    );
                    ui.data_mut(|data| data.insert_temp(key, value));
                    if model.servo.is_some() {
                        (Direct::Velocity(value), "Hold to drive actuator")
                    } else {
                        (Direct::Effort(value), "Hold to apply effort")
                    }
                })
        } else {
            None
        };
        if let Some(direct) = direct {
            direct_command(ui, editor, observation, address, direct);
        }
        let mut settings = fields
            .iter()
            .filter_map(|&(key, label, unit)| {
                let default = joint
                    .and_then(|joint| key.joint_default(joint))
                    .or_else(|| light.and_then(|light| key.light_default(light)))?;
                let unit = match key {
                    MaximumEffort | BrakeEffort | Friction => effort,
                    MaximumSpeed => speed,
                    EncoderResolution => {
                        if rotational {
                            "rad"
                        } else {
                            "m"
                        }
                    }
                    Damping | BrakeDamping => {
                        if rotational {
                            "N·m·s/rad"
                        } else {
                            "N·s/m"
                        }
                    }
                    _ => unit,
                };
                Some((key, label, unit, default))
            })
            .peekable();
        if let Some((_, name, ..)) = settings.peek() {
            let modified = observation
                .tuning
                .values
                .get(address)
                .is_some_and(|values| fields.iter().any(|(key, _, _)| values.contains_key(key)));
            let label = if modified {
                "Simulation settings · Changed"
            } else {
                "Simulation settings"
            };
            let id = ui.id().with(("simulation-settings", address, name));
            widgets::dialog::disclosure(ui, label, id, false, |ui| {
                let reset =
                    widgets::action(ui, "Reset to defaults", widgets::Action::Ordinary, modified)
                        .clicked();
                let mut updates = Vec::new();
                for (key, label, unit, default) in settings {
                    if reset {
                        updates.push((key, None));
                        continue;
                    }
                    let mut value = observation.tuning.get(address, key, default);
                    widgets::form::control_row(ui, label, |ui, id| {
                        let suffix = if unit.is_empty() {
                            String::new()
                        } else {
                            format!(" {unit}")
                        };
                        if ui
                            .add(
                                egui::DragValue::new(&mut value)
                                    .range(key.range(default))
                                    .speed((default.abs() * 0.015).max(0.001))
                                    .suffix(suffix),
                            )
                            .labelled_by(id)
                            .changed()
                        {
                            updates.push((key, Some(value)));
                        }
                    });
                }
                if !updates.is_empty() {
                    match editor
                        .run
                        .tune(observation.identity.clone(), address.clone(), updates)
                    {
                        Err(error) => editor.fail(error),
                        Ok(()) => editor
                            .run
                            .replay
                            .mark(observation.time_ns, format!("Settings · {address}")),
                    }
                }
            });
            ui.separator();
        }
    }
    light_control
}

fn direct_command(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    observation: &Observation,
    address: &Address,
    (command, label): (Direct, &str),
) {
    let running = editor.run.state.mode == Mode::Running;
    let light = matches!(command, Direct::Illuminate);
    let output = observation.powered.lights.get(address).filter(|_| light);
    let unpowered = output.is_some_and(|output| !output.powered);
    let response = ui
        .horizontal_wrapped(|ui| {
            let response = widgets::button::hold_action(
                ui,
                label,
                widgets::Action::Primary,
                running && !unpowered,
                0.,
            );
            if light {
                let (status, color) = match output {
                    Some(output) if output.current_on => ("Light on", theme::SUCCESS.color()),
                    Some(output) if !output.powered => {
                        ("No simulation power", theme::WARNING.color())
                    }
                    Some(_) => ("Light off", theme::SECONDARY.color()),
                    None => ("Awaiting light output", theme::SECONDARY.color()),
                };
                ui.colored_label(color, status);
            }
            response
        })
        .inner;
    let response = response.on_disabled_hover_text(if unpowered {
        "Supply simulation power to illuminate this light."
    } else {
        "Resume playback to apply this command."
    });
    let now = Instant::now();
    let key = response.id.with(&observation.identity);
    let held = crate::ui::controller::holding(ui, &response);
    let sent = ui.data_mut(|data| data.get_temp::<Instant>(key));
    if held
        && sent.is_none_or(|sent| now.saturating_duration_since(sent) >= Duration::from_millis(32))
    {
        if let Err(error) = editor.run.direct(
            observation.identity.clone(),
            Some((address.clone(), command, now + Duration::from_millis(150))),
        ) {
            editor.fail(error);
        } else if sent.is_none() {
            editor
                .run
                .replay
                .mark(observation.time_ns, format!("Override · {address}"));
        }
        ui.data_mut(|data| data.insert_temp(key, now));
    } else if !held && sent.is_some() {
        let _ = editor.run.direct(observation.identity.clone(), None);
        ui.data_mut(|data| data.remove::<Instant>(key));
    }
    if held {
        ui.ctx().request_repaint_after(Duration::from_millis(32));
    }
    ui.weak(if !running {
        "Resume playback to send a direct simulation command."
    } else if light {
        "Release to end direct control."
    } else if held {
        "Direct command held"
    } else {
        "Release to end the command. The device may coast."
    });
    ui.separator();
}
