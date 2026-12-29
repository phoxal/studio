use super::{
    Asset, MAX_DECODED_BYTES, MAX_DEPTH, MAX_PRIMITIVES, MAX_TRIANGLES, MAX_VERTICES, Result,
    SourceNode,
};
use super::{asset_key, container, material, mesh, volume};
use glam::DMat4;
use phoxal_tooling::model::GltfSettings;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

pub(super) struct Budget<'a> {
    cancel: &'a AtomicBool,
    bytes: usize,
    vertices: usize,
    triangles: usize,
}
impl Budget<'_> {
    pub(super) fn check(&self) -> Result<()> {
        if self.cancel.load(Ordering::Acquire) {
            Err("GLB import canceled".into())
        } else {
            Ok(())
        }
    }
    pub(super) fn reserve(&mut self, bytes: usize) -> Result<()> {
        self.check()?;
        let total = self
            .bytes
            .checked_add(bytes)
            .ok_or("GLB decoded byte budget overflow")?;
        if total > MAX_DECODED_BYTES {
            return Err("GLB exceeds its 128 MiB decoded data budget".into());
        }
        self.bytes = total;
        Ok(())
    }

    pub(super) fn reserve_geometry(&mut self, vertices: usize, triangles: usize) -> Result<()> {
        let vertices = self
            .vertices
            .checked_add(vertices)
            .ok_or("GLB vertex budget overflow")?;
        let triangles = self
            .triangles
            .checked_add(triangles)
            .ok_or("GLB triangle budget overflow")?;
        if vertices > MAX_VERTICES || triangles > MAX_TRIANGLES {
            return Err("GLB exceeds two million evaluated vertices or triangles".into());
        }
        self.vertices = vertices;
        self.triangles = triangles;
        Ok(())
    }

    pub(super) fn adjust_reservation(&mut self, reserved: usize, retained: usize) -> Result<()> {
        if retained > reserved {
            self.reserve(retained - reserved)?;
        } else {
            self.bytes -= reserved - retained;
        }
        Ok(())
    }
}

/// Decode frozen bytes only. This function cannot open external files or execute source behavior.
/// Run it on an import worker, never in an editor input or rendering callback.
pub fn decode(source: Arc<[u8]>, settings: GltfSettings, cancel: &AtomicBool) -> Result<Asset> {
    use sha2::{Digest, Sha256};
    let rotation = super::source_rotation(settings)?;
    let mut budget = Budget {
        cancel,
        bytes: 0,
        vertices: 0,
        triangles: 0,
    };
    budget.check()?;
    let glb = container::open(&source)?;
    let bin = glb
        .blob
        .as_deref()
        .ok_or("GLB needs one embedded binary chunk")?;
    container::validate(&glb.document, bin, &budget)?;
    let scenes = glb.scenes().collect::<Vec<_>>();
    let scene = glb
        .default_scene()
        .or_else(|| (scenes.len() == 1).then(|| scenes[0].clone()))
        .ok_or(
            "GLB needs a default scene or exactly one scene; export the intended static assembly",
        )?;
    let source_digest: [u8; 32] = Sha256::digest(&source).into();
    let cache_key = asset_key(source_digest, settings)?;
    let (materials, textures, images) = material::decode(&glb.document, bin, &mut budget)?;
    let canonical = DMat4::from_mat3(rotation * settings.unit_scale);
    let mut nodes = Vec::new();
    let mut primitives = Vec::new();
    let mut pending = scene
        .nodes()
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .map(|node| (node, None, DMat4::IDENTITY, 0))
        .collect::<Vec<_>>();
    while let Some((node, _parent, parent_world, depth)) = pending.pop() {
        budget.check()?;
        if depth > MAX_DEPTH {
            return Err("GLB hierarchy exceeds 128 levels".into());
        }
        let local = DMat4::from_cols_array_2d(&node.transform().matrix().map(|r| r.map(f64::from)));
        let world = parent_world * local;
        if !world.is_finite() {
            return Err(format!(
                "GLB node {} has a non-finite transform",
                node.index()
            ));
        }
        nodes.push(SourceNode {
            name: node.name().map(str::to_owned),
        });
        if let Some(source_mesh) = node.mesh() {
            if node.skin().is_some() || source_mesh.weights().is_some() || node.weights().is_some()
            {
                return Err(format!(
                    "GLB node {} uses skinning or morph weights; export a static mesh",
                    node.index()
                ));
            }
            for p in source_mesh.primitives() {
                if primitives.len() == MAX_PRIMITIVES {
                    return Err("GLB exceeds 4096 mesh primitives".into());
                }
                primitives.push(mesh::decode(
                    &p,
                    node.index(),
                    source_mesh.index(),
                    canonical * world,
                    bin,
                    &materials,
                    &mut budget,
                )?);
            }
        }
        for child in node.children().collect::<Vec<_>>().into_iter().rev() {
            pending.push((child, Some(node.index()), world, depth + 1));
        }
    }
    if primitives.is_empty() {
        return Err("The selected GLB scene contains no static triangle meshes".into());
    }
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for p in &primitives {
        for index in p.triangles.iter().flatten() {
            let v = &p.vertices[*index as usize];
            for i in 0..3 {
                lo[i] = lo[i].min(v.position[i]);
                hi[i] = hi[i].max(v.position[i]);
            }
        }
    }
    let volumes = volume::qualify(&primitives, cancel);
    if let Ok(volumes) = &volumes {
        budget.reserve(volumes.iter().map(|volume| volume.retained_bytes).sum())?;
    }
    if cancel.load(Ordering::Acquire) {
        return Err("Import cancelled".into());
    }
    Ok(Asset {
        volumes,
        surface: Default::default(),
        source,
        source_digest,
        cache_key,
        settings,
        nodes,
        primitives,
        materials,
        textures,
        images,
        bounds: (lo, hi),
        display_edges: Arc::default(),
        step_mass: None,
        derived_mesh: None,
        cad_base_digest: None,
    })
}

/// Admit the private tessellation and reports produced from one captured STEP revision.
pub fn decode_step(
    source: Arc<[u8]>,
    mesh: Arc<[u8]>,
    mass_report: &str,
    display_edges: &str,
    settings: GltfSettings,
    cancel: &AtomicBool,
) -> Result<Asset> {
    use sha2::{Digest, Sha256};
    let step_mass = super::step_mass::StepMass::parse(mass_report, settings)?;
    let mut asset = decode(mesh, settings, cancel)?;
    asset.display_edges = super::display_edges::parse(display_edges, settings)?.into();
    let original_digest: [u8; 32] = Sha256::digest(&source).into();
    let mut key = Sha256::new();
    key.update(b"phoxal.step.v2\0");
    key.update(original_digest);
    key.update(asset.cache_key);
    key.update(mass_report.as_bytes());
    key.update(display_edges.as_bytes());
    asset.cache_key = key.finalize().into();
    let mesh_digest = asset.source_digest;
    asset.source_digest = original_digest;
    asset.derived_mesh = Some((std::mem::replace(&mut asset.source, source), mesh_digest));
    asset.step_mass = step_mass;
    Ok(asset)
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::{Budget, MAX_DECODED_BYTES, MAX_VERTICES};

    #[test]
    fn checks_allocation_geometry_and_cancellation_budgets() {
        let cancelled = AtomicBool::new(false);
        let mut budget = Budget {
            cancel: &cancelled,
            bytes: 0,
            vertices: 0,
            triangles: 0,
        };
        budget.reserve(MAX_DECODED_BYTES).unwrap();
        assert!(budget.reserve(1).is_err());
        budget.reserve_geometry(MAX_VERTICES, 1).unwrap();
        assert!(budget.reserve_geometry(1, 0).is_err());
        cancelled.store(true, Ordering::Release);
        assert!(budget.check().is_err());
    }
}
