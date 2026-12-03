#![no_std]

extern crate alloc;

use alloc::string::String;
use phoxal::{
    api::Error,
    hardware::{GpioInput, Grants, Provider},
};
use phoxal_driver_settings_fixture::{Ports, Reading, Settings};

pub struct Hardware(Ports, Reading, GpioInput);

impl Provider for Hardware {
    type Ports = Ports;
    type Resources = GpioInput;
    type Settings = Settings;

    fn bind_resources(grants: &mut impl Grants) -> Result<GpioInput, String> {
        grants.gpio_input("input")
    }

    fn new(ports: Ports, input: GpioInput, settings: Settings) -> Result<Self, Error> {
        Ok(Self(ports, settings.into(), input))
    }

    fn tick(&mut self, _: core::time::Duration) -> Result<(), Error> {
        self.2.read()?;
        self.0.reading.publish(self.1)
    }
}
