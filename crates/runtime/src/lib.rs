//! Supervise bounded native Driver and Scenario application processes.

#[cfg(any(target_os = "linux", target_os = "macos"))]
mod driver;
pub mod elf;
mod error;
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub mod native;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod scenario;

pub use error::Error;
