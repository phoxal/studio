use super::{Prepared, Simulation};
use crate::{powered::HostMode, source::Definition};
use phoxal::{api::Error, model::identity::RunGeneration};
use std::sync::atomic::AtomicBool;

pub(crate) fn typed_light_panel_fixture() -> tempfile::TempDir {
    let folder = tempfile::tempdir().unwrap();
    let example = crate::test_data::path("examples/getting-started/light-strip/panel");
    super::testing::copy(
        &example,
        folder.path(),
        &crate::bindings::sdk_directory().unwrap(),
    );
    let hardware = folder.path().join("emitter/driver/hardware/Cargo.toml");
    let package = std::fs::read_to_string(&hardware).unwrap();
    std::fs::write(
        hardware,
        format!("{package}\nphoxal-test-unavailable-hardware-dependency = \"0.0.0\"\n"),
    )
    .unwrap();
    folder
}

#[test]
#[ignore = "requires the managed Linux builder and runtime"]
fn typed_scenario_controls_all_three_emitters_through_managed_linux() {
    let folder = typed_light_panel_fixture();
    let report = crate::scenario::run_matrix(
        &[folder.path().join("scenario.xml")],
        &[1],
        &[Default::default()],
        &AtomicBool::new(false),
        |_| {},
    );
    assert!(
        report.passed(),
        "{}",
        serde_json::to_string(&report).unwrap()
    );
    let case = &report.results[0];
    assert_eq!(case.program_transport, Some(HostMode::LinuxVm));
    for name in ["All three emitters light up", "All three emitters turn off"] {
        assert!(
            case.assertions
                .iter()
                .any(|entry| { entry.assertion.name == name && entry.assertion.passed })
        );
    }
    assert_eq!(case.public_responses.len(), 2);
    assert!(
        case.public_responses.iter().all(|response| {
            response.result == Ok(phoxal::scenario::ControllerValue::PortStaged)
        })
    );
}

#[test]
#[ignore = "requires the managed Linux builder and runtime"]
fn scenario_controller_admission_checks_identity_visibility_and_defers_commands() {
    use phoxal::{
        port::{Epoch, Stamp, WireCommand},
        scenario::{ControllerAction, ControllerRequest, ControllerValue},
    };
    let folder = typed_light_panel_fixture();
    let capture = Prepared::capture_scenario_test(
        &folder.path().join("scenario.xml"),
        &AtomicBool::new(false),
        |_| {},
    )
    .unwrap();
    let Definition::Scenario(scenario) = capture.root.root().definition() else {
        panic!("expected a Scenario capture");
    };
    let subject = scenario.participants.first().unwrap();
    let request = |ticket, source: &str| ControllerRequest {
        ticket,
        occurrence: subject.id.to_string(),
        definition: subject.expected_uid.as_ref().unwrap().to_string(),
        action: ControllerAction::PortCommand {
            source: source.into(),
            command: WireCommand {
                path: "set".into(),
                stamp: Stamp {
                    epoch: Epoch {
                        run: RunGeneration::INITIAL.get(),
                        host: None,
                    },
                    published_at_ns: 0,
                    valid_until_ns: Some(100_000_000),
                },
                continuous: false,
                payload: br#"{"on":true,"effect_ms":100}"#.to_vec(),
            },
        },
    };
    let mut private = request(1, "panel.set");
    private.occurrence = "emitters".into();
    let mut stale = request(2, "panel.set");
    stale.definition = "uid://smsm5z7jnvgjhlm7nw2x32ny6u".into();
    let unpublished = request(3, "panel.private");
    let good = request(4, "panel.set");
    let mut simulation = Simulation::new(capture, RunGeneration::INITIAL).unwrap();
    simulation
        .stage_scenario(vec![private, stale, unpublished, good], 0)
        .unwrap();
    simulation.step().unwrap();
    assert!(simulation.take_scenario_responses().is_empty());
    simulation.step().unwrap();
    let results = simulation
        .take_scenario_responses()
        .into_iter()
        .map(|response| (response.request.ticket, response.result))
        .collect::<std::collections::BTreeMap<_, _>>();
    assert_eq!(results.len(), 4);
    assert_eq!(results[&1], Err(Error::Authority));
    assert_eq!(results[&2], Err(Error::StaleGeneration));
    assert_eq!(results[&3], Err(Error::Authority));
    assert_eq!(results[&4], Ok(ControllerValue::PortStaged));
    assert!(simulation.observation().powered.host_faults.is_empty());
}

#[test]
#[ignore = "requires the managed Linux builder and runtime"]
fn scenario_play_controller_preserves_state_and_consumes_each_event_once() {
    use crate::powered::live::{Call, Operation, ResultValue};
    use serde_json::json;
    use std::time::{Duration, Instant};
    use tokio::sync::oneshot;

    let folder = typed_light_panel_fixture();
    let capture = Prepared::capture_for_play(
        &folder.path().join("scenario.xml"),
        &AtomicBool::new(false),
        None,
        HostMode::LinuxVm,
        |_| {},
    )
    .unwrap();
    let mut simulation = Simulation::new(capture.clone(), RunGeneration::INITIAL).unwrap();
    let mut call = |port: &str, action| {
        let (reply, mut receipt) = oneshot::channel();
        simulation.powered.stage_live(
            crate::powered::live::Source::Desktop,
            Call {
                target: format!("strip.{port}"),
                action,
            },
            Instant::now() + Duration::from_secs(5),
            reply,
        );
        let receipt = loop {
            simulation.step().unwrap();
            match receipt.try_recv() {
                Ok(receipt) => break receipt,
                Err(oneshot::error::TryRecvError::Empty) if simulation.tick < 3 => {}
                Err(error) => panic!("expected a public {port} receipt: {error}"),
            }
        };
        for _ in 0..5 {
            simulation.step().unwrap();
        }
        receipt
    };
    let requested = json!({"on":true,"effect_ms":100});
    let sent = call(
        "set",
        Operation::Send {
            payload: requested.clone(),
            valid_for_ms: 500,
            continuous: false,
        },
    )
    .unwrap();
    assert!(
        matches!(sent.result, ResultValue::Staged { valid_until_ns } if valid_until_ns == sent.time_ns + 500_000_000)
    );
    for (port, event) in [
        ("requested", false),
        ("requested", false),
        ("received", true),
    ] {
        let result = call(port, Operation::Read { event }).unwrap();
        let ResultValue::Observed {
            sample: Some(sample),
        } = result.result
        else {
            panic!("expected a public {port} sample");
        };
        assert_eq!(sample.payload, requested);
        assert!(sample.stamp.published_at_ns > sent.time_ns);
        assert_eq!(result.generation, sent.generation);
    }
    assert!(matches!(
        call("received", Operation::Read { event: true })
            .unwrap()
            .result,
        ResultValue::Observed { sample: None }
    ));
    assert!(call("emitters.set", Operation::Read { event: true }).is_err());
    assert!(simulation.observation().powered.host_faults.is_empty());
}
