//! Power-transition qualification through ordinary captured Scenes and the real Host adapter.
use super::*;
use phoxal::model::identity::{DefinitionUid, InstanceId};
use std::sync::atomic::AtomicU64;

fn source(path: &Path, kind: &str, id: u8, body: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(
        path,
        format!(
            "<{kind} schema=\"1\" uid=\"{}\" name=\"Energy qualification\">{body}</{kind}>",
            DefinitionUid::from_bytes([id; 16]).unwrap()
        ),
    )
    .unwrap();
}

fn driver_free_capture(body: &str) -> Result<Arc<Prepared>, String> {
    driver_free_capture_at_step(body, 2_000_000)
}
fn driver_free_capture_at_step(body: &str, step_ns: u64) -> Result<Arc<Prepared>, String> {
    let folder = tempfile::tempdir().unwrap();
    source(&folder.path().join("component.xml"), "component", 242, body);
    let scene = folder.path().join("scene.xml");
    source(
        &scene,
        "scene",
        243,
        &format!(
            r#"<environment gravity="0 0 0" ground="false" step_ns="{step_ns}"/>
<include id="subject" ownership="owned" path="component.xml"/>"#
        ),
    );
    Prepared::capture(&scene, &AtomicBool::new(false))
}

#[test]
fn canonical_battery_intervals_report_actual_clipped_debit_and_reset() {
    let prepared = driver_free_capture(
        r#"
<solid id="body" geometry="box" size="0.1 0.1 0.1"/><primary body="body"/>
<contact_sensor id="touch" body="body" period_ns="2000000" freshness_ns="6000000" power_w="1"/>
<battery id="cell" body="body" capacity_j="1" initial_j="0.001" max_w="2" voltage="12"/>
<battery id="unused" body="body" capacity_j="3" initial_j="3" max_w="2" voltage="12"/>
<power battery="cell"/>"#,
    )
    .unwrap();
    let mut run = Simulation::new(prepared.clone(), RunGeneration::INITIAL).unwrap();
    assert!(run.observation().powered.battery_steps.is_empty());
    run.step().unwrap();
    let observation = run.observation();
    assert_eq!(observation.powered.battery_steps.len(), 2);
    for (origin, step) in &observation.powered.battery_steps {
        assert_eq!(step.started_at_ns, 0);
        assert_eq!(step.duration_ns, 2_000_000);
        if origin.capability.as_str() == "cell" {
            assert_eq!(step.stored_before_j, 0.001);
            assert_eq!(
                step.consumed_j, 0.001,
                "actual debit is clipped to stored energy, not the 0.002 J demand"
            );
            assert_eq!(observation.powered.batteries[origin], 0.);
        } else {
            assert_eq!(step.stored_before_j, 3.);
            assert_eq!(step.consumed_j, 0.);
            assert_eq!(observation.powered.batteries[origin], 3.);
        }
    }
    run.step().unwrap();
    for step in run.observation().powered.battery_steps.values() {
        assert_eq!(step.started_at_ns, 2_000_000);
        assert_eq!(step.consumed_j, 0.);
    }
    let reset = Simulation::new(prepared, RunGeneration::new(2).unwrap()).unwrap();
    assert!(reset.observation().powered.battery_steps.is_empty());
    assert_eq!(reset.observation().tick, 0);
}

#[test]
fn driver_free_scene_rejects_an_unqualified_board_profile() {
    let result = driver_free_capture(
        r#"
<solid id="body" geometry="box" size="0.1 0.1 0.1"/><primary body="body"/>
<computing id="cpu" body="body" profile="unqualified.physical.board"/>"#,
    );
    let error = result
        .err()
        .expect("an unused unqualified Board cannot be silently admitted");
    assert!(
        error.contains("Unsupported virtual Board Profile"),
        "{error}"
    );
}

#[test]
fn driver_free_scene_rejects_an_incompatible_encoder_period() {
    let result = driver_free_capture(
        r#"
<solid id="housing" geometry="box" size="0.1 0.1 0.1"/>
<solid id="shaft" geometry="box" size="0.05 0.05 0.05" position="0.2 0 0"/>
<joint id="axle" kind="rotational" a="housing" b="shaft" frame_a="0.2 0 0">
<encoder period_ns="3000000" freshness_ns="6000000" resolution="0.001" power_w="1"/></joint>
<primary body="housing"/>
<battery id="cell" body="housing" capacity_j="10" initial_j="1" max_w="10" voltage="12"/>
<power battery="cell"/>"#,
    );
    let error = result
        .err()
        .expect("sampling admission must not depend on a Driver being present");
    assert!(
        error.contains("Encoder axle period must be a positive multiple"),
        "{error}"
    );
}

#[test]
fn driver_free_scene_rejects_brake_features_on_a_fixed_joint() {
    let result = driver_free_capture(
        r#"
<solid id="housing" geometry="box" size="0.1 0.1 0.1"/>
<solid id="shaft" geometry="box" size="0.05 0.05 0.05" position="0.2 0 0"/>
<joint id="axle" kind="fixed" a="housing" b="shaft" frame_a="0.2 0 0">
<brake damping="0.1" max_torque="1"/></joint><primary body="housing"/>"#,
    );
    let error = result
        .err()
        .expect("a Fixed Joint cannot acquire a physical Brake degree of freedom");
    assert!(error.contains("Fixed Joints"), "{error}");
}

#[test]
fn driver_free_scene_rejects_powered_motion_features_on_a_fixed_joint() {
    let result = driver_free_capture(
        r#"
<solid id="housing" geometry="box" size="0.1 0.1 0.1"/>
<solid id="shaft" geometry="box" size="0.05 0.05 0.05" position="0.2 0 0"/>
<joint id="slide" kind="fixed" a="housing" b="shaft" frame_a="0.2 0 0">
<actuation max_torque="1" max_speed="1" max_w="4"/>
<encoder period_ns="2000000" freshness_ns="6000000" resolution="0.001" power_w="1"/></joint>
<primary body="housing"/>
<battery id="cell" body="housing" capacity_j="10" initial_j="1" max_w="10" voltage="12"/>
<power battery="cell"/>"#,
    );
    let error = result
        .err()
        .expect("a Fixed Joint cannot acquire powered motion features");
    assert!(error.contains("Fixed Joints"), "{error}");
}

#[test]
fn zero_watt_encoder_still_requires_an_actual_available_supply() {
    let component = r#"
<solid id="housing" geometry="box" size="0.1 0.1 0.1"/>
<solid id="shaft" geometry="box" size="0.05 0.05 0.05" position="0.2 0 0"/>
<joint id="axle" kind="rotational" a="housing" b="shaft" frame_a="0.2 0 0">
<encoder period_ns="2000000" freshness_ns="6000000" resolution="0.001" power_w="0"/></joint>
<primary body="housing"/>
<battery id="cell" body="housing" capacity_j="10" initial_j="1" max_w="10" voltage="12"/>
<power battery="cell"/>"#;
    let prepared = driver_free_capture(component).unwrap();
    let mut run = Simulation::new(prepared, RunGeneration::INITIAL).unwrap();
    let shaft = run
        .bodies
        .iter()
        .find(|(a, _)| a.object.as_str() == "shaft")
        .unwrap()
        .1
        .body;
    run.world.bodies[shaft].set_angvel(Vector::Z * 2., true);
    for _ in 0..20 {
        run.step().unwrap();
    }
    let observation = run.observation();
    let reading = observation.powered.encoders.values().next().unwrap();
    assert_eq!(reading.validity, phoxal::physical::Validity::Fresh);
    assert!(reading.value.unwrap().position > 0.);
    assert_eq!(reading.sampled_at_ns, 38_000_000);
    assert_eq!(*observation.powered.batteries.values().next().unwrap(), 1.);

    let prepared = driver_free_capture(
        &component.replace("<power battery=\"cell\"/>", "<power inherit=\"true\"/>"),
    )
    .unwrap();
    let mut unassigned = Simulation::new(prepared, RunGeneration::INITIAL).unwrap();
    unassigned.step().unwrap();
    let observation = unassigned.observation();
    let reading = observation.powered.encoders.values().next().unwrap();
    assert_eq!(reading.validity, phoxal::physical::Validity::Unpowered);
    assert!(
        reading.value.is_none(),
        "zero nominal watts cannot manufacture a power allocation"
    );
}

#[test]
fn rotational_passive_brake_dissipates_motion_without_driver_host_or_power() {
    let component = r#"
<solid id="housing" geometry="box" size="0.1 0.1 0.1"/>
<solid id="shaft" geometry="box" size="0.05 0.05 0.05" position="0.2 0 0"/>
<joint id="axle" kind="rotational" a="housing" b="shaft" frame_a="0.2 0 0">
<brake damping="0.001" max_torque="0.01"/></joint><primary body="housing"/>"#;
    let prepared = driver_free_capture(component).unwrap();
    assert!(prepared.powered.hosts.is_empty());
    assert!(prepared.powered.plan.power.is_empty());
    let mut damped = Simulation::new(prepared, RunGeneration::INITIAL).unwrap();
    let mut passive = Simulation::new(
        driver_free_capture(
            &component.replace("<brake damping=\"0.001\" max_torque=\"0.01\"/>", ""),
        )
        .unwrap(),
        RunGeneration::INITIAL,
    )
    .unwrap();
    for run in [&mut damped, &mut passive] {
        let shaft = run
            .bodies
            .iter()
            .find(|(a, _)| a.object.as_str() == "shaft")
            .unwrap()
            .1
            .body;
        run.world.bodies[shaft].set_angvel(Vector::Z * 2., true);
    }
    let mut previous: f64 = damped
        .world
        .bodies
        .iter()
        .map(|(_, b)| b.kinetic_energy())
        .sum();
    let initial = previous;
    let mut dissipated = 0.;
    for _ in 0..100 {
        damped.step().unwrap();
        passive.step().unwrap();
        let observation = damped.observation();
        let step = observation.brakes.values().next().unwrap();
        assert!(step.applied_effort <= 0. && step.applied_effort.abs() <= 0.01);
        assert!(step.dissipated_j >= 0.);
        assert_eq!(step.duration_ns, 2_000_000);
        assert_eq!(step.started_at_ns + step.duration_ns, observation.time_ns);
        dissipated += step.dissipated_j;
        let energy: f64 = damped
            .world
            .bodies
            .iter()
            .map(|(_, b)| b.kinetic_energy())
            .sum();
        assert!(
            energy <= previous + 1e-12,
            "a passive Brake cannot create kinetic energy"
        );
        previous = energy;
    }
    let coast: f64 = passive
        .world
        .bodies
        .iter()
        .map(|(_, b)| b.kinetic_energy())
        .sum();
    assert!(
        previous < initial * 0.05 && previous < coast * 0.05,
        "Brake energy {previous} J; initial {initial} J; unbraked {coast} J"
    );
    assert!(dissipated > 0. && previous + dissipated <= initial + 1e-9);
}

#[test]
fn passive_brake_bounds_effort_and_does_not_hold_a_stationary_joint() {
    let component = r#"
<solid id="housing" geometry="box" size="0.1 0.1 0.1"/>
<solid id="shaft" geometry="box" size="0.05 0.05 0.05" position="0.2 0 0"/>
<joint id="axle" kind="rotational" a="housing" b="shaft" frame_a="0.2 0 0">
<brake damping="100000" max_torque="0.00001"/></joint><primary body="housing"/>"#;
    let prepared = driver_free_capture(component).unwrap();
    for direction in [1., -1.] {
        let mut run = Simulation::new(prepared.clone(), RunGeneration::INITIAL).unwrap();
        let shaft = run
            .bodies
            .iter()
            .find(|(a, _)| a.object.as_str() == "shaft")
            .unwrap()
            .1
            .body;
        run.world.bodies[shaft].set_angvel(Vector::Z * 2. * direction, true);
        run.step().unwrap();
        let step = *run.observation().brakes.values().next().unwrap();
        assert!((step.applied_effort + direction * 0.00001).abs() < 1e-14);
        assert!(step.dissipated_j > 0.);
        assert!(run.world.bodies[shaft].angvel().z * direction > 0.);
    }
    let mut resting = Simulation::new(prepared, RunGeneration::INITIAL).unwrap();
    let shaft = resting
        .bodies
        .iter()
        .find(|(a, _)| a.object.as_str() == "shaft")
        .unwrap()
        .1
        .body;
    // An external physical load starts motion. Passive viscosity supplies no holding torque.
    resting.world.bodies[shaft].add_torque(Vector::Z * 0.0001, true);
    resting.step().unwrap();
    let step = *resting.observation().brakes.values().next().unwrap();
    assert_eq!(step.applied_effort, 0.);
    assert_eq!(step.dissipated_j, 0.);
    assert!(resting.world.bodies[shaft].angvel().z > 0.);
    resting.step().unwrap();
    assert!(
        resting
            .observation()
            .brakes
            .values()
            .next()
            .unwrap()
            .applied_effort
            < 0.
    );
}

#[test]
fn stiff_passive_brake_cannot_reverse_motion_across_qualified_step_extremes() {
    let component = r#"
<solid id="housing" geometry="box" size="0.1 0.1 0.1"/>
<solid id="shaft" geometry="box" size="0.05 0.05 0.05" position="0.2 0 0"/>
<joint id="axle" kind="rotational" a="housing" b="shaft" frame_a="0.2 0 0">
<brake damping="1000000" max_torque="1000000"/></joint><primary body="housing"/>"#;
    for step_ns in [100_000, 2_000_000, 100_000_000] {
        for direction in [1., -1.] {
            let mut run = Simulation::new(
                driver_free_capture_at_step(component, step_ns).unwrap(),
                RunGeneration::INITIAL,
            )
            .unwrap();
            let shaft = run
                .bodies
                .iter()
                .find(|(a, _)| a.object.as_str() == "shaft")
                .unwrap()
                .1
                .body;
            let housing = run
                .bodies
                .iter()
                .find(|(a, _)| a.object.as_str() == "housing")
                .unwrap()
                .1
                .body;
            run.world.bodies[shaft].set_angvel(Vector::Z * 0.0001 * direction, true);
            let before: f64 = run
                .world
                .bodies
                .iter()
                .map(|(_, b)| b.kinetic_energy())
                .sum();
            run.step().unwrap();
            let after: f64 = run
                .world
                .bodies
                .iter()
                .map(|(_, b)| b.kinetic_energy())
                .sum();
            assert!(after <= before + 1e-20);
            let relative =
                run.world.bodies[shaft].angvel().z - run.world.bodies[housing].angvel().z;
            assert!(
                relative * direction >= -1e-12,
                "Brake reversed velocity at step {step_ns}: {relative}"
            );
            let observed = run.observation();
            let brake = observed.brakes.values().next().unwrap();
            assert!(brake.applied_effort * direction <= 0.);
            assert!(brake.dissipated_j >= 0. && brake.dissipated_j <= before);
        }
    }
}

#[test]
fn controlled_passive_brake_motion_and_dissipation_agree_across_step_sizes() {
    let component = r#"
<solid id="housing" geometry="box" size="0.1 0.1 0.1"/>
<solid id="shaft" geometry="box" size="0.05 0.05 0.05" position="0.2 0 0"/>
<joint id="axle" kind="rotational" a="housing" b="shaft" frame_a="0.2 0 0">
<brake damping="0.001" max_torque="0.01"/></joint><primary body="housing"/>"#;
    let mut results = Vec::new();
    for step_ns in [1_000_000, 2_000_000] {
        let mut run = Simulation::new(
            driver_free_capture_at_step(component, step_ns).unwrap(),
            RunGeneration::INITIAL,
        )
        .unwrap();
        let shaft = run
            .bodies
            .iter()
            .find(|(a, _)| a.object.as_str() == "shaft")
            .unwrap()
            .1
            .body;
        run.world.bodies[shaft].set_angvel(Vector::Z * 2., true);
        let mut dissipated = 0.;
        for _ in 0..200_000_000 / step_ns {
            run.step().unwrap();
            dissipated += run
                .observation()
                .brakes
                .values()
                .next()
                .unwrap()
                .dissipated_j;
        }
        results.push((run.observation(), dissipated));
    }
    let [(finer, finer_j), (ordinary, ordinary_j)] = results.as_slice() else {
        unreachable!()
    };
    assert_eq!(finer.time_ns, ordinary.time_ns);
    assert!((finer_j - ordinary_j).abs() <= ordinary_j * 0.02);
    for (address, coordinate) in &ordinary.coordinates {
        assert!((finer.coordinates[address] - coordinate).abs() <= coordinate.abs() * 0.02);
    }
}

#[test]
fn depletion_invalidates_the_completed_boundary_measurement() {
    let folder = tempfile::tempdir().unwrap();
    source(
        &folder.path().join("component.xml"),
        "component",
        230,
        r#"
<solid id="housing" geometry="box" size="0.1 0.1 0.1"/>
<solid id="shaft" geometry="box" size="0.05 0.05 0.05" position="0.2 0 0"/>
<joint id="axle" kind="rotational" a="housing" b="shaft" frame_a="0.2 0 0" axis="0 0 1">
<encoder period_ns="10000000" freshness_ns="20000000" resolution="0.001" power_w="1"/></joint>
<primary body="housing"/><battery id="cell" body="housing" capacity_j="10" initial_j="0.004" max_w="10" voltage="12"/>
<power battery="cell"/>"#,
    );
    let scene = folder.path().join("scene.xml");
    source(
        &scene,
        "scene",
        231,
        r#"<environment gravity="0 0 0" ground="false"/>
<include id="subject" ownership="owned" path="component.xml"/>"#,
    );
    let prepared = Prepared::capture(&scene, &AtomicBool::new(false)).unwrap();
    let mut run = Simulation::new(prepared, RunGeneration::INITIAL).unwrap();
    run.step().unwrap();
    assert_eq!(
        run.observation()
            .powered
            .encoders
            .values()
            .next()
            .unwrap()
            .validity,
        phoxal::physical::Validity::Fresh
    );
    run.step().unwrap();
    let observation = run.observation();
    assert_eq!(observation.tick, 2);
    assert_eq!(*observation.powered.batteries.values().next().unwrap(), 0.);
    let measurement = observation.powered.encoders.values().next().unwrap();
    assert_eq!(
        measurement.validity,
        phoxal::physical::Validity::Unpowered,
        "depletion must invalidate measurement before the completed Step is observed"
    );
    assert!(measurement.value.is_none());
    assert_eq!(
        measurement.sampled_at_ns, 0,
        "power loss is not a new physical measurement"
    );
    assert!(measurement.valid_until_ns <= observation.time_ns);
    run.step().unwrap();
    assert_eq!(run.observation().tick, 3, "passive physics must continue");
}

#[test]
fn powered_computing_idle_draw_is_counted_once_without_a_driver() {
    let folder = tempfile::tempdir().unwrap();
    source(
        &folder.path().join("component.xml"),
        "component",
        232,
        r#"
<solid id="body" geometry="box" size="0.1 0.1 0.1"/><primary body="body"/>
<battery id="cell" body="body" capacity_j="10" initial_j="1" max_w="10" voltage="12"/>
<computing id="cpu" body="body" profile="phoxal.virtual.v1"/>"#,
    );
    let scene = folder.path().join("scene.xml");
    source(
        &scene,
        "scene",
        233,
        r#"<environment gravity="0 0 0" ground="false"/>
<include id="subject" ownership="owned" path="component.xml"/>"#,
    );
    let prepared = Prepared::capture(&scene, &AtomicBool::new(false)).unwrap();
    assert!(
        prepared.powered.hosts.is_empty(),
        "a Board without Drivers needs no VM"
    );
    let mut run = Simulation::new(prepared, RunGeneration::INITIAL).unwrap();
    for _ in 0..500 {
        run.step().unwrap();
    }
    let observed = run.observation();
    assert_eq!(observed.time_ns, 1_000_000_000);
    assert_eq!(observed.powered.batteries.len(), 1);
    assert!(
        (observed.powered.batteries.values().next().unwrap() - 0.75).abs() < 1e-10,
        "one canonical powered Board draws its 0.25 W baseline over one logical second"
    );
}

struct PoweredFixture {
    directory: tempfile::TempDir,
}
impl PoweredFixture {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        source(
            &root.join("motor/component.xml"),
            "component",
            234,
            r#"
<solid id="housing" geometry="box" size="0.1 0.1 0.1"/>
<solid id="shaft" geometry="box" size="0.05 0.05 0.05" position="0.2 0 0"/>
<joint id="axle" kind="rotational" a="housing" b="shaft" frame_a="0.2 0 0" axis="0 0 1">
<actuation max_torque="1" max_speed="1000" idle_w="1" max_w="4"/>
<encoder period_ns="2000000" freshness_ns="10000000" resolution="0.001" power_w="1"/></joint>
<primary body="housing"/>
<driver manifest="driver/Cargo.toml" tick_ns="10000000" memory_bytes="65536" fuel_per_callback="2000000"/>"#,
        );
        source(
            &root.join("board.xml"),
            "component",
            235,
            r#"
<solid id="body" geometry="box" size="0.1 0.1 0.1"/><primary body="body"/>
<computing id="cpu" body="body" profile="phoxal.virtual.v1"/>"#,
        );
        source(
            &root.join("a.xml"),
            "component",
            236,
            r#"
<solid id="body" geometry="box" size="0.1 0.1 0.1"/><primary body="body"/>
<battery id="cell" body="body" capacity_j="1000" initial_j="0.014" max_w="20" voltage="12"/>"#,
        );
        source(
            &root.join("system.xml"),
            "system",
            238,
            r#"
<include id="left" ownership="owned" path="motor/component.xml"/>
<include id="right" ownership="owned" path="right/component.xml" position="1 0 0"/>
<include id="board" ownership="owned" path="board.xml" position="2 0 0"/>
<include id="a" ownership="owned" path="a.xml" position="3 0 0"/>

<attachment id="lr" a="left.solid:housing" b="right.solid:housing" frame_a="1 0 0"/>
<attachment id="lc" a="left.solid:housing" b="board.solid:body" frame_a="2 0 0"/>
<attachment id="la" a="left.solid:housing" b="a.solid:body" frame_a="3 0 0"/>

<host component="board" computing="cpu"/>"#,
        );
        source(
            &root.join("scene.xml"),
            "scene",
            239,
            r#"<environment gravity="0 0 0" ground="false"/>
<include id="robot" ownership="owned" path="system.xml"/>"#,
        );
        let driver = root.join("motor/driver");
        std::fs::create_dir_all(driver.join("src")).unwrap();

        let sdk = crate::bindings::sdk_directory().unwrap();
        std::fs::write(driver.join("Cargo.toml"),format!("[package]\nname=\"energy-proof\"\nversion=\"0.0.0\"\nedition=\"2024\"\n[dependencies]\nphoxal={{path={sdk:?},default-features=false}}")).unwrap();
        std::fs::write(driver.join("src/lib.rs"),r#"#![no_std]
use phoxal::{api::{Error,Torque}, driver::{Context,Driver,Level}};
#[derive(Default)]pub struct Motor;
#[phoxal::api]impl Motor{}
#[phoxal::driver]
impl Driver for Motor{
fn initialize(&mut self,ctx:&mut Context<'_>)->Result<(),Error>{self.tick(ctx)}
fn tick(&mut self,ctx:&mut Context<'_>)->Result<(),Error>{ctx.log(Level::Info,"active")?;physical::Bindings::default().joint_axle_actuation.request(ctx,Torque(0.5))}}
"#).unwrap();
        Self { directory }
    }
    fn reuse_motor_definition(&self) {
        self.replace(
            "system.xml",
            "path=\"right/component.xml\"",
            "path=\"motor/component.xml\"",
        );
    }

    fn isolate_computing_load(&self) {
        self.replace("motor/component.xml", "idle_w=\"1\"", "idle_w=\"0\"");
        self.replace("motor/component.xml", "power_w=\"1\"", "power_w=\"0\"");
        self.replace("motor/driver/src/lib.rs", "Torque(0.5)", "Torque(0.)");
    }

    fn try_capture(&self) -> Result<Arc<Prepared>, String> {
        let root = self.directory.path();
        let motor = root.join("motor");
        let right = root.join("right");
        std::fs::create_dir_all(right.join("driver/src")).unwrap();
        let source = std::fs::read_to_string(motor.join("component.xml")).unwrap();
        let old_uid = DefinitionUid::from_bytes([234; 16]).unwrap();
        let new_uid = DefinitionUid::from_bytes([240; 16]).unwrap();
        let source = source.replace(old_uid.as_str(), new_uid.as_str()).replace(
            "</component>",
            r#"
<solid id="pack" geometry="box" size="0.1 0.1 0.1" position="3 0 0"/>
<joint id="battery_mount" kind="fixed" a="housing" b="pack" frame_a="3 0 0"/>
</component>"#,
        );
        std::fs::write(right.join("component.xml"), source).unwrap();
        let manifest = std::fs::read_to_string(motor.join("driver/Cargo.toml")).unwrap();
        std::fs::write(
            right.join("driver/Cargo.toml"),
            manifest.replace("energy-proof", "energy-proof-right"),
        )
        .unwrap();
        std::fs::copy(
            motor.join("driver/src/lib.rs"),
            right.join("driver/src/lib.rs"),
        )
        .unwrap();
        Prepared::capture(&root.join("scene.xml"), &AtomicBool::new(false))
    }

    fn capture(&self) -> Arc<Prepared> {
        self.try_capture().unwrap()
    }
    fn replace(&self, path: &str, from: &str, to: &str) {
        let path = self.directory.path().join(path);
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains(from));
        std::fs::write(path, text.replace(from, to)).unwrap();
    }
    fn linear_configuration(&self) {
        self.set_linear_joint();
        self.replace("a.xml", "initial_j=\"0.014\"", "initial_j=\"1000\"");
    }

    fn set_linear_joint(&self) {
        self.replace(
            "motor/component.xml",
            "kind=\"rotational\"",
            "kind=\"linear\"",
        );
        self.replace("motor/component.xml", "max_torque=\"1\"", "max_force=\"1\"");
        self.replace(
            "motor/component.xml",
            "max_speed=\"1000\"",
            "max_speed=\"1\"",
        );
    }
}

#[test]
#[ignore = "requires a provisioned managed build and runtime environment"]
fn captured_motor_servos_track_typed_targets_then_expire_and_reset() {
    use phoxal::driver::MotorMode;
    use phoxal::model::identity::ObjectId;

    let fixture = PoweredFixture::new();
    fixture.linear_configuration();
    fixture.replace(
        "system.xml",
        "<attachment id=\"lr\"",
        "<primary child=\"left\"/><attachment id=\"lr\"",
    );
    fixture.replace(
        "scene.xml",
        r#"path="system.xml"/>"#,
        r#"path="system.xml" placement="fixed"><anchor endpoint="primary"/></include>"#,
    );
    fixture.replace(
        "motor/component.xml",
        "axis=\"0 0 1\">",
        "axis=\"0 0 1\" min=\"-0.2\" max=\"0.2\">",
    );
    fixture.replace(
        "motor/component.xml",
        "idle_w=\"1\" max_w=\"4\"/>",
        r#"idle_w="1" max_w="4"><servo velocity_gain="4" position_gain="4" integral_gain="0.1" integral_effort_limit="0.02"/></actuation>"#,
    );
    fixture.replace(
        "motor/driver/src/lib.rs",
        "physical::Bindings::default().joint_axle_actuation.request(ctx,Torque(0.5))",
        r#"let motor=physical::Bindings::default().joint_axle_actuation;
match ctx.now_ns() {
    0..500_000_000 => motor.request_velocity(ctx, phoxal::api::Velocity(0.3)),
    500_000_000..2_800_000_000 => motor.request_position(ctx, phoxal::api::Displacement(0.05)),
    _ => Ok(()),
}"#,
    );
    fixture.replace("motor/driver/src/lib.rs", "Error,Torque", "Error");
    let prepared = fixture.capture();
    let address = Address {
        scope: ["robot", "left"]
            .map(|id| InstanceId::new(id).unwrap())
            .into(),
        object: ObjectId::new("axle").unwrap(),
    };
    let mut run = Simulation::new(prepared.clone(), RunGeneration::INITIAL).unwrap();
    for _ in 0..200 {
        run.step().unwrap();
    }
    let velocity = run.observation();
    assert_eq!(
        velocity.actuation[&address].target,
        Some((MotorMode::Velocity, 0.3))
    );
    assert!((velocity.joint_velocities[&address] - 0.3).abs() < 0.015);
    for _ in 200..1390 {
        run.step().unwrap();
    }
    let position = run.observation();
    assert!(
        position.powered.host_faults.is_empty(),
        "{:?}",
        position.powered.host_faults
    );
    assert_eq!(
        position.actuation[&address].target,
        Some((MotorMode::Position, 0.05))
    );
    assert!(
        (position.coordinates[&address] - 0.05).abs() < 0.012,
        "position {}, velocity {}, actuation {:?}",
        position.coordinates[&address],
        position.joint_velocities[&address],
        position.actuation[&address],
    );
    for _ in 1390..1500 {
        run.step().unwrap();
    }
    let expired = run.observation();
    assert_eq!(expired.actuation[&address].target, None);
    assert_eq!(expired.actuation[&address].applied_effort, 0.);
    assert_eq!(expired.actuation[&address].integral_effort, 0.);

    let mut reset = Simulation::new(prepared, RunGeneration::INITIAL).unwrap();
    for _ in 0..200 {
        reset.step().unwrap();
    }
    assert_eq!(
        reset.observation().joint_velocities[&address],
        velocity.joint_velocities[&address]
    );
}

#[test]
#[ignore = "requires a provisioned managed build and runtime environment"]
fn portable_driver_reads_typed_perception_from_its_captured_mount() {
    let fixture = PoweredFixture::new();
    fixture.replace("a.xml", "initial_j=\"0.014\"", "initial_j=\"1000\"");
    fixture.replace(
        "motor/component.xml",
        "<primary body=\"housing\"/>",
        r#"<primary body="housing"/>
<range_sensor id="near" body="housing" rotation="0 0.7071067811865476 0 0.7071067811865476" max_m="0.3" period_ns="2000000" freshness_ns="6000000" power_w="0.05"/>
<camera id="view" body="housing" format="depth" width="1" height="1" intrinsics="1 1 0.5 0.5" rotation="0 0.7071067811865476 0 0.7071067811865476" max_m="0.3" period_ns="2000000" freshness_ns="6000000" power_w="0.05"/>
"#,
    );
    fixture.replace("motor/driver/src/lib.rs", "Error,Torque", "Error");
    fixture.replace(
        "motor/driver/src/lib.rs",
        "ctx.log(Level::Info,\"active\")?;physical::Bindings::default().joint_axle_actuation.request(ctx,Torque(0.5))",
        r#"if ctx.now_ns() == 0 { return Ok(()); }
let bindings = physical::Bindings::default();
let range = bindings.distance_near.read(ctx).value.ok_or(Error::Unavailable)?;
let camera = bindings.depth_view.read(ctx).value.ok_or(Error::Unavailable)?;
if !(0.17..0.18).contains(&range.returned.ok_or(Error::Unavailable)?.0) {
    return Err(Error::OutOfRange);
}
let phoxal::physical::CameraPixels::Depth(values) = camera.pixels else {
    return Err(Error::InvalidFrame);
};
if values.as_ref() != [175] { return Err(Error::InvalidFrame); }
ctx.log(Level::Info,"known target measured")"#,
    );
    let mut run = Simulation::new(fixture.capture(), RunGeneration::INITIAL).unwrap();
    for _ in 0..20 {
        run.step().unwrap();
    }
    let observation = run.observation();
    assert!(
        observation.powered.host_faults.is_empty(),
        "{:?}",
        observation.powered.host_faults
    );
    assert_eq!(observation.powered.perception.len(), 4);
    assert!(
        observation
            .powered
            .logs
            .iter()
            .any(|log| log.message == "known target measured")
    );
}

#[test]
#[ignore = "requires a provisioned managed build and runtime environment"]
fn linear_driver_applies_force_and_samples_displacement_on_the_existing_host() {
    let fixture = PoweredFixture::new();
    fixture.linear_configuration();
    fixture.replace("motor/driver/src/lib.rs", "Torque", "Force");
    fixture.replace(
        "motor/driver/src/lib.rs",
        "#![no_std]",
        "#![no_std]\nextern crate alloc;",
    );
    fixture.replace(
        "motor/driver/src/lib.rs",
        "pub struct Motor;",
        "pub struct Motor{ticks:u32,position:f64}",
    );
    fixture.replace(
        "motor/driver/src/lib.rs",
        "ctx.log(Level::Info,\"active\")?",
        "let reading=physical::Bindings::default().joint_axle_encoder.read(ctx);if reading.validity!=phoxal::physical::Validity::Fresh{return Err(Error::Unavailable);}let value:phoxal::api::Displacement=reading.value.unwrap();self.position=value.0;if ctx.now_ns()>=50_000_000 && self.position<=0.{return Err(Error::InvalidFrame);}self.ticks+=1;ctx.log(Level::Info,alloc::format!(\"tick {}\",self.ticks))?",
    );
    fixture.replace("motor/driver/src/lib.rs", "#[phoxal::api]impl Motor{}",
        "#[phoxal::api]impl Motor{#[query(range=(-1.0,1.0))]pub fn position(&self)->Result<phoxal::api::Displacement,Error>{Ok(phoxal::api::Displacement(self.position))}}");
    let prepared = fixture.capture();
    assert_eq!(prepared.powered.hosts.len(), 1);
    assert_eq!(
        prepared.powered.hosts.values().next().unwrap().slots.len(),
        2
    );
    assert_eq!(
        prepared.powered.hosts.values().next().unwrap().slots[0]
            .metadata
            .queries[0]
            .unit,
        "m"
    );
    let mut run = Simulation::new(prepared, RunGeneration::INITIAL).unwrap();
    let mut work = 0.;
    for _ in 0..100 {
        run.step().unwrap();
        let observed = run.observation();
        work += observed.actuation.values().map(|s| s.work_j).sum::<f64>();
        let kinetic: f64 = run
            .world
            .bodies
            .iter()
            .map(|(_, b)| b.kinetic_energy())
            .sum();
        assert!(
            kinetic <= work + 1e-9,
            "Linear work {work} J cannot fund {kinetic} J of motion"
        );
        assert!(
            observed
                .actuation
                .values()
                .all(|s| s.requested_effort == 0.5 && s.applied_effort.abs() <= 0.5)
        );
    }
    let observed = run.observation();
    assert!(observed.powered.host_faults.is_empty());
    assert_eq!(observed.coordinates.len(), 2);
    for (address, displacement) in &observed.coordinates {
        assert!(
            *displacement > 0.01 && *displacement <= 0.2,
            "Linear displacement: {displacement} m"
        );
        let reading = &observed.powered.encoders[address];
        assert_eq!(reading.validity, phoxal::physical::Validity::Fresh);
        assert!(reading.value.unwrap().position > 0.01);
        assert_eq!(reading.sampled_at_ns, 198_000_000);
        let logs = observed
            .powered
            .logs
            .iter()
            .filter(|l| l.scope == address.scope)
            .collect::<Vec<_>>();
        assert_eq!(logs.first().unwrap().message, "tick 1");
        assert_eq!(
            logs.last().unwrap().message,
            "tick 20",
            "reused Drivers retain independent state"
        );
    }
}

#[test]
#[ignore = "requires a provisioned managed build and runtime environment"]
fn changing_a_joint_to_linear_invalidates_a_torque_driver_without_replacing_its_capture() {
    let fixture = PoweredFixture::new();
    fixture.replace("a.xml", "initial_j=\"0.014\"", "initial_j=\"1000\"");
    let mut old = Simulation::new(fixture.capture(), RunGeneration::INITIAL).unwrap();
    old.step().unwrap();
    assert!(old.observation().powered.host_faults.is_empty());
    fixture.set_linear_joint();
    let error = fixture
        .try_capture()
        .err()
        .expect("a Torque request cannot compile against a Linear force binding");
    assert!(
        error.contains("Force") && error.contains("Torque"),
        "{error}"
    );
    old.step().unwrap();
    let observation = old.observation();
    assert!(
        observation.powered.host_faults.is_empty(),
        "the captured Rotational program remains its own valid code: {:?}",
        observation.powered.host_faults
    );
}

#[test]
#[ignore = "requires a provisioned managed build and runtime environment"]
fn a_forged_rotational_handle_cannot_command_a_linear_resource() {
    let fixture = PoweredFixture::new();
    fixture.linear_configuration();
    fixture.replace(
        "motor/driver/src/lib.rs",
        "physical::Bindings::default().joint_axle_actuation.request(ctx,Torque(0.5))",
        "phoxal::physical::RotationalActuation::binding(\"axle\").request(ctx,Torque(0.5))",
    );
    let mut run = Simulation::new(fixture.capture(), RunGeneration::INITIAL).unwrap();
    let shaft = run
        .bodies
        .iter()
        .find(|(a, _)| a.object.as_str() == "shaft")
        .unwrap()
        .1
        .body;
    run.world.bodies[shaft].set_linvel(Vector::Z * 0.1, true);
    run.step().unwrap();
    assert_eq!(run.observation().powered.host_faults.len(), 1);
    assert!(run.observation().powered.efforts.values().all(|v| *v == 0.));
    let before = run.observation().coordinates;
    run.step().unwrap();
    assert_ne!(
        run.observation().coordinates,
        before,
        "passive motion survives the application's authority fault"
    );
}

#[test]
fn independent_linear_encoder_and_brake_use_metric_motion_without_a_host() {
    let component = r#"
<solid id="housing" geometry="box" size="0.1 0.1 0.1"/>
<solid id="shaft" geometry="box" size="0.05 0.05 0.05" position="0 0 0.2"/>
<joint id="slide" kind="linear" a="housing" b="shaft" frame_a="0 0 0.2">
<encoder period_ns="2000000" freshness_ns="6000000" resolution="0.000001" power_w="0"/>
<brake damping="1" max_force="1"/></joint><primary body="housing"/>
<battery id="cell" body="housing" capacity_j="10" initial_j="1" max_w="10" voltage="12"/>
<power battery="cell"/>"#;
    let prepared = driver_free_capture(component).unwrap();
    assert!(prepared.powered.hosts.is_empty());
    assert!(prepared.powered.plan.drivers.is_empty());
    let mut run = Simulation::new(prepared, RunGeneration::INITIAL).unwrap();
    let shaft = run
        .bodies
        .iter()
        .find(|(a, _)| a.object.as_str() == "shaft")
        .unwrap()
        .1
        .body;
    let housing = run
        .bodies
        .iter()
        .find(|(a, _)| a.object.as_str() == "housing")
        .unwrap()
        .1
        .body;
    run.world.bodies[shaft].set_linvel(Vector::Z * 0.1, true);
    let initial: f64 = run
        .world
        .bodies
        .iter()
        .map(|(_, b)| b.kinetic_energy())
        .sum();
    let mut dissipated = 0.;
    for _ in 0..100 {
        run.step().unwrap();
        let observed = run.observation();
        let brake = observed.brakes.values().next().unwrap();
        assert!(brake.applied_effort <= 0. && brake.applied_effort.abs() <= 1.);
        dissipated += brake.dissipated_j;
        let kinetic: f64 = run
            .world
            .bodies
            .iter()
            .map(|(_, b)| b.kinetic_energy())
            .sum();
        assert!(kinetic + dissipated <= initial + 1e-12);
    }
    let observed = run.observation();
    assert!(*observed.coordinates.values().next().unwrap() > 0.001);
    let reading = observed.powered.encoders.values().next().unwrap();
    assert_eq!(reading.validity, phoxal::physical::Validity::Fresh);
    assert!(reading.value.unwrap().position > 0.001);
    assert_eq!(*observed.powered.batteries.values().next().unwrap(), 1.);
    let relative = run.world.bodies[shaft].linvel().z - run.world.bodies[housing].linvel().z;
    assert!(
        (0. ..0.03).contains(&relative),
        "relative speed {relative} m/s"
    );
    assert!(
        observed.actuation.is_empty(),
        "Encoder and Brake do not create an actuator"
    );

    let brake_only=component.replace("<encoder period_ns=\"2000000\" freshness_ns=\"6000000\" resolution=\"0.000001\" power_w=\"0\"/>","")
        .replace("<power battery=\"cell\"/>","<power inherit=\"true\"/>");
    let mut brake_only = Simulation::new(
        driver_free_capture(&brake_only).unwrap(),
        RunGeneration::INITIAL,
    )
    .unwrap();
    let shaft = brake_only
        .bodies
        .iter()
        .find(|(a, _)| a.object.as_str() == "shaft")
        .unwrap()
        .1
        .body;
    brake_only.world.bodies[shaft].set_linvel(Vector::Z * 0.1, true);
    brake_only.step().unwrap();
    assert!(brake_only.observation().powered.encoders.is_empty());
    assert!(
        brake_only
            .observation()
            .brakes
            .values()
            .all(|b| b.dissipated_j > 0.)
    );
}

#[test]
#[ignore = "requires a provisioned managed build and runtime environment"]
fn a_shared_nearly_empty_battery_cannot_fund_a_full_step_of_stall_torque() {
    for linear in [false, true] {
        let fixture = PoweredFixture::new();
        if linear {
            fixture.linear_configuration();
            fixture.replace("motor/driver/src/lib.rs", "Torque", "Force");
            fixture.replace("a.xml", "initial_j=\"1000\"", "initial_j=\"0.014\"");
        }
        fixture.reuse_motor_definition();
        let battery = fixture.directory.path().join("a.xml");
        std::fs::write(
            &battery,
            std::fs::read_to_string(&battery)
                .unwrap()
                .replace("initial_j=\"0.014\"", "initial_j=\"0.008901\""),
        )
        .unwrap();
        let mut run = Simulation::new(fixture.capture(), RunGeneration::INITIAL).unwrap();
        run.step().unwrap();
        let kinetic_j: f64 = run
            .world
            .bodies
            .iter()
            .map(|(_, b)| b.kinetic_energy())
            .sum();
        // Motor and Encoder idle demand plus the shared Host and two callbacks reserve .0089 J.
        // Both Motors start at rest, so their combined supplied mechanical work is at most 1 µJ.
        assert!(kinetic_j > 0., "funded motion must still be possible");
        assert!(
            kinetic_j <= 0.000001 * (1. + 1e-6),
            "mechanical energy {kinetic_j} J exceeded the shared available activity energy"
        );
        let remaining = run
            .observation()
            .powered
            .batteries
            .into_iter()
            .find(|(o, _)| o.scope.last().unwrap().as_str() == "a")
            .unwrap()
            .1;
        assert!(remaining <= 1e-14);
        let observation = run.observation();
        assert!(observation.powered.efforts.values().all(|v| *v == 0.));
        let step_work: f64 = observation.actuation.values().map(|s| s.work_j).sum();
        assert!(step_work > 0. && step_work <= 0.000001 * (1. + 1e-6));
        assert!(
            observation.actuation.values().all(|s| {
                s.started_at_ns == 0
                    && s.duration_ns == 2_000_000
                    && s.requested_effort == 0.5
                    && s.applied_effort >= 0.
                    && s.applied_effort < s.requested_effort
            }),
            "completed-step evidence must survive retirement without becoming active authority"
        );
        assert!(
            observation
                .actuation
                .values()
                .all(|s| s.applied_effort > 0.),
            "both active motors receive part of the limited budget"
        );
        run.step().unwrap();
        assert!(
            run.observation().actuation.values().all(|s| {
                s.started_at_ns == 2_000_000
                    && s.requested_effort == 0.
                    && s.applied_effort == 0.
                    && s.work_j == 0.
            }),
            "the next unpowered step must replace the prior effects record"
        );
    }
}

#[test]
#[ignore = "requires a provisioned managed build and runtime environment"]
fn idle_and_callback_energy_cannot_fund_motor_work() {
    let fixture = PoweredFixture::new();
    fixture.reuse_motor_definition();
    fixture.replace("a.xml", "initial_j=\"0.014\"", "initial_j=\"0.0089\"");
    let mut run = Simulation::new(fixture.capture(), RunGeneration::INITIAL).unwrap();
    run.step().unwrap();
    let kinetic_j: f64 = run
        .world
        .bodies
        .iter()
        .map(|(_, b)| b.kinetic_energy())
        .sum();
    assert!(
        kinetic_j < 1e-20,
        "unfunded motor work produced {kinetic_j} J"
    );
    let observation = run.observation();
    assert!(observation.powered.efforts.values().all(|v| *v == 0.));
    assert!(
        observation
            .powered
            .encoders
            .values()
            .all(|r| r.value.is_none())
    );
    assert_eq!(
        observation
            .powered
            .computing
            .values()
            .next()
            .unwrap()
            .callbacks,
        2
    );
    assert_eq!(observation.powered.host_faults.len(), 1);
    assert!(
        observation
            .actuation
            .values()
            .all(|s| { s.requested_effort == 0.5 && s.applied_effort == 0. && s.work_j == 0. }),
        "an admitted request does not promise funded physical effort"
    );
}

#[test]
#[ignore = "requires a provisioned managed build and runtime environment"]
fn motor_startup_and_running_work_fit_total_electrical_power() {
    let fixture = PoweredFixture::new();
    fixture.replace("a.xml", "initial_j=\"0.014\"", "initial_j=\"1000\"");
    let mut run = Simulation::new(fixture.capture(), RunGeneration::INITIAL).unwrap();
    let mut previous = run.observation().powered.batteries;
    let mut mechanical_budget = 0.;
    for step in 0..100 {
        run.step().unwrap();
        let observation = run.observation();
        let activity = if step % 5 == 0 { 0.0004 } else { 0. };
        let computing = 0.25 * 0.002 + activity;
        for (origin, remaining) in &observation.powered.batteries {
            let consumed = previous[origin] - remaining;
            let physical = consumed - computing;
            // Each motor's maximum includes 1 W idle plus a separate 1 W Encoder.
            assert!(physical <= 2. * 5. * 0.002 + 1e-12);
            assert!(physical >= 2. * 2. * 0.002 - 1e-12);
            mechanical_budget += physical - 2. * 2. * 0.002;
            if step == 0 {
                assert!(physical > 0.008, "startup work cannot be free");
            }
        }
        assert!(
            (observation
                .powered
                .computing
                .values()
                .map(|c| c.activity_j)
                .sum::<f64>()
                - activity)
                .abs()
                < 1e-14
        );
        assert!(observation.powered.efforts.values().all(|v| v.abs() <= 0.5));
        assert!(observation.powered.host_faults.is_empty());
        let kinetic_j: f64 = run
            .world
            .bodies
            .iter()
            .map(|(_, b)| b.kinetic_energy())
            .sum();
        assert!(kinetic_j > 0.);
        assert!(
            kinetic_j <= mechanical_budget + 1e-9,
            "kinetic energy {kinetic_j} J exceeded consumed motor work {mechanical_budget} J"
        );
        previous = observation.powered.batteries;
    }
}

#[test]
fn non_regenerative_braking_charges_work_through_zero_speed() {
    // Effective inverse inertia 2: an impulse of 1 stops a -2 rad/s rotor.
    // Another impulse of 1 reaches +2 rad/s. Each half dissipates/consumes 1 J.
    let power = |available_j| MotorPower {
        available_j,
        efficiency: 1.,
        stall_loss_j: 0.,
        stall_impulse: 0.,
    };
    let FundedImpulse {
        impulse,
        work_j,
        electrical_j,
        limit,
    } = effort_impulse(2., -2., 2., 100., power(2.)).unwrap();
    assert_eq!(limit, None);
    assert_eq!(impulse, 2.);
    assert_eq!(work_j, 2.);
    assert_eq!(electrical_j, 2.);
    let FundedImpulse {
        impulse,
        electrical_j,
        ..
    } = effort_impulse(2., -2., 2., 100., power(1.)).unwrap();
    // Work has zero derivative at the stop point; f64 work rounding permits O(sqrt(epsilon))
    // impulse error there, while the funded work bound remains strict.
    assert!((impulse - 1.).abs() < 1e-7);
    assert!(electrical_j <= 1.);
    let FundedImpulse {
        impulse,
        electrical_j,
        ..
    } = effort_impulse(-2., 2., 2., 100., power(1.)).unwrap();
    assert!((impulse + 1.).abs() < 1e-7);
    assert!(electrical_j <= 1.);
    let stopped = effort_impulse(2., 0., 2., 100., power(0.)).unwrap();
    assert_eq!(
        (stopped.impulse, stopped.electrical_j, stopped.limit),
        (0., 0., Some(ActuationLimit::Power))
    );
    let FundedImpulse { impulse, limit, .. } = effort_impulse(2., 0., 2., 1., power(100.)).unwrap();
    assert_eq!(limit, Some(ActuationLimit::Speed));
    assert_eq!(
        impulse, 0.5,
        "own impulse must not overshoot the speed bound"
    );
}

#[test]
#[ignore = "requires a provisioned managed build and runtime environment"]
fn energy_uses_logical_duration_independent_of_wall_clock_pacing() {
    let fixture = PoweredFixture::new();
    fixture.replace("a.xml", "initial_j=\"0.014\"", "initial_j=\"1000\"");
    let prepared = fixture.capture();
    let mut paced = Simulation::new(prepared.clone(), RunGeneration::INITIAL).unwrap();
    let mut batched = Simulation::new(prepared, RunGeneration::new(2).unwrap()).unwrap();
    for i in 0..100 {
        paced.step().unwrap();
        if i == 50 {
            std::thread::sleep(Duration::from_millis(30));
        }
    }
    for _ in 0..100 {
        batched.step().unwrap();
    }
    let ordinary = paced.observation();
    let replay = batched.observation();
    assert_eq!(ordinary.time_ns, 200_000_000);
    assert_eq!(ordinary.powered.batteries, replay.powered.batteries);
    assert_eq!(ordinary.coordinates, replay.coordinates);

    fixture.replace(
        "scene.xml",
        "ground=\"false\"",
        "ground=\"false\" step_ns=\"1000000\"",
    );
    let mut finer = Simulation::new(fixture.capture(), RunGeneration::INITIAL).unwrap();
    for _ in 0..200 {
        finer.step().unwrap();
    }
    let finer = finer.observation();
    assert_eq!(ordinary.time_ns, finer.time_ns);
    for (origin, energy) in ordinary.powered.batteries {
        let consumed = 1000. - energy;
        let finer_consumed = 1000. - finer.powered.batteries[&origin];
        assert!(
            (consumed - finer_consumed).abs() <= consumed * 0.02,
            "1 ms versus 2 ms energy: {finer_consumed} versus {consumed} J for {origin}"
        );
    }
}

#[test]
#[ignore = "requires a provisioned managed build and runtime environment"]
fn controlled_constant_torque_has_qualified_energy_and_motion_step_tolerance() {
    let fixture = PoweredFixture::new();
    fixture.replace("a.xml", "initial_j=\"0.014\"", "initial_j=\"1000\"");
    fixture.replace("motor/driver/src/lib.rs", "Torque(0.5)", "Torque(0.005)");
    let mut ordinary = Simulation::new(fixture.capture(), RunGeneration::INITIAL).unwrap();
    for _ in 0..100 {
        ordinary.step().unwrap();
    }
    fixture.replace(
        "scene.xml",
        "ground=\"false\"",
        "ground=\"false\" step_ns=\"1000000\"",
    );
    let mut finer = Simulation::new(fixture.capture(), RunGeneration::INITIAL).unwrap();
    for _ in 0..200 {
        finer.step().unwrap();
    }
    let ordinary = ordinary.observation();
    let finer = finer.observation();
    assert_eq!(ordinary.time_ns, finer.time_ns);
    for (origin, energy) in ordinary.powered.batteries {
        // Both motors, the Host's idle load, and 40 invocations are common to both steps.
        let nonmechanical_j = (4. + 0.25) * 0.2 + 40. * 0.0002;
        let consumed = 1000. - energy - nonmechanical_j;
        let finer_consumed = 1000. - finer.powered.batteries[&origin] - nonmechanical_j;
        assert!(consumed > 0.);
        assert!(
            (consumed - finer_consumed).abs() <= consumed * 0.02,
            "controlled 1 ms versus 2 ms work: {finer_consumed} versus {consumed} J for {origin}"
        );
    }
    for (address, coordinate) in ordinary.coordinates {
        let finer_coordinate = finer.coordinates[&address];
        assert!(
            (coordinate - finer_coordinate).abs() <= coordinate.abs() * 0.02,
            "controlled 1 ms versus 2 ms coordinate: {finer_coordinate} versus {coordinate} for {address}"
        );
    }
}

#[test]
#[ignore = "requires a provisioned managed build and runtime environment"]
fn actuator_depletion_retires_its_commands_before_observation_and_restoration() {
    let fixture = PoweredFixture::new();
    fixture.replace("a.xml", "initial_j=\"0.014\"", "initial_j=\"0.05\"");
    fixture.replace(
        "motor/component.xml",
        "power_w=\"1\"/></joint>",
        "power_w=\"1\"/><brake damping=\"0.001\" max_torque=\"0.05\"/></joint>",
    );
    let prepared = fixture.capture();
    assert_eq!(prepared.powered.hosts.len(), 1);
    assert_eq!(
        prepared.powered.hosts.values().next().unwrap().slots.len(),
        2
    );
    let left = vec![
        InstanceId::new("robot").unwrap(),
        InstanceId::new("left").unwrap(),
    ];
    let right = vec![
        InstanceId::new("robot").unwrap(),
        InstanceId::new("right").unwrap(),
    ];
    let mut run = Simulation::new(prepared.clone(), RunGeneration::INITIAL).unwrap();
    run.step().unwrap();
    let first = run.observation();
    let applied_work: f64 = first.actuation.values().map(|s| s.work_j).sum();
    let dissipated_work: f64 = first.brakes.values().map(|s| s.dissipated_j).sum();
    let kinetic: f64 = run
        .world
        .bodies
        .iter()
        .map(|(_, b)| b.kinetic_energy())
        .sum();
    assert!(
        dissipated_work > 0. && kinetic + dissipated_work <= applied_work + 1e-9,
        "motor work must fund both remaining motion and passive Brake dissipation"
    );
    assert!(
        run.observation()
            .powered
            .efforts
            .iter()
            .any(|(a, v)| a.scope == left && *v > 0.)
    );
    let supply = first.powered.batteries.keys().next().unwrap().clone();
    for _ in 0..20 {
        if run.observation().powered.batteries[&supply] == 0. {
            break;
        }
        run.step().unwrap();
    }
    let depleted = run.observation();
    assert_eq!(depleted.powered.batteries[&supply], 0.);
    assert!(
        depleted
            .powered
            .efforts
            .iter()
            .all(|(a, v)| a.scope != left || *v == 0.),
        "a completed depletion boundary cannot retain powered effort"
    );
    assert!(
        depleted
            .powered
            .encoders
            .iter()
            .filter(|(a, _)| a.scope == left)
            .all(|(_, r)| r.value.is_none() && r.validity == phoxal::physical::Validity::Unpowered)
    );
    let old_logs = depleted
        .powered
        .logs
        .iter()
        .filter(|l| l.scope == left)
        .count();
    run.step().unwrap();
    assert!(
        run.observation()
            .brakes
            .iter()
            .filter(|(a, _)| a.scope == left)
            .all(|(_, step)| step.applied_effort < 0. && step.dissipated_j > 0.),
        "passive Brake resistance persists after physical power and Driver authority retire"
    );
    // Privileged test stimulus at a worker boundary, standing in for later qualified charging.
    // Ordinary Drivers and UI observation copies cannot write the authoritative energy state.
    run.powered.observation.batteries.insert(supply, 1.);
    for _ in 0..10 {
        run.step().unwrap();
    }
    let restored = run.observation();
    assert!(
        restored
            .actuation
            .iter()
            .filter(|(a, _)| a.scope == left)
            .all(|(_, step)| {
                step.requested_effort == 0. && step.applied_effort == 0. && step.work_j == 0.
            })
    );
    assert!(
        restored
            .powered
            .efforts
            .iter()
            .all(|(a, v)| a.scope != left || *v == 0.),
        "restored charge cannot renew old held or autonomous Driver commands"
    );
    assert_eq!(
        restored
            .powered
            .logs
            .iter()
            .filter(|l| l.scope == left)
            .count(),
        old_logs,
        "the affected Driver must require deliberate recovery"
    );
    assert!(depleted.powered.power_retired_drivers.contains(&left));
    assert!(depleted.powered.power_retired_drivers.contains(&right));
    assert_eq!(restored.powered.logs.len(), depleted.powered.logs.len());
    assert_eq!(restored.powered.host_faults.len(), 1);
    assert!(
        restored
            .powered
            .encoders
            .iter()
            .filter(|(a, _)| a.scope == left)
            .all(|(_, sample)| sample.value.is_some()
                && sample.validity == phoxal::physical::Validity::Fresh
                && sample.sampled_at_ns >= 4_000_000),
        "restored sensor power produces a new sample without reauthorizing Driver commands"
    );
    let mut recovered = Simulation::new(prepared, RunGeneration::new(2).unwrap()).unwrap();
    assert!(
        recovered.observation().actuation.is_empty(),
        "Reset cannot retain old step evidence"
    );
    assert!(recovered.observation().brakes.is_empty());
    recovered.step().unwrap();
    assert!(
        recovered
            .observation()
            .powered
            .efforts
            .iter()
            .any(|(a, v)| a.scope == left && *v > 0.),
        "deliberate Run recreation may initialize a fresh Driver after power loss"
    );
}

#[test]
#[ignore = "requires a provisioned managed build and runtime environment"]
fn computing_depletion_retires_its_host_before_observation_and_power_restoration() {
    let fixture = PoweredFixture::new();
    fixture.isolate_computing_load();
    fixture.replace("a.xml", "initial_j=\"0.014\"", "initial_j=\"0.0009\"");
    let mut run = Simulation::new(fixture.capture(), RunGeneration::INITIAL).unwrap();
    let shaft = run
        .bodies
        .iter()
        .find(|(address, _)| address.object.as_str() == "shaft")
        .unwrap()
        .1
        .body;
    run.world.bodies[shaft].set_angvel(Vector::Z * 0.1, true);
    run.step().unwrap();
    let depleted = run.observation();
    let supply = depleted
        .powered
        .batteries
        .keys()
        .find(|o| o.scope.last().unwrap().as_str() == "a")
        .unwrap()
        .clone();
    assert_eq!(depleted.powered.batteries[&supply], 0.);
    assert_eq!(
        depleted.powered.host_faults.len(),
        1,
        "the exhausted Computing application must retire in this completed Step"
    );
    assert!(
        depleted
            .powered
            .host_faults
            .values()
            .all(|reason| reason.message.contains("Computing power"))
    );
    assert!(depleted.powered.efforts.values().all(|v| *v == 0.));
    assert!(
        depleted
            .powered
            .encoders
            .values()
            .all(|r| r.validity == phoxal::physical::Validity::Unpowered),
        "the shared Battery supplies both Computing and physical sensors"
    );
    run.powered.observation.batteries.insert(supply, 1.);
    for _ in 0..10 {
        run.step().unwrap();
    }
    let restored = run.observation();
    assert_eq!(restored.tick, 11);
    assert_eq!(
        restored.powered.logs.len(),
        depleted.powered.logs.len(),
        "restored Computing power cannot restart the retired application"
    );
    assert!(restored.powered.efforts.values().all(|v| *v == 0.));
    assert_ne!(
        restored.coordinates, depleted.coordinates,
        "passive Joint motion must continue after authority retirement"
    );
}

#[test]
#[ignore = "requires a provisioned managed build and runtime environment"]
fn linear_actuation_does_not_require_an_encoder() {
    let fixture = PoweredFixture::new();
    fixture.linear_configuration();
    fixture.replace("motor/driver/src/lib.rs", "Torque", "Force");
    fixture.replace("motor/component.xml", "<encoder period_ns=\"2000000\" freshness_ns=\"10000000\" resolution=\"0.001\" power_w=\"1\"/>", "");
    let mut run = Simulation::new(fixture.capture(), RunGeneration::INITIAL).unwrap();
    for _ in 0..20 {
        run.step().unwrap();
    }
    let observation = run.observation();
    assert!(observation.powered.host_faults.is_empty());
    assert!(observation.powered.encoders.is_empty());
    assert!(observation.coordinates.values().all(|v| *v > 0.));
    assert!(
        observation
            .actuation
            .values()
            .all(|s| s.applied_effort > 0. && s.applied_effort <= 0.5 && s.work_j > 0.)
    );
}

#[test]
#[ignore = "requires a provisioned managed build and runtime environment"]
fn linear_power_loss_invalidates_samples_and_restoration_cannot_revive_commands() {
    let fixture = PoweredFixture::new();
    fixture.linear_configuration();
    fixture.replace("motor/driver/src/lib.rs", "Torque", "Force");
    fixture.replace("a.xml", "initial_j=\"1000\"", "initial_j=\"0.014\"");
    fixture.replace(
        "motor/component.xml",
        "power_w=\"1\"/></joint>",
        "power_w=\"1\"/><brake damping=\"1\" max_force=\"0.05\"/></joint>",
    );
    let mut run = Simulation::new(fixture.capture(), RunGeneration::INITIAL).unwrap();
    let left = vec![
        InstanceId::new("robot").unwrap(),
        InstanceId::new("left").unwrap(),
    ];
    let supply = run
        .observation()
        .powered
        .batteries
        .keys()
        .find(|a| a.scope.last().unwrap().as_str() == "a")
        .unwrap()
        .clone();
    let mut work = 0.;
    let mut dissipated = 0.;
    let mut depleted = false;
    for _ in 0..20 {
        run.step().unwrap();
        let observation = run.observation();
        work += observation
            .actuation
            .values()
            .map(|s| s.work_j)
            .sum::<f64>();
        dissipated += observation
            .brakes
            .values()
            .map(|s| s.dissipated_j)
            .sum::<f64>();
        let kinetic: f64 = run
            .world
            .bodies
            .iter()
            .map(|(_, b)| b.kinetic_energy())
            .sum();
        assert!(kinetic + dissipated <= work + 1e-9);
        if observation.powered.batteries[&supply] == 0. {
            assert!(
                observation
                    .powered
                    .efforts
                    .iter()
                    .filter(|(a, _)| a.scope == left)
                    .all(|(_, v)| *v == 0.)
            );
            assert!(
                observation
                    .powered
                    .encoders
                    .iter()
                    .filter(|(a, _)| a.scope == left)
                    .all(|(_, r)| r.value.is_none()
                        && r.validity == phoxal::physical::Validity::Unpowered)
            );
            depleted = true;
            break;
        }
    }
    assert!(
        depleted,
        "the small Linear supply must deplete at an observed boundary"
    );
    let logs = run
        .observation()
        .powered
        .logs
        .iter()
        .filter(|l| l.scope == left)
        .count();
    // A privileged worker-boundary stimulus until the physical charging model is qualified.
    run.powered.observation.batteries.insert(supply, 1.);
    for _ in 0..10 {
        run.step().unwrap();
    }
    let observation = run.observation();
    assert_eq!(observation.powered.host_faults.len(), 1);
    assert_eq!(
        observation
            .powered
            .logs
            .iter()
            .filter(|l| l.scope == left)
            .count(),
        logs
    );
    assert_eq!(observation.powered.logs.len(), 2 * logs);
    assert!(
        observation
            .actuation
            .iter()
            .filter(|(a, _)| a.scope == left)
            .all(|(_, s)| s.requested_effort == 0. && s.applied_effort == 0. && s.work_j == 0.)
    );
    assert!(
        observation
            .powered
            .encoders
            .iter()
            .filter(|(a, _)| a.scope == left)
            .all(|(_, r)| r.value.is_some() && r.validity == phoxal::physical::Validity::Fresh)
    );
    assert!(
        observation
            .brakes
            .iter()
            .filter(|(a, _)| a.scope == left)
            .all(|(_, s)| s.applied_effort < 0. && s.dissipated_j > 0.)
    );
}

#[test]
fn linear_brake_is_passive_at_step_extremes_and_converges_for_controlled_motion() {
    let component = r#"
<solid id="housing" geometry="box" size="0.1 0.1 0.1"/>
<solid id="shaft" geometry="box" size="0.05 0.05 0.05" position="0 0 0.2"/>
<joint id="slide" kind="linear" a="housing" b="shaft" frame_a="0 0 0.2">
<brake damping="1" max_force="1"/></joint><primary body="housing"/>"#;
    let mut controlled = Vec::new();
    for step_ns in [100_000, 1_000_000, 2_000_000, 100_000_000] {
        for direction in [-1., 1.] {
            let stiff = component.replace(
                "damping=\"1\" max_force=\"1\"",
                "damping=\"1000000\" max_force=\"1000000\"",
            );
            let mut run = Simulation::new(
                driver_free_capture_at_step(&stiff, step_ns).unwrap(),
                RunGeneration::INITIAL,
            )
            .unwrap();
            let shaft = run
                .bodies
                .iter()
                .find(|(a, _)| a.object.as_str() == "shaft")
                .unwrap()
                .1
                .body;
            let housing = run
                .bodies
                .iter()
                .find(|(a, _)| a.object.as_str() == "housing")
                .unwrap()
                .1
                .body;
            run.world.bodies[shaft].set_linvel(Vector::Z * direction * 0.1, true);
            let initial: f64 = run
                .world
                .bodies
                .iter()
                .map(|(_, b)| b.kinetic_energy())
                .sum();
            run.step().unwrap();
            let relative =
                run.world.bodies[shaft].linvel().z - run.world.bodies[housing].linvel().z;
            assert!(relative * direction >= -1e-12, "step {step_ns}: {relative}");
            let observation = run.observation();
            let brake = observation.brakes.values().next().unwrap();
            let kinetic: f64 = run
                .world
                .bodies
                .iter()
                .map(|(_, b)| b.kinetic_energy())
                .sum();
            assert!(kinetic + brake.dissipated_j <= initial + 1e-12);
            assert!(brake.applied_effort * direction <= 0.);
        }
        if ![1_000_000, 2_000_000].contains(&step_ns) {
            continue;
        }
        let mut run = Simulation::new(
            driver_free_capture_at_step(component, step_ns).unwrap(),
            RunGeneration::INITIAL,
        )
        .unwrap();
        let shaft = run
            .bodies
            .iter()
            .find(|(a, _)| a.object.as_str() == "shaft")
            .unwrap()
            .1
            .body;
        run.world.bodies[shaft].set_linvel(Vector::Z * 0.1, true);
        let mut dissipated = 0.;
        for _ in 0..200_000_000 / step_ns {
            run.step().unwrap();
            dissipated += run
                .observation()
                .brakes
                .values()
                .next()
                .unwrap()
                .dissipated_j;
        }
        controlled.push((
            *run.observation().coordinates.values().next().unwrap(),
            dissipated,
        ));
    }
    for i in 0..2 {
        let (fine, ordinary) = if i == 0 {
            (controlled[0].0, controlled[1].0)
        } else {
            (controlled[0].1, controlled[1].1)
        };
        assert!(
            (fine - ordinary).abs() <= ordinary.abs() * 0.02,
            "{fine} vs {ordinary}"
        );
    }
}

#[test]
#[ignore = "requires a provisioned managed build and runtime environment"]
fn computing_activity_energy_follows_invocations_once_per_canonical_host() {
    let fixture = PoweredFixture::new();
    fixture.isolate_computing_load();
    fixture.replace("a.xml", "initial_j=\"0.014\"", "initial_j=\"1000\"");
    let prepared = fixture.capture();
    assert_eq!(prepared.powered.hosts.len(), 1);
    let mut run = Simulation::new(prepared, RunGeneration::INITIAL).unwrap();
    run.step().unwrap();
    let supply = run
        .observation()
        .powered
        .batteries
        .keys()
        .find(|o| o.scope.last().unwrap().as_str() == "a")
        .unwrap()
        .clone();
    let remaining = run.observation().powered.batteries[&supply];
    // 0.25 W baseline for 2 ms plus two actually dispatched 2M-fuel callback budgets at 0.1 nJ/fuel.
    assert!(
        (1000. - remaining - 0.0009).abs() < 1e-10,
        "remaining {remaining}"
    );
    run.step().unwrap();
    assert!(
        (remaining - run.observation().powered.batteries[&supply] - 0.0005).abs() < 1e-10,
        "an idle boundary does not consume callback activity energy"
    );
}

#[test]
#[ignore = "requires a provisioned managed build and runtime environment"]
fn computing_cannot_dispatch_unfunded_callbacks_or_restore_their_authority() {
    let fixture = PoweredFixture::new();
    fixture.isolate_computing_load();
    fixture.replace("a.xml", "initial_j=\"0.014\"", "initial_j=\"0.00055\"");
    let mut run = Simulation::new(fixture.capture(), RunGeneration::INITIAL).unwrap();
    let shaft = run
        .bodies
        .iter()
        .find(|(a, _)| a.object.as_str() == "shaft")
        .unwrap()
        .1
        .body;
    run.world.bodies[shaft].set_angvel(Vector::Z * 0.1, true);
    run.step().unwrap();
    let observation = run.observation();
    assert!(
        observation.powered.logs.is_empty(),
        "an unfunded Boot must not execute its code"
    );
    assert!(
        observation
            .powered
            .host_faults
            .values()
            .all(|e| e.message.contains("Computing power budget"))
    );
    assert_eq!(observation.powered.host_faults.len(), 1);
    let activity = observation.powered.computing.values().next().unwrap();
    assert_eq!(activity.callbacks, 0);
    assert_eq!(activity.reserved_fuel, 0);
    assert_eq!(activity.activity_j, 0.);
    let supply = observation
        .powered
        .batteries
        .keys()
        .find(|o| o.scope.last().unwrap().as_str() == "a")
        .unwrap()
        .clone();
    run.powered.observation.batteries.insert(supply, 1.);
    for _ in 0..10 {
        run.step().unwrap();
    }
    let restored = run.observation();
    assert!(restored.powered.logs.is_empty());
    assert!(restored.powered.efforts.values().all(|v| *v == 0.));
    assert_ne!(
        observation.coordinates, restored.coordinates,
        "passive physics continues"
    );
}

#[test]
#[ignore = "requires a provisioned managed build and runtime environment"]
fn shared_supply_reserves_computing_activity_before_motor_work() {
    let fixture = PoweredFixture::new();
    fixture.replace("a.xml", "initial_j=\"0.014\"", "initial_j=\"0.008901\"");
    fixture.reuse_motor_definition();
    let mut run = Simulation::new(fixture.capture(), RunGeneration::INITIAL).unwrap();
    run.step().unwrap();
    let observation = run.observation();
    let computing = observation.powered.computing.values().next().unwrap();
    assert_eq!(computing.callbacks, 2);
    assert_eq!(computing.reserved_fuel, 4_000_000);
    assert!((computing.activity_j - 0.0004).abs() < 1e-14);
    let work: f64 = observation.actuation.values().map(|s| s.work_j).sum();
    let kinetic: f64 = run
        .world
        .bodies
        .iter()
        .map(|(_, b)| b.kinetic_energy())
        .sum();
    // Physical baselines .008 J + Computing .0005 J + callback estimate .0004 J leave one µJ.
    assert!(work > 0. && work <= 0.000001 + 1e-15, "motor work {work}");
    assert!(kinetic <= work + 1e-12);
    let remaining = observation
        .powered
        .batteries
        .iter()
        .find(|(o, _)| o.scope.last().unwrap().as_str() == "a")
        .unwrap()
        .1;
    assert!(*remaining <= 1e-15);
    assert_eq!(observation.powered.logs.len(), 2);
    assert!(observation.powered.efforts.values().all(|v| *v == 0.));
    assert_eq!(observation.powered.host_faults.len(), 1);
}

#[test]
#[ignore = "requires a provisioned managed build and runtime environment"]
fn computing_activity_is_logical_and_scales_with_callback_cadence() {
    let fixture = PoweredFixture::new();
    fixture.isolate_computing_load();
    fixture.replace("a.xml", "initial_j=\"0.014\"", "initial_j=\"1000\"");
    let prepared = fixture.capture();
    let mut fast = Simulation::new(prepared.clone(), RunGeneration::INITIAL).unwrap();
    let mut paced = Simulation::new(prepared, RunGeneration::INITIAL).unwrap();
    let mut activity = 0.;
    for _ in 0..100 {
        fast.step().unwrap();
        paced.step().unwrap();
        std::thread::sleep(Duration::from_micros(20));
        activity += fast
            .observation()
            .powered
            .computing
            .values()
            .map(|c| c.activity_j)
            .sum::<f64>();
    }
    let supply = fast
        .observation()
        .powered
        .batteries
        .keys()
        .find(|o| o.scope.last().unwrap().as_str() == "a")
        .unwrap()
        .clone();
    assert!((activity - 0.008).abs() < 1e-12);
    assert_eq!(
        fast.observation().powered.batteries,
        paced.observation().powered.batteries
    );
    assert!((1000. - fast.observation().powered.batteries[&supply] - 0.058).abs() < 1e-9);
    fixture.replace(
        "motor/component.xml",
        "tick_ns=\"10000000\"",
        "tick_ns=\"20000000\"",
    );
    let mut half = Simulation::new(fixture.capture(), RunGeneration::INITIAL).unwrap();
    for _ in 0..100 {
        half.step().unwrap();
    }
    assert!((1000. - half.observation().powered.batteries[&supply] - 0.054).abs() < 1e-9);
}

#[test]
#[ignore = "requires a provisioned managed build and runtime environment"]
fn peak_computing_demand_warns_and_unfunded_callbacks_fault_at_runtime() {
    let fixture = PoweredFixture::new();
    fixture.isolate_computing_load();
    fixture.replace("a.xml", "max_w=\"20\"", "max_w=\"0.26\"");
    let prepared = fixture.capture();
    assert!(
        prepared.powered.plan.warnings.iter().any(|issue| {
            matches!(&issue.kind, crate::resources::IssueKind::BatteryCapacity(_))
        })
    );
    let mut run = Simulation::new(prepared, RunGeneration::INITIAL).unwrap();
    run.step().unwrap();
    assert_eq!(run.observation().powered.host_faults.len(), 1);
}

#[test]
#[ignore = "requires a provisioned managed build and runtime environment"]
fn a_trapped_callback_consumes_its_activity_estimate_and_cannot_execute_again() {
    let fixture = PoweredFixture::new();
    fixture.isolate_computing_load();
    fixture.replace("a.xml", "initial_j=\"0.014\"", "initial_j=\"1000\"");
    fixture.replace("motor/driver/src/lib.rs", "ctx.log(Level::Info,\"active\")?;physical::Bindings::default().joint_axle_actuation.request(ctx,Torque(0.))", "let _=ctx;let _=Torque(0.);loop {core::hint::spin_loop();}");
    // The faulting Driver shares a native application with a healthy Driver.
    let mut run = Simulation::new(fixture.capture(), RunGeneration::INITIAL).unwrap();
    run.step().unwrap();
    let observation = run.observation();
    assert_eq!(observation.powered.host_faults.len(), 1);
    let activity = observation.powered.computing.values().next().unwrap();
    assert_eq!(activity.callbacks, 1);
    assert_eq!(activity.reserved_fuel, 2_000_000);
    assert!((activity.activity_j - 0.0002).abs() < 1e-14);
    let supply = observation
        .powered
        .batteries
        .keys()
        .find(|o| o.scope.last().unwrap().as_str() == "a")
        .unwrap();
    assert!((1000. - observation.powered.batteries[supply] - 0.0007).abs() < 1e-10);
    run.step().unwrap();
    assert_eq!(
        run.observation()
            .powered
            .computing
            .values()
            .next()
            .unwrap()
            .callbacks,
        0
    );
}

#[test]
#[ignore = "requires a provisioned managed build and runtime environment"]
fn physical_dock_restoration_cannot_hide_shared_depletion() {
    let fixture = PoweredFixture::new();
    fixture.reuse_motor_definition();
    fixture.replace("a.xml", "initial_j=\"0.014\"", "initial_j=\"0.008901\"");
    fixture.replace("a.xml", "</component>", r#"<charge_port id="socket" body="body" battery="cell" role="receiver" max_w="10" reach="0.03" alignment="0.1" max_speed="0.02" rotation="1 0 0 0"/></component>"#);
    source(
        &fixture.directory.path().join("dock.xml"),
        "component",
        217,
        r#"
<solid id="body" geometry="box" size="0.01 0.01 0.01"/><primary body="body"/>
<battery id="storage" body="body" capacity_j="1000" initial_j="1000" max_w="20" voltage="12"/>
<charge_port id="dock" body="body" battery="storage" role="source" max_w="10" reach="0.03" alignment="0.1" max_speed="0.02" position="0 0 0.05"/>"#,
    );
    fixture.replace(
        "scene.xml",
        "</scene>",
        r#"<include id="dock" ownership="owned" path="dock.xml" position="3 0 -0.07"/></scene>"#,
    );
    let prepared = fixture.capture();
    let mut run = Simulation::new(prepared.clone(), RunGeneration::INITIAL).unwrap();
    run.step().unwrap();
    let restored = run.observation();
    let supply = restored
        .powered
        .batteries
        .keys()
        .find(|o| o.scope.last().unwrap().as_str() == "a")
        .unwrap();
    assert!(
        restored.powered.batteries[supply] > 0.,
        "physical charging restored actual storage at this boundary"
    );
    assert!(!restored.charging.is_empty());
    assert!(
        restored
            .charging
            .values()
            .all(|step| step.received_j > 0. && step.received_j <= 0.02)
    );
    assert_eq!(
        restored.powered.logs.len(),
        2,
        "both Boot callbacks were funded"
    );
    assert_eq!(restored.powered.host_faults.len(), 1);
    assert!(
        restored
            .powered
            .host_faults
            .values()
            .all(|fault| fault.message.contains("Computing power"))
    );
    assert_eq!(restored.powered.power_retired_drivers.len(), 2);
    assert!(
        restored
            .powered
            .encoders
            .values()
            .all(|reading| reading.value.is_none()
                && reading.validity == phoxal::physical::Validity::Unpowered)
    );
    assert!(
        restored
            .powered
            .efforts
            .values()
            .all(|effort| *effort == 0.)
    );
    for _ in 0..20 {
        run.step().unwrap();
    }
    let later = run.observation();
    assert_eq!(
        later.powered.logs.len(),
        2,
        "charging cannot restart retired authority"
    );
    assert!(later.powered.efforts.values().all(|effort| *effort == 0.));
    assert_ne!(
        later.coordinates, restored.coordinates,
        "passive motion continues during charging"
    );
    assert!(
        later
            .powered
            .encoders
            .values()
            .all(|reading| reading.value.is_some()
                && reading.validity == phoxal::physical::Validity::Fresh)
    );
    let mut reset = Simulation::new(prepared, RunGeneration::new(2).unwrap()).unwrap();
    assert!(reset.observation().charging.is_empty());
    reset.step().unwrap();
    assert_eq!(
        reset.observation().powered.logs.len(),
        2,
        "Reset admits fresh callbacks"
    );
}

#[test]
#[ignore = "requires a provisioned managed build and runtime environment"]
fn driver_log_history_reports_scoped_loss_after_real_guest_callbacks() {
    fn labels(run: &Simulation, scope: &[InstanceId]) -> String {
        let ctx = bevy_egui::egui::Context::default();
        ctx.enable_accesskit();
        frame(run, scope, &ctx, vec![]).0
    }
    fn frame(
        run: &Simulation,
        scope: &[InstanceId],
        ctx: &bevy_egui::egui::Context,
        events: Vec<bevy_egui::egui::Event>,
    ) -> (
        String,
        Vec<(
            bevy_egui::egui::accesskit::NodeId,
            bevy_egui::egui::accesskit::Node,
        )>,
    ) {
        use bevy_egui::egui;
        let key = egui::Id::new("driver-log-test-filter");
        let mut filters = ctx
            .data(|data| data.get_temp::<crate::analysis_ui::events::LiveFilter>(key))
            .unwrap_or_default();
        let output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(320., 720.),
                )),
                focused: true,
                events,
                ..Default::default()
            },
            |ui| {
                crate::run_ui::driver_logs(
                    ui,
                    &run.observation(),
                    &run.prepared,
                    &crate::run_ui::Selection::Occurrence(scope.to_vec()),
                    &mut filters,
                );
            },
        );
        ctx.data_mut(|data| data.insert_temp(key, filters));
        fn collect(shape: &bevy_egui::egui::Shape, text: &mut String) {
            match shape {
                bevy_egui::egui::Shape::Text(t) => {
                    text.push_str(&t.galley.job.text);
                    text.push('\n');
                }
                bevy_egui::egui::Shape::Vec(shapes) => {
                    for shape in shapes {
                        collect(shape, text)
                    }
                }
                _ => {}
            }
        }
        let mut text = String::new();
        for shape in &output.shapes {
            collect(&shape.shape, &mut text);
        }
        let nodes = output
            .platform_output
            .accesskit_update
            .as_ref()
            .unwrap()
            .nodes
            .clone();
        output.drop_without_applying_deltas();
        (text, nodes)
    }
    fn click(run: &Simulation, scope: &[InstanceId], ctx: &bevy_egui::egui::Context, name: &str) {
        use bevy_egui::egui;
        frame(run, scope, ctx, vec![]);
        let (_, nodes) = frame(run, scope, ctx, vec![]);
        let target = nodes
            .iter()
            .find(|(_, node)| {
                node.label() == Some(name)
                    || node.labelled_by().iter().any(|label| {
                        nodes
                            .iter()
                            .any(|(id, n)| id == label && n.value() == Some(name))
                    })
            })
            .unwrap_or_else(|| {
                panic!(
                    "missing {name}: {:?}",
                    nodes
                        .iter()
                        .filter_map(|(_, n)| n.label().or(n.value()))
                        .collect::<Vec<_>>()
                )
            });
        let r = target.1.bounds().unwrap();
        assert!(
            r.x0 >= 0. && r.x1 <= 320.,
            "{name} must fit the narrow inspector: {r:?}"
        );
        let pos = egui::pos2(((r.x0 + r.x1) / 2.) as f32, ((r.y0 + r.y1) / 2.) as f32);
        for pressed in [true, false] {
            frame(
                run,
                scope,
                ctx,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
    }
    let fixture = PoweredFixture::new();
    fixture.replace("a.xml", "initial_j=\"0.014\"", "initial_j=\"1000\"");
    fixture.replace(
        "motor/driver/src/lib.rs",
        "ctx.log(Level::Info,\"active\")?;",
        "ctx.log(Level::Warning,\"first\")?;ctx.log(Level::Error,\"second\")?;",
    );
    fixture.replace(
        "system.xml",
        "id=\"left\" ownership=",
        "id=\"left\" label=\"Left Drive\" ownership=",
    );
    fixture.replace(
        "system.xml",
        "id=\"right\" ownership=",
        "id=\"right\" label=\"Right Drive\" ownership=",
    );
    let prepared = fixture.capture();
    let mut run = Simulation::new(prepared.clone(), RunGeneration::INITIAL).unwrap();
    for _ in 0..500 {
        run.step().unwrap();
    }
    let observation = run.observation();
    assert!(observation.powered.host_faults.is_empty());
    assert_eq!(
        observation.powered.logs.len(),
        256,
        "the real Driver process emitted 400 logs into a bounded history"
    );
    let robot = vec![InstanceId::new("robot").unwrap()];
    let mut left = robot.clone();
    left.push(InstanceId::new("left").unwrap());
    let system = labels(&run, &robot);
    assert!(system.contains("144 older messages discarded"), "{system}");
    let component = labels(&run, &left);
    assert!(
        component.contains("72 older messages discarded"),
        "{component}"
    );
    assert!(system.contains("Left Drive") && system.contains("Right Drive"));
    assert!(system.contains("Showing 64 of 256 retained messages"));
    assert!(component.contains("Showing 64 of 128 retained messages"));
    assert!(
        component.contains("Left Drive") && !component.contains("Right Drive"),
        "selection cannot mix unrelated occurrence records"
    );
    let ctx = bevy_egui::egui::Context::default();
    ctx.enable_accesskit();
    click(&run, &robot, &ctx, "Search Driver logs");
    let (filtered, _) = frame(
        &run,
        &robot,
        &ctx,
        vec![bevy_egui::egui::Event::Text("LeFt".into())],
    );
    assert!(filtered.contains("Showing 64 of 128 matches"), "{filtered}");
    assert!(filtered.contains("Left Drive") && !filtered.contains("Right Drive"));
    click(&run, &robot, &ctx, "Severity");
    click(&run, &robot, &ctx, "Warning");
    let (warnings, _) = frame(&run, &robot, &ctx, vec![]);
    assert!(warnings.contains("Showing 64 of 64 matches"), "{warnings}");
    assert!(warnings.contains("Warning") && !warnings.contains("second"));
    let mut right = robot.clone();
    right.push(InstanceId::new("right").unwrap());
    let (empty, _) = frame(&run, &right, &ctx, vec![]);
    assert!(empty.contains("Showing 0 of 0 matches"), "{empty}");
    assert!(empty.contains("128 messages retained"));
    click(&run, &right, &ctx, "Clear filters");
    let (all_right, _) = frame(&run, &right, &ctx, vec![]);
    assert!(all_right.contains("Showing 64 of 128 retained messages"));
    click(&run, &robot, &ctx, "Search Driver logs");
    let (source_matches, _) = frame(
        &run,
        &robot,
        &ctx,
        vec![bevy_egui::egui::Event::Text(
            observation
                .powered
                .logs
                .front()
                .unwrap()
                .source
                .file_name()
                .unwrap()
                .to_string_lossy()
                .into_owned(),
        )],
    );
    assert!(
        source_matches.contains("Showing 64 of 256 matches"),
        "{source_matches}"
    );
    click(&run, &robot, &ctx, "Clear filters");
    click(&run, &robot, &ctx, "Search Driver logs");
    let (messages, _) = frame(
        &run,
        &robot,
        &ctx,
        vec![bevy_egui::egui::Event::Text("first".into())],
    );
    assert!(messages.contains("Showing 64 of 128 matches"), "{messages}");
    assert!(!messages.contains("second"));
    assert_eq!(run.observation().tick, observation.tick);
    assert_eq!(run.observation().poses, observation.poses);
    assert_eq!(run.observation().powered.logs, observation.powered.logs);
    assert_eq!(
        run.observation().powered.dropped_logs,
        observation.powered.dropped_logs
    );
    assert_eq!(
        observation.powered.logs.front().unwrap().time_ns,
        360_000_000
    );
    assert_eq!(
        observation.powered.logs.back().unwrap().time_ns,
        990_000_000
    );
    for log in &observation.powered.logs {
        assert_eq!(log.execution, run.identity);
        assert_eq!(log.host, prepared.powered.plan.execution[&log.scope]);
        assert_eq!(log.host_generation, 1);
        let driver = &prepared.powered.hosts[&log.host].slots[log.driver_slot as usize].driver;
        assert_eq!(driver.scope, log.scope);
        assert_eq!(driver.source, log.source);
        assert_eq!(log.sequence, log.time_ns / 10_000_000 + 1);
        assert!(matches!(
            log.level,
            phoxal::driver::Level::Warning | phoxal::driver::Level::Error
        ));
    }
    let old_identity = run.identity.clone();
    let retained_before = observation.powered.logs.clone();
    let mut active = Some(run);
    active.as_mut().unwrap().fail_after_physics = true;
    let mut retired = Readout {
        mode: Mode::Paused,
        prepared: Some(prepared.clone()),
        ..Default::default()
    };
    assert!(step_active(&mut active, &mut retired).is_err());
    assert!(active.is_none());
    assert_eq!(retired.mode, Mode::Faulted);
    let finished = retired.observation.as_ref().unwrap();
    assert!(!finished.powered.logs.is_empty());
    assert!(
        finished
            .powered
            .logs
            .iter()
            .all(|l| l.execution == old_identity)
    );
    assert_eq!(
        retained_before, observation.powered.logs,
        "a retained snapshot is immutable"
    );
    let mut recovered = Simulation::new(prepared, RunGeneration::new(2).unwrap()).unwrap();
    assert!(recovered.observation().powered.logs.is_empty());
    assert!(recovered.observation().powered.dropped_logs.is_empty());
    recovered.step().unwrap();
    let current = recovered.observation();
    assert_eq!(current.powered.logs.len(), 4);
    let (fresh, _) = frame(&recovered, &robot, &ctx, vec![]);
    assert!(
        fresh.contains("Showing 4 of 4 retained messages"),
        "a new Run clears old UI filters: {fresh}"
    );
    assert!(
        current
            .powered
            .logs
            .iter()
            .all(|l| l.execution == current.identity
                && l.execution.generation.get() == 2
                && l.execution.run != old_identity.run)
    );
    assert!(
        finished
            .powered
            .logs
            .iter()
            .all(|l| l.execution.generation.get() == 1)
    );
}

#[test]
fn driver_free_contact_sensor_requires_a_real_local_target_and_step_period() {
    let body = r#"<solid id="body" geometry="box" size="0.1 0.1 0.1"/>
<primary body="body"/>
<contact_sensor id="touch" body="body" period_ns="2000000" freshness_ns="6000000" power_w="0.5"/>
<battery id="cell" body="body" capacity_j="10" initial_j="1" max_w="10" voltage="12"/>
<power battery="cell"/>"#;
    let prepared = driver_free_capture(body)
        .expect("a qualified physical ContactSensor must prepare without Rust or a Host");
    assert!(prepared.powered.hosts.is_empty());
    assert_eq!(
        prepared
            .powered
            .plan
            .demand_w
            .values()
            .copied()
            .sum::<f64>(),
        0.5
    );
    let error =
        driver_free_capture(&body.replace("body=\"body\" period", "body=\"missing\" period"))
            .err()
            .unwrap();
    assert!(error.contains("local Solid"), "{error}");
    let error =
        driver_free_capture(&body.replace("period_ns=\"2000000\"", "period_ns=\"3000000\""))
            .err()
            .unwrap();
    assert!(error.contains("ContactSensor touch period"), "{error}");
}

#[test]
fn paired_contact_reads_a_spring_loaded_plunger_and_ignores_ground() {
    use phoxal::model::identity::ObjectId;
    use phoxal::scenario::{ObjectTarget, Stimulus};
    let folder = tempfile::tempdir().unwrap();
    source(
        &folder.path().join("component.xml"),
        "component",
        214,
        r#"
        <solid id="housing" geometry="box" size="0.16 0.16 0.1" position="0 0 0.05"/>
        <solid id="plunger" geometry="box" size="0.06 0.06 0.05" position="0 0 0.15"/>
        <joint id="slide" kind="linear" a="housing" b="plunger" frame_a="0 0 0.1" axis="0 0 1" min="-0.045" max="0.03">
          <mechanics rest="0" stiffness="1400" damping="42" max_effort="100"/>
        </joint>
        <primary body="housing"/>
        <contact_sensor id="any" body="housing" period_ns="2000000" freshness_ns="6000000"/>
        <contact_sensor id="switch" body="housing" against="plunger" period_ns="2000000" freshness_ns="6000000"/>
        <contact_sensor id="normal" body="housing" against="plunger" range_n="100" axis="0 0 -1" period_ns="2000000" freshness_ns="6000000"/>
        <battery id="cell" body="housing" capacity_j="10" initial_j="10" max_w="10" voltage="12"/>
        <power battery="cell"/>"#,
    );
    let system = folder.path().join("system.xml");
    source(
        &system,
        "system",
        215,
        r#"<include id="panel" ownership="owned" path="component.xml"/><primary child="panel"/>"#,
    );
    let xml = std::fs::read_to_string(&system).unwrap();
    std::fs::write(
        &system,
        xml.replacen("<system ", "<system self_collision=\"off\" ", 1),
    )
    .unwrap();
    let scene = folder.path().join("scene.xml");
    source(
        &scene,
        "scene",
        233,
        r#"<include id="bench" ownership="owned" path="system.xml"/>"#,
    );
    let prepared = Prepared::capture(&scene, &AtomicBool::new(false)).unwrap();
    let address = |id| Address {
        scope: vec![
            InstanceId::new("bench").unwrap(),
            InstanceId::new("panel").unwrap(),
        ],
        object: ObjectId::new(id).unwrap(),
    };
    let mut run = Simulation::new(prepared, RunGeneration::INITIAL).unwrap();
    for _ in 0..250 {
        run.step().unwrap();
    }
    let sample = |run: &Simulation, name| run.observation().powered.contacts[&address(name)].value;
    assert_eq!(sample(&run, "any"), Some(1.));
    assert_eq!(sample(&run, "switch"), Some(0.));
    assert_eq!(sample(&run, "normal"), Some(0.));

    let target = ObjectTarget {
        scope: vec!["bench".into(), "panel".into()],
        definition: DefinitionUid::from_bytes([214; 16]).unwrap().to_string(),
        object: "plunger".into(),
    };
    run.admit_scenario_stimuli(
        1,
        &[Stimulus::Force {
            target,
            point_m: [0., 0., 0.025],
            force_n: [0., 0., -65.],
            duration_ns: 200_000_000,
        }],
        run.observation().time_ns,
    )
    .unwrap();
    for _ in 0..100 {
        run.step().unwrap();
    }
    assert_eq!(sample(&run, "switch"), Some(1.));
    assert!((25. ..55.).contains(&sample(&run, "normal").unwrap()));

    for _ in 0..250 {
        run.step().unwrap();
    }
    assert!(run.scenario_force.is_none());
    assert_eq!(sample(&run, "any"), Some(1.));
    assert_eq!(sample(&run, "switch"), Some(0.));
    assert_eq!(sample(&run, "normal"), Some(0.));
}

#[test]
fn force_sensor_uses_signed_solver_load_and_preserves_binary_contact() {
    use phoxal::{model::identity::ObjectId, physical::Validity};
    let folder = tempfile::tempdir().unwrap();
    source(
        &folder.path().join("component.xml"),
        "component",
        216,
        r#"
<solid id="body" geometry="box" size="0.1 0.1 0.1" position="0 0 0.05"/>
<primary body="body"/>
<contact_sensor id="binary" body="body" period_ns="2000000" freshness_ns="6000000" power_w="0"/>
<contact_sensor id="up" body="body" period_ns="2000000" freshness_ns="6000000" power_w="0" range_n="100"/>
<contact_sensor id="down" body="body" period_ns="2000000" freshness_ns="6000000" power_w="0" axis="0 0 -1" range_n="3"/>
<battery id="cell" body="body" capacity_j="10" initial_j="10" max_w="10" voltage="12"/>
<power battery="cell"/>
"#,
    );
    let scene = folder.path().join("scene.xml");
    source(
        &scene,
        "scene",
        217,
        r#"<include id="scale" ownership="owned" path="component.xml"/>"#,
    );
    let prepared = Prepared::capture(&scene, &AtomicBool::new(false)).unwrap();
    let address = |id| Address {
        scope: vec![InstanceId::new("scale").unwrap()],
        object: ObjectId::new(id).unwrap(),
    };
    let mut run = Simulation::new(prepared, RunGeneration::INITIAL).unwrap();
    run.step().unwrap();
    assert_eq!(
        run.observation().powered.contacts[&address("up")].validity,
        Validity::Unavailable
    );
    for _ in 0..1200 {
        run.step().unwrap();
    }
    let observation = run.observation();
    let readings = observation.powered.contacts;
    assert_eq!(readings[&address("binary")].value, Some(1.));
    assert_eq!(readings[&address("down")].value, Some(-3.));
    let supported = readings[&address("up")].value.unwrap();
    assert!(
        (supported - 9.81).abs() < 0.05,
        "supported load: {supported} N"
    );
    assert_eq!(
        readings[&address("up")].sampled_at_ns,
        observation.time_ns - 2_000_000
    );
}

#[test]
fn binary_contact_and_contact_inspection_distinguish_prediction_from_touching() {
    use phoxal::model::identity::ObjectId;
    let folder = tempfile::tempdir().unwrap();
    source(
        &folder.path().join("component.xml"),
        "component",
        218,
        r#"
        <solid id="ball" geometry="sphere" radius="0.05"/>
        <primary body="ball"/>
        <contact_sensor id="touch" body="ball" period_ns="2000000" freshness_ns="6000000" power_w="0"/>
        <battery id="cell" body="ball" capacity_j="10" initial_j="10" max_w="10" voltage="12"/>
    "#,
    );
    let scene = folder.path().join("scene.xml");
    source(
        &scene,
        "scene",
        219,
        r#"
        <environment gravity="0 0 0"/>
        <include id="probe" ownership="owned" path="component.xml" position="0 0 0.055"/>
    "#,
    );
    let prepared = Prepared::capture(&scene, &AtomicBool::new(false)).unwrap();
    let mut run = Simulation::new(prepared, RunGeneration::INITIAL).unwrap();
    let address = |id| Address {
        scope: vec![InstanceId::new("probe").unwrap()],
        object: ObjectId::new(id).unwrap(),
    };
    let ball = run.bodies[&address("ball")].body;
    let touch = address("touch");
    let snapshot = |run: &Simulation| {
        run.contact_surfaces
            .snapshot(&run.world, run.tick * 2_000_000, 2_000_000, None)
    };
    for velocity in [0., -0.1] {
        run.world.bodies[ball].set_linvel(Vector::Z * velocity, true);
        run.step().unwrap();
        assert_eq!(run.contact_truth()[&touch], 0.);
        let captured = snapshot(&run);
        assert_eq!(captured.pairs.len(), 1, "expected a predictive pair");
        let pair = &captured.pairs[0];
        assert!(!pair.touching);
        assert!(pair.separation_m > 0.004);
    }
    let mut impact = Simulation::new(run.prepared.clone(), RunGeneration::INITIAL).unwrap();
    let ball = impact.bodies[&address("ball")].body;
    impact.world.bodies[ball].set_translation(Vector::Z * 0.049, true);
    impact.world.bodies[ball].set_linvel(-Vector::Z, true);
    impact.step().unwrap();
    let captured = snapshot(&impact);
    let pair = &captured.pairs[0];
    assert_eq!(
        impact.contact_truth()[&touch],
        1.,
        "gap {}",
        pair.separation_m
    );
    assert!(pair.touching && pair.normal_impulse_ns > 0.);
}

#[test]
fn contact_sensor_samples_actual_collision_and_invalidates_at_depletion() {
    use phoxal::physical::Validity;
    let body = r#"<solid id="body" geometry="box" size="0.1 0.1 0.1" position="0 0 0.05"/>
<primary body="body"/>
<contact_sensor id="touch" body="body" period_ns="2000000" freshness_ns="6000000" power_w="0.5"/>
<battery id="cell" body="body" capacity_j="10" initial_j="1" max_w="10" voltage="12"/>
<power battery="cell"/>"#;
    let folder = tempfile::tempdir().unwrap();
    source(&folder.path().join("component.xml"), "component", 220, body);
    let scene = folder.path().join("scene.xml");
    source(
        &scene,
        "scene",
        221,
        r#"<include id="subject" ownership="owned" path="component.xml"/>"#,
    );
    let prepared = Prepared::capture(&scene, &AtomicBool::new(false)).unwrap();
    let address = Address {
        scope: vec![InstanceId::new("subject").unwrap()],
        object: phoxal::model::identity::ObjectId::new("touch").unwrap(),
    };
    let target = Address {
        object: phoxal::model::identity::ObjectId::new("body").unwrap(),
        ..address.clone()
    };
    let mut run = Simulation::new(prepared.clone(), RunGeneration::INITIAL).unwrap();
    assert!(run.observation().powered.contacts.is_empty());
    run.step().unwrap();
    assert_eq!(run.observation().powered.contacts[&address].value, None);
    assert_eq!(
        run.observation().powered.contacts[&address].validity,
        Validity::Unavailable
    );
    for _ in 0..100 {
        run.step().unwrap();
    }
    let before = run.observation();
    assert!(before.bodies[&target].contacts > 0);
    let reading = &before.powered.contacts[&address];
    assert_eq!(reading.value, Some(1.));
    assert_eq!(reading.validity, Validity::Fresh);
    assert_eq!(reading.sampled_at_ns, before.time_ns - 2_000_000);
    let cell = before.powered.batteries.keys().next().unwrap().clone();
    assert!((before.powered.batteries[&cell] - (1. - 0.5 * 0.202)).abs() < 1e-12);
    // Privileged worker-boundary storage stimulus, never available to ordinary Drivers.
    run.powered
        .observation
        .batteries
        .insert(cell.clone(), 0.001);
    run.step().unwrap();
    let depleted = run.observation();
    assert_eq!(depleted.powered.batteries[&cell], 0.);
    assert_eq!(depleted.powered.contacts[&address].value, None);
    assert_eq!(
        depleted.powered.contacts[&address].validity,
        Validity::Unpowered
    );
    assert!(
        depleted.bodies[&target].contacts > 0,
        "physical contact persists while its powered measurement is invalid"
    );
    let sampled_at = depleted.powered.contacts[&address].sampled_at_ns;
    run.step().unwrap();
    assert_eq!(
        run.observation().powered.contacts[&address].sampled_at_ns,
        sampled_at
    );
    run.powered.observation.batteries.insert(cell, 1.);
    run.step().unwrap();
    assert_eq!(run.observation().powered.contacts[&address].value, Some(1.));
    assert_eq!(
        before.powered.contacts[&address].validity,
        Validity::Fresh,
        "retained diagnostics remain immutable"
    );
    let reset = Simulation::new(prepared, RunGeneration::new(2).unwrap()).unwrap();
    assert!(reset.observation().powered.contacts.is_empty());
    let unpowered = driver_free_capture(
        &body
            .replace("<power battery=\"cell\"/>", "<power inherit=\"true\"/>")
            .replace("power_w=\"0.5\"", "power_w=\"0\""),
    )
    .unwrap();
    let mut unpowered = Simulation::new(unpowered, RunGeneration::INITIAL).unwrap();
    unpowered.step().unwrap();
    assert_eq!(
        unpowered.observation().powered.contacts[&address].validity,
        Validity::Unpowered,
        "even zero-watt sensors need a real available allocation"
    );
}

#[test]
#[ignore = "requires a provisioned managed build and runtime environment"]
fn contact_sensor_real_driver_reads_only_its_captured_sample() {
    let fixture = PoweredFixture::new();
    fixture.replace("a.xml", "initial_j=\"0.014\"", "initial_j=\"1000\"");
    fixture.replace("motor/component.xml","<primary body=\"housing\"/>",r#"<primary body="housing"/>
<contact_sensor id="touch" body="housing" period_ns="2000000" freshness_ns="6000000" power_w="0.5"/>"#);
    fixture.replace("motor/driver/src/lib.rs", "ctx.log(Level::Info,\"active\")?;",r#"let reading=physical::Bindings::default().contact_touch.read(ctx);if ctx.now_ns()>0&&(reading.validity!=phoxal::physical::Validity::Fresh||reading.value!=Some(false)){return Err(Error::Unavailable);}ctx.log(Level::Info,"contact clear")?;"#);
    let prepared = fixture.capture();
    assert!(
        prepared
            .powered
            .hosts
            .values()
            .all(|a| a.slots.iter().all(|s| s
                .metadata
                .resources
                .iter()
                .any(|r| r.kind == phoxal::driver::ResourceKind::ContactSensor)))
    );
    let mut run = Simulation::new(prepared, RunGeneration::INITIAL).unwrap();
    for _ in 0..10 {
        run.step().unwrap();
    }
    let observation = run.observation();
    assert!(
        observation.powered.host_faults.is_empty(),
        "{:?}",
        observation.powered.host_faults
    );
    assert_eq!(observation.powered.contacts.len(), 2);
    assert!(
        observation
            .powered
            .logs
            .iter()
            .all(|l| l.message == "contact clear")
    );
    assert_eq!(observation.powered.logs.len(), 4);
    let left = vec![
        InstanceId::new("robot").unwrap(),
        InstanceId::new("left").unwrap(),
    ];
    let supply = observation
        .powered
        .batteries
        .keys()
        .find(|o| o.scope.last().unwrap().as_str() == "a")
        .unwrap()
        .clone();
    run.powered
        .observation
        .batteries
        .insert(supply.clone(), 0.001);
    run.step().unwrap();
    let depleted = run.observation();
    assert!(depleted.powered.power_retired_drivers.contains(&left));
    assert_eq!(depleted.powered.host_faults.len(), 1);
    assert!(
        depleted
            .powered
            .host_faults
            .values()
            .all(|fault| fault.message.contains("Computing power"))
    );
    assert!(
        depleted
            .powered
            .contacts
            .iter()
            .filter(|(a, _)| a.scope == left)
            .all(|(_, r)| r.value.is_none() && r.validity == phoxal::physical::Validity::Unpowered)
    );
    let left_logs = depleted
        .powered
        .logs
        .iter()
        .filter(|l| l.scope == left)
        .count();
    run.powered.observation.batteries.insert(supply, 1.);
    for _ in 0..10 {
        run.step().unwrap();
    }
    let restored = run.observation();
    assert!(
        restored
            .powered
            .contacts
            .iter()
            .filter(|(a, _)| a.scope == left)
            .all(|(_, r)| r.value == Some(0.) && r.validity == phoxal::physical::Validity::Fresh)
    );
    assert_eq!(
        restored
            .powered
            .logs
            .iter()
            .filter(|l| l.scope == left)
            .count(),
        left_logs,
        "restored physical measurements cannot revive a retired Driver"
    );
    assert_eq!(restored.powered.logs.len(), depleted.powered.logs.len());
    fixture.replace("scene.xml", "ground=\"false\"", "ground=\"true\"");
    fixture.replace("motor/driver/src/lib.rs", "Some(false)", "Some(true)");
    let mut touching = Simulation::new(fixture.capture(), RunGeneration::INITIAL).unwrap();
    for _ in 0..10 {
        touching.step().unwrap();
    }
    let touching = touching.observation();
    assert!(
        touching.powered.host_faults.is_empty(),
        "{:?}",
        touching.powered.host_faults
    );
    assert!(
        touching
            .powered
            .contacts
            .values()
            .all(|r| r.value == Some(1.)),
        "actual Ground contacts must reach the typed boolean resource"
    );
    fixture.replace("scene.xml", "ground=\"true\"", "ground=\"false\"");
    fixture.replace("motor/driver/src/lib.rs", "Some(true)", "Some(false)");
    fixture.replace(
        "motor/driver/src/lib.rs",
        "physical::Bindings::default().contact_touch.read(ctx)",
        "phoxal::physical::ContactSensor::binding(\"private\").read(ctx)",
    );
    // Ignoring a fabricated-handle error must still poison the actual bounded callback.
    fixture.replace("motor/driver/src/lib.rs", "if ctx.now_ns()>0&&(reading.validity!=phoxal::physical::Validity::Fresh||reading.value!=Some(false)){return Err(Error::Unavailable);}","let _=reading;");
    let mut forged = Simulation::new(fixture.capture(), RunGeneration::INITIAL).unwrap();
    forged.step().unwrap();
    assert_eq!(forged.observation().powered.host_faults.len(), 1);
    assert!(
        forged.observation().powered.logs.is_empty(),
        "invalid callback batches must not leak staged logs"
    );
}

#[test]
fn contact_sensor_freshness_expires_on_the_completed_boundary() {
    use phoxal::physical::Validity;
    let prepared = driver_free_capture(
        r#"<solid id="body" geometry="box" size="0.1 0.1 0.1"/><primary body="body"/>
<contact_sensor id="touch" body="body" period_ns="6000000" freshness_ns="6000000" power_w="0"/>
<battery id="cell" body="body" capacity_j="1" initial_j="1" max_w="1" voltage="12"/>
<power battery="cell"/>"#,
    )
    .unwrap();
    let mut run = Simulation::new(prepared, RunGeneration::INITIAL).unwrap();
    run.step().unwrap();
    let reading = run
        .observation()
        .powered
        .contacts
        .values()
        .next()
        .unwrap()
        .clone();
    assert_eq!(reading.value, None);
    assert_eq!(reading.validity, Validity::Unavailable);
    assert_eq!(reading.sampled_at_ns, 0);
    for _ in 0..5 {
        run.step().unwrap();
    }
    let expired = run.observation();
    let reading = expired.powered.contacts.values().next().unwrap();
    assert_eq!(expired.time_ns, 12_000_000);
    assert_eq!(reading.value, None);
    assert_eq!(reading.validity, Validity::Expired);
    assert_eq!(reading.sampled_at_ns, 6_000_000);
    run.step().unwrap();
    assert_eq!(
        run.observation()
            .powered
            .contacts
            .values()
            .next()
            .unwrap()
            .value,
        Some(0.)
    );
}

#[test]
#[ignore = "requires a provisioned managed build and runtime environment"]
fn driver_log_provenance_tracks_worker_reset_and_replacement() {
    let fixture = PoweredFixture::new();
    fixture.replace("a.xml", "initial_j=\"0.014\"", "initial_j=\"1000\"");
    let prepared = fixture.capture();
    let worker = Worker::new();
    worker
        .send(Command::Adopt(
            Simulation::new(prepared.clone(), RunGeneration::INITIAL).map(Box::new),
        ))
        .unwrap();
    let first = worker.inspect().observation.unwrap().identity.clone();
    worker.send(Command::Pause(first.clone())).unwrap();
    worker.send(Command::Reset(first)).unwrap();
    let reset = worker.inspect().observation.unwrap();
    worker.send(Command::Step(reset.identity.clone())).unwrap();
    let stepped = worker.inspect().observation.unwrap();
    assert!(!stepped.powered.logs.is_empty());
    assert!(
        stepped
            .powered
            .logs
            .iter()
            .all(|l| l.execution == stepped.identity),
        "Reset logs must name the actual retained Run identity and new generation"
    );
    worker
        .send(Command::Adopt(
            Simulation::new(prepared, RunGeneration::INITIAL).map(Box::new),
        ))
        .unwrap();
    let replaced = worker.inspect().observation.unwrap();
    worker
        .send(Command::Step(replaced.identity.clone()))
        .unwrap();
    let stepped = worker.inspect().observation.unwrap();
    assert_eq!(stepped.identity.generation.get(), 3);
    assert!(
        stepped
            .powered
            .logs
            .iter()
            .all(|l| l.execution == stepped.identity),
        "replacement admission must seal the actual worker generation into provenance"
    );
}

fn imu_body() -> &'static str {
    r#"<solid id="body" geometry="sphere" radius="0.05"/><primary body="body"/>
<imu id="inertial" body="body" model="ideal" period_ns="2000000" freshness_ns="6000000" power_w="0.5"/>
<battery id="cell" body="body" capacity_j="10" initial_j="1" max_w="10" voltage="12"/>
<power battery="cell"/>"#
}
fn imu_address() -> Address {
    Address {
        scope: vec![InstanceId::new("subject").unwrap()],
        object: phoxal::model::identity::ObjectId::new("inertial").unwrap(),
    }
}
#[test]
fn imu_sampling_requires_a_qualified_model_local_solid_and_integral_period() {
    for (old, new, expected) in [
        ("model=\"ideal\"", "model=\"attitude\"", "ideal six-axis"),
        (
            "body=\"body\" model",
            "body=\"private\" model",
            "local Solid",
        ),
        (
            "period_ns=\"2000000\"",
            "period_ns=\"3000000\"",
            "IMU inertial period",
        ),
    ] {
        let error = driver_free_capture(&imu_body().replace(old, new))
            .err()
            .unwrap();
        assert!(error.contains(expected), "{error}");
    }
}
fn imu_scene_capture(body: &str, placement: &str, step_ns: u64) -> Arc<Prepared> {
    let folder = tempfile::tempdir().unwrap();
    source(&folder.path().join("component.xml"), "component", 245, body);
    let scene = folder.path().join("scene.xml");
    source(
        &scene,
        "scene",
        246,
        &format!(
            r#"<environment gravity="0 0 -9.80665" ground="false" step_ns="{step_ns}"/><include id="subject" ownership="owned" path="component.xml" {placement}</include>"#
        ),
    );
    Prepared::capture(&scene, &AtomicBool::new(false)).unwrap()
}

#[test]
fn modeled_imu_replays_the_case_seed_and_discards_samples_pending_at_power_loss() {
    use phoxal::physical::Validity;
    let source = imu_body().replace(
        r#"freshness_ns="6000000" power_w="0.5"/>"#,
        r#"freshness_ns="12000000" power_w="0.5">
          <measurement bias="0.1 0 0 0 0 0" noise="0.05 0 0 0 0 0"
            range="1 1 1 5 5 5" delay_ns="4000000"/>
        </imu>"#,
    );
    let capture = imu_scene_capture(
        &source,
        r#"placement="fixed"><anchor endpoint="primary"/>"#,
        2_000_000,
    );
    let address = imu_address();
    let replay = |seed| {
        let mut run = Simulation::with_seed(capture.clone(), RunGeneration::INITIAL, seed).unwrap();
        let mut rows = Vec::new();
        for step in 0..12 {
            run.step().unwrap();
            let observed = run.observation();
            if step < 2 {
                assert!(!observed.powered.imus.contains_key(&address));
            }
            if let Some(reading) = observed.powered.imus.get(&address)
                && let Some(value) = reading.value
            {
                assert_eq!(reading.validity, Validity::Fresh);
                assert_eq!(reading.delivered_at_ns - reading.sampled_at_ns, 4_000_000);
                assert_eq!(reading.valid_until_ns - reading.sampled_at_ns, 12_000_000);
                assert!((0.05..=0.15).contains(&value.angular_velocity[0].0));
                assert_eq!(value.specific_force[2].0, 5.);
                rows.push((reading.sampled_at_ns, value));
            }
        }
        assert!(!rows.is_empty());
        (run.identity.configuration, rows)
    };
    let first = replay(7);
    assert_eq!(first, replay(7));
    assert_ne!(first, replay(11));

    let mut run = Simulation::new(capture, RunGeneration::INITIAL).unwrap();
    run.step().unwrap();
    let cell = run
        .powered
        .observation
        .batteries
        .keys()
        .next()
        .unwrap()
        .clone();
    run.powered
        .observation
        .batteries
        .insert(cell.clone(), 0.001);
    run.step().unwrap();
    run.powered.observation.batteries.insert(cell, 1.);
    for _ in 0..2 {
        run.step().unwrap();
        assert!(run.observation().powered.imus[&address].value.is_none());
    }
    run.step().unwrap();
    let observation = run.observation();
    assert_eq!(observation.powered.imus[&address].sampled_at_ns, 4_000_000);
    assert!(observation.powered.imus[&address].value.is_some());
}
#[test]
fn imu_measures_gravity_freefall_rotated_frame_and_offset_rotation() {
    use phoxal::physical::Validity;
    let prepared = imu_scene_capture(
        imu_body(),
        r#"placement="fixed"><anchor endpoint="primary"/>"#,
        2_000_000,
    );
    let address = imu_address();
    let body_address = Address {
        object: phoxal::model::identity::ObjectId::new("body").unwrap(),
        ..address.clone()
    };
    let mut supported = Simulation::new(prepared.clone(), RunGeneration::INITIAL).unwrap();
    supported.step().unwrap();
    assert_eq!(
        supported.observation().powered.imus[&address].validity,
        Validity::Unavailable
    );
    supported.step().unwrap();
    for _ in 0..200 {
        supported.step().unwrap();
    }
    let value = supported.observation().powered.imus[&address]
        .value
        .unwrap();
    assert_eq!(value.angular_velocity.map(|v| v.0), [0.; 3]);
    assert!(
        (value.specific_force[2].0 - 9.80665).abs() < 1e-6,
        "{value:?}"
    );
    let mut fall = Simulation::new(
        imu_scene_capture(imu_body(), ">", 2_000_000),
        RunGeneration::INITIAL,
    )
    .unwrap();
    fall.step().unwrap();
    fall.step().unwrap();
    let value = fall.observation().powered.imus[&address].value.unwrap();
    assert!(
        value.specific_force.iter().all(|v| v.0.abs() < 1e-9),
        "{value:?}"
    );
    for step_ns in [100_000, 100_000_000] {
        let body = imu_body()
            .replace("period_ns=\"2000000\"", &format!("period_ns=\"{step_ns}\""))
            .replace(
                "freshness_ns=\"6000000\"",
                &format!("freshness_ns=\"{}\"", step_ns * 3),
            );
        let mut fall = Simulation::new(
            imu_scene_capture(&body, ">", step_ns),
            RunGeneration::INITIAL,
        )
        .unwrap();
        fall.step().unwrap();
        fall.step().unwrap();
        let value = fall.observation().powered.imus[&address].value.unwrap();
        assert!(
            value.specific_force.iter().all(|v| v.0.abs() < 1e-9),
            "{step_ns}: {value:?}"
        );
    }
    let rotated = imu_body().replace(
        "model=\"ideal\"",
        "model=\"ideal\" rotation=\"0 0.7071067811865475 0 0.7071067811865476\"",
    );
    let mut rotated = Simulation::new(
        driver_free_capture(&rotated).unwrap(),
        RunGeneration::INITIAL,
    )
    .unwrap();
    rotated.world.bodies[rotated.bodies[&body_address].body]
        .set_angvel(Vector::new(0., 0., 2.), true);
    rotated.step().unwrap();
    rotated.step().unwrap();
    let value = rotated.observation().powered.imus[&address].value.unwrap();
    assert!(
        (value.angular_velocity[0].0 + 2.).abs() < 1e-10,
        "{value:?}"
    );
    assert!(value.angular_velocity[1].0.abs() < 1e-10 && value.angular_velocity[2].0.abs() < 1e-10);
    let offset = imu_body().replace("model=\"ideal\"", "model=\"ideal\" position=\"0.1 0 0\"");
    let mut offset = Simulation::new(
        driver_free_capture(&offset).unwrap(),
        RunGeneration::INITIAL,
    )
    .unwrap();
    offset.world.bodies[offset.bodies[&body_address].body]
        .set_angvel(Vector::new(0., 0., 2.), true);
    offset.step().unwrap();
    offset.step().unwrap();
    let value = offset.observation().powered.imus[&address].value.unwrap();
    assert!((value.specific_force[0].0 + 0.4).abs() < 1e-4, "{value:?}");
    assert!(value.specific_force[1].0.abs() < 0.001 && value.specific_force[2].0.abs() < 1e-10);
}
#[test]
fn imu_depletion_recovery_and_freshness_follow_completed_boundaries() {
    use phoxal::physical::Validity;
    let prepared = driver_free_capture(imu_body()).unwrap();
    let address = imu_address();
    let mut run = Simulation::new(prepared.clone(), RunGeneration::INITIAL).unwrap();
    for _ in 0..3 {
        run.step().unwrap();
    }
    let retained = run.observation();
    assert_eq!(retained.powered.imus[&address].validity, Validity::Fresh);
    let cell = retained.powered.batteries.keys().next().unwrap().clone();
    assert!((retained.powered.batteries[&cell] - (1. - 0.5 * 0.006)).abs() < 1e-12);
    run.powered
        .observation
        .batteries
        .insert(cell.clone(), 0.001);
    run.step().unwrap();
    let depleted = run.observation();
    assert_eq!(depleted.powered.batteries[&cell], 0.);
    assert_eq!(
        depleted.powered.imus[&address].validity,
        Validity::Unpowered
    );
    assert!(depleted.powered.imus[&address].value.is_none());
    let sampled_at = depleted.powered.imus[&address].sampled_at_ns;
    for _ in 0..10 {
        run.step().unwrap();
    }
    assert_eq!(
        run.observation().powered.imus[&address].sampled_at_ns,
        sampled_at
    );
    run.powered.observation.batteries.insert(cell, 1.);
    run.step().unwrap();
    assert_eq!(
        run.observation().powered.imus[&address].validity,
        Validity::Fresh
    );
    assert_eq!(retained.powered.imus[&address].validity, Validity::Fresh);
    let reset = Simulation::new(prepared, RunGeneration::new(2).unwrap()).unwrap();
    assert!(reset.observation().powered.imus.is_empty());
    let mut expiry = Simulation::new(
        driver_free_capture(&imu_body().replace("period_ns=\"2000000\"", "period_ns=\"6000000\""))
            .unwrap(),
        RunGeneration::INITIAL,
    )
    .unwrap();
    for _ in 0..4 {
        expiry.step().unwrap();
    }
    assert_eq!(
        expiry.observation().powered.imus[&address].validity,
        Validity::Fresh
    );
    expiry.step().unwrap();
    expiry.step().unwrap();
    assert_eq!(
        expiry.observation().powered.imus[&address].validity,
        Validity::Expired
    );
    assert!(expiry.observation().powered.imus[&address].value.is_none());
    let mut unpowered = Simulation::new(
        driver_free_capture(
            &imu_body()
                .replace("<power battery=\"cell\"/>", "<power inherit=\"true\"/>")
                .replace("power_w=\"0.5\"", "power_w=\"0\""),
        )
        .unwrap(),
        RunGeneration::INITIAL,
    )
    .unwrap();
    unpowered.step().unwrap();
    unpowered.step().unwrap();
    assert_eq!(
        unpowered.observation().powered.imus[&address].validity,
        Validity::Unpowered
    );
}

#[test]
#[ignore = "requires a provisioned managed build and runtime environment"]
fn native_imu_driver_has_typed_samples_independent_occurrences_and_forged_handle_faults() {
    let fixture = PoweredFixture::new();
    fixture.replace("a.xml", "initial_j=\"0.014\"", "initial_j=\"1000\"");
    fixture.replace("motor/component.xml","<primary body=\"housing\"/>",r#"<primary body="housing"/>
<imu id="inertial" body="housing" model="ideal" period_ns="2000000" freshness_ns="6000000" power_w="0.5"/>"#);
    let driver = r#"let reading=physical::Bindings::default().imu_inertial.read(ctx);if ctx.now_ns()>0&&(reading.validity!=phoxal::physical::Validity::Fresh||!reading.value.is_some_and(|v|v.is_finite())){return Err(Error::Unavailable);}ctx.log(Level::Info,"imu sample")?;"#;
    fixture.replace(
        "motor/driver/src/lib.rs",
        "ctx.log(Level::Info,\"active\")?;",
        driver,
    );
    let prepared = fixture.capture();
    assert!(
        prepared
            .powered
            .hosts
            .values()
            .all(|a| a.slots.iter().all(|s| s
                .metadata
                .resources
                .iter()
                .any(|r| r.kind == phoxal::driver::ResourceKind::Imu)))
    );
    let mut run = Simulation::new(prepared, RunGeneration::INITIAL).unwrap();
    for _ in 0..10 {
        run.step().unwrap();
    }
    let before = run.observation();
    assert!(
        before.powered.host_faults.is_empty(),
        "{:?}",
        before.powered.host_faults
    );
    assert_eq!(before.powered.imus.len(), 2);
    assert_eq!(before.powered.logs.len(), 4);
    assert!(
        before
            .powered
            .logs
            .iter()
            .all(|l| l.message == "imu sample")
    );
    let left = vec![
        InstanceId::new("robot").unwrap(),
        InstanceId::new("left").unwrap(),
    ];
    let cell = run.prepared.powered.plan.power[&crate::resources::Consumer::Physical(left.clone())]
        .clone();
    run.powered.observation.batteries.insert(cell.clone(), 0.);
    run.step().unwrap();
    let lost = run.observation();
    assert!(lost.powered.imus.values().all(|reading| {
        reading.value.is_none() && reading.validity == phoxal::physical::Validity::Unpowered
    }));
    let left_logs = lost.powered.logs.iter().filter(|l| l.scope == left).count();
    run.powered.observation.batteries.insert(cell, 10.);
    for _ in 0..10 {
        run.step().unwrap();
    }
    let restored = run.observation();
    assert!(restored.powered.imus.values().all(|r| r.value.is_some()));
    assert_eq!(
        restored
            .powered
            .logs
            .iter()
            .filter(|l| l.scope == left)
            .count(),
        left_logs,
        "fresh restored samples must not resurrect retired Driver authority"
    );
    fixture.replace(
        "motor/driver/src/lib.rs",
        "physical::Bindings::default().imu_inertial.read(ctx)",
        "phoxal::physical::Imu::binding(\"private\").read(ctx)",
    );
    fixture.replace("motor/driver/src/lib.rs","if ctx.now_ns()>0&&(reading.validity!=phoxal::physical::Validity::Fresh||!reading.value.is_some_and(|v|v.is_finite())){return Err(Error::Unavailable);}","let _=reading;");
    let mut forged = Simulation::new(fixture.capture(), RunGeneration::INITIAL).unwrap();
    forged.step().unwrap();
    assert_eq!(forged.observation().powered.host_faults.len(), 1);
    assert!(forged.observation().powered.logs.is_empty());
}

fn indicator_fixture() -> PoweredFixture {
    let fixture = PoweredFixture::new();
    fixture.replace("a.xml", "initial_j=\"0.014\"", "initial_j=\"1000\"");
    fixture.replace("motor/component.xml","<primary body=\"housing\"/>",r#"<primary body="housing"/><light id="led" body="housing" model="indicator" position="0 0 0.06" color="0.1 1 0.2" power_w="0.02"/>"#);
    fixture.replace(
        "motor/component.xml",
        r#"<actuation max_torque="1" max_speed="1000" idle_w="1" max_w="4"/>"#,
        "",
    );
    fixture.replace(
        "motor/component.xml",
        r#"<encoder period_ns="2000000" freshness_ns="10000000" resolution="0.001" power_w="1"/>"#,
        "",
    );
    fixture.replace(
        "motor/driver/src/lib.rs",
        "physical::Bindings::default().joint_axle_actuation.request(ctx,Torque(0.5))",
        "physical::Bindings::default().light_led.set(ctx,true)",
    );
    fixture
}
#[test]
fn indicator_light_is_off_without_driver_and_rejects_unsupported_sensor_models() {
    let tiny = r#"<solid id="body" geometry="box" size="0.1 0.1 0.1"/><primary body="body"/><light id="led" body="body" model="indicator" color="1 0 0" power_w="5e-324"/>"#;
    let error = driver_free_capture(tiny).err().unwrap();
    assert!(
        error.contains("activity energy cannot be represented"),
        "{error}"
    );

    let body = r#"<solid id="body" geometry="box" size="0.1 0.1 0.1"/><primary body="body"/><light id="led" body="body" model="indicator" color="1 0 0" power_w="0.02"/><battery id="cell" body="body" capacity_j="10" initial_j="1" max_w="1" voltage="12"/><power battery="cell"/>"#;
    let mut run =
        Simulation::new(driver_free_capture(body).unwrap(), RunGeneration::INITIAL).unwrap();
    for _ in 0..10 {
        run.step().unwrap();
    }
    let obs = run.observation();
    let light = obs.powered.lights.values().next().unwrap();
    assert!(!light.current_on && light.powered && !light.request_active);
    assert_eq!(light.energy_j, 0.);
    assert_eq!(obs.powered.batteries.values().next().copied(), Some(1.));
    let error = driver_free_capture(&body.replace("model=\"indicator\"", "model=\"illumination\""))
        .err()
        .unwrap();
    assert!(
        error.contains("LightSensor models are unavailable"),
        "{error}"
    );
}
#[test]
#[ignore = "requires a provisioned managed build and runtime environment"]
fn indicator_light_real_guest_energy_depletion_and_restore_cannot_revive_stale_output() {
    let fixture = indicator_fixture();
    let prepared = fixture.capture();
    assert!(prepared.powered.hosts.values().all(|a| {
        a.slots.iter().all(|s| {
            s.metadata.resources.len() == 2
                && s.metadata.resources[0].kind == phoxal::driver::ResourceKind::Light
        })
    }));
    let mut run = Simulation::new(prepared.clone(), RunGeneration::INITIAL).unwrap();
    for _ in 0..3 {
        run.step().unwrap();
    }
    let obs = run.observation();
    assert!(
        obs.powered.host_faults.is_empty(),
        "{:?}",
        obs.powered.host_faults
    );
    assert!(
        obs.powered.efforts.is_empty(),
        "Light must not masquerade as a Joint effort observation"
    );
    assert_eq!(obs.powered.lights.len(), 2);
    assert!(
        obs.powered
            .lights
            .values()
            .all(|o| o.current_on && o.request_active && o.mean_output == 1.)
    );
    let left = vec![
        InstanceId::new("robot").unwrap(),
        InstanceId::new("left").unwrap(),
    ];
    let cell = run.prepared.powered.plan.power[&crate::resources::Consumer::Physical(left.clone())]
        .clone();
    assert!(
        (obs.powered.batteries[&cell] - (1000. - (0.25 + 2. * 0.02) * 0.006 - 0.0004)).abs()
            < 1e-10
    );
    run.powered
        .observation
        .batteries
        .insert(cell.clone(), 0.00052);
    run.step().unwrap();
    let depleted = run.observation();
    let left_output = depleted
        .powered
        .lights
        .iter()
        .find(|(a, _)| a.scope == left)
        .unwrap()
        .1;
    assert_eq!(left_output.requested_on, Some(true));
    assert!((left_output.mean_output - 0.5).abs() < 1e-12);
    assert!((left_output.energy_j - 0.00002).abs() < 1e-14);
    assert!(!left_output.current_on && !left_output.request_active && !left_output.powered);
    assert_eq!(depleted.powered.batteries[&cell], 0.);
    assert!(
        depleted
            .powered
            .lights
            .iter()
            .filter(|(a, _)| a.scope != left)
            .all(|(_, output)| !output.current_on && output.energy_j.abs() < 1e-14)
    );
    run.powered.observation.batteries.insert(cell, 1.);
    for _ in 0..10 {
        run.step().unwrap();
    }
    let restored = run.observation();
    assert!(
        restored
            .powered
            .lights
            .iter()
            .filter(|(a, _)| a.scope == left)
            .all(|(_, o)| o.powered && !o.current_on && !o.request_active && o.energy_j == 0.)
    );
    assert!(
        restored
            .powered
            .lights
            .iter()
            .filter(|(a, _)| a.scope != left)
            .all(|(_, output)| output.powered && !output.current_on && output.energy_j == 0.)
    );
    let mut reset = Simulation::new(prepared, RunGeneration::new(2).unwrap()).unwrap();
    assert!(reset.observation().powered.lights.is_empty());
    reset.step().unwrap();
    assert!(
        reset
            .observation()
            .powered
            .lights
            .values()
            .all(|o| o.current_on)
    );
    reset.powered.retire("qualification fault");
    assert!(
        reset
            .observation()
            .powered
            .lights
            .values()
            .all(|o| !o.current_on && !o.request_active)
    );
    assert!(
        obs.powered.lights.values().all(|o| o.current_on),
        "retained interval observations stay immutable"
    );
}
#[test]
#[ignore = "requires a provisioned managed build and runtime environment"]
fn indicator_light_requests_inside_a_step_fund_only_until_their_deadline() {
    let fixture = indicator_fixture();
    fixture.replace(
        "motor/driver/src/lib.rs",
        "physical::Bindings::default().light_led.set(ctx,true)",
        "if ctx.now_ns() == 0 { physical::Bindings::default().light_led.set_until(ctx, true, core::time::Duration::from_millis(1)) } else { Ok(()) }",
    );
    let mut run = Simulation::new(fixture.capture(), RunGeneration::INITIAL).unwrap();
    run.step().unwrap();
    let pulse = run.observation();
    assert_eq!(pulse.time_ns, 2_000_000);
    assert!(pulse.powered.host_faults.is_empty());
    assert_eq!(pulse.powered.lights.len(), 2);
    for output in pulse.powered.lights.values() {
        assert_eq!(output.requested_on, Some(true));
        assert_eq!(output.valid_until_ns, 1_000_000);
        assert!(!output.request_active && !output.current_on);
        assert!((output.mean_output - 0.5).abs() < 1e-12);
        assert!((output.energy_j - 0.00002).abs() < 1e-14);
    }

    run.step().unwrap();
    let expired = run.observation();
    assert_eq!(expired.time_ns, 4_000_000);
    assert!(expired.powered.lights.values().all(|output| {
        output.requested_on.is_none()
            && !output.request_active
            && !output.current_on
            && output.mean_output == 0.
            && output.energy_j == 0.
    }));
}

#[test]
#[ignore = "requires a provisioned managed build and runtime environment"]
fn indicator_light_off_expiry_host_fault_and_stop_retire_output_without_erasing_interval_work() {
    let fixture = indicator_fixture();
    fixture.replace("motor/driver/src/lib.rs","physical::Bindings::default().light_led.set(ctx,true)","if ctx.now_ns()<10000000 {physical::Bindings::default().light_led.set(ctx,true)} else {Ok(())}");
    let mut run = Simulation::new(fixture.capture(), RunGeneration::INITIAL).unwrap();
    run.step().unwrap();
    assert!(
        run.observation()
            .powered
            .lights
            .values()
            .all(|o| o.current_on)
    );
    for _ in 0..4 {
        run.step().unwrap();
    }
    let last_funded = run.observation();
    assert_eq!(last_funded.time_ns, 10_000_000);
    assert_eq!(last_funded.powered.lights.len(), 2);
    assert!(last_funded.powered.lights.values().all(|o| {
        o.current_on
            && !o.request_active
            && o.started_at_ns + o.duration_ns == last_funded.time_ns
            && o.valid_until_ns == last_funded.time_ns
            && o.mean_output == 1.
            && o.energy_j > 0.
    }));

    run.step().unwrap();
    let expired = run.observation();
    assert_eq!(expired.time_ns, 12_000_000);
    assert!(expired.powered.lights.values().all(|o| {
        !o.current_on && !o.request_active && o.mean_output == 0. && o.energy_j == 0.
    }));
    fixture.replace("motor/driver/src/lib.rs","if ctx.now_ns()<10000000 {physical::Bindings::default().light_led.set(ctx,true)} else {Ok(())}","physical::Bindings::default().light_led.set(ctx,ctx.now_ns()<10000000)");
    let mut off = Simulation::new(fixture.capture(), RunGeneration::INITIAL).unwrap();
    for _ in 0..6 {
        off.step().unwrap();
    }
    assert!(
        off.observation()
            .powered
            .lights
            .values()
            .all(|o| !o.current_on
                && o.request_active
                && o.requested_on == Some(false)
                && o.energy_j == 0.)
    );
    fixture.replace(
        "motor/driver/src/lib.rs",
        "physical::Bindings::default().light_led.set(ctx,ctx.now_ns()<10000000)",
        "physical::Bindings::default().light_led.set(ctx,true)",
    );
    let mut stopped = Some(Simulation::new(fixture.capture(), RunGeneration::INITIAL).unwrap());
    for _ in 0..5 {
        stopped.as_mut().unwrap().step().unwrap();
    }
    let before_stop = stopped.as_ref().unwrap().observation();
    assert_eq!(before_stop.time_ns, 10_000_000);
    assert!(before_stop.powered.lights.values().all(|output| {
        output.current_on && !output.request_active && output.valid_until_ns == before_stop.time_ns
    }));
    let mut state = Readout::default();
    let mut handled = 0;
    assert!(observe_stop(
        &AtomicU64::new(1),
        &mut handled,
        &mut stopped,
        &mut state
    ));
    assert!(stopped.is_none());
    assert!(
        state
            .observation
            .unwrap()
            .powered
            .lights
            .values()
            .all(|o| !o.current_on && !o.request_active && o.mean_output == 1. && o.energy_j > 0.)
    );
    fixture.replace(
        "motor/driver/src/lib.rs",
        "physical::Bindings::default().light_led.set(ctx,true)",
        "{let _=phoxal::physical::Light::binding(\"private\").set(ctx,true);Ok(())}",
    );
    let mut forged = Simulation::new(fixture.capture(), RunGeneration::INITIAL).unwrap();
    forged.step().unwrap();
    let obs = forged.observation();
    assert_eq!(obs.powered.host_faults.len(), 1);
    assert!(obs.powered.logs.is_empty());
    assert!(
        obs.powered
            .lights
            .values()
            .all(|o| !o.current_on && o.energy_j == 0.)
    );
}

#[test]
#[ignore = "requires a provisioned managed build and runtime environment"]
fn indicator_lights_share_one_canonical_residual_budget_after_fixed_sensor_loads() {
    let fixture = indicator_fixture();
    fixture.replace("motor/component.xml","<primary body=\"housing\"/>",r#"<primary body="housing"/><contact_sensor id="touch" body="housing" period_ns="2000000" freshness_ns="6000000" power_w="0.01"/><light id="second" body="housing" model="indicator" color="1 0 0" power_w="0.02"/>"#);
    fixture.replace("motor/driver/src/lib.rs","physical::Bindings::default().light_led.set(ctx,true)","{physical::Bindings::default().light_led.set(ctx,true)?;physical::Bindings::default().light_second.set(ctx,true)}");
    fixture.replace("a.xml", "initial_j=\"1000\"", "initial_j=\"0.001\"");
    let mut run = Simulation::new(fixture.capture(), RunGeneration::INITIAL).unwrap();
    run.step().unwrap();
    let obs = run.observation();
    let left = vec![
        InstanceId::new("robot").unwrap(),
        InstanceId::new("left").unwrap(),
    ];
    let lights = obs
        .powered
        .lights
        .iter()
        .filter(|(a, _)| a.scope == left)
        .map(|(_, o)| o)
        .collect::<Vec<_>>();
    assert_eq!(lights.len(), 2);
    assert!((lights.iter().map(|o| o.energy_j).sum::<f64>() - 0.00006).abs() < 1e-15);
    let mut fractions = lights.iter().map(|o| o.mean_output).collect::<Vec<_>>();
    fractions.sort_by(f64::total_cmp);
    assert!((fractions[0] - 0.5).abs() < 1e-12 && (fractions[1] - 1.).abs() < 1e-12);
    assert!(lights.iter().all(|o| !o.current_on));
    assert!(obs.powered.batteries.values().all(|j| *j >= 0.));
    assert!(
        obs.powered
            .contacts
            .iter()
            .filter(|(a, _)| a.scope == left)
            .all(|(_, r)| r.value.is_none() && r.validity == phoxal::physical::Validity::Unpowered)
    );
}

#[test]
#[ignore = "requires a provisioned managed build and runtime environment"]
fn real_drivers_observe_the_owning_system_battery_and_react_to_low_charge() {
    let fixture = PoweredFixture::new();
    fixture.replace(
        "motor/driver/src/lib.rs",
        r#"ctx.log(Level::Info,"active")?;physical::Bindings::default().joint_axle_actuation.request(ctx,Torque(0.5))"#,
        r#"let bindings = physical::Bindings::default();
let reading = bindings.battery.read(ctx);
let battery = reading.value.ok_or(Error::Unavailable)?;
if reading.sampled_at_ns != ctx.now_ns() || battery.capacity_j != 1000. {
    return Err(Error::InvalidFrame);
}
if ctx.now_ns() > 0 && battery.consumption_w <= 0. {
    return Err(Error::InvalidFrame);
}
let torque = if battery.charge_fraction < 0.2 {
    ctx.log(Level::Warning, "Low charge")?;
    0.
} else {
    0.5
};
bindings.joint_axle_actuation.request(ctx, Torque(torque))"#,
    );
    fixture.replace("a.xml", r#"initial_j="0.014""#, r#"initial_j="100""#);
    let mut run = Simulation::new(fixture.capture(), RunGeneration::INITIAL).unwrap();
    for _ in 0..12 {
        run.step().unwrap();
    }
    let observation = run.observation();
    assert!(observation.powered.host_faults.is_empty());
    assert_eq!(observation.powered.batteries.len(), 1);
    for name in ["left", "right"] {
        assert!(observation.powered.logs.iter().any(|record| {
            record.scope.last().unwrap().as_str() == name && record.message == "Low charge"
        }));
    }
    assert!(
        observation
            .actuation
            .values()
            .all(|step| step.applied_effort == 0.)
    );
}

#[test]
fn stalled_ideal_motor_debits_effort_losses_without_mechanical_work() {
    let funded = effort_impulse(
        0.5,
        0.,
        0.,
        10.,
        MotorPower {
            available_j: 10.,
            efficiency: 1.,
            stall_loss_j: 4.,
            stall_impulse: 1.,
        },
    )
    .unwrap();
    assert_eq!(funded.work_j, 0.);
    assert_eq!(funded.electrical_j, 1.);
    assert_eq!(funded.impulse, 0.5);
}

#[test]
fn manual_room_keeps_selected_batteries_and_external_supplies_per_participant() {
    use crate::resources::Consumer;
    let folder = tempfile::tempdir().unwrap();
    let sensor = r#"<solid id="body" geometry="box" size="0.1 0.1 0.1"/><primary body="body"/>
<contact_sensor id="touch" body="body" period_ns="2000000" freshness_ns="6000000" power_w="1"/>"#;
    let battery = r#"<battery id="cell" body="body" capacity_j="1" initial_j="0.001" max_w="2" voltage="12"/>"#;
    let selected = format!(
        r#"{sensor}{battery}
<battery id="reserve" body="body" capacity_j="3" initial_j="3" max_w="2" voltage="12"/>
<power battery="cell"/>"#
    );
    source(
        &folder.path().join("selected.xml"),
        "component",
        1,
        &selected,
    );
    source(
        &folder.path().join("powered.xml"),
        "component",
        2,
        &format!("{sensor}{battery}"),
    );
    source(&folder.path().join("bare.xml"), "component", 3, sensor);
    for (name, id) in [("powered", 4), ("bare", 5)] {
        source(
            &folder.path().join(format!("robot-{name}.xml")),
            "component",
            id,
            &format!(
                r#"<include id="part" ownership="owned" path="{name}.xml"/><primary child="part"/>"#
            ),
        );
    }
    let scene = folder.path().join("scene.xml");
    source(
        &scene,
        "scene",
        6,
        r#"
<include id="selected" ownership="owned" path="selected.xml"/>
<include id="powered" ownership="owned" path="robot-powered.xml" position="1 0 0"/>
<include id="bare" ownership="owned" path="robot-bare.xml" position="2 0 0"/>"#,
    );
    let root = crate::resolution::resolve(&scene).unwrap();
    root.require_valid().unwrap();
    let plan = crate::resources::Plan::devices(&root, 2_000_000);
    assert!(plan.issues.is_empty(), "{:?}", plan.issues);
    let load = |path: &str| {
        Consumer::Physical(
            path.split('/')
                .map(|s| InstanceId::new(s).unwrap())
                .collect(),
        )
    };
    for name in ["selected", "powered/part"] {
        let consumer = load(name);
        let supply = &plan.power[&consumer];
        assert_eq!(supply.capability.as_str(), "cell");
        assert_eq!(Some(&supply.scope), consumer.simulation_scope());
        assert!(!plan.has_external_power(&consumer));
    }
    assert!(plan.has_external_power(&load("bare/part")));
    assert!(!plan.power.contains_key(&load("bare/part")));
    let programmed = crate::resources::Plan::resolve(&root, 2_000_000);
    assert!(!programmed.has_external_power(&load("bare/part")));
}
