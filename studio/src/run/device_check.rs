//! A short repeatable probe of a captured assembly. No program runs and no live state is modified.
use super::{
    Address, BTreeMap, Instant, JointKind, Prepared, RunGeneration, Simulation, Vector,
    joint_measurement,
    live_inspector::{Direct, Lease, Tuning},
};
use crate::{mechanics, preparation::check_cancelled};
use phoxal::{model::identity::InstanceId, physical::Validity};
use std::{
    sync::{Arc, atomic::AtomicBool},
    time::Duration,
};

pub(crate) struct Response {
    pub address: Address,
    pub rotational: bool,
    pub speed: f64,
    pub encoder: Option<f64>,
    pub has_encoder: bool,
}

pub(crate) struct Alignment {
    pub address: Address,
    pub axis: [f64; 3],
    pub fresh: bool,
    pub depth_returns: Option<crate::run_observation::camera::DepthReturns>,
}

pub(crate) struct Travel {
    pub body: Address,
    pub drive_m: f64,
    pub coast_m: f64,
    pub settled: bool,
}

pub(crate) struct Report {
    pub responses: Vec<Response>,
    pub alignment: Vec<Alignment>,
    pub travel: Option<Travel>,
}

// Use the actual sample and identify its frame separately from ground truth.
// Camera and ranging rays both look along local +Z.
fn sensors(sim: &Simulation, subject: &InstanceId) -> Vec<Alignment> {
    let mut alignment = Vec::new();
    for occurrence in &sim.prepared.root.occurrences {
        let scope = &occurrence.path.instances;
        if scope.first() != Some(subject) {
            continue;
        }
        let Some(component) = sim.prepared.graph.assembly(scope) else {
            continue;
        };
        for sensor in &component.perception_sensors {
            let mount = Address {
                scope: scope.clone(),
                object: sensor.body.clone(),
            };
            let Some(solid) = sim.bodies.get(&mount) else {
                continue;
            };
            let frame = solid.pose(&sim.world) * mechanics::rigid(sensor.pose);
            let address = Address {
                scope: scope.clone(),
                object: sensor.id.clone(),
            };
            let reading = sim
                .powered
                .observation
                .perception
                .get(&address)
                .filter(|s| s.validity == Validity::Fresh)
                .and_then(|s| s.value.as_ref());
            let depth_returns = match reading {
                Some(phoxal::driver::SampleValue::Camera(frame)) => {
                    crate::run_observation::camera::DepthReturns::from_frame(frame)
                }
                _ => None,
            };
            alignment.push(Alignment {
                address,
                axis: (frame.rotation * Vector::Z).to_array(),
                fresh: reading.is_some(),
                depth_returns,
            });
        }
    }
    alignment
}

pub(crate) fn run(
    prepared: Arc<Prepared>,
    subject: InstanceId,
    commands: BTreeMap<Address, Direct>,
    tuning: Tuning,
    cancel: &AtomicBool,
) -> Result<Report, String> {
    check_cancelled(cancel)?;
    if prepared.purpose != crate::run::Purpose::Manual
        || !prepared.allows_direct()
        || commands.keys().any(|a| a.scope.first() != Some(&subject))
    {
        return Err("Select devices on the robot you are controlling in manual mode.".into());
    }
    let step = prepared.environment.step_ns;
    let ticks = |ms: u64| (ms * 1_000_000).div_ceil(step);
    let primary = prepared
        .graph
        .primary(std::slice::from_ref(&subject))
        .ok()
        .map(|anchor| anchor.body);
    let mut sim = Simulation::new(prepared.clone(), RunGeneration::INITIAL)?;
    sim.powered.live_tuning = tuning;
    let advance = |sim: &mut Simulation| -> Result<(), String> {
        check_cancelled(cancel)?;
        sim.step()
    };
    for _ in 0..ticks(300) {
        advance(&mut sim)?;
    }
    let alignment = sensors(&sim, &subject);
    let motors = prepared
        .graph
        .constraints
        .iter()
        .filter(|c| {
            commands.contains_key(&c.address)
                && c.joint.as_ref().is_some_and(|j| j.actuation.is_some())
        })
        .collect::<Vec<_>>();
    if motors.is_empty() {
        return Ok(Report {
            responses: Vec::new(),
            alignment,
            travel: None,
        });
    }

    let position = |sim: &Simulation| -> Option<_> {
        let body = sim.bodies.get(primary.as_ref()?)?;
        Some(body.pose(&sim.world).translation)
    };
    let mut last = position(&sim);
    let mut travel = primary.as_ref().map(|body| Travel {
        body: body.clone(),
        drive_m: 0.,
        coast_m: 0.,
        settled: false,
    });
    let mut distance = |sim: &Simulation| {
        let next = position(sim);
        let d = last.zip(next).map_or(0., |(a, b)| a.distance(b));
        last = next;
        d
    };

    for _ in 0..ticks(400) {
        sim.lease(Some(Lease {
            commands: commands.clone(),
            until: Instant::now() + Duration::from_millis(150),
        }))?;
        advance(&mut sim)?;
        if let Some(travel) = &mut travel {
            travel.drive_m += distance(&sim);
        }
    }
    sim.lease(None)?;
    let responses = motors
        .iter()
        .map(|c| {
            let (_, speed, kind) = joint_measurement(&sim.world, &sim.bodies, c)
                .ok_or("The actuator has no moving axis.")?;
            let encoder = sim
                .powered
                .observation
                .encoders
                .get(&c.address)
                .filter(|s| s.validity == Validity::Fresh)
                .and_then(|s| s.value)
                .map(|v| v.velocity);
            Ok::<_, String>(Response {
                address: c.address.clone(),
                rotational: kind == JointKind::Rotational,
                speed,
                encoder,
                has_encoder: c.joint.as_ref().is_some_and(|j| j.encoder.is_some()),
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    // Require sustained rest on both the reference body and every commanded axis.
    // The path is sampled at physics boundaries, including turns and reversals.
    let mut quiet = 0;
    if let Some(travel) = &mut travel {
        for _ in 0..ticks(2000) {
            advance(&mut sim)?;
            travel.coast_m += distance(&sim);
            let solid = &sim.bodies[&travel.body];
            let settled = solid.velocity(&sim.world).length() < 0.002
                && sim.world.bodies[solid.body].angvel().length() < 0.02
                && motors.iter().all(|c| {
                    joint_measurement(&sim.world, &sim.bodies, c).is_some_and(|(_, v, kind)| {
                        v.abs()
                            < if kind == JointKind::Rotational {
                                0.02
                            } else {
                                0.002
                            }
                    })
                });
            quiet = if settled { quiet + 1 } else { 0 };
            if quiet >= ticks(100) {
                travel.settled = true;
                break;
            }
        }
    }
    Ok(Report {
        responses,
        alignment,
        travel,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{app::Editor, documents::DocumentSession, run::live_inspector::Setting};

    fn capture(path: &std::path::Path) -> Arc<Prepared> {
        let source = crate::resolution::resolve(path).unwrap();
        let prepared = Prepared::capture_world(
            source.into(),
            &AtomicBool::new(false),
            None,
            crate::powered::HostMode::LinuxVm,
            crate::run::Purpose::Manual,
            |_| {},
        )
        .unwrap();
        assert!(prepared.purpose == crate::run::Purpose::Manual && prepared.allows_direct());
        assert!(prepared.powered.plan.execution.is_empty());
        assert!(prepared.powered.live_catalog.is_empty());
        prepared
    }

    #[test]
    fn the_rover_can_drive_without_programs_and_rejects_an_invalid_pair() {
        let path = crate::test_data::path("examples/robotics/differential-drive/scene.xml");
        let prepared = capture(&path);
        let cancel = AtomicBool::new(false);
        let left: Address = "rover/left/axle".parse().unwrap();
        let right: Address = "rover/right/axle".parse().unwrap();
        let commands = BTreeMap::from([
            (left.clone(), Direct::Velocity(2.)),
            (right.clone(), Direct::Velocity(-2.)),
        ]);
        let mut sim = Simulation::new(prepared.clone(), RunGeneration::INITIAL).unwrap();
        let subject = InstanceId::new("rover").unwrap();
        let result = run(
            prepared.clone(),
            subject.clone(),
            commands.clone(),
            Tuning::default(),
            &cancel,
        )
        .unwrap();
        let travel = result.travel.unwrap();
        assert!(travel.drive_m > 0.02, "distance {}", travel.drive_m);
        assert!(travel.coast_m.is_finite() && travel.coast_m >= 0.);
        assert_eq!(result.responses.len(), 2);
        for response in result.responses {
            let sign = if response.address == left { 1. } else { -1. };
            assert!(response.speed * sign > 0.5);
            assert!(response.encoder.unwrap() * sign > 0.5);
        }
        assert_eq!(sim.tick, 0);
        assert!(
            run(
                prepared,
                subject,
                commands.clone(),
                Tuning::default(),
                &AtomicBool::new(true)
            )
            .is_err()
        );

        let request = |commands| Lease {
            commands,
            until: Instant::now() + Duration::from_millis(150),
        };
        for invalid in [
            Direct::Velocity(f64::NAN),
            Direct::Velocity(-21.),
            Direct::Effort(3.),
            Direct::Illuminate,
        ] {
            let mut pair = commands.clone();
            pair.insert(right.clone(), invalid);
            assert!(sim.lease(Some(request(pair))).is_err());
            assert!(sim.powered.direct.is_none());
        }
        sim.lease(Some(request(commands.clone()))).unwrap();
        sim.step().unwrap();
        assert!(sim.actuation[&left].target.is_some() && sim.actuation[&right].target.is_some());
        sim.powered.direct.as_mut().unwrap().until = Instant::now();
        sim.step().unwrap();
        assert!(sim.actuation[&left].target.is_none() && sim.actuation[&right].target.is_none());
        sim.lease(Some(request(commands.clone()))).unwrap();
        sim.tune(left.clone(), vec![(Setting::MaximumSpeed, Some(0.5))])
            .unwrap();
        assert!(sim.powered.direct.is_none());
        assert!(sim.lease(Some(request(commands))).is_err());
    }

    #[test]
    fn manual_vacuum_draws_power_only_during_a_valid_grip_command() {
        let source =
            crate::test_data::path("library/components/end-effectors/vacuum-gripper/component.xml");
        let mut editor = Editor::testing(DocumentSession::open(&source).unwrap());
        editor.new_scenario_from_active();
        assert!(editor.untitled(), "{:?}", editor.error);
        let prepared = capture(editor.active.as_ref().unwrap());
        let mut sim = Simulation::new(prepared, RunGeneration::INITIAL).unwrap();
        let cup: Address = "subject/component/cup".parse().unwrap();
        let hold = |action| {
            Lease::single(
                cup.clone(),
                action,
                Instant::now() + Duration::from_millis(150),
            )
        };
        assert!(sim.lease(Some(hold(Direct::Illuminate))).is_err());
        sim.lease(Some(hold(Direct::Grip))).unwrap();
        sim.step().unwrap();
        let active = sim.powered.observation.vacuums[&cup];
        assert!(active.powered && active.requested && active.energy_j > 0.);
        sim.lease(None).unwrap();
        sim.step().unwrap();
        let released = sim.powered.observation.vacuums[&cup];
        assert!(!released.requested);
        assert_eq!(released.energy_j, 0.);
        assert_eq!(
            released.state,
            phoxal::capabilities::vacuum::GripState::Released
        );
    }

    #[test]
    fn a_predefined_wheel_and_camera_can_run_independently_of_rust_and_report_real_sensor_axes() {
        for model in ["motion-and-mechanics/ddsm115", "sensing/realsense-d435"] {
            let source =
                crate::test_data::path(format!("library/components/{model}/component.xml"));
            let original = std::fs::read(&source).unwrap();
            let mut editor = Editor::testing(DocumentSession::open(&source).unwrap());
            let until = Instant::now() + Duration::from_secs(8);
            while editor.assets.is_loading() {
                editor.poll();
                assert!(Instant::now() < until);
                std::thread::sleep(Duration::from_millis(5));
            }
            editor.new_scenario_from_active();
            assert!(editor.untitled(), "{:?}", editor.error);
            let prepared = capture(editor.active.as_ref().unwrap());
            let subject = prepared.subjects[0].clone();
            let outputs = if model.contains("ddsm") {
                BTreeMap::from([(
                    "subject/component/axle".parse().unwrap(),
                    Direct::Velocity(1.),
                )])
            } else {
                BTreeMap::new()
            };
            let result = run(
                prepared,
                subject,
                outputs,
                Tuning::default(),
                &AtomicBool::new(false),
            )
            .unwrap();
            if model.contains("ddsm") {
                assert_eq!(result.responses.len(), 1);
                assert!(result.responses[0].encoder.unwrap() > 0.);
            } else {
                assert_eq!(result.alignment.len(), 2);
                let returns = result
                    .alignment
                    .iter()
                    .find_map(|s| s.depth_returns.as_ref())
                    .unwrap();
                assert!(
                    returns.valid_pixels > 0 && returns.valid_pixels < returns.total_pixels,
                    "{returns:?}"
                );
                for sample in result.alignment {
                    assert!(sample.fresh);
                    assert!(sample.axis[0] > 0.95, "{:?}", sample.axis);
                }
            }
            assert_eq!(std::fs::read(source).unwrap(), original);
        }
    }
}
