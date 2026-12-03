#![no_std]

use core::time::Duration;
use phoxal::api::Error;
use phoxal_light_strip::Ports;

/// Apply the next admitted request through the output supplied by the Host.
pub fn update(
    ports: &mut Ports,
    write_output: impl FnOnce(bool, Duration) -> Result<(), Error>,
) -> Result<(), Error> {
    if let Some(command) = ports.light.set.try_recv_command()? {
        write_output(command.value.on, command.light_effect_until())?;
    }
    Ok(())
}
