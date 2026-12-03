#![no_std]
extern crate alloc;

use alloc::rc::Rc;
use core::{
    cell::Cell,
    pin::pin,
    task::{Context as TaskContext, Poll, Waker},
    time::Duration,
};
use phoxal::{
    api::Error,
    behavior::{Behavior as _, Context as LogicalContext},
    capabilities::light::{LightClient, LightServer, SetLight},
    driver::{Context, Driver},
    physical::{Light, PhysicalAccess},
    port::{CommandIn, CommandOut},
};
use phoxal_light_strip::Ports;

const STALL_AT_NS: Option<u64> = None;

#[phoxal::ports]
struct BlinkPorts {
    light: LightClient,
}

struct Blinker {
    ports: BlinkPorts,
    on: bool,
}

#[phoxal::behavior(ports = BlinkPorts)]
impl Blinker {
    fn new(ports: Self::Ports) -> Self {
        Self { ports, on: false }
    }

    #[phoxal::step(hz = 2)]
    fn blink(&mut self) -> Result<(), Error> {
        let on = !self.on;
        self.ports.light.set.send(SetLight { on, effect_ms: 500 })?;
        self.on = on;
        Ok(())
    }
}

pub struct Simulation {
    blinker: Blinker,
    strip: Strip,
    previous: Duration,
}

impl Default for Simulation {
    fn default() -> Self {
        let pending = Rc::new(Cell::new(None));
        let staged = Rc::clone(&pending);
        let Ok(blinker) = Blinker::construct(
            BlinkPorts {
                light: LightClient {
                    set: CommandOut::bind(move |command| {
                        if staged.get().is_some() {
                            return Err(Error::Capacity);
                        }
                        staged.set(Some(command));
                        Ok(())
                    }),
                },
            },
            (),
        );
        let strip = Strip::new(
            Ports {
                light: LightServer {
                    set: CommandIn::bind(move || Ok(pending.take())),
                },
            },
            [
                Light::binding("left"),
                Light::binding("center"),
                Light::binding("right"),
            ],
        );
        Self {
            blinker,
            strip,
            previous: Duration::ZERO,
        }
    }
}

#[phoxal::api]
impl Simulation {}

impl Driver for Simulation {
    fn tick(&mut self, context: &mut Context<'_>) -> Result<(), Error> {
        if STALL_AT_NS.is_some_and(|boundary| context.now_ns() >= boundary) {
            loop {
                core::hint::spin_loop();
            }
        }
        let now = Duration::from_nanos(context.now_ns());
        let step = Blinker::STEPS[0];
        if step.due_between(self.previous, now) != 0 {
            let logical = LogicalContext::at(now);
            match pin!(self.blinker.invoke(step.name, &logical))
                .poll(&mut TaskContext::from_waker(Waker::noop()))
            {
                Poll::Ready(result) => result?,
                Poll::Pending => return Err(Error::Faulted),
            }
        }
        self.previous = now;
        self.strip.tick(context)
    }
}

/// A strip whose one public switch controls three admitted emitters.
pub struct Strip {
    ports: Ports,
    emitters: [Light; 3],
    on: bool,
}

impl Strip {
    pub fn new(ports: Ports, emitters: [Light; 3]) -> Self {
        Self {
            ports,
            emitters,
            on: false,
        }
    }

    /// Apply the current request through this interval's staged physical effects.
    pub fn tick(&mut self, access: &mut impl PhysicalAccess) -> Result<(), Error> {
        let on = self
            .ports
            .light
            .set
            .try_recv()?
            .map_or(self.on, |command| command.on);
        for emitter in self.emitters {
            emitter.set(access, on)?;
        }
        self.on = on;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::{Error, Light, Ports, Strip};
    use phoxal::{
        capabilities::light::{LightServer, SetLight},
        driver::{
            self, Action, Application, Context, Driver, Outcome, Request, Resource, ResourceKind,
        },
        port::CommandIn,
    };

    const EMITTERS: [Light; 3] = [
        Light::binding("first"),
        Light::binding("second"),
        Light::binding("third"),
    ];
    const RESOURCES: [Resource; 3] = [
        Resource {
            joint: "first",
            kind: ResourceKind::Light,
            maximum: 1.,
        },
        Resource {
            joint: "second",
            kind: ResourceKind::Light,
            maximum: 1.,
        },
        Resource {
            joint: "third",
            kind: ResourceKind::Light,
            maximum: 1.,
        },
    ];

    struct Simulation(Strip);

    impl Default for Simulation {
        fn default() -> Self {
            let mut commands = [Some(true), None, Some(false)].into_iter();
            Self(Strip::new(
                Ports {
                    light: LightServer {
                        set: CommandIn::bind(move || {
                            Ok(commands
                                .next()
                                .flatten()
                                .map(|on| SetLight { on, effect_ms: 500 }))
                        }),
                    },
                },
                EMITTERS,
            ))
        }
    }

    #[phoxal::api]
    impl Simulation {}

    impl Driver for Simulation {
        fn tick(&mut self, context: &mut Context<'_>) -> Result<(), Error> {
            self.0.tick(context)
        }
    }

    fn invoke(application: &mut Application, sequence: u64, action: Action) -> Outcome {
        application
            .invoke(&Request {
                slot: 0,
                run_generation: 1,
                host_generation: 1,
                sequence,
                time_ns: sequence,
                deadline_ns: sequence + 1,
                action,
                samples: std::vec![],
                capture_ports: false,
            })
            .outcome
    }

    fn boot(factory: driver::Factory) -> Application {
        let mut application = Application::new(&[factory]).unwrap();
        assert!(matches!(
            invoke(
                &mut application,
                1,
                Action::Boot {
                    configuration: None
                }
            ),
            Outcome::Applied(_)
        ));
        application
    }

    #[test]
    fn one_command_stages_all_three_emitters_in_one_callback() {
        let mut application = boot(|| driver::instance::<Simulation>([1; 32], &RESOURCES));
        for (sequence, expected) in [(2, 1.), (3, 1.), (4, 0.), (5, 0.)] {
            let Outcome::Applied(effects) = invoke(&mut application, sequence, Action::Tick) else {
                panic!("expected one admitted light command");
            };
            let staged: std::vec::Vec<_> = effects
                .efforts
                .iter()
                .map(|effect| (effect.resource, effect.value))
                .collect();
            assert_eq!(staged, [(0, expected), (1, expected), (2, expected)]);
        }
    }

    #[test]
    fn an_unadmitted_emitter_rejects_the_entire_effect_batch() {
        let mut application = boot(|| driver::instance::<Simulation>([1; 32], &RESOURCES[..2]));
        assert_eq!(
            invoke(&mut application, 2, Action::Tick),
            Outcome::Fault(Error::Authority)
        );
    }
}
