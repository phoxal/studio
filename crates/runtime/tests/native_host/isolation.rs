//! Real native application slot configuration, fault isolation and restart.
use std::{io, thread, time::Duration};

use phoxal::{
    api::{Api, ConfigurationValue, Error, Torque},
    driver::{self, Action, Context, Driver, Effects, Level, Metadata, Outcome, Request},
    physical::RotationalActuation,
    scenario,
};
use phoxal_runtime::{Error as RuntimeError, native::Host};

#[phoxal::configuration]
pub struct Settings {
    #[range(-1.0, 1.0)]
    #[initial(Torque(0.0))]
    pub effort: Torque,
}

#[phoxal::event]
pub struct EffortReported {
    #[range(-1.0, 1.0)]
    pub effort: Torque,
}

#[derive(Default)]
struct Counter {
    ticks: u32,
    effort: f64,
}

#[phoxal::api(configuration = Settings, events = [EffortReported])]
impl Counter {
    fn configure(&mut self, settings: Settings) -> Result<(), Error> {
        self.effort = settings.effort.0;
        Ok(())
    }

    #[query(range = (-1.0, 1.0))]
    pub fn requested_effort(&self) -> Result<Torque, Error> {
        Ok(Torque(self.effort))
    }
}

impl Driver for Counter {
    fn tick(&mut self, context: &mut Context<'_>) -> Result<(), Error> {
        self.ticks += 1;
        context.log(Level::Info, format!("tick {}", self.ticks))?;
        context.emit(EffortReported {
            effort: Torque(self.effort),
        })
    }
}

#[derive(Default)]
struct Fault<const SLOT: u32>;

impl<const SLOT: u32> Api for Fault<SLOT> {}

impl<const SLOT: u32> Driver for Fault<SLOT> {
    fn tick(&mut self, context: &mut Context<'_>) -> Result<(), Error> {
        match SLOT {
            2 => panic!("deliberate native Driver failure"),
            3 => thread::sleep(Duration::from_secs(30)),
            _ => {
                let _ = RotationalActuation::binding("foreign_joint").request(context, Torque(0.1));
            }
        }
        Ok(())
    }
}

pub(super) fn child() -> io::Result<()> {
    fn entry<T: Driver + 'static>() -> driver::BoxedEntry {
        driver::instance::<T>([3; 32], &[])
    }
    phoxal::native::serve_drivers(&[
        entry::<Counter>,
        entry::<Counter>,
        entry::<Fault<2>>,
        entry::<Fault<3>>,
        entry::<Fault<4>>,
    ])
}

fn request(slot: u32, sequence: u64, action: Action) -> Request {
    Request {
        slot,
        run_generation: 1,
        host_generation: 1,
        sequence,
        time_ns: sequence * 10_000_000,
        deadline_ns: (sequence + 1) * 10_000_000,
        action,
        samples: Vec::new(),
        capture_ports: false,
    }
}

fn applied(host: &mut Host, request: &Request, timeout: Duration) -> Effects {
    match host.call_driver(request, timeout).unwrap().outcome {
        Outcome::Applied(effects) => effects,
        other => panic!("expected Driver effects, got {other:?}"),
    }
}

fn boot(slot: u32) -> Request {
    request(
        slot,
        1,
        Action::Boot {
            configuration: None,
        },
    )
}

fn configuration(host: &mut Host, timeout: Duration) -> Metadata {
    let Outcome::Metadata(metadata) = host
        .call_driver(&request(0, 1, Action::Describe), timeout)
        .unwrap()
        .outcome
    else {
        panic!("expected native Driver metadata");
    };
    assert_eq!(metadata.revision, [3; 32]);
    assert_eq!(metadata.sdk_revision, phoxal::SOURCE_REVISION);
    let description = metadata.configuration.as_ref().unwrap();
    let configuration = description
        .resolve(
            &description.id,
            &[ConfigurationValue {
                name: "effort".to_owned(),
                value: 0.375,
                unit: "N m".to_owned(),
            }],
        )
        .unwrap();
    applied(
        host,
        &request(
            0,
            2,
            Action::Boot {
                configuration: Some(configuration),
            },
        ),
        timeout,
    );
    applied(host, &boot(1), timeout);
    for (slot, sequence, value) in [(0, 3, 0.375), (1, 2, 0.0)] {
        let id = metadata.queries[0].id.clone();
        let result = host
            .call_driver(
                &request(slot, sequence, Action::Query { id: id.clone() }),
                timeout,
            )
            .unwrap();
        assert_eq!(result.outcome, Outcome::Value { id, value });
        let effects = applied(host, &request(slot, sequence + 1, Action::Tick), timeout);
        assert_eq!(effects.logs[0].message, "tick 1");
        assert_eq!(effects.events[0].id, metadata.events[0].id);
        assert_eq!(effects.events[0].values, [value]);
    }
    metadata
}

pub(super) fn qualify(start: impl Fn() -> Host, timeout: Duration) {
    let mut independent = start();
    let metadata = configuration(&mut independent, timeout);
    let mut colocated = start();
    configuration(&mut colocated, timeout);
    let duplicate_boot = request(
        0,
        5,
        Action::Boot {
            configuration: None,
        },
    );
    assert!(matches!(
        colocated.call_driver(&duplicate_boot, timeout),
        Err(RuntimeError::Trap(_))
    ));

    for (index, slot) in [2, 3, 4].into_iter().enumerate() {
        let mut failed = start();
        applied(&mut failed, &boot(0), timeout);
        applied(&mut failed, &boot(slot), timeout);
        let deadline = if slot == 3 {
            Duration::from_millis(100)
        } else {
            timeout
        };
        let error = failed
            .call_driver(&request(slot, 2, Action::Tick), deadline)
            .unwrap_err();
        assert!(matches!(&error, RuntimeError::Trap(_)), "{error}");
        if slot == 3 {
            assert!(error.to_string().contains("deadline"), "{error}");
        }
        if slot == 4 {
            assert!(error.to_string().contains("Authority"), "{error}");
        }
        assert!(matches!(
            failed.call_driver(&request(0, 2, Action::Tick), timeout),
            Err(RuntimeError::Retired)
        ));

        let effects = applied(
            &mut independent,
            &request(0, index as u64 + 5, Action::Tick),
            timeout,
        );
        assert_eq!(effects.logs[0].message, format!("tick {}", index + 2));
        assert_eq!(effects.events[0].id, metadata.events[0].id);
        assert_eq!(effects.events[0].values, [0.375]);
    }

    let mut restarted = start();
    let mut boot = boot(0);
    boot.host_generation = 2;
    applied(&mut restarted, &boot, timeout);
    let mut tick = request(0, 2, Action::Tick);
    tick.host_generation = 2;
    let effects = applied(&mut restarted, &tick, timeout);
    assert_eq!(effects.logs[0].message, "tick 1");
    assert_eq!(effects.events[0].values, [0.0]);

    let wrong_role = scenario::Request {
        session: "driver-cannot-serve-scenario".into(),
        run_generation: 1,
        sequence: 1,
        time_ns: 0,
        step_ns: 2_000_000,
        seed: 1,
        action: scenario::Action::Describe,
        observations: Vec::new(),
        runtime_objects: Vec::new(),
        light_observations: Vec::new(),
        public_responses: Vec::new(),
    };
    assert!(matches!(
        restarted.call_scenario(&wrong_role, timeout),
        Err(RuntimeError::Trap(_))
    ));
    assert!(matches!(
        restarted.call_driver(&tick, timeout),
        Err(RuntimeError::Retired)
    ));
}
