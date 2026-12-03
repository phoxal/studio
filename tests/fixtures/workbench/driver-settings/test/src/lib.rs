#![no_std]

extern crate alloc;

use phoxal::{api::Error, port::StateIn, scenario::ScenarioContext};
use phoxal_driver_settings_fixture::Reading;

#[phoxal::ports]
pub struct Ports {
    pub left: StateIn<Reading>,
    pub right: StateIn<Reading>,
}

#[phoxal::scenario(ports = Ports)]
async fn settings(ctx: ScenarioContext) -> Result<(), Error> {
    let (left, right) = ctx
        .wait_for(|boundary| {
            let ports = world::ports(boundary);
            Ok(ports.left.latest()?.zip(ports.right.latest()?))
        })
        .await?;
    ctx.check(
        "Both installations receive their effective constructor settings",
        left.value.delay.0 == 0.1
            && left.value.timeout.0 == 0.7
            && right.value.delay.0 == 0.25
            && right.value.timeout.0 == 0.7,
        &alloc::format!("Left {:?}, right {:?}.", left.value, right.value),
    )
}
