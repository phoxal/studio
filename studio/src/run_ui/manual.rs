//! Direct commands in an isolated simulation of the current assembly.
use super::{Editor, Mode, Selection, egui, theme, widgets};
use crate::{
    assembly::Address,
    preparation::Job,
    run::{
        Observation, Prepared,
        device_check::{self, Report},
        live_inspector::{Direct, Setting, Tuning},
    },
    source::JointKind,
};
use phoxal::{model::identity::InstanceId, physical::Validity};
use std::{collections::BTreeMap, sync::Arc};

#[derive(Default)]
pub(crate) struct Panel {
    outputs: BTreeMap<Address, (bool, f64)>,
    pub(super) devices: bool,
    single_control: Option<(egui::ViewportId, u64, Address)>,
    check: Option<Check>,
}

/// Record what actually went into the diagnostic, including speed edits shared
/// with the inspector. A result is useful only for those exact settings.
struct Check {
    commands: BTreeMap<Address, Direct>,
    tuning: Tuning,
    state: CheckState,
}

enum CheckState {
    Running(Job<Report>),
    Finished(Result<Report, String>),
}

impl Panel {
    /// An inspector can control the device if this viewport has no visible
    /// control for it. A multi-output panel always controls a separate group.
    pub(super) fn shows_single_control(&self, ui: &egui::Ui, address: &Address) -> bool {
        self.single_control
            .as_ref()
            .is_some_and(|(id, pass, axis)| {
                *id == ui.ctx().viewport_id()
                    && *pass == ui.ctx().cumulative_pass_nr()
                    && axis == address
            })
    }

    pub(crate) fn motor(&mut self, axis: &Address, limit: f64) -> &mut (bool, f64) {
        let output = self
            .outputs
            .entry(axis.clone())
            .or_insert((false, 0.1 * limit));
        output.1 = output.1.clamp(-limit, limit);
        output
    }
}

pub(super) fn device_name<'a>(prepared: &'a Prepared, address: &Address) -> &'a str {
    let name = prepared.graph.scope_name(&address.scope);
    name.split_once(" / ")
        .map_or(name, |(_, relative)| relative)
}

/// Match the displayed precision so a stationary wheel never appears to roll backwards.
pub(super) fn signed_speed(value: f64) -> String {
    if value.abs() < 0.0005 {
        "0.000".into()
    } else {
        format!("{value:+.3}")
    }
}

fn speed(angular: bool) -> &'static str {
    if angular { "rad/s" } else { "m/s" }
}

/// All manual control surfaces use the captured device and the live tuning
/// limit. A velocity servo and an effort-only drive accept different commands.
#[derive(Clone, Copy)]
pub(super) struct Motor {
    pub limit: f64,
    pub unit: &'static str,
    servo: bool,
}

impl Motor {
    pub fn from_joint(
        joint: &crate::source::Joint,
        observation: &Observation,
        address: &Address,
    ) -> Option<Self> {
        let model = joint.actuation.as_ref()?;
        let angular = joint.kind == JointKind::Rotational;
        let servo = model.servo.is_some();
        let (key, default, unit) = if servo {
            (Setting::MaximumSpeed, model.maximum_speed, speed(angular))
        } else {
            (
                Setting::MaximumEffort,
                model.maximum_effort,
                if angular { "N·m" } else { "N" },
            )
        };
        Some(Self {
            limit: observation.tuning.get(address, key, default),
            unit,
            servo,
        })
    }

    pub fn command(self, value: f64) -> Direct {
        if self.servo {
            Direct::Velocity(value)
        } else {
            Direct::Effort(value)
        }
    }

    pub fn control(
        self,
        ui: &mut egui::Ui,
        panel: &mut Panel,
        address: &Address,
    ) -> (Direct, &'static str) {
        let value = &mut panel.motor(address, self.limit).1;
        widgets::form::control_row(
            ui,
            if self.servo {
                "Target speed"
            } else {
                "Target effort"
            },
            |ui, id| {
                ui.horizontal(|ui| {
                    self.field(ui, value).labelled_by(id);
                    Self::reverse(ui, value, "Reverse target");
                });
            },
        );
        (
            self.command(*value),
            if self.servo {
                "Hold to drive actuator"
            } else {
                "Hold to apply effort"
            },
        )
    }

    /// Change the sign without losing the calibrated magnitude or sending a command.
    fn reverse(ui: &mut egui::Ui, value: &mut f64, label: &str) {
        let response = widgets::button::toolbar_glyph(
            ui,
            label,
            "Reverse this target. The change takes effect on the next press.",
            None,
            *value != 0.,
            egui::Vec2::splat(28.),
            |p, c, color| {
                let stroke = egui::Stroke::new(1.5, color);
                for sign in [1., -1.] {
                    let to = c + egui::vec2(7., -3.) * sign;
                    p.line_segment([to - egui::vec2(14., 0.) * sign, to], stroke);
                    p.line_segment([to - egui::vec2(3.2, 3.2) * sign, to], stroke);
                }
            },
        );
        if response.clicked() {
            *value = -*value;
        }
    }

    fn field(self, ui: &mut egui::Ui, value: &mut f64) -> egui::Response {
        ui.add(
            egui::DragValue::new(value)
                .speed(self.limit * 0.005)
                .range(-self.limit..=self.limit)
                .max_decimals(4)
                .suffix(format!(" {}", self.unit)),
        )
    }
}

/// Built once per capture. The index is local to that immutable graph.
/// Keep tunable limits and readings out of this description.
#[derive(Default)]
pub(super) struct Devices {
    motors: Vec<Axis>,
    switches: Vec<(Address, Direct)>,
    sensors: Vec<Address>,
    has_sensor: bool,
    supply: bool,
}
struct Axis {
    index: usize,
    device: String,
    name: String,
}

impl Devices {
    pub fn for_subject(prepared: &Prepared, subject: &InstanceId) -> Self {
        let graph = &prepared.graph;
        let mut devices = Self {
            supply: prepared
                .powered
                .plan
                .external_power
                .contains(std::slice::from_ref(subject)),
            ..Default::default()
        };
        let mut counts = BTreeMap::new();
        for (index, constraint) in graph.constraints.iter().enumerate() {
            let axis = &constraint.address;
            if axis.scope.first() != Some(subject)
                || !constraint
                    .joint
                    .as_ref()
                    .is_some_and(|j| j.actuation.is_some())
            {
                continue;
            }
            let device = device_name(prepared, axis);
            *counts.entry(device).or_insert(0_usize) += 1;
            devices.motors.push(Axis {
                index,
                device: device.to_owned(),
                name: prepared.object_name(axis),
            });
        }
        for motor in &mut devices.motors {
            if counts[motor.device.as_str()] > 1 {
                let axis = &graph.constraints[motor.index].address;
                motor.device = format!(
                    "{} · {}",
                    motor.device,
                    axis.scope
                        .last()
                        .expect("a device belongs to a participant")
                );
            }
        }
        for occurrence in &prepared.root.occurrences {
            let scope = &occurrence.path.instances;
            if scope.first() != Some(subject) {
                continue;
            }
            let Some(model) = graph.assembly(scope) else {
                continue;
            };
            let address = |object| Address {
                scope: scope.clone(),
                object,
            };
            devices.switches.extend(
                model
                    .lights
                    .iter()
                    .map(|light| (address(light.id.clone()), Direct::Illuminate)),
            );
            devices.switches.extend(
                model
                    .vacuums
                    .iter()
                    .map(|cup| (address(cup.id.clone()), Direct::Grip)),
            );
            devices.has_sensor |= !model.perception_sensors.is_empty();
            devices.sensors.extend(
                model
                    .perception_sensors
                    .iter()
                    .filter(|s| s.camera.is_none())
                    .map(|s| address(s.id.clone())),
            );
        }
        devices
    }

    fn outputs(&self) -> usize {
        self.motors.len() + self.switches.len()
    }

    pub fn height(&self, canvas: egui::Rect, reporting: bool) -> f32 {
        let rows = self.outputs() + self.sensors.len();
        let wanted = match rows {
            0 | 1 if reporting && self.outputs() == 0 => 190.,
            0 => 40.,
            1 => 168.,
            _ => 249.,
        };
        // Keep the hold and check actions pinned when the list has to scroll.
        f32::min(wanted, (canvas.height() - 148.).max(123.))
    }

    pub fn show(&self, ui: &mut egui::Ui, editor: &mut Editor) {
        let state = editor.displayed_run();
        let (Some(prepared), Some(obs)) = (state.prepared.clone(), state.observation.clone())
        else {
            return;
        };
        let Some(subject) = editor.run.subject.clone() else {
            return;
        };
        let live = prepared.allows_direct()
            && !editor.run.attached()
            && !editor.run.replay.active()
            && matches!(editor.run.state.mode, Mode::Running | Mode::Paused)
            && !editor.run.preparing
            && !editor.run.state.resetting;
        let mut panel = std::mem::take(&mut editor.run.inspector.manual);
        let mut commands = BTreeMap::new();
        let mut selection = None;
        let checkable = live && (!self.motors.is_empty() || self.has_sensor);
        let actions = if self.outputs() > 0 { 34. } else { 0. }
            + if checkable || self.supply { 33. } else { 0. };
        let height = (ui.available_height() - actions).max(0.);
        let reveal = live
            && editor.run.input.is_none()
            && !ui.input(|i| i.pointer.any_down())
            && panel.poll_check();
        let mut close = false;
        if height > 0. {
            egui::ScrollArea::vertical()
                .id_salt(("manual-devices", &subject))
                .max_height(height)
                .min_scrolled_height(height)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    for axis in &self.motors {
                        let constraint = &prepared.graph.constraints[axis.index];
                        let address = &constraint.address;
                        let Some(joint) = constraint.joint.as_ref() else {
                            continue;
                        };
                        let Some(motor) = Motor::from_joint(joint, &obs, address) else {
                            continue;
                        };
                        let (enabled, value) = panel.motor(address, motor.limit);
                        ui.push_id(address, |ui| {
                            ui.spacing_mut().item_spacing.y = 2.;
                            self.toggle(ui, address, &axis.device, enabled, live);
                            let inspect = axis.controls(ui, motor, value, live);
                            if inspect {
                                selection = Some(Selection::Actuation(address.clone()));
                            }
                            if joint.encoder.is_some() {
                                encoder(
                                    ui,
                                    &obs,
                                    address,
                                    joint.kind == JointKind::Rotational,
                                    motor,
                                );
                            }
                        });
                        if *enabled {
                            commands.insert(address.clone(), motor.command(*value));
                        }
                    }
                    for (address, command) in &self.switches {
                        let enabled = &mut panel.outputs.entry(address.clone()).or_default().0;
                        ui.push_id(address, |ui| {
                            let label = format!(
                                "{} · {}",
                                device_name(&prepared, address),
                                prepared.object_name(address)
                            );
                            self.toggle(ui, address, &label, enabled, live);
                            if let Some(reading) = obs.powered.vacuums.get(address) {
                                ui.weak(super::physical_capabilities::grip(reading));
                            }
                        });
                        if *enabled {
                            commands.insert(address.clone(), *command);
                        }
                    }
                    for address in &self.sensors {
                        ui.push_id(address, |ui| {
                            ui.strong(prepared.object_name(address))
                                .on_hover_text(address.to_string());
                            if widgets::button::action(
                                ui,
                                "See readings",
                                widgets::Action::Ordinary,
                                true,
                            )
                            .clicked()
                            {
                                selection = Some(Selection::PerceptionSensor(address.clone()));
                            }
                        });
                    }
                    panel
                        .check
                        .take_if(|check| check.commands != commands || check.tuning != obs.tuning);
                    if let Some(Check {
                        state: CheckState::Finished(result),
                        commands,
                        ..
                    }) = &panel.check
                    {
                        ui.separator();
                        let heading = if has_motor(commands) {
                            "Motion check results"
                        } else {
                            "Alignment check results"
                        };
                        let title = ui
                            .horizontal(|ui| {
                                let title = ui.label(
                                    egui::RichText::new(heading)
                                        .font(crate::ui::typography::semibold(14.))
                                        .color(theme::ACCENT.color()),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if widgets::button::toolbar_icon(
                                            ui,
                                            crate::ui::icons::Icon::Close,
                                            "Close check results",
                                            "Return to the device targets.",
                                            None,
                                            true,
                                        )
                                        .clicked()
                                        {
                                            close = true;
                                        }
                                    },
                                );
                                title
                            })
                            .inner;
                        if reveal {
                            title.scroll_to_me(Some(egui::Align::TOP));
                        }
                        match result {
                            Ok(report) => results(ui, &prepared, report),
                            Err(error) => {
                                ui.colored_label(theme::WARNING.color(), error);
                            }
                        }
                    }
                });
        }
        if close {
            panel.check = None;
        }
        if self.outputs() > 0 {
            let running = live && editor.run.state.mode == Mode::Running;
            let label = if editor.run.attached() {
                "Controlled by client"
            } else if editor.run.replay.active() {
                "Return to live to control"
            } else if !running {
                "Resume to run devices"
            } else if commands.is_empty() {
                "Select a device above"
            } else if commands.len() > 1 {
                "Hold to run together"
            } else {
                "Hold to run"
            };
            let button = widgets::button::hold_action(
                ui,
                label,
                widgets::Action::Primary,
                running && !commands.is_empty(),
                ui.available_width(),
            );
            if self.outputs() == 1
                && ui.clip_rect().contains(button.rect.center())
                && let Some(address) = commands.keys().next()
            {
                panel.single_control = Some((
                    ui.ctx().viewport_id(),
                    ui.ctx().cumulative_pass_nr(),
                    address.clone(),
                ));
            }
            super::direct::hold(
                ui,
                editor,
                &button,
                || commands.clone(),
                "Manual control",
                false,
            );
        }
        ui.horizontal(|ui| {
            if checkable {
                panel.check_action(ui, prepared, subject, commands, &obs.tuning, self.has_sensor);
            }
            if self.supply {
                let note = egui::RichText::new("Simulated supply").small().weak();
                ui.add(egui::Label::new(note).truncate()).on_hover_text(
                    "This robot runs on external power in the simulator. Add a battery to test its limits.",
                );
            }
        });
        editor.run.inspector.manual = panel;
        if let Some(target) = selection {
            super::inspect_marker(editor, target);
        }
    }

    fn toggle(
        &self,
        ui: &mut egui::Ui,
        address: &Address,
        label: &str,
        enabled: &mut bool,
        live: bool,
    ) {
        if self.outputs() == 1 {
            *enabled = true;
            ui.add(egui::Label::new(egui::RichText::new(label).strong()).truncate())
        } else {
            ui.scope(|ui| {
                let visuals = ui.visuals_mut();
                visuals.widgets.inactive.bg_stroke = egui::Stroke::new(1., theme::BORDER.color());
                visuals.widgets.inactive.corner_radius = egui::CornerRadius::same(3);
                ui.add_enabled(live, egui::Checkbox::new(enabled, label))
            })
            .inner
        }
        .on_hover_text(address.to_string());
    }
}

impl Axis {
    fn controls(&self, ui: &mut egui::Ui, motor: Motor, value: &mut f64, live: bool) -> bool {
        ui.horizontal(|ui| {
            let width = (ui.available_width() - 143.).max(28.);
            let inspect = ui
                .allocate_ui_with_layout(
                    egui::vec2(width, 28.),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.set_min_width(width);
                        let label = widgets::button::status_link(
                            ui,
                            &self.name,
                            theme::ACCENT.color(),
                            &format!(
                                "Inspect this joint · limit ±{:.3} {}",
                                motor.limit, motor.unit
                            ),
                        );
                        ui.ctx().accesskit_node_builder(label.id, |node| {
                            node.set_label(format!("Inspect {} · {}", self.device, self.name));
                        });
                        label.clicked()
                    },
                )
                .inner;
            ui.add_enabled_ui(live, |ui| {
                let field = motor.field(ui, value);
                ui.ctx().accesskit_node_builder(field.id, |node| {
                    node.set_label(format!("{} · {}", self.device, self.name));
                });
                Motor::reverse(ui, value, &format!("Reverse {}", self.device));
            });
            inspect
        })
        .inner
    }
}

fn encoder(ui: &mut egui::Ui, obs: &Observation, address: &Address, angular: bool, motor: Motor) {
    let sample = obs
        .powered
        .encoders
        .get(address)
        .filter(|r| r.validity == Validity::Fresh)
        .and_then(|r| r.value);
    let Some(reading) = sample else {
        ui.weak("Encoder unavailable");
        return;
    };
    // The reading shares its row with the meter and has no button hit area.
    ui.spacing_mut().interact_size.y = 18.;
    ui.horizontal(|ui| {
        ui.small(format!(
            "Encoder  {} {}",
            signed_speed(reading.velocity),
            speed(angular)
        ));
        // A measured velocity can only be compared to a speed limit.
        if !motor.servo || motor.limit <= 0. || ui.available_width() < 42. {
            return;
        }
        let (r, response) =
            ui.allocate_exact_size(egui::vec2(ui.available_width(), 12.), egui::Sense::hover());
        let center = r.center();
        let value = (reading.velocity / motor.limit).clamp(-1., 1.) as f32;
        let x = center.x + value * r.width() * 0.5;
        let painter = ui.painter();
        painter.hline(
            r.x_range(),
            center.y,
            egui::Stroke::new(3., theme::DIVIDER.color()),
        );
        painter.hline(
            center.x.min(x)..=center.x.max(x),
            center.y,
            egui::Stroke::new(3., theme::ACCENT.color()),
        );
        painter.vline(
            center.x,
            center.y - 4. ..=center.y + 4.,
            egui::Stroke::new(1., theme::SECONDARY.color()),
        );
        response.on_hover_text(format!(
            "Measured speed · ±{:.3} {}",
            motor.limit, motor.unit
        ));
    });
}

fn has_motor(commands: &BTreeMap<Address, Direct>) -> bool {
    commands
        .values()
        .any(|c| matches!(c, Direct::Velocity(_) | Direct::Effort(_)))
}

impl Panel {
    pub(super) fn checking(&self) -> bool {
        self.check.is_some()
    }

    fn poll_check(&mut self) -> bool {
        if let Some(Check { state, .. }) = &mut self.check
            && let CheckState::Running(job) = state
            && let Some(result) = job.poll()
        {
            *state = CheckState::Finished(result);
            return true;
        }
        false
    }

    fn check_action(
        &mut self,
        ui: &mut egui::Ui,
        prepared: Arc<Prepared>,
        subject: InstanceId,
        commands: BTreeMap<Address, Direct>,
        tuning: &Tuning,
        has_sensor: bool,
    ) {
        if let Some(Check {
            state: CheckState::Running(_),
            ..
        }) = &self.check
        {
            ui.spinner();
            if ui.button("Cancel check").clicked() {
                self.check = None;
            }
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(32));
            return;
        }
        let motors = has_motor(&commands);
        if !motors && !has_sensor {
            ui.small("Select a motor to check it.");
            return;
        }
        let label = if motors {
            "Check motion"
        } else {
            "Check alignment"
        };
        let help = if motors {
            "Test the selected outputs for 0.4 s in a separate simulation."
        } else {
            "Check sensor direction in a separate simulation."
        };
        if widgets::button::action(ui, label, widgets::Action::Ordinary, true)
            .on_hover_text(help)
            .clicked()
        {
            let tuning = tuning.clone();
            self.check = Some(Check {
                commands: commands.clone(),
                tuning: tuning.clone(),
                state: CheckState::Running(Job::spawn(move |cancel| {
                    device_check::run(prepared, subject, commands, tuning, &cancel)
                })),
            });
        }
    }
}

fn results(ui: &mut egui::Ui, prepared: &Prepared, report: &Report) {
    if let Some(travel) = &report.travel {
        ui.add_space(theme::GAP);
        ui.strong("Body travel")
            .on_hover_text(prepared.object_name(&travel.body));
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
    for response in &report.responses {
        let unit = speed(response.rotational);
        ui.add_space(theme::GAP);
        ui.strong(device_name(prepared, &response.address));
        ui.label(format!("Axis  {} {unit}", signed_speed(response.speed)));
        if response.has_encoder {
            ui.label(response.encoder.map_or_else(
                || "No fresh encoder reading".to_string(),
                |v| format!("Encoder  {} {unit}", signed_speed(v)),
            ));
        }
    }
    for reading in &report.alignment {
        ui.add_space(theme::GAP);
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
                    "Valid depth  {} / {} px",
                    depth.valid_pixels, depth.total_pixels
                ))
                .on_hover_text("Pixels with a measured distance in the depth sample.");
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
