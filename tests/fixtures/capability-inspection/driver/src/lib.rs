#![no_std]
use phoxal::{
    api::Error,
    driver::{Context, Driver},
};
#[derive(Default)]
pub struct Probe;
#[phoxal::api]
impl Probe {}
#[phoxal::driver]
impl Driver for Probe {
    fn tick(&mut self, ctx: &mut Context<'_>) -> Result<(), Error> {
        physical::Bindings::default().light_led.set(ctx, true)
    }
}
