//! Native static GLB evaluation over frozen source bytes and authored import settings.
mod asset;
mod container;
mod decode;
mod display_edges;
mod limits;
mod material;
mod mesh;
mod picking;
mod step_mass;
mod volume;

pub use asset::{Asset, SourceNode, asset_key, decoder_identity};
pub use decode::{decode, decode_step};
pub use display_edges::{DisplaySegment, MAX_DISPLAY_EDGE_BYTES};
pub use limits::MAX_SOURCE_BYTES;
pub use material::{Alpha, Image, Material, Pixels, Texture, TextureSlot};
pub use mesh::{Primitive, Vertex};
pub use picking::{SurfaceSample, VisibleHit, srgb_to_linear};
pub use volume::Volume;

use decode::Budget;
use glam::{DMat3, DVec3};
use limits::{
    MAX_DECODED_BYTES, MAX_DEPTH, MAX_GENERATED_TANGENT_FAN, MAX_IMAGE_EDGE, MAX_NODES,
    MAX_PRIMITIVES, MAX_TRIANGLES, MAX_VERTICES,
};
use phoxal_tooling::model::GltfSettings;

type Result<T> = std::result::Result<T, String>;

fn source_rotation(settings: GltfSettings) -> Result<DMat3> {
    let [x, y, z] = settings.basis()?.map(DVec3::from_array);
    Ok(DMat3::from_cols(x, y, z).transpose())
}
