//! Run-local physical tuning and short-lived intervention at physics boundaries.

use super::{Address, BTreeMap, Instant, Simulation};
use crate::source::{Joint, Light};
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Setting {
    Damping,
    Friction,
    MaximumEffort,
    MaximumSpeed,
    VelocityGain,
    EncoderPeriod,
    EncoderResolution,
    BrakeDamping,
    BrakeEffort,
    LightIntensity,
    LightPower,
}

impl Setting {
    pub(crate) fn joint_default(self, joint: &Joint) -> Option<f64> {
        Some(match self {
            Self::Damping if joint.kind != crate::source::JointKind::Fixed => {
                joint.mechanics.as_ref().map_or(0., |model| model.damping)
            }
            Self::Friction if joint.kind != crate::source::JointKind::Fixed => {
                joint.mechanics.as_ref().map_or(0., |model| model.friction)
            }
            Self::MaximumEffort => joint.actuation.as_ref()?.maximum_effort,
            Self::MaximumSpeed => joint.actuation.as_ref()?.maximum_speed,
            Self::VelocityGain => joint.actuation.as_ref()?.servo?.velocity_gain,
            Self::EncoderPeriod => joint.encoder.as_ref()?.period_ns as f64 / 1e6,
            Self::EncoderResolution => joint.encoder.as_ref()?.resolution,
            Self::BrakeDamping => joint.brake.as_ref()?.damping,
            Self::BrakeEffort => joint.brake.as_ref()?.maximum_effort,
            _ => return None,
        })
    }

    pub(crate) fn light_default(self, light: &Light) -> Option<f64> {
        match self {
            Self::LightIntensity => Some(light.beam?.peak_cd),
            Self::LightPower => Some(light.power_w),
            _ => None,
        }
    }

    pub(crate) fn range(self, default: f64) -> std::ops::RangeInclusive<f64> {
        let minimum: f64 = match self {
            Self::EncoderPeriod => 0.1,
            Self::MaximumEffort
            | Self::MaximumSpeed
            | Self::VelocityGain
            | Self::BrakeEffort
            | Self::LightIntensity
            | Self::LightPower => 1e-9,
            _ => 0.,
        };
        let maximum: f64 = match self {
            Self::EncoderPeriod => 1000.,
            Self::LightPower | Self::LightIntensity => 1000.,
            Self::EncoderResolution | Self::VelocityGain => 100.,
            _ => 1e5,
        };
        minimum.min(default)..=maximum.max(default)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Direct {
    Velocity(f64),
    Effort(f64),
    Illuminate,
    Grip,
}

#[derive(Clone, Default, PartialEq)]
pub(crate) struct Tuning {
    pub(crate) values: BTreeMap<Address, BTreeMap<Setting, f64>>,
}

impl Tuning {
    pub(crate) fn get(&self, address: &Address, setting: Setting, default: f64) -> f64 {
        self.values
            .get(address)
            .and_then(|values| values.get(&setting))
            .copied()
            .unwrap_or(default)
    }

    pub(crate) fn joint(&self, address: &Address, joint: &Joint) -> Option<Joint> {
        let values = self.values.get(address)?;
        let mut joint = joint.clone();
        for (&key, &value) in values {
            match key {
                Setting::MaximumEffort => joint.actuation.as_mut()?.maximum_effort = value,
                Setting::MaximumSpeed => joint.actuation.as_mut()?.maximum_speed = value,
                Setting::VelocityGain => {
                    joint.actuation.as_mut()?.servo.as_mut()?.velocity_gain = value
                }
                Setting::BrakeDamping => joint.brake.as_mut()?.damping = value,
                Setting::BrakeEffort => joint.brake.as_mut()?.maximum_effort = value,
                Setting::Damping | Setting::Friction => {
                    let model = joint
                        .mechanics
                        .get_or_insert(crate::source::JointMechanics {
                            rest: joint.initial,
                            stiffness: 0.,
                            damping: 0.,
                            friction: 0.,
                            maximum_effort: 1e5,
                            stop: None,
                        });
                    if key == Setting::Damping {
                        model.damping = value;
                    } else {
                        model.friction = value;
                    }
                }
                _ => {}
            }
        }
        Some(joint)
    }
}

#[derive(Clone)]
pub(crate) struct Lease {
    pub commands: BTreeMap<Address, Direct>,
    pub until: Instant,
}

#[cfg(test)]
impl Lease {
    pub(crate) fn single(address: Address, command: Direct, until: Instant) -> Self {
        Self {
            commands: BTreeMap::from([(address, command)]),
            until,
        }
    }
}

impl super::Prepared {
    pub(crate) fn allows_direct(&self) -> bool {
        self.purpose == super::Purpose::Manual
            && self.powered.hosts.is_empty()
            && self.powered.plan.drivers.is_empty()
            && self.powered.plan.programs.is_empty()
    }
    fn captured_joint(&self, address: &Address) -> Option<&Joint> {
        self.graph
            .constraints
            .iter()
            .find(|c| &c.address == address)?
            .joint
            .as_ref()
    }

    fn captured_light(&self, address: &Address) -> Option<&Light> {
        self.graph
            .assembly(&address.scope)?
            .lights
            .iter()
            .find(|light| light.id == address.object)
    }

    /// Rechecked at the worker boundary against the effective device limits.
    pub(super) fn validate_commands(
        &self,
        commands: &BTreeMap<Address, Direct>,
        tuning: &Tuning,
    ) -> Result<(), String> {
        if !self.allows_direct() {
            return Err(
                "Programs control this run. Stop it and choose Manual in Run options.".into(),
            );
        }
        let Some(subject) = commands.keys().next().and_then(|a| a.scope.first()) else {
            return Err("Select devices before sending a command.".into());
        };
        if commands.keys().any(|a| a.scope.first() != Some(subject)) {
            return Err("A manual command can target only one robot at a time.".into());
        }
        for (address, &action) in commands {
            let allowed = match action {
                Direct::Illuminate => self.captured_light(address).is_some(),
                Direct::Grip => self
                    .graph
                    .assembly(&address.scope)
                    .is_some_and(|model| model.vacuums.iter().any(|cup| cup.id == address.object)),
                Direct::Velocity(value) | Direct::Effort(value) => self
                    .captured_joint(address)
                    .and_then(|joint| {
                        let tuned = tuning.joint(address, joint);
                        let model = tuned.as_ref().unwrap_or(joint).actuation.as_ref()?;
                        let maximum = match action {
                            Direct::Velocity(_) if model.servo.is_some() => model.maximum_speed,
                            Direct::Effort(_) => model.maximum_effort,
                            _ => return None,
                        };
                        Some((-maximum..=maximum).contains(&value))
                    })
                    .unwrap_or(false),
            };
            if !allowed {
                return Err(format!(
                    "The manual command for {address} exceeds the captured device limits."
                ));
            }
        }
        Ok(())
    }
}

impl Simulation {
    pub(super) fn tune(
        &mut self,
        address: Address,
        changes: Vec<(Setting, Option<f64>)>,
    ) -> Result<(), String> {
        for &(setting, value) in &changes {
            let default = self
                .prepared
                .captured_joint(&address)
                .and_then(|joint| setting.joint_default(joint))
                .or_else(|| {
                    self.prepared
                        .captured_light(&address)
                        .and_then(|light| setting.light_default(light))
                })
                .ok_or("This setting is unavailable on the captured capability.")?;
            if value.is_some_and(|value| !setting.range(default).contains(&value)) {
                return Err("The value is outside the simulation setting range.".into());
            }
        }
        // A changed limit invalidates the entire held command.
        if self
            .powered
            .direct
            .as_ref()
            .is_some_and(|lease| lease.commands.contains_key(&address))
        {
            self.powered.cancel_direct();
        }
        let values = self
            .powered
            .live_tuning
            .values
            .entry(address.clone())
            .or_default();
        for (setting, value) in changes {
            if let Some(value) = value {
                values.insert(setting, value);
            } else {
                values.remove(&setting);
            }
        }
        if values.is_empty() {
            self.powered.live_tuning.values.remove(&address);
        }
        Ok(())
    }

    pub(super) fn lease(&mut self, request: Option<Lease>) -> Result<(), String> {
        let Some(lease) = request else {
            self.powered.cancel_direct();
            return Ok(());
        };
        // A single owner holds all selected outputs together. Reject the entire request
        // before replacing the previous one if any part is invalid.
        let now = Instant::now();
        if lease.until <= now
            || lease.until.saturating_duration_since(now) > Duration::from_millis(200)
        {
            return Ok(());
        }
        self.prepared
            .validate_commands(&lease.commands, &self.powered.live_tuning)?;
        self.powered.direct = Some(lease);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::run::{Command, Mode, Prepared, qualification_support::paused};
    use phoxal::model::identity::{InstanceId, ObjectId, RunGeneration};
    use std::sync::atomic::AtomicBool;

    #[test]
    fn attaching_a_wheel_preserves_its_pose_and_independent_motion_after_reopen() {
        use crate::source::{Attachment, AttachmentMethod, Edit, Endpoint};
        let directory = tempfile::tempdir().unwrap();
        let package = directory.path();
        let system = package.join("system.xml");
        for (file, source) in [
            (
                "deck.xml",
                r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae">
                <solid id="deck" geometry="box" size="0.2 0.1 0.01"/><primary body="deck"/>
            </component>"#,
            ),
            (
                "motor.xml",
                r#"<component schema="1" uid="uid://mmjljon26etxb7l5y4yhc2n7um">
                <solid id="housing" geometry="box" size="0.04 0.04 0.04"/>
                <solid id="shaft" geometry="cylinder" radius="0.006" length="0.02" position="0 0 0.03"/>
                <joint id="axle" kind="rotational" a="housing" b="shaft" frame_a="0 0 0.03" axis="0 0 1" collide="false">
                    <actuation max_torque="0.3" max_speed="12" idle_w="0.1" max_w="4">
                        <servo velocity_gain="0.4" position_gain="4"/>
                    </actuation>
                    <encoder period_ns="8000000" freshness_ns="18000000" resolution="0.001" power_w="0.03"/>
                </joint>
                <primary body="housing"/>
            </component>"#,
            ),
            (
                "wheel.xml",
                r#"<component schema="1" uid="uid://jbeeqscijbeeqscijbeeqscija">
                <solid id="tyre" geometry="cylinder" radius="0.05" length="0.02"/><primary body="tyre"/>
            </component>"#,
            ),
            (
                "system.xml",
                r#"<system schema="1" uid="uid://5xznrh2synb5jnc4vguhojdpha">
                <include id="deck" path="deck.xml" ownership="owned"/>
                <include id="motor" path="motor.xml" ownership="owned" position="0 0 0.025"/>
                <include id="wheel" path="wheel.xml" ownership="owned" position="0 0 0.075"/>
                <primary child="deck"/>
            </system>"#,
            ),
            (
                "scene.xml",
                r#"<scene schema="1" uid="uid://bicoafdg6vb6bop6tzat3clw5y">
                <environment ground="false" step_ns="2000000"/>
                <include id="bench" path="system.xml" ownership="owned" placement="fixed">
                    <anchor endpoint="primary"/>
                </include>
            </scene>"#,
            ),
        ] {
            std::fs::write(package.join(file), source).unwrap();
        }
        let mut editor =
            crate::app::Editor::testing(crate::documents::DocumentSession::open(&system).unwrap());
        for (id, parent, attached) in [
            ("frame", "deck.solid:deck", "motor.solid:housing"),
            ("drive", "motor.solid:shaft", "wheel.solid:tyre"),
        ] {
            let a = Endpoint::parse(parent).unwrap();
            let b = Endpoint::parse(attached).unwrap();
            let (frame_a, frame_b) = crate::assembly_ui::rigid_frames_at_current_pose(
                editor.graph.as_ref().unwrap(),
                &[],
                &a,
                &b,
            )
            .unwrap();
            editor
                .apply(&[Edit::AddAttachment(Attachment {
                    id: ObjectId::new(id).unwrap(),
                    a,
                    b,
                    frame_a,
                    frame_b,
                    collide: false,
                    method: AttachmentMethod::Explicit,
                    geometry_a: None,
                    geometry_b: None,
                })])
                .unwrap();
        }
        let session = editor.session.as_mut().unwrap();
        let connected = session.root().digest();
        assert!(session.undo().unwrap());
        assert_eq!(session.root().definition().attachments().len(), 1);
        assert!(session.redo().unwrap());
        assert_eq!(session.root().digest(), connected);
        editor.save().unwrap();
        drop(editor);
        let reopened = crate::documents::DocumentSession::open(&system).unwrap();
        assert_eq!(reopened.root().digest(), connected);
        let prepared = Prepared::capture_saved(
            crate::resolution::resolve(package.join("scene.xml")).unwrap(),
            crate::run::Purpose::Manual,
            &AtomicBool::new(false),
            |_| {},
        )
        .unwrap();
        assert!(prepared.powered.hosts.is_empty());
        let shaft: Address = "bench/motor/axle".parse().unwrap();
        let housing: Address = "bench/motor/housing".parse().unwrap();
        let wheel: Address = "bench/wheel/tyre".parse().unwrap();
        assert!(prepared.fixed_solids.contains(&housing));
        assert!(!prepared.fixed_solids.contains(&wheel));
        let mut sim = Simulation::new(prepared, RunGeneration::INITIAL).unwrap();
        let start = sim.observation();
        assert_eq!(start.poses[&wheel].position, [0., 0., 0.075]);
        for _ in 0..100 {
            sim.lease(Some(Lease::single(
                shaft.clone(),
                Direct::Velocity(2.),
                Instant::now() + Duration::from_millis(150),
            )))
            .unwrap();
            sim.step().unwrap();
        }
        let moving = sim.observation();
        assert!(moving.coordinates[&shaft] > 0.1);
        assert_eq!(start.poses[&housing], moving.poses[&housing]);
        assert_ne!(start.poses[&wheel].rotation, moving.poses[&wheel].rotation);
        sim.lease(None).unwrap();
        sim.step().unwrap();
        assert_eq!(sim.observation().actuation[&shaft].target, None);
    }

    #[test]
    fn direct_led_bypasses_the_driver_and_tuning_survives_worker_reset() {
        let source = crate::test_data::path("library/components/lighting-and-indicators/blue-led");
        let fixture = tempfile::tempdir().unwrap();
        let package = fixture.path();
        std::fs::create_dir(package.join("assets")).unwrap();
        std::fs::copy(
            source.join("assets/blue-led.glb"),
            package.join("assets/blue-led.glb"),
        )
        .unwrap();
        let component = std::fs::read_to_string(source.join("component.xml")).unwrap();
        let start = component.find("  <driver").unwrap();
        let end = component.find("</component>").unwrap();
        let path = package.join("component.xml");
        std::fs::write(
            &path,
            format!("{}{}", &component[..start], &component[end..]),
        )
        .unwrap();

        let document = crate::documents::DocumentSession::open(&path).unwrap();
        let mut editor = crate::app::Editor::testing(document);
        editor.new_scenario_from_active();
        assert!(editor.untitled(), "{:?}", editor.error);
        let prepared = Prepared::capture_saved(
            crate::resolution::resolve(editor.active.as_ref().unwrap()).unwrap(),
            crate::run::Purpose::Manual,
            &AtomicBool::new(false),
            |_| {},
        )
        .unwrap();
        assert!(prepared.powered.hosts.is_empty());
        let addr = Address {
            scope: ["subject", "component"]
                .into_iter()
                .map(|value| InstanceId::new(value).unwrap())
                .collect(),
            object: ObjectId::new("indicator").unwrap(),
        };
        let mut simulation = Simulation::new(prepared.clone(), RunGeneration::INITIAL).unwrap();
        simulation
            .tune(addr.clone(), vec![(Setting::LightPower, Some(0.13))])
            .unwrap();
        simulation
            .lease(Some(Lease::single(
                addr.clone(),
                Direct::Illuminate,
                Instant::now() + Duration::from_millis(150),
            )))
            .unwrap();
        simulation.step().unwrap();
        let lit = &simulation.powered.observation.lights[&addr];
        assert!(lit.current_on);
        assert!((lit.energy_j - 0.13 * lit.duration_ns as f64 / 1e9).abs() < 1e-10);
        simulation.lease(None).unwrap();
        simulation.step().unwrap();
        assert!(!simulation.powered.observation.lights[&addr].current_on);

        let (worker, identity, _) = paused(prepared);
        worker
            .send(Command::Tune(
                identity.clone(),
                addr.clone(),
                vec![(Setting::LightPower, Some(0.13))],
            ))
            .unwrap();
        worker.send(Command::Reset(identity)).unwrap();
        let readout = worker.inspect();
        assert_eq!(readout.mode, Mode::Paused);
        let observation = readout.observation.unwrap();
        assert_eq!(observation.tuning.get(&addr, Setting::LightPower, 0.), 0.13);
    }
}
