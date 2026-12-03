/// Limits on the untrusted GLB input and the decoded allocation it can request.
pub const IMPORTER_VERSION: &str = "phoxal-static-glb-v1";
pub const MAX_SOURCE_BYTES: usize = 32 * 1024 * 1024;
pub const MAX_DECODED_BYTES: usize = 128 * 1024 * 1024;
pub const MAX_NODES: usize = 4096;
pub const MAX_DEPTH: usize = 128;
pub const MAX_PRIMITIVES: usize = 4096;
pub const MAX_VERTICES: usize = 2_000_000;
pub const MAX_TRIANGLES: usize = 2_000_000;
pub const MAX_IMAGE_EDGE: u32 = 4096;
pub const MAX_GENERATED_TANGENT_FAN: usize = 256;
