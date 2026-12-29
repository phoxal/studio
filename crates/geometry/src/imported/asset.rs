use super::limits::IMPORTER_VERSION;
use super::step_mass::StepMass;
use super::{DisplaySegment, Image, Material, Pixels, Primitive, Result, Texture, Vertex, Volume};
use phoxal_tooling::model::{GeometryFormat, GltfSettings};
use std::sync::Arc;

#[derive(Clone, Debug)]
pub struct SourceNode {
    pub name: Option<String>,
}
#[derive(Clone, Debug)]
pub struct Asset {
    pub source: Arc<[u8]>,
    pub source_digest: [u8; 32],
    pub cache_key: [u8; 32],
    pub settings: GltfSettings,
    pub nodes: Vec<SourceNode>,
    pub primitives: Vec<Primitive>,
    pub materials: Vec<Material>,
    pub textures: Vec<Texture>,
    pub images: Vec<Image>,
    pub bounds: ([f64; 3], [f64; 3]),
    pub display_edges: Arc<[DisplaySegment]>,
    pub volumes: Result<Vec<Volume>>,
    pub(super) surface: std::sync::OnceLock<Result<crate::prototype::Surface>>,
    pub(crate) step_mass: Option<StepMass>,
    pub(super) derived_mesh: Option<(Arc<[u8]>, [u8; 32])>,
    pub(super) cad_base_digest: Option<[u8; 32]>,
}
impl Asset {
    /// Only prepare triangle contacts when explicitly requested. Most GLBs
    /// contain decoration and can use simpler independent collision shapes.
    pub fn surface(&self) -> Result<&crate::prototype::Surface> {
        self.surface
            .get_or_init(|| {
                let mesh = crate::prototype::Mesh::from_asset(self)?;
                crate::prototype::Surface::from_mesh(&mesh)
            })
            .as_ref()
            .map_err(Clone::clone)
    }

    /// Exact volume reported by the CAD evaluator, in cubic metres.
    pub fn volume(&self) -> Option<f64> {
        self.step_mass.map(StepMass::volume)
    }

    /// Digest of the authored file used to prepare this asset.
    pub fn input_digest(&self) -> [u8; 32] {
        self.cad_base_digest.unwrap_or(self.source_digest)
    }

    /// Bind an evaluated STEP asset to the exact revision of its imported CAD base.
    #[must_use]
    pub fn with_cad_base(mut self, base: &[u8]) -> Self {
        use sha2::{Digest, Sha256};
        let digest: [u8; 32] = Sha256::digest(base).into();
        let mut key = Sha256::new();
        key.update(b"phoxal.cad-base.v1\0");
        key.update(self.cache_key);
        key.update(digest);
        self.cache_key = key.finalize().into();
        self.cad_base_digest = Some(digest);
        self
    }

    pub fn source_format(&self) -> GeometryFormat {
        if self.derived_mesh.is_some() {
            GeometryFormat::Step
        } else {
            GeometryFormat::Glb
        }
    }

    /// Render-ready bytes. A STEP asset retains its exact source separately.
    pub fn mesh_bytes(&self) -> &Arc<[u8]> {
        self.derived_mesh
            .as_ref()
            .map_or(&self.source, |mesh| &mesh.0)
    }

    pub fn mesh_digest(&self) -> [u8; 32] {
        self.derived_mesh
            .as_ref()
            .map_or(self.source_digest, |mesh| mesh.1)
    }

    /// Conservative retained allocation accounting for a collection of decoded assets. Shared
    /// results are counted once by their owner; in-flight decoder workspace has its own budget.
    pub fn retained_bytes(&self) -> usize {
        let mut bytes = std::mem::size_of::<Self>() + self.source.len();
        bytes = bytes.saturating_add(self.derived_mesh.as_ref().map_or(0, |mesh| mesh.0.len()));
        bytes = bytes.saturating_add(std::mem::size_of_val(self.display_edges.as_ref()));
        bytes = bytes.saturating_add(self.nodes.capacity() * std::mem::size_of::<SourceNode>());
        for node in &self.nodes {
            bytes = bytes.saturating_add(node.name.as_ref().map_or(0, String::capacity));
        }
        bytes = bytes.saturating_add(self.primitives.capacity() * std::mem::size_of::<Primitive>());
        for p in &self.primitives {
            bytes = bytes.saturating_add(p.vertices.capacity() * std::mem::size_of::<Vertex>());
            bytes = bytes.saturating_add(p.triangles.capacity() * std::mem::size_of::<[u32; 3]>());
            bytes = bytes.saturating_add(p.retained_surface_bytes());
        }
        bytes = bytes.saturating_add(self.materials.capacity() * std::mem::size_of::<Material>());
        for material in &self.materials {
            bytes = bytes.saturating_add(material.name.as_ref().map_or(0, String::capacity));
        }
        bytes = bytes.saturating_add(self.textures.capacity() * std::mem::size_of::<Texture>());
        bytes = bytes.saturating_add(self.images.capacity() * std::mem::size_of::<Image>());
        for image in &self.images {
            bytes = bytes.saturating_add(image.name.as_ref().map_or(0, String::capacity));
            bytes = bytes.saturating_add(match &image.pixels {
                Pixels::Rgba8(data) => data.len(),
                Pixels::Rgba16(data) => data.len() * 2,
            });
        }
        bytes = bytes.saturating_add(match &self.volumes {
            Ok(volumes) => {
                volumes.capacity() * std::mem::size_of::<Volume>()
                    + volumes.iter().map(|v| v.retained_bytes).sum::<usize>()
            }
            Err(error) => error.capacity(),
        });
        // Budget for the optional triangle tree even if prepared after insertion.
        let count = self
            .primitives
            .iter()
            .map(|p| p.triangles.len())
            .sum::<usize>();
        if count <= crate::prototype::MAX_FACES {
            bytes = bytes.saturating_add(count * 448);
        }
        bytes
    }
}
/// Derived data belongs to this exact decoder source and acquired dependency graph. Absolute
/// checkout paths never enter the identity, and a dependency/source change cannot reuse old data.
pub fn decoder_identity() -> [u8; 32] {
    use sha2::{Digest, Sha256};
    static ID: std::sync::OnceLock<[u8; 32]> = std::sync::OnceLock::new();
    *ID.get_or_init(|| {
        let mut hash = Sha256::new();
        hash.update(IMPORTER_VERSION.as_bytes());
        hash.update(std::env::consts::ARCH.as_bytes());
        for source in [
            include_bytes!("asset.rs").as_slice(),
            include_bytes!("decode.rs"),
            include_bytes!("display_edges.rs"),
            include_bytes!("limits.rs"),
            include_bytes!("container.rs"),
            include_bytes!("material.rs"),
            include_bytes!("mesh.rs"),
            include_bytes!("picking.rs"),
            include_bytes!("step_mass.rs"),
            include_bytes!("volume.rs"),
            include_bytes!("../prototype.rs"),
            include_bytes!("../prototype/mesh.rs"),
            include_bytes!("../prototype/surface.rs"),
            include_bytes!("../../Cargo.toml"),
            include_bytes!("../../../../Cargo.lock"),
        ] {
            hash.update((source.len() as u64).to_le_bytes());
            hash.update(source);
        }
        hash.finalize().into()
    })
}
pub fn asset_key(source_digest: [u8; 32], settings: GltfSettings) -> Result<[u8; 32]> {
    use sha2::{Digest, Sha256};
    settings.basis()?;
    let mut key = Sha256::new();
    key.update(IMPORTER_VERSION.as_bytes());
    key.update(decoder_identity());
    key.update(source_digest);
    key.update(settings.unit_scale.to_le_bytes());
    key.update(settings.source_up.name().as_bytes());
    key.update(settings.source_forward.name().as_bytes());
    Ok(key.finalize().into())
}
