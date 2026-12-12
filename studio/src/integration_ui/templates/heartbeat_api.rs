#![no_std]

use phoxal::api::Seconds;

#[phoxal::event]
pub struct Heartbeat {
    #[range(0.0, 1_000_000_000_000.0)]
    pub elapsed: Seconds,
}

#[phoxal::configuration]
pub struct HeartbeatSettings {
    #[range(0.01, 3600.0)]
    #[initial(Seconds::from_secs(1.0))]
    pub heartbeat_period: Seconds,
}
