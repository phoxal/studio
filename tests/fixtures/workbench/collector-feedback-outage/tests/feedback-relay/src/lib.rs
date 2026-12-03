#![no_std]

use phoxal::{
    api::{Displacement, Error},
    behavior::Context,
    port::{CommandIn, StateIn, StateOut},
};

#[phoxal::ports]
pub struct Ports {
    pub interrupt: CommandIn<bool>,
    pub source: StateIn<Displacement>,
    pub forwarded: StateOut<Displacement>,
}

pub struct FeedbackRelay {
    ports: Ports,
    interrupted: bool,
}

#[phoxal::behavior(ports = Ports)]
impl FeedbackRelay {
    fn new(ports: Self::Ports) -> Self {
        Self {
            ports,
            interrupted: false,
        }
    }

    #[phoxal::step(hz = 100)]
    fn relay(&mut self, context: &Context) -> Result<(), Error> {
        let now = context.now();
        if let Some(command) = self.ports.interrupt.try_recv_command()?
            && command.published_at() <= now
            && now < command.valid_until()
        {
            self.interrupted = command.value;
        }
        if !self.interrupted
            && let Some(sample) = self.ports.source.latest()?
            && let Some(deadline) = sample.valid_until
            && sample.remaining_validity(now).is_some()
        {
            self.ports
                .forwarded
                .publish_derived(sample.value, &sample, deadline)?;
        }
        Ok(())
    }
}
