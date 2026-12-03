#![no_std]

use phoxal::{api::Error, driver::Context, simulation::Provider};
use phoxal_driver_settings_fixture::{Ports, Reading, Settings};

pub struct Simulation(Ports, Reading);

impl Provider for Simulation {
    type Ports = Ports;
    type Settings = Settings;

    fn new(ports: Ports, settings: Settings) -> Result<Self, Error> {
        Ok(Self(ports, settings.into()))
    }

    fn tick(&mut self, _: &mut Context<'_>) -> Result<(), Error> {
        self.0.reading.publish(self.1)
    }
}
