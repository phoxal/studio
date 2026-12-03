#![no_std]

use phoxal::capabilities::light::LightServer;

#[phoxal::ports]
pub struct Ports {
    pub light: LightServer,
}
