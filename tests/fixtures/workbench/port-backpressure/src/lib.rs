#![no_std]

use core::time::Duration;
use phoxal::{
    api::Error,
    behavior::Context,
    capabilities::light::{LightClient, SetLight},
    port::{CommandIn, CommandOut, EventIn, EventOut, StateIn, StateOut},
};

const EVENTS: u32 = 32;
const SLOW_START: Duration = Duration::from_millis(60);
const LIVE_COMMAND: Duration = Duration::from_millis(80);
const COMMAND_LIFETIME: Duration = Duration::from_millis(20);

#[phoxal::ports]
pub struct SourcePorts {
    pub events: EventOut<u32>,
    pub blocked: StateOut<u32>,
    pub light: CommandOut<SetLight>,
}

pub struct Source {
    ports: SourcePorts,
    sent: u32,
    blocked: u32,
}

#[phoxal::behavior(ports = SourcePorts)]
impl Source {
    fn new(ports: Self::Ports) -> Self {
        Self {
            ports,
            sent: 0,
            blocked: 0,
        }
    }

    #[phoxal::step(hz = 500)]
    fn publish(&mut self, context: &Context) -> Result<(), Error> {
        if self.sent < EVENTS {
            match self.ports.events.emit(self.sent + 1) {
                Ok(()) => self.sent += 1,
                Err(Error::Capacity) => self.blocked += 1,
                Err(error) => return Err(error),
            }
        }
        self.ports.blocked.publish(self.blocked)?;
        let now = context.now();
        if now < SLOW_START {
            self.ports.light.send_for(
                SetLight {
                    on: false,
                    effect_ms: 100,
                },
                Duration::from_millis(4),
            )?;
        }
        if now == LIVE_COMMAND {
            self.ports.light.send_for(
                SetLight {
                    on: true,
                    effect_ms: 100,
                },
                COMMAND_LIFETIME,
            )?;
        }
        Ok(())
    }
}

#[phoxal::ports]
pub struct SinkPorts {
    pub fast: EventIn<u32>,
    pub slow: EventIn<u32>,
    pub blocked: StateIn<u32>,
    pub light: CommandIn<SetLight>,
    pub indicator: LightClient,
}

pub struct Sink {
    ports: SinkPorts,
    fast: u32,
    slow: u32,
    live_command: bool,
    done: bool,
}

#[phoxal::behavior(ports = SinkPorts)]
impl Sink {
    fn new(ports: Self::Ports) -> Self {
        Self {
            ports,
            fast: 0,
            slow: 0,
            live_command: false,
            done: false,
        }
    }

    #[phoxal::step(hz = 500)]
    fn consume(&mut self, context: &Context) -> Result<(), Error> {
        let now = context.now();
        while let Some(event) = self.ports.fast.try_recv()? {
            self.fast += 1;
            if event.value != self.fast || (now < SLOW_START && self.fast > 8) {
                return Err(Error::InvalidFrame);
            }
        }
        if now >= SLOW_START
            && now.as_millis() % 10 == 0
            && let Some(event) = self.ports.slow.try_recv()?
        {
            self.slow += 1;
            if event.value != self.slow {
                return Err(Error::InvalidFrame);
            }
        }
        if now >= Duration::from_millis(90)
            && let Some(command) = self.ports.light.try_recv_command()?
        {
            if self.live_command
                || !command.value.on
                || command.published_at() != LIVE_COMMAND
                || command.valid_until() != LIVE_COMMAND + COMMAND_LIFETIME
            {
                return Err(Error::InvalidFrame);
            }
            self.live_command = true;
        }
        if let Some(state) = self.ports.blocked.latest()? {
            if now - state.published_at != Duration::from_millis(2) {
                return Err(Error::InvalidFrame);
            }
            if !self.done
                && self.fast == EVENTS
                && self.slow == EVENTS
                && self.live_command
                && state.value > 8
            {
                self.ports.indicator.set.send(SetLight {
                    on: true,
                    effect_ms: 100,
                })?;
                self.done = true;
            }
        }
        Ok(())
    }
}
