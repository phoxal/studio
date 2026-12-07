//! Schema 1 source authority for authored Components, Systems, Scenes and Scenarios.
mod cad_parameters;
mod connectivity;
mod contour_constraints;
mod document;
mod edit;
mod line_constraints;
mod parse;
mod point_midpoint;
mod point_symmetry;
mod sketch_offsets;
mod sketch_section;
mod sketch_tangent;
mod types;
mod vocabulary;

pub use connectivity::{HardwareRequirement, HostTarget, InterfaceKind, InterfaceRef, Wire};
pub(crate) use connectivity::{PhysicalConnectivity, UsbRole};
pub use contour_constraints::{CadContour, CadContourAxis, CadContourError, CadContourSegment};
pub use document::{Issue, SourceDocument, ValidatedAssembly};
pub use edit::{Edit, RemovalDependency, SolidAppearance, resource_target};
pub use line_constraints::{SketchLineConstraint, SketchLineRelation, SketchSegmentRef};
pub use parse::material_presets;
pub use point_symmetry::{SketchPointSymmetry, SketchSymmetryAxis};
pub use sketch_offsets::{OffsetGeometry, SketchBoundaryRef, SketchOffset, path_curves};
pub use sketch_section::{
    SketchProjectedFace, SketchSectionLink, SolidSection, identify_projected_face, solid_section,
};
pub use sketch_tangent::SketchTangentArc;
pub use types::*;

pub const SCHEMA_VERSION: &str = "1";
pub(super) const PROGRAM_SETTING_VALUE_FIELDS: [&str; 9] = [
    "value",
    "solid",
    "parameter",
    "measure",
    "a",
    "b",
    "region",
    "a_region",
    "b_region",
];

pub(crate) const SYSTEM_EXECUTION_ASSIGNMENT: &str =
    "Execution uses the System Host. Remove the execution assignment.";
pub(crate) const EXECUTION_ALIAS: &str =
    "Execution aliases are unsupported. Choose Computing in the System Host selection.";

/// The single Driver belongs to its definition package, never to an arbitrary source location.
pub const DRIVER_DIRECTORY: &str = "driver";
pub const DRIVER_MANIFEST: &str = "driver/Cargo.toml";
