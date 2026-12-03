#![no_std]

use phoxal::{
    api::Error,
    behavior::Context,
    capabilities::light::{LightClient, SetLight},
    port::{CommandIn, EventIn, StateIn},
};

#[phoxal::ports]
pub struct Ports {
    pub command: CommandIn<SetLight>,
    pub state: StateIn<SetLight>,
    pub event: EventIn<SetLight>,
    pub copy: EventIn<SetLight>,
    pub lights: LightClient,
}

pub struct Readback {
    ports: Ports,
}

#[phoxal::behavior(ports = Ports)]
impl Readback {
    fn new(ports: Self::Ports) -> Self {
        Self { ports }
    }

    #[phoxal::step(hz = 100)]
    fn read(&mut self, context: &Context) -> Result<(), Error> {
        while let Some(command) = self.ports.command.try_recv_command()? {
            let state = self.ports.state.latest()?.ok_or(Error::Unavailable)?;
            let event = self.ports.event.try_recv()?.ok_or(Error::Unavailable)?;
            let copy = self.ports.copy.try_recv()?.ok_or(Error::Unavailable)?;
            if event != copy
                || event.value != state.value
                || event.published_at != state.published_at
                || state.valid_until.is_none()
                || event.valid_until.is_some()
                || command.value != event.value
                || command.published_at() >= event.published_at
                || context.now().checked_sub(event.published_at)
                    != Some(core::time::Duration::from_millis(10))
                || command.valid_until() - command.published_at()
                    != core::time::Duration::from_secs(1)
            {
                return Err(Error::InvalidFrame);
            }
            self.ports.lights.set.forward(command)?;
        }
        Ok(())
    }
}
