#![no_std]

use phoxal::{api::Seconds, port::StateOut};

#[phoxal::configuration]
pub struct Settings {
    #[range(0.01, 1.0)]
    #[initial(Seconds(0.1))]
    pub delay: Seconds,
    #[range(0.01, 2.0)]
    #[initial(Seconds(0.5))]
    pub timeout: Seconds,
}

#[phoxal::payload]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reading {
    pub delay: Seconds,
    pub timeout: Seconds,
}

impl From<Settings> for Reading {
    fn from(settings: Settings) -> Self {
        Self {
            delay: settings.delay,
            timeout: settings.timeout,
        }
    }
}

#[phoxal::ports]
pub struct Ports {
    pub reading: StateOut<Reading>,
}
