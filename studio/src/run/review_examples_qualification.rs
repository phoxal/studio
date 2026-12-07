//! Review examples use captured physics, managed applications and public control contracts.
use super::*;
use crate::{powered::HostMode, source::Environment};
use phoxal::model::identity::InstanceId;
use phoxal::model::identity::ObjectId;

fn capture_scene(path: &Path) -> Result<Arc<Prepared>, String> {
    let capture = Prepared::capture_for_play(
        path,
        &AtomicBool::new(false),
        None,
        HostMode::LinuxVm,
        |_| {},
    )?;
    for artifact in capture.powered.hosts.values() {
        assert!(artifact.captured_executable()?.starts_with(b"\x7fELF"));
    }
    Ok(capture)
}

struct ScenarioCommand {
    definition: String,
    occurrence: String,
    source: String,
    target: String,
    next_ticket: u64,
}

impl ScenarioCommand {
    fn for_subject(capture: &Prepared, target: &str) -> Self {
        let Definition::Scenario(scenario) = capture.root.root().definition() else {
            panic!("expected a Scenario capture");
        };
        let subject = scenario.local_system.as_ref().unwrap();
        let command = scenario
            .connections
            .iter()
            .find(|connection| {
                !connection.observes && connection.controller.port.as_str() == target
            })
            .unwrap();
        Self {
            definition: subject.expected_uid.as_ref().unwrap().to_string(),
            occurrence: subject.id.to_string(),
            source: command.scenario_port.to_string(),
            target: target.to_string(),
            next_ticket: 1,
        }
    }

    fn send(&mut self, sim: &mut Simulation, payload: serde_json::Value) {
        use phoxal::{
            port::{Epoch, Stamp, WireCommand},
            scenario::{ControllerAction, ControllerRequest},
        };
        let now = sim.tick * sim.prepared.environment.step_ns;
        let call = ControllerRequest {
            ticket: self.next_ticket,
            occurrence: self.occurrence.clone(),
            definition: self.definition.clone(),
            action: ControllerAction::PortCommand {
                source: self.source.clone(),
                command: WireCommand {
                    path: self.target.clone(),
                    stamp: Stamp {
                        epoch: Epoch {
                            run: RunGeneration::INITIAL.get(),
                            host: None,
                        },
                        published_at_ns: now,
                        valid_until_ns: Some(now + 100_000_000),
                    },
                    continuous: true,
                    payload: serde_json::to_vec(&payload).unwrap(),
                },
            },
        };
        sim.stage_scenario(vec![call], now).unwrap();
        self.next_ticket += 1;
    }
}

fn step_with_typed_commands(sim: &mut Simulation) {
    sim.step().unwrap();
    for response in sim.take_scenario_responses() {
        assert_eq!(
            response.result,
            Ok(phoxal::scenario::ControllerValue::PortStaged)
        );
    }
    assert!(sim.powered.observation.host_faults.is_empty());
}

#[test]
fn emergency_stop_proxy_closes_against_the_housing_and_springs_open() {
    use phoxal::scenario::{ObjectTarget, Stimulus};

    let folder = tempfile::tempdir().unwrap();
    let library_path = "library/components/power-and-safety/emergency-stop";
    crate::run::testing::copy_repository_paths(folder.path(), &[library_path]);
    std::fs::write(folder.path().join("system.xml"), format!(r#"
        <system schema="1" uid="uid://fivcukrkfivcukrkfivcukrkfi" name="Switch bench" self_collision="off">
          <include id="estop" ownership="owned" path="{library_path}/component.xml"/>
          <primary child="estop"/>
        </system>"#).trim()).unwrap();
    let scene = folder.path().join("scene.xml");
    std::fs::write(&scene, r#"<scene schema="1" uid="uid://phnrkn5cqzfpdoqbgqqilbgx7m" name="Switch bench">
        <include id="bench" ownership="owned" path="system.xml" position="0 0 0.02" placement="fixed"><anchor endpoint="primary"/></include>
    </scene>"#).unwrap();
    let prepared = capture_scene(&scene).unwrap();
    let definition = prepared
        .root
        .occurrences
        .iter()
        .find(|occurrence| {
            occurrence
                .path
                .instances
                .last()
                .is_some_and(|id| id.as_str() == "estop")
        })
        .unwrap()
        .definition
        .to_string();
    let contact = Address {
        scope: vec![
            InstanceId::new("bench").unwrap(),
            InstanceId::new("estop").unwrap(),
        ],
        object: ObjectId::new("stop_switch").unwrap(),
    };
    let mut run = Simulation::new(prepared, RunGeneration::INITIAL).unwrap();
    for _ in 0..50 {
        run.step().unwrap();
    }
    let reading = |run: &Simulation| run.observation().powered.contacts[&contact].value;
    assert_eq!(reading(&run), Some(0.));
    run.admit_scenario_stimuli(
        1,
        &[Stimulus::Force {
            target: ObjectTarget {
                scope: vec!["bench".into(), "estop".into()],
                definition,
                object: "plunger".into(),
            },
            point_m: [0., 0., 0.021],
            force_n: [0., 0., -15.],
            duration_ns: 200_000_000,
        }],
        run.observation().time_ns,
    )
    .unwrap();
    for _ in 0..100 {
        run.step().unwrap();
    }
    assert_eq!(reading(&run), Some(1.));
    for _ in 0..50 {
        run.step().unwrap();
    }
    assert_eq!(reading(&run), Some(0.));
}

#[test]
fn passive_caster_swivels_and_rolls_under_a_tire_load() {
    use phoxal::scenario::{ObjectTarget, Stimulus};

    let folder = tempfile::tempdir().unwrap();
    let component = "library/components/motion-and-mechanics/passive-caster";
    crate::run::testing::copy_repository_paths(folder.path(), &[component]);
    let scene = folder.path().join("scene.xml");
    std::fs::write(
        &scene,
        format!(
            r#"<scene schema="1" uid="uid://ti2nv7kpb3i3vfxtt24zj34jra" name="Caster bench">
  <environment ground="false" gravity="0 0 0" step_ns="1000000"/>
  <include id="caster" ownership="owned" path="{component}/component.xml" placement="fixed">
    <anchor endpoint="primary"/>
  </include>
</scene>"#,
        ),
    )
    .unwrap();
    let prepared = capture_scene(&scene).unwrap();
    let definition = prepared
        .root
        .occurrences
        .iter()
        .find(|occurrence| occurrence.path.instances.len() == 1)
        .unwrap()
        .definition
        .to_string();
    let mut run = Simulation::new(prepared, RunGeneration::INITIAL).unwrap();
    run.admit_scenario_stimuli(
        1,
        &[Stimulus::Force {
            target: ObjectTarget {
                scope: vec!["caster".into()],
                definition,
                object: "wheel".into(),
            },
            point_m: [0., 0.022, 0.],
            force_n: [1., 0., 1.],
            duration_ns: 20_000_000,
        }],
        0,
    )
    .unwrap();
    for _ in 0..20 {
        run.step().unwrap();
    }

    let observation = run.observation();
    let address = |id| Address {
        scope: vec![InstanceId::new("caster").unwrap()],
        object: ObjectId::new(id).unwrap(),
    };
    for id in ["swivel", "axle"] {
        let joint = address(id);
        assert!(!observation.actuation.contains_key(&joint));
        let angle = observation.coordinates[&joint];
        assert!(angle.abs() > 0.025, "{id} rotated only {angle} rad");
    }
    let plate = Vector::from_array(observation.poses[&address("plate")].position);
    assert!(plate.length() < 1e-8, "the fixed plate moved to {plate:?}");
}

#[test]
#[ignore = "requires the managed Linux builder and runtime"]
fn robot_v1_delivers_camera_streams_and_brakes_through_its_public_drive_port() {
    use phoxal::{driver::SampleValue, physical::Validity};

    let repo = crate::test_data::path("");
    let prepared = capture_scene(&repo.join("examples/robotics/robot-v1/scene.xml")).unwrap();
    assert!(!prepared.powered.hosts.is_empty());
    let robot = InstanceId::new("robot").unwrap();
    let mut simulation = Simulation::new(prepared, RunGeneration::INITIAL).unwrap();
    while simulation.time_ns() < 10_000_000_000 {
        simulation.step().unwrap();
    }
    let chassis = Address {
        scope: vec![robot.clone(), InstanceId::new("frame").unwrap()],
        object: ObjectId::new("chassis").unwrap(),
    };
    let [x, y, z] = simulation.observation().poses[&chassis].position;
    assert!(
        x.hypot(y) < 0.05 && (z - 0.09).abs() < 0.002,
        "the idle chassis moved to [{x:.4}, {y:.4}, {z:.4}] m in 10 s"
    );
    let observed = simulation.observation();
    for stream in ["depth", "rgb"] {
        let sample = &observed.powered.perception[&Address {
            scope: vec![
                robot.clone(),
                InstanceId::new("camera").unwrap(),
                InstanceId::new("hardware").unwrap(),
            ],
            object: ObjectId::new(stream).unwrap(),
        }];
        assert_eq!(sample.validity, Validity::Fresh);
        let Some(SampleValue::Camera(frame)) = &sample.value else {
            panic!("expected the {stream} camera frame");
        };
        assert_eq!((frame.width, frame.height), (640, 360));
    }
    assert!(observed.powered.host_faults.is_empty());
    let report = crate::scenario::run_matrix(
        &[repo.join("library/systems/robots/robot-v1/depth_stop.scenario.xml")],
        &[7],
        &[crate::scenario::CaseParameters::default()],
        &AtomicBool::new(false),
        |_| {},
    );
    assert!(
        report.passed(),
        "{}",
        serde_json::to_string(&report).unwrap()
    );
}

#[test]
#[ignore = "requires the managed Linux builder and runtime"]
fn ddsm115_cad_contact_regions_keep_the_nominal_mass_on_one_rotor() {
    let repo = crate::test_data::path("");
    let prepared =
        capture_scene(&repo.join("examples/hardware-benches/ddsm115-wheel-bench/scenario.xml"))
            .unwrap();
    let axle = prepared
        .graph
        .constraints
        .iter()
        .find(|joint| joint.address.object.as_str() == "axle")
        .unwrap();
    for (probe_at, label, friction) in [
        (Vector::new(0.052, 0., 0.036), "Tread rubber", 1.1_f64),
        (Vector::new(0., 0., 0.067), "Aluminum alloy cover", 0.5_f64),
    ] {
        let mut run = Simulation::new(prepared.clone(), RunGeneration::INITIAL).unwrap();
        let rotor = run.bodies[&axle.b].body;
        let wheel = &run.world.bodies[rotor];
        assert_eq!(wheel.colliders().len(), 5);
        let observed = run.observation();
        assert!(
            (observed.bodies[&axle.a].mass_kg + observed.bodies[&axle.b].mass_kg - 0.765).abs()
                < 1e-12,
            "the motor's nominal mass belongs to the two authored Solids"
        );
        assert!(
            (wheel.mass() - observed.bodies[&axle.b].mass_kg).abs() < 1e-12,
            "the moving rotor must retain its own solver mass"
        );
        let axial_inertia = wheel
            .mass_properties()
            .local_mprops
            .reconstruct_inertia_matrix()
            .z_axis
            .z;
        assert!(axial_inertia > 0. && axial_inertia < wheel.mass() * 0.05035_f64.powi(2));

        let probe = *wheel.position() * probe_at;
        let (_, probe) = run.world.insert(
            RigidBodyBuilder::dynamic().translation(probe),
            ColliderBuilder::ball(0.003)
                .friction(1.)
                .friction_combine_rule(CoefficientCombineRule::Multiply),
        );
        run.step().unwrap();
        let hits: Vec<_> = run
            .world
            .contact_pairs()
            .filter_map(|pair| {
                let peer = if pair.collider1 == probe {
                    pair.collider2
                } else if pair.collider2 == probe {
                    pair.collider1
                } else {
                    return None;
                };
                let surface = run.contact_surfaces.for_subshape(peer, 0)?;
                let penetrating = pair.solver_manifolds().iter().any(|m| {
                    m.data.num_active_contacts() > 0 && m.points.iter().any(|point| point.dist < 0.)
                });
                (surface.body.as_ref() == Some(&axle.b) && penetrating).then_some((surface, pair))
            })
            .collect();
        assert!(!hits.is_empty(), "probe never hit {label}");
        for (surface, pair) in hits {
            assert_eq!(surface.material.name(), label);
            assert!(
                pair.solver_manifolds()
                    .iter()
                    .filter(|m| m.data.num_active_contacts() > 0)
                    .all(|m| (m.data.friction - friction.sqrt()).abs() < 1e-12)
            );
        }
    }
}

#[test]
#[ignore = "requires the managed Linux builder and runtime"]
fn ddsm115_locked_rotor_debits_only_funded_torque_at_both_timesteps() {
    let repo = crate::test_data::path("");
    let folder = tempfile::tempdir().unwrap();
    for relative in [
        "examples/hardware-benches/ddsm115-wheel-bench",
        "library/components/motion-and-mechanics/ddsm115",
    ] {
        crate::run::testing::copy(
            &repo.join(relative),
            &folder.path().join(relative),
            &crate::bindings::sdk_directory().unwrap(),
        );
    }
    let bench = folder
        .path()
        .join("examples/hardware-benches/ddsm115-wheel-bench");
    let scenario = bench.join("scenario.xml");
    let scene = bench.join("environment.scene.xml");
    let original = crate::resolution::read_source(&scene).unwrap();
    let environment = &original.definition().world().unwrap().environment;
    let mut peak_energy = Vec::new();
    for step_ns in [1_000_000, 2_000_000] {
        let source = original
            .apply(&crate::source::Edit::SetEnvironment(Environment {
                step_ns,
                ..environment.clone()
            }))
            .unwrap();
        std::fs::write(&scene, source.source()).unwrap();
        let capture = capture_scene(&scenario).unwrap();
        let axle = capture
            .graph
            .constraints
            .iter()
            .find(|joint| joint.address.object.as_str() == "axle")
            .unwrap()
            .clone();
        let response = capture.graph.assembly(&axle.address.scope).unwrap().joints[0]
            .actuation
            .as_ref()
            .unwrap()
            .response
            .as_ref()
            .unwrap();
        let [rated_speed, rated_torque] = response.rated_point.unwrap();
        let dt = step_ns as f64 / 1e9;
        assert_eq!(motor_effort(response, 2., 0., 0., dt), 2.);
        assert!((motor_effort(response, 2., 0., rated_speed, dt) - rated_torque).abs() < 1e-12);
        assert_eq!(
            motor_effort(response, 2., 0., response.no_load_speed, dt),
            0.
        );
        let mut run = Simulation::new(capture.clone(), RunGeneration::INITIAL).unwrap();
        for body in [&axle.a, &axle.b] {
            run.world.bodies[run.bodies[body].body].lock_rotations(true, true);
        }
        let mut loss = 0.;
        for _ in 0..1_300_000_000 / step_ns {
            run.step().unwrap();
            let reading = &run.actuation[&axle.address];
            let now = run.tick * step_ns;
            if (200_000_000..=700_000_000).contains(&now) {
                assert!(
                    reading.requested_effort >= 2.,
                    "the commanded speed must request at least the locked-rotor torque"
                );
                assert_eq!(reading.limit, Some(ActuationLimit::Power));
                assert!(
                    (1.6..1.81).contains(&reading.applied_effort),
                    "{}",
                    reading.applied_effort
                );
                assert!(reading.work_j.abs() < 1e-10);
                let expected = dt * 44.1 * (reading.applied_effort / 2.).powi(2);
                assert!((reading.electrical_j - expected).abs() < 1e-9);
                let battery = run
                    .powered
                    .observation
                    .battery_steps
                    .values()
                    .next()
                    .unwrap();
                assert!(battery.consumed_j >= reading.electrical_j + 4.5 * dt - 1e-9);
                assert!(reading.electrical_j <= (40. - 4.5) * dt + 1e-9);
                assert!(battery.consumed_j <= 40. * dt + 1e-9);
                loss += reading.electrical_j;
            }
            if now >= 1_080_000_000 {
                assert_eq!(reading.applied_effort, 0.);
                assert_eq!(reading.electrical_j, 0.);
            }
        }
        assert!(run.powered.observation.host_faults.is_empty());
        peak_energy.push(loss);
    }
    assert!(peak_energy[0] > 16.);
    assert!(
        (peak_energy[0] - peak_energy[1]).abs() < 0.1,
        "{peak_energy:?}"
    );
}

#[test]
fn camera_rgb_and_depth_see_through_masked_geometry_with_or_without_a_proxy_hit() {
    use phoxal::model::identity::DefinitionUid;
    use phoxal::{driver::SampleValue, physical::CameraPixels};
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path();
    let component = path.join("component.xml");
    let scene = path.join("scene.xml");
    let component_uid = DefinitionUid::from_bytes([164; 16]).unwrap();
    let scene_uid = DefinitionUid::from_bytes([165; 16]).unwrap();
    std::fs::write(
        &scene,
        format!(
            r#"<scene schema="1" uid="{scene_uid}">
      <environment ground="false" gravity="0 0 0"/>
      <include id="optics" ownership="owned" path="component.xml"/>
    </scene>"#
        ),
    )
    .unwrap();
    std::fs::write(
        path.join("panels.glb"),
        super::glb_fixture::two_part_glb(|json| {
            json["nodes"] = serde_json::json!([
                {"mesh":0,"translation":[0.22,0.,1.]},
                {"mesh":1,"translation":[0.22,0.,2.]}
            ]);
            json["materials"][0].as_object_mut().unwrap().extend(
                serde_json::json!({
                    "alphaMode":"MASK", "alphaCutoff":0.5, "doubleSided":true,
                    "pbrMetallicRoughness":{"baseColorFactor":[0.0,0.0,1.0,0.0]}
                })
                .as_object()
                .unwrap()
                .clone(),
            );
            json["materials"][1] = serde_json::json!({
                "pbrMetallicRoughness":{"baseColorFactor":[1.0,0.0,0.0,1.0]},
                "doubleSided":true, "extensions":{"KHR_materials_unlit":{}}
            });
            json["extensionsUsed"] = serde_json::json!(["KHR_materials_unlit"]);
        }),
    )
    .unwrap();
    for collision in [
        r#"collider="convex"/>"#,
        r#"collider="cylinders"><collision_cylinder region="Center" radius="0.04" min_z="1" max_z="1.2"/></solid>"#,
    ] {
        std::fs::write(&component, format!(r#"<component schema="1" uid="{component_uid}">
          <solid id="housing" geometry="box" size="0.03 0.04 0.02"/>
          <solid id="panels" geometry="glb" asset="panels.glb" scale="1" up="+Z" forward="+X"
            mass="1" inertia="1 1 1 0 0 0" {collision}
          <primary body="housing"/>
          <joint id="mount" kind="fixed" a="housing" b="panels" collide="false"/>
          <camera id="rgb" body="housing" position="0.22 0 0" format="rgb" width="1" height="1" intrinsics="1 1 0.5 0.5" min_m="0.05" max_m="5" period_ns="2000000" freshness_ns="6000000" power_w="1"/>
          <camera id="depth" body="housing" position="0.22 0 0" format="depth" width="1" height="1" intrinsics="1 1 0.5 0.5" min_m="0.05" max_m="5" period_ns="2000000" freshness_ns="6000000" power_w="1"/>
          <battery id="battery" body="housing" capacity_j="10" initial_j="10" max_w="10" voltage="12"/>

        </component>"#)).unwrap();
        let prepared = capture_scene(&scene).unwrap();
        let mut run = Simulation::new(prepared, RunGeneration::INITIAL).unwrap();
        run.step().unwrap();
        run.step().unwrap();
        let observed = run.observation();
        let frame = |id: &str| {
            observed
                .powered
                .perception
                .iter()
                .find_map(|(key, reading)| {
                    (key.object.as_str() == id).then_some(reading.value.as_ref()?)
                })
                .unwrap()
        };
        let SampleValue::Camera(depth) = frame("depth") else {
            panic!()
        };
        let SampleValue::Camera(rgb) = frame("rgb") else {
            panic!()
        };
        assert_eq!(depth.pixels, CameraPixels::Depth([1950].into()));
        assert_eq!(rgb.pixels, CameraPixels::Rgb([[255, 0, 0]].into()));
    }
}

#[test]
fn masked_visual_geometry_casts_no_camera_shadow_through_its_collision_proxy() {
    use phoxal::{driver::SampleValue, model::identity::DefinitionUid, physical::CameraPixels};
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path();
    let scene = path.join("scene.xml");
    let component_uid = DefinitionUid::from_bytes([166; 16]).unwrap();
    let scene_uid = DefinitionUid::from_bytes([167; 16]).unwrap();
    std::fs::write(&scene, format!(r#"<scene schema="1" uid="{scene_uid}">
      <environment ground="false" gravity="0 0 0" sun_azimuth_deg="0" sun_elevation_deg="-45" sun_lux="20000" ambient_light="0" exposure_ev="12"/>
      <include id="optics" ownership="owned" path="component.xml"/>
    </scene>"#)).unwrap();
    std::fs::write(path.join("component.xml"), format!(r#"<component schema="1" uid="{component_uid}">
      <solid id="housing" geometry="box" size="0.03 0.04 0.02"/>
      <solid id="receiver" geometry="box" size="0.3 0.3 0.1" position="0.22 0 2" color="1 1 1 1"/>
      <solid id="blocker" geometry="glb" asset="blocker.glb" scale="1" up="+Z" forward="+X" collider="convex"
        position="1.22 0 0.95" mass="1" inertia="1 1 1 0 0 0"/>
      <primary body="housing"/>
      <joint id="screen" kind="fixed" a="housing" b="receiver" frame_a="0.22 0 2"/>
      <joint id="shade" kind="fixed" a="housing" b="blocker" frame_a="1.22 0 0.95"/>
      <camera id="rgb" body="housing" position="0.22 0 0" format="rgb" width="1" height="1" intrinsics="1 1 0.5 0.5" min_m="0.05" max_m="5" period_ns="2000000" freshness_ns="6000000" power_w="1"/>
      <battery id="battery" body="housing" capacity_j="10" initial_j="10" max_w="10" voltage="12"/>
    </component>"#)).unwrap();
    let shade = |opacity: f64| {
        std::fs::write(
            path.join("blocker.glb"),
            super::glb_fixture::two_part_glb(|json| {
                json["nodes"] =
                    serde_json::json!([{"mesh":0}, {"mesh":1,"translation":[0.,0.2,0.]}]);
                json["materials"][0] = serde_json::json!({
                    "alphaMode":"MASK", "alphaCutoff":0.5, "doubleSided":true,
                    "pbrMetallicRoughness":{"baseColorFactor":[1.,1.,1.,opacity]}
                });
            }),
        )
        .unwrap();
        let prepared = capture_scene(&scene).unwrap();
        let mut run = Simulation::new(prepared, RunGeneration::INITIAL).unwrap();
        run.step().unwrap();
        run.step().unwrap();
        let observation = run.observation();
        let sample = observation
            .powered
            .perception
            .values()
            .next()
            .unwrap()
            .value
            .as_ref()
            .unwrap();
        let SampleValue::Camera(frame) = sample else {
            panic!("expected an RGB frame")
        };
        let CameraPixels::Rgb(pixels) = &frame.pixels else {
            panic!("expected RGB pixels")
        };
        pixels[0]
    };
    assert_eq!(shade(1.), [0; 3]);
    let lit = shade(0.);
    assert!(lit.into_iter().all(|channel| channel > 150), "{lit:?}");
}

#[test]
fn range_bench_replays_catalog_components_and_checks_mounts_cad_and_measurements() {
    use phoxal::driver::SampleValue;
    use phoxal::physical::{CameraPixels, Validity};
    let repo = crate::test_data::path("");
    let prepared =
        capture_scene(&repo.join("examples/perception/range-sensing/scene.xml")).unwrap();
    let address = |component: &str, id: &str| Address {
        scope: ["bench", component, "hardware"]
            .map(|part| InstanceId::new(part).unwrap())
            .to_vec(),
        object: ObjectId::new(id).unwrap(),
    };
    let factory_dimensions = [
        ("distance", [0.015, 0.042, 0.016], 0.005),
        ("lidar", [0.0968, 0.0703, 0.055], 0.17),
        ("d435", [0.025, 0.09, 0.025], 0.072),
    ];
    for (component, dimensions, mass) in factory_dimensions {
        let body = address(component, "housing");
        let asset = prepared
            .assets
            .get(&prepared.asset_bindings[&body])
            .unwrap();
        let authored = &prepared.graph.bodies[&body].solid;
        let crate::source::MassProperties::Manual { mass: actual, .. } = authored.mass else {
            panic!("{component} must use its specified assembly mass");
        };
        assert_eq!(actual, mass);
        assert!(
            asset.primitives.len() > 5,
            "{component} is missing CAD detail"
        );
        for (axis, expected) in dimensions.iter().enumerate() {
            let extent = asset.bounds.1[axis] - asset.bounds.0[axis];
            assert!(
                (extent - expected).abs() < 0.001,
                "{component} axis {axis} measured {extent}, expected {expected}"
            );
        }
    }
    assert_eq!(
        prepared.graph.bodies[&address("distance", "housing")].source,
        prepared.graph.bodies[&address("blind", "housing")].source
    );
    let run = |seed, generation| {
        let mut simulation = Simulation::with_seed(prepared.clone(), generation, seed).unwrap();
        let distance = address("distance", "distance");
        let mut trace = Vec::new();
        for tick in 1..=93 {
            simulation.step().unwrap();
            let observation = simulation.observation();
            let reading = observation.powered.perception.get(&distance);
            if tick <= 6 {
                assert!(reading.is_none_or(|reading| reading.validity == Validity::Unavailable));
            }
            let Some(reading) = reading else { continue };
            if let Some(SampleValue::Range(scan)) = &reading.value
                && trace
                    .last()
                    .is_none_or(|(acquired, _)| *acquired != reading.sampled_at_ns)
            {
                assert_eq!(reading.delivered_at_ns - reading.sampled_at_ns, 2_000_000);
                let measured = scan.returns[0].expect("TFmini-S misses the 2 m panel").0;
                assert!((measured - 2.).abs() <= 0.061, "reported {measured}");
                assert!((100. * measured - (100. * measured).round()).abs() < 1e-9);
                trace.push((reading.sampled_at_ns, measured));
            }
        }

        let observation = simulation.observation();
        let samples = &observation.powered.perception;
        let scan = |component, id| {
            let reading = &samples[&address(component, id)];
            assert_eq!(reading.validity, Validity::Fresh);
            let Some(SampleValue::Range(scan)) = reading.value.as_ref() else {
                panic!("{component}/{id} has no scan")
            };
            scan
        };
        assert_eq!(scan("blind", "distance").returns, [None]);
        let lidar = scan("lidar", "scan");
        assert_eq!(
            samples[&address("lidar", "scan")].sampled_at_ns,
            182_000_000
        );
        assert_eq!(lidar.returns.len(), 32);
        assert!((lidar.first_angle.0 + std::f64::consts::PI).abs() < 1e-12);
        assert!((lidar.angle_step.0.to_degrees() - 11.25).abs() < 1e-12);
        assert!((lidar.returns[16].unwrap().0 - 2.).abs() <= 0.021);
        assert!(lidar.returns[17].is_none(), "{:?}", lidar.returns);

        let frame = |id, width| {
            let reading = &samples[&address("d435", id)];
            assert_eq!(reading.sampled_at_ns, 170_000_000);
            assert_eq!(reading.validity, Validity::Fresh);
            let Some(SampleValue::Camera(frame)) = reading.value.as_ref() else {
                panic!("{id} has no frame")
            };
            assert_eq!((frame.width, frame.height), (width, 17));
            &frame.pixels
        };
        let CameraPixels::Depth(depth) = frame("depth", 31) else {
            panic!("expected a depth frame")
        };
        assert_eq!(depth[8 * 31 + 15], 2002);
        assert_eq!(depth[0], 0);
        let CameraPixels::Rgb(rgb) = frame("rgb", 29) else {
            panic!("expected an RGB frame")
        };
        let center = rgb[8 * 29 + 14];
        assert!(center[0] > center[1] && center[1] > center[2], "{center:?}");
        assert_eq!(rgb[0], [38, 48, 61]);
        assert!(trace.len() >= 18);
        trace
    };
    let first = run(7, RunGeneration::INITIAL);
    assert_eq!(first, run(7, RunGeneration::new(2).unwrap()));
    assert_ne!(first, run(11, RunGeneration::INITIAL));
}

#[test]
fn camera_inspection_example_distinguishes_stereo_blind_zone_from_rgb() {
    use phoxal::driver::SampleValue;
    use phoxal::physical::{CameraPixels, Validity};
    let repo = crate::test_data::path("");
    let prepared =
        capture_scene(&repo.join("examples/perception/camera-inspection/scene.xml")).unwrap();
    let mut simulation = Simulation::new(prepared, RunGeneration::INITIAL).unwrap();
    for _ in 0..19 {
        simulation.step().unwrap();
    }
    let observation = simulation.observation();
    let frame = |id: &str| {
        let address = Address {
            scope: ["bench", "d435", "hardware"]
                .map(|part| InstanceId::new(part).unwrap())
                .to_vec(),
            object: ObjectId::new(id).unwrap(),
        };
        let reading = &observation.powered.perception[&address];
        assert_eq!(reading.validity, Validity::Fresh);
        assert_eq!(reading.sampled_at_ns, 34_000_000);
        let Some(SampleValue::Camera(frame)) = &reading.value else {
            panic!("{id} did not deliver a camera frame");
        };
        &frame.pixels
    };
    let CameraPixels::Depth(depth) = frame("depth") else {
        panic!("expected depth pixels")
    };
    assert_eq!(depth[8 * 31 + 15], 0);
    assert_eq!(
        depth[8 * 31 + 19],
        2002,
        "the farther panel remains visible beside the near one"
    );
    let CameraPixels::Rgb(rgb) = frame("rgb") else {
        panic!("expected RGB pixels")
    };
    let [r, g, b] = rgb[8 * 29 + 14];
    assert!(
        r > g && g > b,
        "the near card's GLB color is visible in RGB"
    );
}

#[test]
fn terrain_traverse_keeps_contact_through_the_cad_valley() {
    let repo = crate::test_data::path("");
    let prepared =
        capture_scene(&repo.join("examples/motion-and-contact/terrain-traverse/scene.xml"))
            .unwrap();
    let terrain = Address {
        scope: vec![InstanceId::new("terrain").unwrap()],
        object: ObjectId::new("deck").unwrap(),
    };
    let bearing = Address {
        scope: vec![InstanceId::new("bearing").unwrap()],
        object: ObjectId::new("roller").unwrap(),
    };
    let run = |generation| {
        let mut simulation = Simulation::new(prepared.clone(), generation).unwrap();
        let terrain_body = simulation.bodies[&terrain].body;
        assert!(simulation.world.bodies[terrain_body].is_fixed());
        let mut valley = None;
        let mut exit = None;
        let mut low = f64::INFINITY;
        for tick in 0..1400 {
            simulation.step().unwrap();
            let [x, y, z] = simulation.world.bodies[simulation.bodies[&bearing].body]
                .position()
                .translation
                .to_array();
            assert!(y.abs() < 0.06, "roller drifted off the deck: {x}, {y}, {z}");
            low = low.min(z);
            if x >= 0.70 && valley.is_none() {
                valley = Some(tick);
                assert!(
                    (0.009..=0.017).contains(&z),
                    "roller must reach the valley, got {z}"
                );
            }
            if x >= 0.91 {
                exit = Some(tick);
                assert!(z > 0.02, "roller must climb the second surface, got {z}");
                break;
            }
        }
        assert!(low >= 0.008, "roller penetrated the track, z={low}");
        (
            valley.expect("never crossed the valley"),
            exit.expect("never reached the exit slope"),
        )
    };
    assert_eq!(
        run(RunGeneration::INITIAL),
        run(RunGeneration::new(2).unwrap())
    );
}

#[test]
fn asphalt_cad_mesh_crosses_the_seam_and_applies_both_contact_materials() {
    let repo = crate::test_data::path("");
    let path = repo.join("examples/motion-and-contact/terrain-traverse/asphalt.scene.xml");
    let prepared = capture_scene(&path).unwrap();
    let terrain = Address {
        scope: vec![InstanceId::new("terrain").unwrap()],
        object: ObjectId::new("deck").unwrap(),
    };
    let bearing = Address {
        scope: vec![InstanceId::new("bearing").unwrap()],
        object: ObjectId::new("roller").unwrap(),
    };
    let contacts = |sim: &Simulation| {
        sim.contact_surfaces
            .snapshot(&sim.world, sim.tick * 2_000_000, 2_000_000, Some(&bearing))
            .pairs
            .into_iter()
            .filter(|pair| {
                pair.normal_impulse_ns > 0.
                    && pair
                        .sides
                        .iter()
                        .any(|side| side.body.as_ref() == Some(&bearing))
            })
            .collect::<Vec<_>>()
    };
    let run = |generation| {
        let mut sim = Simulation::new(prepared.clone(), generation).unwrap();
        assert_eq!(
            sim.world.bodies[sim.bodies[&terrain].body]
                .colliders()
                .len(),
            1
        );
        let local = sim.world.bodies[sim.bodies[&terrain].body]
            .position()
            .inverse();
        let mut dry = false;
        let mut wet = false;
        let mut lowest = f64::INFINITY;
        let mut regions = std::collections::BTreeSet::new();
        for _ in 0..900 {
            sim.step().unwrap();
            let pos = local
                * sim.world.bodies[sim.bodies[&bearing].body]
                    .position()
                    .translation;
            if pos.x > 1.1 {
                break;
            }
            lowest = lowest.min(pos.z);
            for pair in contacts(&sim) {
                let Some(surface) = pair
                    .sides
                    .iter()
                    .find(|side| side.body.as_ref() == Some(&terrain))
                else {
                    continue;
                };
                regions.insert(surface.region.clone());
                let coefficient = match surface.region.as_deref() {
                    Some("dry_asphalt") => {
                        dry = true;
                        assert_eq!(surface.material.name(), "Asphalt - dry");
                        0.9
                    }
                    Some("wet_asphalt") => {
                        wet = true;
                        assert_eq!(surface.material.name(), "Asphalt - wet");
                        0.35
                    }
                    _ => continue,
                };
                assert!((pair.friction - (coefficient * 0.42_f64).sqrt()).abs() < 1e-12);
            }
        }
        let final_pos = local
            * sim.world.bodies[sim.bodies[&bearing].body]
                .position()
                .translation;
        assert!(
            dry && wet,
            "contacts {regions:?}, final position {final_pos:?}, minimum height {lowest}"
        );
        assert!(lowest > 0.008, "seam lost height: {lowest}");
        sim.world.bodies[sim.bodies[&bearing].body]
            .position()
            .translation
    };
    assert_eq!(
        run(RunGeneration::INITIAL),
        run(RunGeneration::new(2).unwrap())
    );

    let slide_speed = |start_x| {
        let mut sim = Simulation::new(prepared.clone(), RunGeneration::INITIAL).unwrap();
        let track = *sim.world.bodies[sim.bodies[&terrain].body].position();
        let roller = &mut sim.world.bodies[sim.bodies[&bearing].body];
        roller.set_translation(track * Vector::new(start_x, 0., 0.011), true);
        roller.lock_rotations(true, true);
        let along = track.rotation * Vector::X;
        roller.set_linvel(along * 1.2, true);
        for _ in 0..55 {
            sim.step().unwrap();
        }
        sim.world.bodies[sim.bodies[&bearing].body]
            .linvel()
            .dot(along)
    };
    let (dry, wet) = (slide_speed(0.2), slide_speed(1.0));
    assert!(dry + 0.10 < wet, "dry {dry:.3} m/s, wet {wet:.3} m/s");
}

#[test]
fn fixed_triangle_mesh_refuses_a_free_world_placement() {
    let repo = crate::test_data::path("");
    let source = repo.join("library/components/fixtures-and-terrain/continuous-ramp");
    let folder = tempfile::tempdir().unwrap();
    let ramp = folder.path().join("terrain");
    std::fs::create_dir_all(ramp.join("assets")).unwrap();
    for name in ["component.xml", "assets/continuous-ramp.glb"] {
        std::fs::copy(source.join(name), ramp.join(name)).unwrap();
    }
    let scene = folder.path().join("scene.xml");
    std::fs::write(
        &scene,
        r#"<scene schema="1" uid="uid://m3da2a5iqrharmeyvt4qgekypm" name="Unfixed ramp">
  <include id="terrain" ownership="owned" path="terrain/component.xml"/>
</scene>"#,
    )
    .unwrap();
    let error = capture_scene(&scene).err().unwrap();
    assert!(
        error.contains("only Solid in a fixed world placement"),
        "{error}"
    );
}

#[test]
fn spring_carriage_example_settles_and_delivers_repeatable_encoder_samples() {
    let repo = crate::test_data::path("");
    let prepared =
        capture_scene(&repo.join("examples/motion-and-contact/passive-mechanics/scene.xml"))
            .unwrap();
    let address = prepared.graph.constraints[0].address.clone();
    let run = |seed, generation| {
        let mut simulation = Simulation::with_seed(prepared.clone(), generation, seed).unwrap();
        assert!((simulation.coordinates()[&address] - 0.15).abs() < 1e-12);
        let mut trace = Vec::new();
        for tick in 0..1200 {
            simulation.step().unwrap();
            let observed = simulation.observation();
            if tick < 2 {
                assert!(observed.powered.encoders.is_empty());
            }
            if let Some(sample) = observed
                .powered
                .encoders
                .get(&address)
                .filter(|s| s.value.is_some())
            {
                assert_eq!(sample.delivered_at_ns - sample.sampled_at_ns, 4_000_000);
                assert_eq!(sample.validity, phoxal::physical::Validity::Fresh);
                trace.push((sample.sampled_at_ns, sample.value.unwrap()));
            }
        }
        let observed = simulation.observation();
        let settled = observed.coordinates[&address];
        let measured = observed.powered.encoders[&address].value.unwrap().position;
        assert!((settled - 0.04).abs() < 0.001, "{settled}");
        assert!(
            (0.0007..=0.0013).contains(&(measured - settled)),
            "{measured} vs {settled}"
        );
        assert!(observed.actuation.is_empty());
        trace
    };
    let first = run(7, RunGeneration::INITIAL);
    assert_eq!(first, run(7, RunGeneration::new(2).unwrap()));
    assert_ne!(first, run(11, RunGeneration::INITIAL));
}

#[test]
#[ignore = "requires the managed Linux builder and runtime"]
fn powered_rover_repeats_one_command_schedule_on_three_authored_surfaces() {
    use crate::source::{Edit, MaterialDefinition, MaterialRef, PhysicalMaterial};
    let folder = tempfile::tempdir().unwrap();
    let rover = crate::run::testing::copy_rover(folder.path());
    let scene_path = rover.join("environment.scene.xml");
    let drive_path = rover.join("robot/components/drive/component.xml");
    let source = crate::resolution::read_source(&drive_path).unwrap();
    let wheel_id = ObjectId::new("wheel_material").unwrap();
    let mut rubber = source.materials()[&wheel_id].clone();
    rubber.name = "Rubber".into();
    rubber.properties.friction = 1.10;
    let drive = source.apply(&Edit::SetMaterial(rubber)).unwrap();
    std::fs::write(&drive_path, drive.source()).unwrap();

    let scene = crate::resolution::read_source(&scene_path).unwrap();
    let Definition::Scene(definition) = scene.definition() else {
        panic!("expected Scene")
    };
    let address = |parts: &[&str], object| Address {
        scope: parts
            .iter()
            .map(|part| InstanceId::new(*part).unwrap())
            .collect(),
        object: ObjectId::new(object).unwrap(),
    };
    let chassis = address(&["rover", "chassis"], "body");
    let axles = [
        address(&["rover", "left"], "axle"),
        address(&["rover", "right"], "axle"),
    ];
    let wheels = [
        address(&["rover", "left"], "shaft"),
        address(&["rover", "right"], "shaft"),
    ];
    let mut evidence = Vec::new();
    for (name, friction) in [
        ("Asphalt - Dry", 0.90),
        ("Asphalt - Wet", 0.35),
        ("Asphalt - Icy", 0.03),
    ] {
        let material = MaterialDefinition {
            id: ObjectId::new("test_surface").unwrap(),
            name: name.into(),
            properties: PhysicalMaterial {
                friction,
                ..Default::default()
            },
            provenance: Some("Illustrative traction fixture".into()),
            preset: None,
            appearance_color: None,
        };
        let mut environment = definition.environment.clone();
        environment.ground_material = MaterialRef::Local(material.id.clone());
        let authored = scene
            .apply(&Edit::SetMaterial(material))
            .unwrap()
            .apply(&Edit::SetEnvironment(environment))
            .unwrap();
        assert!(authored.is_valid());
        std::fs::write(&scene_path, authored.source()).unwrap();
        let capture = capture_scene(&rover.join("scenario.xml")).unwrap();
        let mut command = ScenarioCommand::for_subject(&capture, "drive");
        let mut sim = Simulation::new(capture, RunGeneration::INITIAL).unwrap();
        for _ in 0..250 {
            sim.step().unwrap();
        }
        let initial = sim.observation().poses[&chassis].position[0];
        let mut slip: f64 = 0.;
        let mut had_effort = false;
        let mut wheels_on_ground = false;
        for step in 0..160 {
            if step % 10 == 0 {
                command.send(
                    &mut sim,
                    serde_json::json!({"Drive": {"linear": 0.6, "angular": 0.}}),
                );
            }
            step_with_typed_commands(&mut sim);
            let observed = sim.observation();
            for axle in &axles {
                let step = observed.actuation[axle];
                had_effort |= step.applied_effort.abs() > 0.05;
                assert!(step.applied_effort.abs() <= 2.);
                let tread_speed = observed.joint_velocities[axle].abs() * 0.07;
                slip = slip.max(tread_speed - observed.bodies[&chassis].linear_velocity[0]);
            }
            if step % 20 == 0 {
                let contacts = sim.contact_surfaces.snapshot(
                    &sim.world,
                    observed.time_ns,
                    sim.prepared.environment.step_ns,
                    None,
                );
                wheels_on_ground |= wheels.iter().all(|wheel| {
                    contacts.pairs.iter().any(|mark| {
                        mark.sides
                            .iter()
                            .any(|side| side.body.as_ref() == Some(wheel))
                            && mark.sides.iter().any(|side| side.body.is_none())
                            && (mark.friction - (1.10 * friction).sqrt()).abs() < 1e-12
                    })
                });
            }
        }
        let end = sim.observation();
        assert!(had_effort, "{name}: the commanded wheels never drove");
        assert!(
            wheels_on_ground,
            "{name}: the wheels never contacted the authored surface"
        );
        for axle in &axles {
            let sample = &end.powered.encoders[axle];
            assert_eq!(sample.validity, phoxal::physical::Validity::Fresh);
            assert!(sample.value.is_some());
        }
        command.send(&mut sim, serde_json::json!("Release"));
        for _ in 0..120 {
            sim.step().unwrap();
        }
        assert!(
            sim.actuation
                .values()
                .all(|step| step.requested_effort == 0. && step.applied_effort == 0.)
        );
        let distance = end.poses[&chassis].position[0] - initial;
        assert!(distance > 0.01, "{name}: {distance}");
        evidence.push((name, distance, slip));
    }
    let [dry, wet, icy] = evidence.as_slice() else {
        unreachable!()
    };
    assert!(dry.1 > icy.1 + 0.02 && wet.1 > icy.1 + 0.02, "{evidence:?}");
    assert!(icy.2 > dry.2 + 0.05 && icy.2 > wet.2 + 0.05, "{evidence:?}");
}

#[test]
#[ignore = "requires the managed Linux builder and runtime"]
fn review_arm_demo_moves_all_segments_under_gravity() {
    let repo = crate::test_data::path("");
    let prepared = capture_scene(&repo.join("examples/robotics/ur5e-workcell/scene.xml")).unwrap();
    let mut sim = Simulation::new(prepared, RunGeneration::INITIAL).unwrap();
    let initial = sim.coordinates();
    assert_eq!(initial.len(), 6);
    let arm = repo
        .join("library/components/robots/ur5e/component.xml")
        .canonicalize()
        .unwrap();
    let Definition::Assembly(system) = sim.prepared.root.definitions[&arm].document.definition()
    else {
        panic!("The Library UR5e must resolve as a Component");
    };
    assert_eq!(system.solids.len(), 7);
    assert_eq!(system.joints.len(), 6);
    assert!(system.integration.children.is_empty());
    assert!(system.integration.attachments.is_empty());
    assert!(
        system
            .integration
            .children
            .iter()
            .all(|child| child.id.as_str() != "pedestal")
    );
    for step in 1..=7500 {
        sim.step().unwrap();
        assert!(sim.powered.observation.host_faults.is_empty());
        if [1500, 4000, 7500].contains(&step) {
            let observed = sim.coordinates();
            let wave = ((step as f64 * 0.002 - 0.02) * 0.4).sin();
            for (address, value) in observed {
                let amplitude = match address.object.as_str() {
                    "base_pan" => 0.35,
                    "shoulder_lift" => 0.12,
                    "elbow" => -0.18,
                    "wrist_pitch" => 0.12,
                    "wrist_roll" => 0.15,
                    "tool_roll" => 0.25,
                    _ => panic!(),
                };
                let target = initial[&address] + amplitude * wave;
                assert!(
                    (value - target).abs() < 0.12,
                    "{address} misses demo target {target}: {value}; actuation {:?}",
                    sim.actuation[&address]
                );
                if step == 1500 {
                    assert!(
                        (value - initial[&address]).abs() > 0.02,
                        "{address} did not move automatically"
                    );
                }
            }
        }
    }
}

#[test]
#[ignore = "requires the managed Linux builder and runtime"]
fn review_arm_jogs_all_six_axes_and_releases_through_the_controller() {
    let repo = crate::test_data::path("");
    let prepared =
        capture_scene(&repo.join("examples/robotics/ur5e-workcell/scenario.xml")).unwrap();
    let sources = prepared
        .root
        .definitions
        .keys()
        .map(|path| (path.clone(), std::fs::read(path).unwrap()))
        .collect::<Vec<_>>();
    let mut command = ScenarioCommand::for_subject(&prepared, "motion");
    let mut sim = Simulation::new(prepared, RunGeneration::INITIAL).unwrap();
    for _ in 0..1500 {
        step_with_typed_commands(&mut sim);
    }
    let before = sim.coordinates();
    let jog = serde_json::json!({"Jog": {
        "base": 0.2, "shoulder": 0.2, "elbow": 0.2, "wrist_pitch": 0.2,
        "wrist_roll": 0.2, "tool_roll": 0.2,
    }});
    for step in 0..500 {
        if step % 10 == 0 {
            command.send(&mut sim, jog.clone());
        }
        step_with_typed_commands(&mut sim);
        for (address, effort) in &sim.actuation {
            let joint = address.object.as_str();
            let limit = if joint.starts_with("wrist") || joint == "tool_roll" {
                28.
            } else {
                150.
            };
            assert!(effort.applied_effort.abs() <= limit);
        }
    }
    let moving = sim.coordinates();
    for (address, value) in &moving {
        let delta = value - before[address];
        assert!(
            delta > 0.04 && delta < 0.4,
            "{address}: commanded +0.2 rad/s for 1 s, actual delta {delta}"
        );
    }
    command.send(&mut sim, serde_json::json!("Release"));
    for _ in 0..1000 {
        step_with_typed_commands(&mut sim);
    }
    for (address, value) in sim.coordinates() {
        assert!(
            (value - moving[&address]).abs() < 0.1,
            "{address}: continued jogging after release: {} -> {value}",
            moving[&address]
        );
    }
    for (path, bytes) in sources {
        assert_eq!(std::fs::read(path).unwrap(), bytes);
    }
}

#[test]
#[ignore = "requires the managed Linux builder and runtime"]
fn review_arm_numeric_pose_uses_typed_controller_and_releases_to_hold() {
    let repo = crate::test_data::path("");
    let prepared =
        capture_scene(&repo.join("examples/robotics/ur5e-workcell/scenario.xml")).unwrap();
    let mut command = ScenarioCommand::for_subject(&prepared, "motion");
    let targets = [0.2, -1.4, 1.4, -1.4, -1.4, 0.15];
    let pose = serde_json::json!({"Pose": {
        "base": targets[0], "shoulder": targets[1], "elbow": targets[2],
        "wrist_pitch": targets[3], "wrist_roll": targets[4], "tool_roll": targets[5],
    }});
    let mut sim = Simulation::new(prepared, RunGeneration::INITIAL).unwrap();
    for _ in 0..250 {
        step_with_typed_commands(&mut sim);
    }
    for step in 0..2000 {
        if step % 10 == 0 {
            command.send(&mut sim, pose.clone());
        }
        step_with_typed_commands(&mut sim);
    }
    let posed = sim.coordinates();
    for (address, value) in &posed {
        let index = [
            "base_pan",
            "shoulder_lift",
            "elbow",
            "wrist_pitch",
            "wrist_roll",
            "tool_roll",
        ]
        .iter()
        .position(|id| address.object.as_str() == *id)
        .unwrap();
        assert!(
            (value - targets[index]).abs() < 0.1,
            "{address}: requested {}, measured {value}; actuation {:?}",
            targets[index],
            sim.actuation[address]
        );
    }
    command.send(&mut sim, serde_json::json!("Release"));
    for _ in 0..1000 {
        step_with_typed_commands(&mut sim);
    }
    for (address, value) in sim.coordinates() {
        assert!(
            (value - posed[&address]).abs() < 0.1,
            "{address} moves after numeric-pose release"
        );
    }
}

#[test]
#[ignore = "requires the managed Linux builder and runtime"]
fn review_arm_demo_has_no_large_joint_jumps_between_display_frames() {
    let repo = crate::test_data::path("");
    let prepared = capture_scene(&repo.join("examples/robotics/ur5e-workcell/scene.xml")).unwrap();
    let mut sim = Simulation::new(prepared, RunGeneration::INITIAL).unwrap();
    let mut previous = sim.coordinates();
    for step in 1..=2500 {
        sim.step().unwrap();
        if step % 8 == 0 {
            let current = sim.coordinates();
            for (address, value) in &current {
                let limit = if step < 250 { 0.04 } else { 0.015 };
                assert!(
                    (value - previous[address]).abs() < limit,
                    "{address} jumps in 16 ms: {} -> {value}",
                    previous[address]
                );
            }
            previous = current;
        }
    }
}

#[test]
#[ignore = "requires the managed Linux builder and runtime"]
fn the_same_catalog_gearmotor_runs_from_two_independent_parent_hosts_and_supplies() {
    use crate::resources::Consumer;
    use phoxal::model::identity::DefinitionUid;

    let repo = crate::test_data::path("");
    let folder = tempfile::tempdir().unwrap();
    let motor = "library/components/motion-and-mechanics/tt-gearmotor";
    crate::run::testing::copy(
        &repo.join(motor),
        &folder.path().join(motor),
        &crate::bindings::sdk_directory().unwrap(),
    );
    for (bench, id) in [("tt-flywheel-bench", 221), ("alternate", 222)] {
        let relative = format!("examples/hardware-benches/{bench}");
        let target = folder.path().join(relative);
        crate::run::testing::copy(
            &repo.join("examples/hardware-benches/tt-flywheel-bench"),
            &target,
            &crate::bindings::sdk_directory().unwrap(),
        );
        let system_file = target.join("system.xml");
        let uid = DefinitionUid::from_bytes([id; 16]).unwrap();
        let mut system = std::fs::read_to_string(&system_file)
            .unwrap()
            .replace("uid://nfcfwz4hop5w376ka2io4m6z4i", uid.as_str());
        if bench == "alternate" {
            system = system
                .replace("bench_controller", "alternative_controller")
                .replace(
                    "behaviors/spin/behavior.xml",
                    "../tt-flywheel-bench/behaviors/spin/behavior.xml",
                );
            let component = target.join("component.xml");
            let text = std::fs::read_to_string(&component)
                .unwrap()
                .replace("bench_supply", "alternative_supply")
                .replace("bench_controller", "alternative_controller")
                .replace(
                    "capacity_j=\"10000\" initial_j=\"10000\"",
                    "capacity_j=\"20000\" initial_j=\"20000\"",
                );
            let source = crate::source::SourceDocument::parse(&text).unwrap();
            let original = source.header().uid.as_ref().unwrap().as_str();
            let uid = DefinitionUid::from_bytes([223; 16]).unwrap();
            std::fs::write(component, text.replace(original, uid.as_str())).unwrap();
            let flywheel = target.join("flywheel.component.xml");
            let source = crate::resolution::read_source(&flywheel).unwrap();
            let original = source.header().uid.as_ref().unwrap().as_str();
            let uid = DefinitionUid::from_bytes([225; 16]).unwrap();
            std::fs::write(flywheel, source.source().replace(original, uid.as_str())).unwrap();
        }
        std::fs::write(&system_file, system).unwrap();
    }
    let scene = folder.path().join("scene.xml");
    let uid = DefinitionUid::from_bytes([224; 16]).unwrap();
    std::fs::write(&scene, format!(r#"<scene schema="1" uid="{uid}">
  <include id="bench" ownership="owned" path="examples/hardware-benches/tt-flywheel-bench/system.xml" placement="fixed"><anchor endpoint="primary"/></include>
  <include id="alternate" ownership="owned" path="examples/hardware-benches/alternate/system.xml" position="0.3 0 0" placement="fixed"><anchor endpoint="primary"/></include>
</scene>"#)).unwrap();
    let prepared = capture_scene(&scene).unwrap();
    let plan = &prepared.powered.plan;
    assert_eq!(plan.batteries.len(), 2);
    assert_eq!(prepared.powered.hosts.len(), 2);
    let motor_source = folder
        .path()
        .join(motor)
        .join("component.xml")
        .canonicalize()
        .unwrap();
    for (name, supply, host) in [
        ("bench", "bench_supply", "bench_controller"),
        ("alternate", "alternative_supply", "alternative_controller"),
    ] {
        let scope = vec![InstanceId::new(name).unwrap()];
        let mut child = scope.clone();
        child.push(InstanceId::new("motor").unwrap());
        let occurrence = prepared
            .root
            .occurrences
            .iter()
            .find(|occurrence| occurrence.path.instances == child)
            .unwrap();
        assert_eq!(occurrence.source, motor_source);
        let power = &plan.power[&Consumer::Physical(child.clone())];
        let execution = &plan.execution[&child];
        let hardware = [
            InstanceId::new(name).unwrap(),
            InstanceId::new("bench").unwrap(),
        ];
        assert_eq!(power.scope, hardware);
        assert_eq!(power.capability.as_str(), supply);
        assert_eq!(execution.scope, hardware);
        assert_eq!(execution.capability.as_str(), host);
    }
    let mut sim = Simulation::new(prepared, RunGeneration::INITIAL).unwrap();
    for _ in 0..700 {
        sim.step().unwrap();
    }
    let observation = sim.observation();
    assert_eq!(observation.coordinates.len(), 2);
    assert!(
        observation
            .joint_velocities
            .values()
            .all(|speed| (10. ..=21.).contains(&speed.abs())),
        "{:?}",
        observation.joint_velocities
    );
    assert!(observation.powered.host_faults.is_empty());
}

#[test]
#[ignore = "requires the managed Linux builder and runtime"]
fn catalog_led_blinks_with_measured_power_through_its_solid_binding() {
    let repo = crate::test_data::path("");
    let prepared =
        capture_scene(&repo.join("examples/hardware-benches/esp32-led-bench/scenario.xml"))
            .unwrap();
    assert_eq!(prepared.graph.bodies.len(), 3);
    assert_eq!(prepared.graph.constraints.len(), 2);
    let board = vec![InstanceId::new("board").unwrap()];
    let mut indicator = board.clone();
    indicator.push(InstanceId::new("indicator").unwrap());
    let plan = &prepared.powered.plan;
    assert_eq!(plan.batteries.len(), 1);
    assert_eq!(plan.computing.len(), 1);
    assert_eq!(
        plan.power[&crate::resources::Consumer::Physical(indicator.clone())].scope,
        [
            InstanceId::new("board").unwrap(),
            InstanceId::new("breadboard").unwrap()
        ]
    );
    let mut esp32 = board.clone();
    esp32.push(InstanceId::new("esp32").unwrap());
    assert_eq!(plan.execution[&indicator].scope, esp32);
    let mut sim = Simulation::new(prepared, RunGeneration::INITIAL).unwrap();
    sim.observe();
    for _ in 0..102 {
        sim.step().unwrap();
    }
    let lit = sim.observation();
    let output = lit.powered.lights.values().next().unwrap();
    assert!(
        output.powered && output.current_on && output.energy_j > 0.,
        "Output on={}, powered={}, energy={}, Host faults {:?}",
        output.current_on,
        output.powered,
        output.energy_j,
        lit.powered.host_faults
    );
    for _ in 0..450 {
        sim.step().unwrap();
    }
    let dark = sim.observation();
    let output = dark.powered.lights.values().next().unwrap();
    assert!(output.powered && !output.current_on);
    assert_eq!(output.energy_j, 0.);
    assert!(dark.powered.host_faults.is_empty());
    let trace = dark.trace.unwrap();
    let light = dark.powered.lights.keys().next().unwrap().to_string();
    let recent = trace.recent.lock().unwrap();
    assert_eq!(recent.frames.len(), 553);
    let mut states = std::collections::BTreeSet::new();
    for (step, frame) in recent.frames.iter().enumerate() {
        assert_eq!(frame.step, Some(step as u64));
        if let Some(signal) = frame
            .signals
            .iter()
            .find(|signal| signal.entity == light && signal.label == "Light emitted (0 or 1)")
        {
            assert!(signal.value == 0. || signal.value == 1.);
            states.insert(signal.value == 1.);
        }
    }
    assert_eq!(states, [false, true].into());
}

#[test]
#[ignore = "requires the managed Linux builder and runtime"]
fn electric_and_vacuum_catalog_compositions_attach_at_the_arm_flange() {
    let repo = crate::test_data::path("");
    let mut body_counts = Vec::new();
    for (package, gripper, drivers, joints) in [
        ("ur5e-electric", "electric-gripper", 2, 8),
        ("ur5e-vacuum", "vacuum-gripper", 2, 6),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("scene.xml");
        for relative in [
            format!("systems/robots/{package}"),
            "components/robots/ur5e".into(),
            format!("components/end-effectors/{gripper}"),
        ] {
            crate::run::testing::copy(
                &repo.join("library").join(&relative),
                &dir.path().join(relative),
                &crate::bindings::sdk_directory().unwrap(),
            );
        }
        let uid = phoxal::model::identity::DefinitionUid::from_bytes([61; 16]).unwrap();
        std::fs::write(
            &path,
            format!(r#"<scene schema="1" uid="{uid}">
<include id="cell" ownership="external" path="systems/robots/{package}/system.xml" position="0 0 0.2" placement="fixed"><anchor endpoint="primary"/></include>
</scene>"#),
        ).unwrap();
        let prepared = capture_scene(&path).unwrap();
        assert_eq!(prepared.powered.hosts.len(), 1);
        let (host, artifact) = prepared.powered.hosts.first_key_value().unwrap();
        assert!(
            host.scope
                .iter()
                .map(InstanceId::as_str)
                .eq(["cell", "arm"])
        );
        assert_eq!(host.capability.as_str(), "controller");
        assert_eq!(artifact.slots.len(), drivers);
        body_counts.push(prepared.graph.bodies.len());
        let mut sim = Simulation::new(prepared, RunGeneration::INITIAL).unwrap();
        for _ in 0..100 {
            sim.step().unwrap();
        }
        assert!(sim.observation().powered.host_faults.is_empty());
        assert_eq!(sim.coordinates().len(), joints);
    }
    assert!(body_counts[0] > body_counts[1]);
}
