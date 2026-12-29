//! Direct commands in an isolated simulation of the current assembly.
use super::{Editor, Mode, Selection, egui, theme, widgets};
use crate::{
    assembly::Address,
    preparation::Job,
    run::{
        Observation, Prepared,
        device_check::{self, Report},
        live_inspector::{Direct, Lease, Setting, Tuning},
    },
    source::JointKind,
};
use phoxal::physical::Validity;
use std::{
    collections::BTreeMap,
    sync::Arc,
    time::{Duration, Instant},
};

#[derive(Default)]
pub(crate) struct Panel {
    outputs: BTreeMap<Address, (bool, f64)>,
    sent: Option<Instant>,
    checking: Option<Job<Report>>,
    result: Option<Result<Report, String>>,
    tuning: Tuning,
}

fn device_name<'a>(prepared: &'a Prepared, address: &Address) -> &'a str {
    let name = prepared.graph.scope_name(&address.scope);
    name.split_once(" / ")
        .map_or(name, |(_, relative)| relative)
}

fn speed(angular: bool) -> &'static str {
    if angular { "rad/s" } else { "m/s" }
}

pub(super) fn show(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    prepared: &Arc<Prepared>,
    obs: &Observation,
    selection: &mut Option<Selection>,
) {
    let Some(subject) = editor.try_system.as_ref().map(|t| t.subject.clone()) else {
        return;
    };
    let mut panel = std::mem::take(&mut editor.run.inspector.manual);
    let mut commands = BTreeMap::new();
    let mut have_sensor = false;
    let mut have_camera = false;
    let live = !editor.run.replay.active()
        && !editor.run.state.resetting
        && !editor.run.preparing
        && matches!(editor.run.state.mode, Mode::Running | Mode::Paused);
    ui.strong("Manual simulation");
    ui.weak(if !live {
        "Read-only. Return to the live run to control devices."
    } else if prepared
        .root
        .root()
        .definition()
        .children()
        .iter()
        .any(|item| item.id.as_str() == crate::try_system::CAMERA_TARGET)
    {
        "The orange target is fixed in the starting scene."
    } else {
        "Programs are off. Select devices to test together."
    });
    let previous = panel.outputs.clone();
    for c in &prepared.graph.constraints {
        let address = &c.address;
        if address.scope.first() != Some(&subject) {
            continue;
        }
        let Some(joint) = &c.joint else { continue };
        let Some(model) = &joint.actuation else {
            continue;
        };
        let angular = joint.kind == JointKind::Rotational;
        let (key, default, unit) = if model.servo.is_some() {
            (Setting::MaximumSpeed, model.maximum_speed, speed(angular))
        } else {
            (
                Setting::MaximumEffort,
                model.maximum_effort,
                if angular { "N·m" } else { "N" },
            )
        };
        let limit = obs.tuning.get(address, key, default);
        let (enabled, value) = panel
            .outputs
            .entry(address.clone())
            .or_insert((false, 0.1 * limit));
        *value = value.clamp(-limit, limit);
        ui.push_id(address, |ui| {
            let title = device_name(prepared, address);
            let name = prepared.object_name(address);
            ui.add_space(4.);
            ui.add_enabled_ui(live, |ui| {
                ui.checkbox(enabled, title)
                    .on_hover_text(address.to_string());
                ui.horizontal_wrapped(|ui| {
                    let label = ui.add(
                        egui::Label::new(&name)
                            .truncate()
                            .selectable(false)
                            .sense(egui::Sense::click()),
                    );
                    if label.clicked() {
                        *selection = Some(Selection::Actuation(address.clone()));
                    }
                    ui.add(
                        egui::DragValue::new(value)
                            .speed(0.005 * limit)
                            .range(-limit..=limit)
                            .max_decimals(4)
                            .suffix(format!(" {unit}")),
                    )
                    .labelled_by(label.id);
                });
            });
            if joint.encoder.is_some() {
                let reading = obs
                    .powered
                    .encoders
                    .get(address)
                    .filter(|r| r.validity == Validity::Fresh)
                    .and_then(|r| r.value);
                let label = reading.map_or_else(
                    || "Encoder unavailable".to_string(),
                    |v| format!("Encoder  {:+.3} {}", v.velocity, speed(angular)),
                );
                ui.weak(label);
            }
        });
        if *enabled {
            commands.insert(
                address.clone(),
                if model.servo.is_some() {
                    Direct::Velocity(*value)
                } else {
                    Direct::Effort(*value)
                },
            );
        }
    }

    for occurrence in &prepared.root.occurrences {
        let scope = &occurrence.path.instances;
        if scope.first() != Some(&subject) {
            continue;
        }
        let Some(model) = prepared.graph.assembly(scope) else {
            continue;
        };
        let lights = model
            .lights
            .iter()
            .map(|light| (&light.id, Direct::Illuminate));
        let cups = model.vacuums.iter().map(|cup| (&cup.id, Direct::Grip));
        for (id, command) in lights.chain(cups) {
            let address = Address {
                scope: scope.clone(),
                object: id.clone(),
            };
            let enabled = &mut panel.outputs.entry(address.clone()).or_default().0;
            ui.push_id(&address, |ui| {
                ui.add_enabled(
                    live,
                    egui::Checkbox::new(
                        enabled,
                        format!(
                            "{} · {}",
                            device_name(prepared, &address),
                            prepared.object_name(&address)
                        ),
                    ),
                );
                if let Some(reading) = obs.powered.vacuums.get(&address) {
                    ui.weak(super::physical_capabilities::grip(reading));
                }
            });
            if *enabled {
                commands.insert(address, command);
            }
        }
    }
    if !panel.outputs.is_empty() {
        ui.add_space(6.);
        let running = live && editor.run.state.mode == Mode::Running;
        let button = widgets::button::hold_action(
            ui,
            "Hold to run",
            widgets::Action::Primary,
            running && !commands.is_empty(),
            ui.available_width(),
        );
        let held = crate::ui::controller::holding(ui, &button);
        let now = Instant::now();
        if held
            && panel
                .sent
                .is_none_or(|sent| now.saturating_duration_since(sent) >= Duration::from_millis(32))
        {
            let lease = Lease {
                commands: commands.clone(),
                until: now + Duration::from_millis(150),
            };
            if let Err(error) = editor
                .run
                .command_devices(obs.identity.clone(), Some(lease))
            {
                editor.fail(error);
            } else if panel.sent.is_none() {
                editor.run.replay.mark(obs.time_ns, "Manual control".into());
            }
            panel.sent = Some(now);
        } else if !held && panel.sent.take().is_some() && live {
            let _ = editor.run.command_devices(obs.identity.clone(), None);
        }
        if held {
            ui.ctx().request_repaint_after(Duration::from_millis(32));
        }
        if live {
            ui.weak(if !running {
                "Resume to run selected devices."
            } else if commands.is_empty() {
                "Select a device first."
            } else if held {
                "Release or press Esc to end the command."
            } else {
                "Release to end the command. Wheels may coast."
            });
        }
    }
    for occurrence in &prepared.root.occurrences {
        let scope = &occurrence.path.instances;
        if scope.first() != Some(&subject) {
            continue;
        }
        let Some(model) = prepared.graph.assembly(scope) else {
            continue;
        };
        for sensor in &model.perception_sensors {
            have_sensor = true;
            // Camera panes already follow live and replay time and respect the user's layout.
            if sensor.camera.is_some() {
                have_camera = true;
                continue;
            }
            let address = Address {
                scope: scope.clone(),
                object: sensor.id.clone(),
            };
            ui.push_id(&address, |ui| {
                ui.add_space(5.);
                ui.strong(prepared.object_name(&address))
                    .on_hover_text(address.to_string());
                if widgets::button::action(ui, "See readings", widgets::Action::Ordinary, true)
                    .clicked()
                {
                    *selection = Some(Selection::PerceptionSensor(address.clone()));
                }
            });
        }
    }
    if have_camera {
        ui.weak("Use Views to show or hide camera feeds.");
    }
    if panel.outputs != previous || obs.tuning != panel.tuning {
        panel.tuning = obs.tuning.clone();
        panel.checking = None;
        panel.result = None;
    }
    let motors = commands
        .values()
        .any(|c| matches!(c, Direct::Velocity(_) | Direct::Effort(_)));
    if live && (motors || have_sensor) {
        ui.add_space(8.);
        if let Some(result) = panel.checking.as_mut().and_then(Job::poll) {
            panel.result = Some(result);
            panel.checking = None;
        }
        if panel.checking.is_some() {
            ui.horizontal_wrapped(|ui| {
                ui.spinner();
                ui.label("Checking devices…");
                if ui.button("Cancel").clicked() {
                    panel.checking = None;
                }
            });
        } else {
            let label = if motors {
                "Check motion"
            } else {
                "Check alignment"
            };
            if widgets::button::action(ui, label, widgets::Action::Ordinary, true).clicked() {
                let world = prepared.clone();
                let tuning = obs.tuning.clone();
                panel.checking = Some(Job::spawn(move |cancel| {
                    device_check::run(world, subject, commands, tuning, &cancel)
                }));
                panel.result = None;
            }
            ui.weak(if motors {
                "Tests these outputs for 0.4 s in a copy of the starting scene."
            } else {
                "Checks sensor direction in a copy of the starting scene."
            });
        }
        match &panel.result {
            Some(Ok(report)) => {
                ui.add_space(theme::GAP);
                ui.separator();
                ui.strong(if motors {
                    "Motion check results"
                } else {
                    "Alignment check results"
                });
                results(ui, prepared, report);
            }
            Some(Err(error)) => {
                ui.colored_label(theme::WARNING.color(), error);
            }
            None => {}
        }
    }
    ui.add_space(6.);
    ui.separator();
    editor.run.inspector.manual = panel;
}

fn results(ui: &mut egui::Ui, prepared: &Prepared, report: &Report) {
    for response in &report.responses {
        let unit = speed(response.rotational);
        ui.add_space(theme::GAP);
        ui.strong(device_name(prepared, &response.address));
        ui.label(format!("Axis  {:+.3} {unit}", response.speed));
        if response.has_encoder {
            ui.label(response.encoder.map_or_else(
                || "No fresh encoder reading".to_string(),
                |v| format!("Encoder  {v:+.3} {unit}"),
            ));
        }
    }
    if let Some(travel) = &report.travel {
        ui.add_space(theme::GAP);
        ui.strong(format!("{} travel", prepared.object_name(&travel.body)));
        ui.label(format!("Under power  {:.1} mm", 1000. * travel.drive_m));
        let coast = 1000. * travel.coast_m;
        if travel.settled {
            ui.label(format!("After release  {coast:.1} mm to rest"));
        } else {
            ui.colored_label(
                theme::WARNING.color(),
                format!("{coast:.1} mm after release. Still moving at 2 s."),
            );
        }
    } else if !report.responses.is_empty() {
        ui.weak("Set a primary body to measure travel.");
    }
    for reading in &report.alignment {
        let [x, y, z] = reading.axis.map(|v| if v.abs() < 0.005 { 0. } else { v });
        ui.strong(prepared.object_name(&reading.address));
        ui.label(format!(
            "Facing in world axes\nX {x:+.2}   Y {y:+.2}   Z {z:+.2}"
        ));
        if let Some(depth) = &reading.depth_returns {
            if depth.valid_pixels == 0 {
                ui.colored_label(theme::WARNING.color(), "Fresh frame, no depth returns");
            } else {
                ui.weak(format!(
                    "Depth returns  {} / {} px",
                    depth.valid_pixels, depth.total_pixels
                ));
            }
        } else {
            ui.weak(if reading.fresh {
                "Fresh sample"
            } else {
                "No fresh sample at 0.3 s"
            });
        }
    }
}
