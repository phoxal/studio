#![no_std]

use phoxal::{
    api::Error,
    driver::{Context, Driver},
};

#[derive(Default)]
pub struct Simulation;

#[phoxal::api]
impl Simulation {}

impl Driver for Simulation {
    fn tick(&mut self, _: &mut Context<'_>) -> Result<(), Error> {
        Ok(())
    }
}
