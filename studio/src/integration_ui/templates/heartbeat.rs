#![no_std]

use driver_api::{Heartbeat, HeartbeatSettings};
use phoxal::{
    api::{Error, Seconds},
    driver::{Context, Driver, Level},
};

#[derive(Default)]
pub struct Simulation {
    period_ns: u64,
    next_heartbeat_ns: u64,
    elapsed_ns: u64,
}

#[phoxal::api(events = [Heartbeat], configuration = HeartbeatSettings)]
impl Simulation {
    fn configure(&mut self, settings: HeartbeatSettings) -> Result<(), Error> {
        // Public quantities use seconds; the execution clock uses integer nanoseconds.
        self.period_ns = (settings.heartbeat_period.0 * 1e9 + 0.5) as u64;
        self.next_heartbeat_ns = self.period_ns;
        Ok(())
    }

    // A read-only query lets an explicitly connected client inspect elapsed logical time.
    #[query(range = (0.0, 1_000_000_000_000.0))]
    pub fn elapsed(&self) -> Result<Seconds, Error> {
        Ok(Seconds(self.elapsed_ns as f64 / 1e9))
    }
}

impl Driver for Simulation {
    fn tick(&mut self, context: &mut Context<'_>) -> Result<(), Error> {
        // Studio invokes this callback at the configured Driver period.
        // Use the supplied clock, not wall-clock time, so pause and reset stay reproducible.
        self.elapsed_ns = context.now_ns();

        if self.elapsed_ns >= self.next_heartbeat_ns {
            self.next_heartbeat_ns = self.elapsed_ns.saturating_add(self.period_ns);

            // Inspect the running occurrence in Scene to see this bounded log message.
            context.log(Level::Info, "Heartbeat")?;

            // Publish one typed observation. Publishing alone does not connect a consumer.
            context.emit(Heartbeat {
                elapsed: Seconds(self.elapsed_ns as f64 / 1e9),
            })?;
        }

        Ok(())
    }
}
