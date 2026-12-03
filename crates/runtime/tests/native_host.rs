//! The test binary doubles as an actual child application.

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn main() {}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn main() {
    supported::run();
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[path = "native_host/camera.rs"]
mod camera;

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[path = "native_host/isolation.rs"]
mod isolation;

#[cfg(any(target_os = "linux", target_os = "macos"))]
mod supported {
    use std::{
        cell::Cell,
        env,
        io::{self, Write},
        pin::pin,
        process::{self, Command, Stdio},
        rc::Rc,
        task::{Context as TaskContext, Poll, Waker},
        thread,
        time::{Duration, Instant},
    };

    use phoxal::{
        api::Error as ProgramError,
        behavior::{Behavior as _, Context},
        capabilities::light::{LightClient, SetLight},
        native::{MAX_FRAME_BYTES, read_frame, serve, write_frame},
        port::CommandOut,
    };
    use phoxal_runtime::native::{Error, Host};

    const TEST_TIMEOUT: Duration = Duration::from_secs(3);
    const CHILD: &str = "--native-host-test-child";

    #[phoxal::ports]
    struct Ports {
        light: LightClient,
    }

    struct Blinker {
        ports: Ports,
        on: bool,
    }

    #[phoxal::behavior(ports = Ports)]
    impl Blinker {
        fn new(ports: Self::Ports) -> Self {
            Self { ports, on: false }
        }

        #[phoxal::step(hz = 2)]
        fn blink(&mut self) -> Result<(), ProgramError> {
            let on = !self.on;
            self.ports.light.set.send(SetLight { on, effect_ms: 500 })?;
            self.on = on;
            Ok(())
        }
    }

    pub(super) fn run() {
        let mut arguments = env::args().skip(1);
        let mode = arguments
            .next()
            .filter(|value| value == CHILD)
            .and_then(|_| arguments.next());
        match mode.as_deref() {
            Some("camera") => super::camera::child(arguments.next().unwrap()).unwrap(),
            Some("camera-stall") => {
                let mut reader =
                    phoxal::native::camera::Reader::attach(io::stdin().lock()).unwrap();
                let request = read_frame(io::stdin().lock()).unwrap().unwrap();
                let token = phoxal::native::camera::Token::decode(&request).unwrap();
                let _frame = reader.read(token).unwrap();
                thread::sleep(Duration::from_secs(30));
            }
            Some("blinker") => blinker_child().unwrap(),
            Some("isolation-host") => super::isolation::child().unwrap(),
            Some("scenario") | Some("stale-scenario-reply") => {
                use phoxal::scenario::{Metadata, Outcome, Reply, decode_request, encode_reply};
                let stale = mode.as_deref() == Some("stale-scenario-reply");
                let _ = serve(io::stdin().lock(), io::stdout().lock(), |bytes| {
                    let request = decode_request(bytes).unwrap();
                    let outcome = match request.action {
                        phoxal::scenario::Action::Describe => Outcome::Metadata(Metadata {
                            sdk_revision: phoxal::SOURCE_REVISION,
                            world_revision: [7; 32],
                        }),
                        phoxal::scenario::Action::Step => Outcome::Applied(Default::default()),
                    };
                    Ok(encode_reply(&Reply {
                        session: request.session,
                        run_generation: request.run_generation,
                        sequence: request.sequence + u64::from(stale),
                        time_ns: request.time_ns,
                        outcome,
                    })
                    .unwrap())
                });
            }
            Some("exits") => {
                read_frame(io::stdin().lock()).unwrap();
                process::exit(42);
            }
            Some("stalls") => {
                read_frame(io::stdin().lock()).unwrap();
                thread::sleep(Duration::from_secs(30));
            }
            Some("stalls-after-ready") => {
                let mut input = io::stdin().lock();
                read_frame(&mut input).unwrap();
                write_frame(io::stdout().lock(), &process::id().to_le_bytes()).unwrap();
                read_frame(&mut input).unwrap();
                thread::sleep(Duration::from_secs(30));
            }
            Some("oversized") => {
                read_frame(io::stdin().lock()).unwrap();
                io::stdout().write_all(&u32::MAX.to_le_bytes()).unwrap();
            }
            Some("never-reads") => {
                thread::sleep(Duration::from_secs(30));
            }
            Some("partial-reply") => {
                read_frame(io::stdin().lock()).unwrap();
                io::stdout().write_all(&[2, 0, 0, 0, 1]).unwrap();
            }
            Some("slow-reply") => {
                read_frame(io::stdin().lock()).unwrap();
                let mut output = io::stdout().lock();
                for byte in [1, 0, 0, 0, 42] {
                    output.write_all(&[byte]).unwrap();
                    output.flush().unwrap();
                    thread::sleep(Duration::from_millis(75));
                }
            }
            Some("stale-driver-reply") => {
                use phoxal::driver::{Effects, Outcome, Reply, encode_reply};
                let _ = serve(io::stdin().lock(), io::stdout().lock(), |bytes| {
                    let request = phoxal::native::DriverRequest::decode(bytes)
                        .unwrap()
                        .request;
                    Ok(encode_reply(&Reply {
                        slot: request.slot,
                        run_generation: request.run_generation - 1,
                        host_generation: request.host_generation,
                        sequence: request.sequence,
                        time_ns: request.time_ns,
                        outcome: Outcome::Applied(Effects {
                            efforts: Vec::new(),
                            logs: Vec::new(),
                            events: Vec::new(),
                            port_capture: None,
                        }),
                    })
                    .unwrap())
                });
            }
            Some(mode) => panic!("unexpected process test mode {mode}"),
            None => {
                typed_callback_uses_the_child_instances_logical_time();
                failed_processes_are_retired();
                one_deadline_covers_partial_reads();
                retirement_is_idempotent();
                stalled_application_is_reaped();
                stale_driver_reply_retires_the_application();
                scenario_callbacks_are_checked_and_bounded();
                super::isolation::qualify(|| start("isolation-host"), TEST_TIMEOUT);
                super::camera::qualify(CHILD);
            }
        }
    }

    fn scenario_callbacks_are_checked_and_bounded() {
        use phoxal::scenario::{Action, Outcome, Request};
        let mut request = Request {
            session: "scenario-proof".into(),
            run_generation: 1,
            sequence: 1,
            time_ns: 0,
            step_ns: 2_000_000,
            seed: 7,
            action: Action::Describe,
            observations: Vec::new(),
            runtime_objects: Vec::new(),
            light_observations: Vec::new(),
            public_responses: Vec::new(),
        };
        let start = |mode| {
            let mut command = Command::new(env::current_exe().unwrap());
            command.args([CHILD, mode]);
            Host::start(command).unwrap()
        };
        let mut program = start("scenario");
        assert!(matches!(
            program.call_scenario(&request, TEST_TIMEOUT).unwrap().outcome,
            Outcome::Metadata(metadata) if metadata.world_revision == [7; 32],
        ));
        request.sequence += 1;
        request.action = Action::Step;
        assert!(matches!(
            program
                .call_scenario(&request, TEST_TIMEOUT)
                .unwrap()
                .outcome,
            Outcome::Applied(_),
        ));
        for (mode, timeout) in [
            ("stale-scenario-reply", TEST_TIMEOUT),
            ("stalls", Duration::from_millis(100)),
        ] {
            let mut host = start(mode);
            let error = host.call_scenario(&request, timeout).unwrap_err();
            assert!(match (mode, error) {
                ("stale-scenario-reply", phoxal_runtime::Error::InvalidModule(message)) => {
                    message.contains("Scenario callback identity mismatch")
                }
                ("stalls", phoxal_runtime::Error::Trap(message)) => message.contains("deadline"),
                _ => false,
            });
            assert!(matches!(
                host.call_scenario(&request, TEST_TIMEOUT),
                Err(phoxal_runtime::Error::Retired),
            ));
        }
    }

    fn blinker_child() -> io::Result<()> {
        let staged = Rc::new(Cell::new(None));
        let mut blinker = None;
        let mut previous = Duration::ZERO;
        serve(
            io::stdin().lock(),
            io::stdout().lock(),
            |request| match request {
                b"describe" => Ok(vec![
                    Blinker::STEPS[0].hz as u8,
                    u8::from(blinker.is_some()),
                ]),
                b"boot" => {
                    let staged = Rc::clone(&staged);
                    let Ok(app) = Blinker::construct(
                        Ports {
                            light: LightClient {
                                set: CommandOut::bind(move |command: SetLight| {
                                    staged.set(Some(command.on));
                                    Ok(())
                                }),
                            },
                        },
                        (),
                    );
                    blinker = Some(app);
                    previous = Duration::ZERO;
                    Ok(vec![1])
                }
                now => {
                    let millis = now
                        .try_into()
                        .map_err(|_| io::Error::other("expected a logical boundary"))?;
                    let now = Duration::from_millis(u64::from_le_bytes(millis));
                    let app = blinker
                        .as_mut()
                        .ok_or_else(|| io::Error::other("boot required"))?;
                    let step = Blinker::STEPS[0];
                    if step.due_between(previous, now) > 0 {
                        let context = Context::at(now);
                        let result = pin!(app.invoke(step.name, &context))
                            .poll(&mut TaskContext::from_waker(Waker::noop()));
                        if result != Poll::Ready(Ok(())) {
                            return Err(io::Error::other("invalid blink result"));
                        }
                    }
                    previous = now;
                    Ok(vec![staged.take().map_or(2, u8::from)])
                }
            },
        )
    }

    fn start(mode: &str) -> Host {
        let mut command = Command::new(env::current_exe().unwrap());
        command.args([CHILD, mode]).stderr(Stdio::null());
        Host::start(command).unwrap()
    }

    fn typed_callback_uses_the_child_instances_logical_time() {
        let mut host = start("blinker");
        assert!(matches!(
            host.exchange(&[], TEST_TIMEOUT),
            Err(Error::InvalidRequest)
        ));
        assert_eq!(host.exchange(b"describe", TEST_TIMEOUT).unwrap(), [2, 0]);
        assert_eq!(host.exchange(b"boot", TEST_TIMEOUT).unwrap(), [1]);
        for (millis, expected) in [(499u64, 2), (500, 1), (501, 2), (1000, 0)] {
            assert_eq!(
                host.exchange(&millis.to_le_bytes(), TEST_TIMEOUT).unwrap(),
                [expected]
            );
        }
        assert_eq!(host.exchange(b"describe", TEST_TIMEOUT).unwrap(), [2, 1]);
        let mut fresh = start("blinker");
        assert_eq!(fresh.exchange(b"describe", TEST_TIMEOUT).unwrap(), [2, 0]);
    }

    fn failed_processes_are_retired() {
        for mode in ["exits", "oversized", "partial-reply"] {
            let mut host = start(mode);
            assert!(
                matches!(
                    host.exchange(b"test", TEST_TIMEOUT),
                    Err(Error::Transport(_))
                ),
                "{mode}"
            );
            assert!(
                matches!(host.exchange(b"test", TEST_TIMEOUT), Err(Error::Retired)),
                "{mode}"
            );
        }
        for mode in ["stalls", "never-reads"] {
            let mut host = start(mode);
            let request = vec![1; MAX_FRAME_BYTES];
            let start = Instant::now();
            assert!(
                matches!(
                    host.exchange(&request, Duration::from_millis(150)),
                    Err(Error::Timeout)
                ),
                "{mode}"
            );
            assert!(start.elapsed() < TEST_TIMEOUT, "failed to retire {mode}");
            assert!(
                matches!(host.exchange(b"test", TEST_TIMEOUT), Err(Error::Retired)),
                "{mode}"
            );
        }
    }

    fn one_deadline_covers_partial_reads() {
        let mut host = start("slow-reply");
        assert!(matches!(
            host.exchange(b"test", Duration::from_millis(175)),
            Err(Error::Timeout)
        ));
        assert!(matches!(
            host.exchange(b"test", TEST_TIMEOUT),
            Err(Error::Retired)
        ));
    }

    fn retirement_is_idempotent() {
        let mut host = start("blinker");
        host.retire();
        host.retire();
        assert!(matches!(
            host.exchange(b"describe", TEST_TIMEOUT),
            Err(Error::Retired)
        ));
    }

    fn stalled_application_is_reaped() {
        use nix::{errno::Errno, sys::signal::kill, unistd::Pid};

        let mut host = start("stalls-after-ready");
        let identity = host.exchange(b"ready", TEST_TIMEOUT).unwrap();
        let child = Pid::from_raw(u32::from_le_bytes(identity.try_into().unwrap()) as i32);
        assert_eq!(kill(child, None), Ok(()));
        assert!(matches!(
            host.exchange(b"stall", Duration::from_millis(150)),
            Err(Error::Timeout)
        ));
        assert_eq!(kill(child, None), Err(Errno::ESRCH));
    }

    fn stale_driver_reply_retires_the_application() {
        use phoxal::driver::{Action, Request};

        let mut host = start("stale-driver-reply");
        let request = Request {
            slot: 0,
            run_generation: 2,
            host_generation: 1,
            sequence: 1,
            time_ns: 0,
            deadline_ns: 10_000_000,
            action: Action::Tick,
            samples: Vec::new(),
            capture_ports: false,
        };
        let error = host.call_driver(&request, TEST_TIMEOUT).unwrap_err();
        assert!(
            matches!(&error, phoxal_runtime::Error::InvalidModule(message) if message.contains("identity")),
            "{error}"
        );
        assert!(matches!(
            host.call_driver(&request, TEST_TIMEOUT),
            Err(phoxal_runtime::Error::Retired)
        ));
    }
}
