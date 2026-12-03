use super::{Budget, MAX_VERTICES, Material, Result};
use glam::{DMat3, DMat4, DVec3};
use gltf::{
    Semantic,
    accessor::{DataType, Dimensions},
    mesh::Mode,
};
use rapier3d::parry::{
    math::Vector,
    partitioning::{BvhNode, BvhNodeIndex, BvhNodeWide},
    shape::TriMesh,
};
use std::sync::Arc;

#[derive(Clone, Debug)]
pub struct Vertex {
    pub position: [f64; 3],
    pub normal: [f32; 3],
    /// Source tangents transformed into the canonical frame. Missing tangents remain explicit.
    pub tangent: Option<[f32; 4]>,
    pub tex_coords: [[f32; 2]; 2],
    pub color: [f32; 4],
}
#[derive(Clone, Debug)]
pub struct Primitive {
    pub material: usize,
    pub vertices: Vec<Vertex>,
    pub triangles: Vec<[u32; 3]>,
    /// Built once on the import worker, after node transforms and unit conversion.
    pub surface: Arc<TriMesh>,
}
impl Primitive {
    pub(super) fn retained_surface_bytes(&self) -> usize {
        // Parry 0.31's BVH estimator counts leaf indices without their Option tag.
        // Its dense VecMap reserves one entry per triangle, with Vec's minimum of four.
        self.surface.total_memory_size()
            + self.triangles.len().max(4)
                * (std::mem::size_of::<Option<BvhNodeIndex>>()
                    - std::mem::size_of::<BvhNodeIndex>())
            + 2 * std::mem::size_of::<usize>() // Arc's strong and weak counters.
    }
}
fn direction(v: [f32; 3]) -> Result<DVec3> {
    let v = DVec3::from_array(v.map(f64::from));
    if !v.is_finite() || v.length_squared() < 1e-20 {
        return Err("GLB has a non-finite or zero normal/tangent".into());
    }
    Ok(v.normalize())
}
fn attribute(
    a: &gltf::Accessor<'_>,
    dimensions: &[Dimensions],
    types: &[DataType],
    normalized_integer: bool,
) -> Result<()> {
    if !dimensions.contains(&a.dimensions())
        || !types.contains(&a.data_type())
        || (a.data_type() == DataType::F32 && a.normalized())
        || (a.data_type() != DataType::F32 && a.normalized() != normalized_integer)
    {
        return Err(
            "GLB vertex attribute has an invalid component type, normalization or shape".into(),
        );
    }
    if let Some(view) = a.view()
        && (!(view.offset() + a.offset()).is_multiple_of(4)
            || !view.stride().unwrap_or(a.size()).is_multiple_of(4))
    {
        // Tightly packed byte/short VEC3 colors use a padded four-byte stride in glTF.
        return Err("GLB vertex attributes require four-byte aligned elements".into());
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub(super) fn decode(
    p: &gltf::Primitive<'_>,
    node: usize,
    _mesh: usize,
    world: DMat4,
    bin: &[u8],
    materials: &[Material],
    budget: &mut Budget<'_>,
) -> Result<Primitive> {
    budget.check()?;
    if p.morph_targets().next().is_some() {
        return Err("GLB uses morph targets; export the intended static mesh".into());
    }
    let positions = p
        .get(&Semantic::Positions)
        .ok_or("GLB triangle meshes require POSITION")?;
    attribute(&positions, &[Dimensions::Vec3], &[DataType::F32], false)?;
    let count = positions.count();
    if count > MAX_VERTICES {
        return Err("GLB exceeds two million vertices".into());
    }
    for (semantic, a) in p.attributes() {
        if a.count() != count {
            return Err("GLB attributes disagree on their vertex count".into());
        }
        match semantic {
            Semantic::Positions | Semantic::Normals => {
                attribute(&a, &[Dimensions::Vec3], &[DataType::F32], false)?
            }
            Semantic::Tangents => attribute(&a, &[Dimensions::Vec4], &[DataType::F32], false)?,
            Semantic::Colors(_) => attribute(
                &a,
                &[Dimensions::Vec3, Dimensions::Vec4],
                &[DataType::F32, DataType::U8, DataType::U16],
                true,
            )?,
            Semantic::TexCoords(_) => attribute(
                &a,
                &[Dimensions::Vec2],
                &[DataType::F32, DataType::U8, DataType::U16],
                true,
            )?,
            Semantic::Joints(_) | Semantic::Weights(_) => {
                return Err("GLB uses skin attributes; export a static mesh".into());
            }
        }
    }
    let index_count = p.indices().map_or(count, |a| a.count());
    let triangle_count = match p.mode() {
        Mode::Triangles if index_count.is_multiple_of(3) => index_count / 3,
        Mode::TriangleStrip | Mode::TriangleFan if index_count >= 3 => index_count - 2,
        _ => return Err(
            "GLB supports triangle lists, strips and fans; export points/lines as a triangle mesh"
                .into(),
        ),
    };
    let flat = p.get(&Semantic::Normals).is_none();
    let material = p.material().index().unwrap_or(materials.len() - 1);
    let tangent_uv = materials[material]
        .normal_texture
        .filter(|_| !materials[material].unlit && (flat || p.get(&Semantic::Tangents).is_none()))
        .map(|slot| slot.tex_coord as usize);
    let expand = flat || tangent_uv.is_some();
    let output_count = if expand { triangle_count * 3 } else { count };
    budget.reserve_geometry(output_count, triangle_count)?;
    budget.reserve(
        (count + if expand { output_count } else { 0 }) * std::mem::size_of::<Vertex>()
            + index_count * std::mem::size_of::<u32>()
            + triangle_count * std::mem::size_of::<[u32; 3]>(),
    )?;
    let linear = DMat3::from_mat4(world);
    let determinant = linear.determinant();
    let normals_matrix = linear.inverse().transpose();
    if !determinant.is_finite()
        || determinant == 0.
        || !normals_matrix.is_finite()
        || world.row(3) != glam::DVec4::W
    {
        return Err(format!(
            "GLB node {node} has a singular or non-affine mesh transform"
        ));
    }
    for slot in materials[material].texture_slots() {
        if p.get(&Semantic::TexCoords(slot.tex_coord)).is_none() {
            return Err(format!(
                "GLB material requires missing TEXCOORD_{}",
                slot.tex_coord
            ));
        }
    }
    if let Some(a) = p.indices() {
        attribute_index(&a)?;
    }
    let reader = p.reader(|_| Some(bin));
    let positions = reader
        .read_positions()
        .ok_or("GLB position accessor cannot be decoded")?;
    let mut normals = reader.read_normals();
    let mut tangents = reader.read_tangents();
    let mut uv0 = reader.read_tex_coords(0).map(|v| v.into_f32());
    let mut uv1 = reader.read_tex_coords(1).map(|v| v.into_f32());
    let mut colors = reader.read_colors(0).map(|v| v.into_rgba_f32());
    let mut vertices = Vec::with_capacity(count);
    for (i, position) in positions.enumerate() {
        if i % 4096 == 0 {
            budget.check()?;
        }
        let position = DVec3::from_array(position.map(f64::from));
        if !position.is_finite() || position.abs().max_element() > f32::MAX as f64 {
            return Err("GLB source vertex is not finite".into());
        }
        let normal = normals
            .as_mut()
            .map(|n| {
                n.next()
                    .ok_or_else(|| "Truncated GLB normals".to_owned())
                    .and_then(direction)
            })
            .transpose()?;
        if normal.is_some_and(|n| !n.is_finite()) {
            return Err("GLB transformed normal is invalid".into());
        }
        let tangent = if let Some(normal) = normal {
            tangents
                .as_mut()
                .map(|t| -> Result<[f32; 4]> {
                    let [x, y, z, w] = t.next().ok_or("Truncated GLB tangents")?;
                    if w != 1. && w != -1. {
                        return Err("GLB tangent handedness must be +1 or -1".into());
                    }
                    let v = direction([x, y, z])?;
                    let v = (v - normal * v.dot(normal)).normalize();
                    if !v.is_finite() {
                        return Err("GLB tangent is parallel to its normal".into());
                    }
                    Ok([v.x as f32, v.y as f32, v.z as f32, w])
                })
                .transpose()?
        } else {
            None
        }; // glTF requires flat normals and ignores supplied tangents when normals are absent.
        let tex_coords = [
            uv0.as_mut()
                .map(|u| u.next().ok_or("Truncated GLB UV0"))
                .transpose()?
                .unwrap_or([0.; 2]),
            uv1.as_mut()
                .map(|u| u.next().ok_or("Truncated GLB UV1"))
                .transpose()?
                .unwrap_or([0.; 2]),
        ];
        let color = colors
            .as_mut()
            .map(|c| c.next().ok_or("Truncated GLB colors"))
            .transpose()?
            .unwrap_or([1.; 4]);
        if tex_coords.into_iter().flatten().any(|v| !v.is_finite())
            || color
                .into_iter()
                .any(|v| !v.is_finite() || !(0. ..=1.).contains(&v))
        {
            return Err("GLB vertex colors or texture coordinates are invalid".into());
        }
        vertices.push(Vertex {
            position: position.to_array(),
            normal: normal.unwrap_or(DVec3::ZERO).as_vec3().to_array(),
            tangent,
            tex_coords,
            color,
        });
    }
    if vertices.len() != count {
        return Err("GLB positions ended before their declared count".into());
    }
    let indices = if let Some(indices) = reader.read_indices() {
        let reserved = match p.indices().unwrap().data_type() {
            DataType::U8 => 255,
            DataType::U16 => 65535,
            _ => u32::MAX,
        };
        let mut out = Vec::with_capacity(index_count);
        for (i, index) in indices.into_u32().enumerate() {
            if i % 4096 == 0 {
                budget.check()?;
            }
            if index as usize >= count || index == reserved {
                return Err(
                    "GLB triangle index is out of range or reserved for primitive restart".into(),
                );
            }
            out.push(index);
        }
        out
    } else {
        (0..count as u32).collect()
    };
    if indices.len() != index_count {
        return Err("GLB indices ended before their declared count".into());
    }
    let mut triangles = Vec::with_capacity(triangle_count);
    for i in 0..triangle_count {
        if i % 4096 == 0 {
            budget.check()?;
        }
        let triangle = match p.mode() {
            Mode::Triangles => [indices[i * 3], indices[i * 3 + 1], indices[i * 3 + 2]],
            Mode::TriangleStrip if i % 2 == 0 => [indices[i], indices[i + 1], indices[i + 2]],
            Mode::TriangleStrip => [indices[i + 1], indices[i], indices[i + 2]],
            Mode::TriangleFan => [indices[0], indices[i + 1], indices[i + 2]],
            _ => unreachable!("validated triangle mode"),
        };
        let [a, b, c] = triangle.map(|i| DVec3::from_array(vertices[i as usize].position));
        if (b - a).cross(c - a).length_squared() > 0. {
            triangles.push(triangle);
        }
    }
    if triangles.is_empty() {
        return Err("GLB primitive contains no nondegenerate triangles".into());
    }
    if expand {
        let mut expanded = Vec::with_capacity(output_count);
        for (i, triangle) in triangles.iter_mut().enumerate() {
            if i % 4096 == 0 {
                budget.check()?;
            }
            let [a, b, c] = triangle.map(|i| DVec3::from_array(vertices[i as usize].position));
            let normal = (b - a).cross(c - a).normalize().as_vec3().to_array();
            for index in triangle {
                let mut v = vertices[*index as usize].clone();
                if flat {
                    v.normal = normal;
                }
                *index = expanded.len() as u32;
                expanded.push(v);
            }
        }
        vertices = expanded;
    }
    if let Some(uv) = tangent_uv {
        generate_tangents(&mut vertices, uv, budget)?;
    }
    for (i, v) in vertices.iter_mut().enumerate() {
        if i % 4096 == 0 {
            budget.check()?;
        }
        let position = world.transform_point3(DVec3::from_array(v.position));
        let normal = (normals_matrix * DVec3::from_array(v.normal.map(f64::from))).normalize();
        if !position.is_finite()
            || position.abs().max_element() > f32::MAX as f64
            || !normal.is_finite()
        {
            return Err(
                "GLB transformed vertex or normal cannot be represented by the renderer".into(),
            );
        }
        v.position = position.to_array();
        v.normal = normal.as_vec3().to_array();
        if let Some([x, y, z, w]) = v.tangent {
            let tangent = linear * direction([x, y, z])?;
            let tangent = (tangent - normal * tangent.dot(normal)).normalize();
            if !tangent.is_finite() || !w.is_finite() || w.abs() != 1. {
                return Err("GLB transformed tangent is invalid".into());
            }
            v.tangent = Some([
                tangent.x as f32,
                tangent.y as f32,
                tangent.z as f32,
                w * determinant.signum() as f32,
            ]);
        }
    }
    if determinant < 0. {
        for triangle in &mut triangles {
            triangle.swap(1, 2);
        }
    }
    // Parry's binned builder retains wide nodes and index maps, and temporarily holds
    // leaf nodes plus a second wide-node buffer while refitting. Vec's minimum capacity
    // is four for these element types. Reserve that peak before copying mesh buffers.
    let reserved = std::mem::size_of::<TriMesh>()
        + 2 * std::mem::size_of::<usize>()
        + vertices.len().max(4) * std::mem::size_of::<Vector>()
        + triangles.len().max(4)
            * (std::mem::size_of::<[u32; 3]>()
                + 2 * std::mem::size_of::<BvhNodeWide>()
                + std::mem::size_of::<BvhNode>()
                + std::mem::size_of::<BvhNodeIndex>()
                + std::mem::size_of::<Option<BvhNodeIndex>>());
    budget.reserve(reserved)?;
    let surface = TriMesh::new(
        vertices
            .iter()
            .map(|v| Vector::from_array(v.position))
            .collect(),
        triangles.clone(),
    )
    .map_err(|e| format!("Cannot prepare GLB surfaces: {e}"))?;
    budget.check()?;
    let primitive = Primitive {
        material,
        vertices,
        triangles,
        surface: Arc::new(surface),
    };
    budget.adjust_reservation(reserved, primitive.retained_surface_bytes())?;
    Ok(primitive)
}
fn generate_tangents(vertices: &mut [Vertex], uv: usize, budget: &mut Budget<'_>) -> Result<()> {
    // Generate in original mesh space, before nonuniform scale and reflection. Each corner is
    // separate so mirrored UV seams cannot overwrite a shared vertex's tangent handedness.
    // MikkTSpace can form quadratic subgroups around one welded vertex. Bound that fan
    // before entering the library, and budget its linear workspace plus the largest subgroup.
    budget.reserve(vertices.len() * 512)?;
    let fan = {
        let mut counts = std::collections::BTreeMap::<[u32; 8], usize>::new();
        let mut fan = 0;
        for (i, vertex) in vertices.iter().enumerate() {
            if i % 4096 == 0 {
                budget.check()?;
            }
            let mut key = [0; 8];
            for (slot, value) in key.iter_mut().zip(
                vertex
                    .position
                    .map(|v| v as f32)
                    .into_iter()
                    .chain(vertex.normal)
                    .chain(vertex.tex_coords[uv]),
            ) {
                *slot = if value == 0. { 0 } else { value.to_bits() };
            }
            let count = counts.entry(key).or_default();
            *count += 1;
            fan = fan.max(*count);
            if fan > super::MAX_GENERATED_TANGENT_FAN {
                return Err("GLB normal-map tangent generation exceeds 256 corners at one welded vertex; export source tangents".into());
            }
        }
        fan
    };
    budget.reserve(fan * fan * std::mem::size_of::<usize>())?;
    struct Input<'a> {
        vertices: &'a mut [Vertex],
        uv: usize,
        missing: bool,
    }
    impl bevy_mikktspace::Geometry for Input<'_> {
        fn num_faces(&self) -> usize {
            self.vertices.len() / 3
        }
        fn num_vertices_of_face(&self, _: usize) -> usize {
            3
        }
        fn position(&self, f: usize, v: usize) -> [f32; 3] {
            self.vertices[f * 3 + v].position.map(|x| x as f32)
        }
        fn normal(&self, f: usize, v: usize) -> [f32; 3] {
            self.vertices[f * 3 + v].normal
        }
        fn tex_coord(&self, f: usize, v: usize) -> [f32; 2] {
            self.vertices[f * 3 + v].tex_coords[self.uv]
        }
        fn set_tangent(&mut self, t: Option<bevy_mikktspace::TangentSpace>, f: usize, v: usize) {
            self.missing |= t.is_none();
            self.vertices[f * 3 + v].tangent = t.map(|t| t.tangent_encoded());
        }
    }
    let mut input = Input {
        vertices,
        uv,
        missing: false,
    };
    bevy_mikktspace::generate_tangents(&mut input)
        .map_err(|e| format!("GLB tangent generation: {e}"))?;
    budget.check()?;
    if input.missing {
        return Err("GLB normal map needs valid UV triangles or exported tangents".into());
    }
    Ok(())
}
fn attribute_index(a: &gltf::Accessor<'_>) -> Result<()> {
    if a.dimensions() != Dimensions::Scalar
        || ![DataType::U8, DataType::U16, DataType::U32].contains(&a.data_type())
        || a.normalized()
        || a.view().is_some_and(|v| v.stride().is_some())
    {
        return Err("GLB indices require unnormalized tightly packed unsigned scalars".into());
    }
    Ok(())
}
