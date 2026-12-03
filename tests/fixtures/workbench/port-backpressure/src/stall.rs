use std::time::Duration;

use phoxal::{api::Error, behavior::Context};

#[phoxal::ports]
pub struct Ports {}

pub struct StalledWorker;

#[phoxal::behavior(ports = Ports)]
impl StalledWorker {
    fn new(_ports: Self::Ports) -> Self {
        Self
    }

    #[phoxal::step(hz = 500)]
    fn poll(&mut self, context: &Context) -> Result<(), Error> {
        if context.now() >= Duration::from_millis(22) {
            std::thread::sleep(Duration::from_secs(30));
        }
        Ok(())
    }
}
