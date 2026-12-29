//! Schema 1 source authority for authored Components, Systems, Scenes and Scenarios.
mod connectivity;
mod document;
mod edit;
mod parse;
mod types;
mod vocabulary;

pub use connectivity::{HardwareRequirement, HostTarget, InterfaceKind, InterfaceRef, Wire};
pub(crate) use connectivity::{PhysicalConnectivity, UsbRole};
pub use document::{Issue, SourceDocument, ValidatedAssembly};
pub use edit::{Edit, RemovalDependency, SolidAppearance, resource_target};
pub use parse::material_presets;
pub use types::*;

pub const SCHEMA_VERSION: &str = "1";
pub(super) const PROGRAM_SETTING_VALUE_FIELDS: [&str; 8] = [
    "value", "solid", "measure", "a", "b", "region", "a_region", "b_region",
];

pub(crate) const SYSTEM_EXECUTION_ASSIGNMENT: &str =
    "Execution uses the System Host. Remove the execution assignment.";
pub(crate) const EXECUTION_ALIAS: &str =
    "Execution aliases are unsupported. Choose Computing in the System Host selection.";

/// The single Driver belongs to its definition package, never to an arbitrary source location.
pub const DRIVER_DIRECTORY: &str = "driver";
pub const DRIVER_MANIFEST: &str = "driver/Cargo.toml";
