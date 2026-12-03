//! Shared exact Sketch geometry for Studio and revision-checked authoring.
mod arc;
mod boundary;
mod curve;
mod paths;

pub use arc::{Arc, ArcError};
pub use boundary::{Boundary, CutoutFit, profile_curves};
pub use curve::{Curve, OverlappingCurves, TOLERANCE};
pub use paths::{
    Connection, End, OutlineError, closed_component, connect, join_paths, validate_curves,
};
