use super::*;
use crate::resolution;
use crate::run::{Observation, Prepared};
use phoxal::model::identity::{DefinitionUid, RunGeneration};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;
struct Fixture {
    directory: tempfile::TempDir,
}
impl Fixture {
    fn new() -> Self {
        let result = Self {
            directory: tempfile::tempdir().unwrap(),
        };
        result.put("dock.xml","component",214,r#"
<solid id="body" geometry="box" size="0.01 0.01 0.01"/><primary body="body"/>
<battery id="cell" body="body" capacity_j="20" initial_j="10" max_w="5" voltage="12"/>
<charge_port id="dock" body="body" battery="cell" role="source" max_w="4" reach="0.03" alignment="0.1" max_speed="0.02" position="0 0 0.05"/>"#);
        result.put("receiver.xml","component",215,r#"
<solid id="body" geometry="box" size="0.01 0.01 0.01"/><primary body="body"/>
<battery id="cell" body="body" capacity_j="20" initial_j="0" max_w="5" voltage="12"/>
<charge_port id="socket" body="body" battery="cell" role="receiver" max_w="3" reach="0.03" alignment="0.1" max_speed="0.02" position="0 0 -0.05" rotation="1 0 0 0"/>"#);
        result.put(
            "scene.xml",
            "scene",
            216,
            r#"<environment gravity="0 0 0" ground="false"/>
<include id="dock" ownership="owned" path="dock.xml"/>
<include id="receiver" ownership="owned" path="receiver.xml" position="0 0 0.12"/>"#,
        );
        result
    }
    fn put(&self, path: &str, kind: &str, id: u8, body: &str) {
        std::fs::write(
            self.directory.path().join(path),
            format!(
                "<{kind} schema=\"1\" uid=\"{}\" name=\"Dock qualification\">{body}</{kind}>",
                DefinitionUid::from_bytes([id; 16]).unwrap()
            ),
        )
        .unwrap();
    }
    fn replace(&self, path: &str, from: &str, to: &str) {
        let path = self.directory.path().join(path);
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains(from));
        std::fs::write(path, text.replace(from, to)).unwrap();
    }
    fn capture(&self) -> Arc<Prepared> {
        Prepared::capture(
            &self.directory.path().join("scene.xml"),
            &AtomicBool::new(false),
        )
        .unwrap()
    }
    fn run(&self) -> Simulation {
        Simulation::new(self.capture(), RunGeneration::INITIAL).unwrap()
    }
}
fn charge(observation: &Observation) -> f64 {
    observation
        .powered
        .batteries
        .iter()
        .find(|(o, _)| o.scope[0].as_str() == "receiver")
        .unwrap()
        .1
        .to_owned()
}

#[test]
fn explicit_dock_ports_transfer_bounded_energy_without_a_driver_or_scene_wiring() {
    let fixture = Fixture::new();
    let prepared = fixture.capture();
    assert!(prepared.powered.hosts.is_empty());
    assert!(prepared.powered.plan.power.is_empty());
    let mut run = Simulation::new(prepared, RunGeneration::INITIAL).unwrap();
    let mut received = 0.;
    let mut drawn = 0.;
    for _ in 0..500 {
        run.step().unwrap();
        let observation = run.observation();
        let receiver = observation
            .charging
            .iter()
            .find(|(a, _)| a.scope[0].as_str() == "receiver")
            .unwrap()
            .1;
        assert!(receiver.received_j > 0. && receiver.received_j <= 0.006);
        assert!(receiver.drawn_j >= receiver.received_j && receiver.drawn_j <= 0.006);
        assert_eq!(receiver.peer.as_ref().unwrap().scope[0].as_str(), "dock");
        assert_eq!(
            receiver.started_at_ns + receiver.duration_ns,
            observation.time_ns
        );
        received += receiver.received_j;
        drawn += receiver.drawn_j;
        for (origin, energy) in &observation.powered.battery_steps {
            assert_eq!(
                energy.started_at_ns + energy.duration_ns,
                observation.time_ns
            );
            assert_eq!(
                energy.consumed_j, 0.,
                "dock transfers are separate from powered load debit"
            );
            let delta = if origin.scope[0].as_str() == "receiver" {
                receiver.received_j
            } else {
                -receiver.drawn_j
            };
            assert!(
                (energy.stored_before_j + delta - observation.powered.batteries[origin]).abs()
                    < 1e-12
            );
        }
        assert!(observation.powered.batteries.values().sum::<f64>() <= 10. + 1e-14);
    }
    let observation = run.observation();
    assert!((charge(&observation) - 3.).abs() < 1e-10);
    assert!((received - 3.).abs() < 1e-10);
    assert!((drawn - received).abs() < 1e-10);
    let no_interface = Fixture::new();
    no_interface.replace("receiver.xml","<charge_port id=\"socket\" body=\"body\" battery=\"cell\" role=\"receiver\" max_w=\"3\" reach=\"0.03\" alignment=\"0.1\" max_speed=\"0.02\" position=\"0 0 -0.05\" rotation=\"1 0 0 0\"/>","");
    let mut inert = no_interface.run();
    inert.step().unwrap();
    assert_eq!(charge(&inert.observation()), 0.);
}
#[test]
fn dock_requires_reach_alignment_approach_voltage_and_bounded_relative_speed() {
    for (path, from, to, expected) in [
        ("scene.xml", "0 0 0.12", "0 0 0.2", "reach"),
        ("scene.xml", "0 0 0.12", "0 0 0.08", "front"),
        (
            "receiver.xml",
            "rotation=\"1 0 0 0\"",
            "rotation=\"0 0 0 1\"",
            "normals",
        ),
        (
            "receiver.xml",
            "voltage=\"12\"",
            "voltage=\"24\"",
            "voltages",
        ),
    ] {
        let fixture = Fixture::new();
        fixture.replace(path, from, to);
        let mut run = fixture.run();
        run.step().unwrap();
        assert_eq!(charge(&run.observation()), 0.);
        assert!(
            run.observation()
                .charging
                .values()
                .all(|s| s.status.contains(expected)),
            "{expected}: {:?}",
            run.observation().charging
        );
    }
    let fixture = Fixture::new();
    let mut run = fixture.run();
    let body = run
        .bodies
        .iter()
        .find(|(a, _)| a.scope[0].as_str() == "receiver")
        .unwrap()
        .1
        .body;
    run.world.bodies[body].set_linvel(Vector::X * 0.03, true);
    run.step().unwrap();
    assert_eq!(charge(&run.observation()), 0.);
    assert!(
        run.observation()
            .charging
            .values()
            .all(|s| s.status.contains("speed"))
    );
}
#[test]
fn ambiguous_dock_ports_do_not_choose_an_invisible_connection() {
    let fixture = Fixture::new();
    fixture.replace("scene.xml","</scene>","<include id=\"other\" ownership=\"owned\" path=\"receiver.xml\" position=\"0.02 0 0.12\"/></scene>");
    let mut run = fixture.run();
    run.step().unwrap();
    let observation = run.observation();
    assert!(
        observation
            .charging
            .values()
            .all(|s| s.received_j == 0. && s.peer.is_none() && s.status.contains("ambiguous"))
    );
    assert_eq!(charge(&observation), 0.);
}
#[test]
fn charging_stops_at_storage_and_source_output_limits_without_negative_energy() {
    for (path, from, to, expected) in [
        ("dock.xml", "initial_j=\"10\"", "initial_j=\"0.001\"", 0.001),
        ("dock.xml", "max_w=\"5\"", "max_w=\"0.1\"", 0.0002),
        (
            "receiver.xml",
            "capacity_j=\"20\"",
            "capacity_j=\"0.001\"",
            0.001,
        ),
    ] {
        let fixture = Fixture::new();
        fixture.replace(path, from, to);
        let mut run = fixture.run();
        run.step().unwrap();
        assert!((charge(&run.observation()) - expected).abs() < 1e-12);
        assert!(
            run.observation()
                .powered
                .batteries
                .values()
                .all(|j| *j >= 0.)
        );
        if expected == 0.001 {
            run.step().unwrap();
            assert!((charge(&run.observation()) - expected).abs() < 1e-12);
        }
    }
}
#[test]
fn charging_is_logical_and_captured_and_does_not_spend_its_source_idle_reservation() {
    let fixture = Fixture::new();
    fixture.replace(
        "dock.xml",
        "</component>",
        "<computing id=\"cpu\" body=\"body\" profile=\"phoxal.virtual.v1\"/></component>",
    );
    fixture.replace("dock.xml", "max_w=\"5\"", "max_w=\"0.5\"");
    let captured = fixture.capture();
    let mut runs = Vec::new();
    for paced in [false, true] {
        let mut run = Simulation::new(captured.clone(), RunGeneration::INITIAL).unwrap();
        for _ in 0..100 {
            run.step().unwrap();
            if paced {
                std::thread::sleep(Duration::from_micros(20));
            }
        }
        runs.push(run.observation());
    }
    assert_eq!(runs[0].powered.batteries, runs[1].powered.batteries);
    assert!(
        (charge(&runs[0]) - 0.05).abs() < 1e-10,
        "only 0.25 W remains for charging after 0.25 W idle"
    );
    assert!((runs[0].powered.batteries.values().sum::<f64>() - 9.95).abs() < 1e-10);
    fixture.replace("receiver.xml", "role=\"receiver\"", "role=\"source\"");
    let mut reset = Simulation::new(captured, RunGeneration::new(2).unwrap()).unwrap();
    assert!(reset.observation().charging.is_empty());
    reset.step().unwrap();
    assert!(charge(&reset.observation()) > 0.);
    let mut replacement = fixture.run();
    replacement.step().unwrap();
    assert_eq!(charge(&replacement.observation()), 0.);
}
#[test]
fn a_tiny_unrepresentable_transfer_cannot_create_energy() {
    let fixture = Fixture::new();
    fixture.replace(
        "dock.xml",
        "capacity_j=\"20\" initial_j=\"10\"",
        "capacity_j=\"1e20\" initial_j=\"1e20\"",
    );
    let mut run = fixture.run();
    run.step().unwrap();
    assert_eq!(charge(&run.observation()), 0.);
    assert!(
        run.observation()
            .charging
            .values()
            .all(|s| s.status.contains("numeric resolution"))
    );
}

#[test]
fn dock_requires_both_boundary_poses_and_never_bills_a_passing_approach() {
    for (start, speed, arriving) in [("0 0 0.13001", -0.01, true), ("0 0 0.12999", 0.01, false)] {
        let fixture = Fixture::new();
        fixture.replace("scene.xml", "0 0 0.12", start);
        let mut run = fixture.run();
        let body = run
            .bodies
            .iter()
            .find(|(a, _)| a.scope[0].as_str() == "receiver")
            .unwrap()
            .1
            .body;
        run.world.bodies[body].set_linvel(Vector::Z * speed, true);
        run.step().unwrap();
        assert_eq!(charge(&run.observation()), 0.);
        if arriving {
            assert!(
                run.observation()
                    .charging
                    .values()
                    .all(|s| s.status.contains("both step boundaries"))
            );
            run.step().unwrap();
            assert!(charge(&run.observation()) > 0.);
        }
    }
}
#[test]
fn dock_rates_agree_across_qualified_step_sizes_and_reused_sources_are_independent() {
    let mut storage = Vec::new();
    for step_ns in [1_000_000, 2_000_000, 100_000_000] {
        let fixture = Fixture::new();
        fixture.replace(
            "scene.xml",
            "ground=\"false\"",
            &format!("ground=\"false\" step_ns=\"{step_ns}\""),
        );
        let mut run = fixture.run();
        for _ in 0..200_000_000 / step_ns {
            run.step().unwrap();
        }
        storage.push(charge(&run.observation()));
    }
    assert!(
        storage.iter().all(|j| (*j - 0.6).abs() < 1e-10),
        "{storage:?}"
    );
    let fixture = Fixture::new();
    fixture.replace("scene.xml","</scene>","<include id=\"dock2\" ownership=\"owned\" path=\"dock.xml\" position=\"1 0 0\"/><include id=\"receiver2\" ownership=\"owned\" path=\"receiver.xml\" position=\"1 0 0.12\"/></scene>");
    let mut run = fixture.run();
    assert_eq!(run.prepared.powered.plan.batteries.len(), 4);
    run.step().unwrap();
    let observation = run.observation();
    assert_eq!(observation.charging.len(), 4);
    assert!(
        observation
            .charging
            .values()
            .all(|s| s.received_j > 0. && s.received_j <= 0.006)
    );
    assert!((observation.powered.batteries.values().sum::<f64>() - 20.).abs() < 1e-12);
}
#[test]
fn a_scene_rejects_more_than_the_bounded_physical_dock_catalog() {
    let fixture = Fixture::new();
    let mut component =
        "<power inherit=\"true\"/><solid id=\"body\" geometry=\"box\" size=\"0.01 0.01 0.01\"/><primary body=\"body\"/>"
            .to_owned();
    for i in 0..257 {
        component.push_str(&format!("<battery id=\"b{i}\" body=\"body\" capacity_j=\"1\" initial_j=\"1\" max_w=\"1\" voltage=\"12\"/><charge_port id=\"p{i}\" body=\"body\" battery=\"b{i}\" role=\"source\" max_w=\"1\" reach=\"0.01\"/>"));
    }
    fixture.put("dock.xml", "component", 214, &component);
    let error = Prepared::capture(
        &fixture.directory.path().join("scene.xml"),
        &AtomicBool::new(false),
    )
    .err()
    .expect("dock matching work must remain bounded");
    assert!(error.contains("256 physical dock ports"), "{error}");
}

fn composed_storage_fixture() -> Fixture {
    let fixture = Fixture::new();
    fixture.put("receiver.xml","component",217,r#"<solid id="body" geometry="box" size="0.01 0.01 0.01"/><primary body="body"/>
<charge_port id="socket" body="body" storage="integrated" role="receiver" max_w="3" reach="0.03" alignment="0.1" max_speed="0.02" position="0 0 -0.05" rotation="1 0 0 0"/>
<requirement id="storage" kind="charging_storage" target="socket.storage"/>"#);
    fixture.put(
        "battery.xml",
        "component",
        218,
        r#"<solid id="body" geometry="box" size="0.01 0.01 0.01"/><primary body="body"/>
<battery id="cell" body="body" capacity_j="20" initial_j="0" max_w="5" voltage="12"/>
<provider id="storage" kind="charging_storage" target="cell.storage"/>
"#,
    );
    fixture.put(
        "electronics.xml",
        "component",
        219,
        r#"<include id="battery" ownership="owned" path="battery.xml"/><primary child="battery"/>"#,
    );
    fixture.put(
        "rover.xml",
        "system",
        220,
        r#"<include id="chassis" ownership="owned" path="receiver.xml"/>
<include id="electronics" ownership="owned" path="electronics.xml" position="0.2 0 0"/>
<attachment id="ce" a="chassis.solid:body" b="electronics.battery.solid:body" frame_a="0.2 0 0"/>
<assign requirement="chassis.storage" provider="electronics/battery.storage"/>"#,
    );
    fixture.replace(
        "scene.xml",
        "id=\"receiver\" ownership=\"owned\" path=\"receiver.xml\"",
        "id=\"receiver\" ownership=\"owned\" path=\"rover.xml\"",
    );
    fixture
}
#[test]
fn chassis_dock_charges_the_canonical_nested_electronics_battery() {
    let fixture = composed_storage_fixture();
    let prepared = fixture.capture();
    assert!(prepared.powered.hosts.is_empty());
    assert_eq!(prepared.powered.plan.batteries.len(), 2);
    let mut run = Simulation::new(prepared, RunGeneration::INITIAL).unwrap();
    for _ in 0..100 {
        run.step().unwrap();
    }
    let observation = run.observation();
    let (battery, stored) = observation
        .powered
        .batteries
        .iter()
        .find(|(o, _)| o.scope[0].as_str() == "receiver")
        .unwrap();
    assert_eq!(
        battery.scope.iter().map(|i| i.as_str()).collect::<Vec<_>>(),
        ["receiver", "electronics", "battery"]
    );
    assert_eq!(battery.capability.as_str(), "cell");
    assert!((*stored - 0.6).abs() < 1e-12);
    assert!((observation.powered.batteries.values().sum::<f64>() - 10.).abs() < 1e-12);
    assert!(
        observation
            .charging
            .iter()
            .any(|(a, s)| a.scope.last().unwrap().as_str() == "chassis" && s.received_j > 0.)
    );
}

#[test]
fn integrated_charging_storage_keeps_aliases_types_and_scene_boundaries_explicit() {
    let fixture = composed_storage_fixture();
    let first = fixture.capture();
    let expected = first.powered.plan.charging_storage.clone();
    fixture.replace(
        "battery.xml",
        "<provider id=\"storage\"",
        "<provider id=\"storage_alias\"",
    );
    fixture.replace(
        "rover.xml",
        "provider=\"electronics/battery.storage\"",
        "provider=\"electronics/battery.storage_alias\"",
    );
    let alias = fixture.capture();
    assert_eq!(
        alias.powered.plan.charging_storage, expected,
        "renaming the provider keeps the canonical Battery"
    );
    assert_eq!(alias.powered.plan.batteries.len(), 2);
    assert!(
        alias.powered.plan.power.is_empty(),
        "storage assignment is not an electrical allocation"
    );
    let endpoint = alias
        .powered
        .plan
        .charging_storage
        .iter()
        .find(|(p, _)| p.scope.last().is_some_and(|s| s.as_str() == "chassis"))
        .unwrap();
    assert_eq!(
        endpoint
            .1
            .scope
            .iter()
            .map(|s| s.as_str())
            .collect::<Vec<_>>(),
        ["receiver", "electronics", "battery"]
    );
    let bad = |fixture: &Fixture| {
        Prepared::capture(
            &fixture.directory.path().join("scene.xml"),
            &AtomicBool::new(false),
        )
        .err()
        .expect("invalid storage integration must refuse capture")
    };
    let missing = composed_storage_fixture();
    missing.replace(
        "rover.xml",
        "<assign requirement=\"chassis.storage\" provider=\"electronics/battery.storage\"/>",
        "",
    );
    assert!(bad(&missing).contains("explicit charging-storage assignment"));
    let wrong = composed_storage_fixture();
    wrong.replace(
        "battery.xml",
        "kind=\"charging_storage\" target=\"cell.storage\"",
        "kind=\"execution\" target=\"cell.storage\"",
    );
    assert!(bad(&wrong).contains("Execution aliases are unsupported"));
    let private = composed_storage_fixture();
    private.replace(
        "rover.xml",
        "electronics/battery.storage",
        "electronics.battery.storage",
    );
    assert!(bad(&private).contains("private descendant"));
    let duplicated = composed_storage_fixture();
    duplicated.replace("receiver.xml","<requirement id=\"storage\" kind=\"charging_storage\" target=\"socket.storage\"/>","<requirement id=\"storage\" kind=\"charging_storage\" target=\"socket.storage\"/><requirement id=\"copy\" kind=\"charging_storage\" target=\"socket.storage\"/>");
    duplicated.replace(
        "rover.xml",
        "</system>",
        "<assign requirement=\"chassis.copy\" provider=\"electronics/battery.storage\"/></system>",
    );
    assert!(bad(&duplicated).contains("already allocated"));
    let scene = composed_storage_fixture();
    scene.put(
        "scene.xml",
        "scene",
        221,
        r#"<environment gravity="0 0 0" ground="false"/>
<include id="chassis" ownership="owned" path="receiver.xml"/>
<include id="electronics" ownership="owned" path="electronics.xml" position="0.2 0 0"/>
<assign requirement="chassis.storage" provider="electronics/battery.storage"/>"#,
    );
    assert!(bad(&scene).contains("element is illegal in this owner"));
}

#[test]
fn one_canonical_battery_cannot_acquire_multiple_dock_ports_through_aliases() {
    let fixture = composed_storage_fixture();
    let root = resolution::resolve(fixture.directory.path().join("receiver.xml")).unwrap();
    let Definition::Assembly(component) = root.root().definition() else {
        panic!()
    };
    let original = component.charge_ports[0].clone();
    let mut second = original;
    second.id = phoxal::model::identity::ObjectId::new("second").unwrap();
    let source = root
        .root()
        .apply(&crate::source::Edit::SetChargePort(second))
        .unwrap();
    std::fs::write(
        fixture.directory.path().join("receiver.xml"),
        source.source(),
    )
    .unwrap();
    fixture.replace("receiver.xml","</component>","<requirement id=\"second_storage\" kind=\"charging_storage\" target=\"second.storage\"/></component>");
    fixture.replace("rover.xml","</system>","<assign requirement=\"chassis.second_storage\" provider=\"electronics/battery.storage\"/></system>");
    let error = Prepared::capture(
        &fixture.directory.path().join("scene.xml"),
        &AtomicBool::new(false),
    )
    .err()
    .unwrap();
    assert!(error.contains("Only one qualified dock port may use canonical Battery receiver/electronics/battery/cell"),"{error}");
}

#[test]
fn composed_source_reserves_its_actual_nested_battery_output_and_own_load() {
    let fixture = composed_storage_fixture();
    fixture.replace("receiver.xml", "role=\"receiver\"", "role=\"source\"");
    fixture.replace("dock.xml", "role=\"source\"", "role=\"receiver\"");
    fixture.replace("dock.xml", "initial_j=\"10\"", "initial_j=\"0\"");
    fixture.replace(
        "battery.xml",
        "initial_j=\"0\" max_w=\"5\"",
        "initial_j=\"10\" max_w=\"2\"",
    );
    fixture.replace(
        "battery.xml",
        "</component>",
        "<computing id=\"cpu\" body=\"body\" profile=\"phoxal.virtual.v1\"/></component>",
    );
    let prepared = fixture.capture();
    assert!(prepared.powered.hosts.is_empty());
    let mut run = Simulation::new(prepared, RunGeneration::INITIAL).unwrap();
    for _ in 0..100 {
        run.step().unwrap();
    }
    let observation = run.observation();
    let charged = observation
        .powered
        .batteries
        .iter()
        .find(|(o, _)| o.scope[0].as_str() == "dock")
        .unwrap()
        .1;
    let source = observation
        .powered
        .batteries
        .iter()
        .find(|(o, _)| o.scope[0].as_str() == "receiver")
        .unwrap()
        .1;
    assert!(
        (*charged - 0.35).abs() < 1e-12,
        "own 0.25 W load leaves 1.75 W of the actual Battery's 2 W output"
    );
    assert!((*source - 9.6).abs() < 1e-12);
    assert!((observation.powered.batteries.values().sum::<f64>() - 9.95).abs() < 1e-12);
}

#[test]
fn reused_rover_storage_endpoints_retain_independent_battery_state() {
    let fixture = composed_storage_fixture();
    fixture.replace("scene.xml","</scene>","<include id=\"other\" ownership=\"owned\" path=\"rover.xml\" position=\"1 0 0.12\"/></scene>");
    let prepared = fixture.capture();
    assert_eq!(prepared.powered.plan.batteries.len(), 3);
    let mut run = Simulation::new(prepared, RunGeneration::INITIAL).unwrap();
    for _ in 0..100 {
        run.step().unwrap();
    }
    let obs = run.observation();
    assert!((charge(&obs) - 0.6).abs() < 1e-12);
    assert_eq!(
        *obs.powered
            .batteries
            .iter()
            .find(|(o, _)| o.scope[0].as_str() == "other")
            .unwrap()
            .1,
        0.
    );
    assert!((obs.powered.batteries.values().sum::<f64>() - 10.).abs() < 1e-12);
}

#[test]
fn dock_uses_the_encapsulated_system_battery_without_storage_assignments() {
    let fixture = composed_storage_fixture();
    fixture.replace("receiver.xml", r#" storage="integrated""#, "");
    fixture.replace(
        "receiver.xml",
        r#"<requirement id="storage" kind="charging_storage" target="socket.storage"/>"#,
        "",
    );
    fixture.replace(
        "battery.xml",
        r#"<provider id="storage" kind="charging_storage" target="cell.storage"/>"#,
        "",
    );
    fixture.replace(
        "rover.xml",
        r#"<assign requirement="chassis.storage" provider="electronics/battery.storage"/>"#,
        "",
    );
    let mut run = Simulation::new(fixture.capture(), RunGeneration::INITIAL).unwrap();
    run.step().unwrap();
    let observation = run.observation();
    let (battery, charge) = observation
        .powered
        .batteries
        .iter()
        .find(|(origin, _)| origin.scope[0].as_str() == "receiver")
        .unwrap();
    assert!((*charge - 0.006).abs() < 1e-12);
    assert_eq!(
        observation.powered.battery_steps[battery].received_j,
        *charge
    );
}
