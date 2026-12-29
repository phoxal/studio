//! Mechanical lowering and decoded geometry shared by authoring, rendering and execution.
pub mod assembly;
pub mod contact;
pub mod design_settings;
pub mod fastener;
pub mod imported;
pub mod mechanics;
pub mod prototype;
pub mod sketch;
pub mod step_worker;

#[cfg(test)]
#[path = "../../../tests/support/glb.rs"]
mod glb_fixture;
#[cfg(test)]
#[path = "../../../tests/support/test_data.rs"]
mod test_data;
