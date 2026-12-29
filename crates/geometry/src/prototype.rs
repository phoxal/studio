//! Short-lived construction tools. A finished operation is a plain GLB with no
//! links to profiles, operand IDs, expressions or development tools.
mod mesh;
mod profile;
mod surface;
#[cfg(test)]
mod tests;

pub use mesh::Mesh;
pub use profile::{MAX_POINTS, Profile};
pub use surface::Surface;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Operation {
    Merge,
    Cut,
    Intersect,
}

/// Bound both generated assets and work on third-party meshes.
pub(crate) const MAX_FACES: usize = 16_384;
const SEGMENTS: u32 = 96;

fn check(cancel: &std::sync::atomic::AtomicBool) -> Result<(), String> {
    if cancel.load(std::sync::atomic::Ordering::Relaxed) {
        return Err("Shape preview cancelled.".into());
    }
    Ok(())
}
