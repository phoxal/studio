#![no_std]

use phoxal::{
    api::Error,
    capabilities::light::{LightClient, SetLight},
    port::{CommandIn, EventOut, StateOut},
};

#[phoxal::ports]
pub struct PublicPorts {
    pub set: CommandIn<SetLight>,
    pub requested: StateOut<SetLight>,
    pub received: EventOut<SetLight>,
}

#[phoxal::ports]
pub struct Ports {
    pub public: PublicPorts,
    pub emitters: LightClient,
    pub relay_state: StateOut<SetLight>,
    pub relay_event: EventOut<SetLight>,
}

pub struct StripController {
    ports: Ports,
}

#[phoxal::behavior(ports = Ports)]
impl StripController {
    fn new(ports: Self::Ports) -> Self {
        Self { ports }
    }

    #[phoxal::step(hz = 100)]
    fn update(&mut self) -> Result<(), Error> {
        while let Some(command) = self.ports.public.set.try_recv_command()? {
            let requested = command.value;
            self.ports.emitters.set.forward(command)?;
            self.ports.public.requested.publish(requested)?;
            self.ports.public.received.emit(requested)?;
            self.ports.relay_state.publish(requested)?;
            self.ports.relay_event.emit(requested)?;
        }
        Ok(())
    }
}
