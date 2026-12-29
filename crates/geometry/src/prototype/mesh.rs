use super::{MAX_FACES, Operation, Profile, check};
use crate::imported::{self, Asset};
use boolmesh::prelude::{Manifold, OpType, compute_boolean};
use glam::{DQuat, DVec3};
use phoxal_tooling::{
    model::GltfSettings,
    source::{Geometry, Pose},
};
use std::{collections::BTreeMap, sync::atomic::AtomicBool};

#[derive(Clone, Debug)]
pub struct Mesh {
    pub(super) vertices: Vec<DVec3>,
    pub(super) faces: Vec<[u32; 3]>,
}

impl Mesh {
    /// Verify a single, consistently oriented surface after welding split GLB normals.
    pub(super) fn new(vertices: Vec<DVec3>, mut faces: Vec<[u32; 3]>) -> Result<Self, String> {
        if !(4..=MAX_FACES).contains(&faces.len()) {
            return Err(format!("Use one solid with 4 to {MAX_FACES} triangles."));
        }
        let mut positions = Vec::new();
        let mut welded = BTreeMap::new();
        let mut edges = BTreeMap::new();
        for (face_id, face) in faces.iter_mut().enumerate() {
            for id in face.iter_mut() {
                let p = *vertices
                    .get(*id as usize)
                    .ok_or("Missing corner in the mesh.")?;
                if !p.is_finite() || p.abs().max_element() > 1e4 {
                    return Err("The shape exceeds the 10 km coordinate limit.".into());
                }
                let bits = p.to_array().map(|x| if x == 0. { 0 } else { x.to_bits() });
                *id = *welded.entry(bits).or_insert_with(|| {
                    positions.push(p);
                    (positions.len() - 1) as u32
                });
            }
            let [a, b, c] = face.map(|id| positions[id as usize]);
            if (b - a).cross(c - a).length_squared() <= 1e-32 {
                return Err(
                    "The shape contains a collapsed face. Increase the smallest dimension.".into(),
                );
            }
            for i in 0..3 {
                if edges
                    .insert((face[i], face[(i + 1) % 3]), face_id)
                    .is_some()
                {
                    return Err("A mesh edge is shared by overlapping or reversed faces.".into());
                }
            }
        }
        let mut seen = vec![false; faces.len()];
        let mut stack = vec![0];
        while let Some(index) = stack.pop() {
            if std::mem::replace(&mut seen[index], true) {
                continue;
            }
            let face = faces[index];
            for i in 0..3 {
                stack.push(
                    *edges
                        .get(&(face[(i + 1) % 3], face[i]))
                        .ok_or("The mesh has an open edge. Use a closed solid.")?,
                );
            }
        }
        if seen.contains(&false) {
            return Err(
                "The result has separate pieces. Keep the solids separate or overlap them.".into(),
            );
        }
        let mut result = Self {
            vertices: positions,
            faces,
        };
        let volume = result.volume();
        if volume.abs() < 1e-15 {
            return Err("The resulting volume is too small.".into());
        }
        if volume < 0. {
            for face in &mut result.faces {
                face.swap(1, 2);
            }
        }
        Ok(result)
    }

    pub(crate) fn creases(&self) -> Vec<[[f64; 3]; 2]> {
        let mut normals = BTreeMap::<(u32, u32), DVec3>::new();
        let mut edges = Vec::new();
        for face in &self.faces {
            let [a, b, c] = face.map(|id| self.vertices[id as usize]);
            let normal = (b - a).cross(c - a).normalize();
            for i in 0..3 {
                let (u, v) = (face[i], face[(i + 1) % 3]);
                if let Some(other) = normals.remove(&(v, u)) {
                    if normal.dot(other) < 30_f64.to_radians().cos() {
                        edges.push([u, v].map(|id| self.vertices[id as usize].to_array()));
                    }
                } else {
                    normals.insert((u, v), normal);
                }
            }
        }
        edges
    }

    pub fn from_asset(asset: &Asset) -> Result<Self, String> {
        let mut vertices = Vec::new();
        let mut faces = Vec::new();
        for prim in &asset.primitives {
            if faces.len() + prim.triangles.len() > MAX_FACES {
                return Err(format!(
                    "Simplify this mesh to at most {MAX_FACES} faces before shaping it."
                ));
            }
            let first = vertices.len() as u32;
            vertices.extend(prim.vertices.iter().map(|p| DVec3::from_array(p.position)));
            faces.extend(prim.triangles.iter().map(|f| f.map(|i| i + first)));
        }
        Self::new(vertices, faces)
    }

    pub fn primitive(g: &Geometry) -> Result<Self, String> {
        use rapier3d::parry::shape::{Ball, Capsule};
        let (positions, indices) = match g {
            Geometry::Box([x, y, z]) => {
                return Profile::rectangle(*x, *y)?.extrude(-z / 2., z / 2.);
            }
            Geometry::Cylinder { radius, length } => {
                return Profile::circle(*radius)?.extrude(-length / 2., length / 2.);
            }
            Geometry::Sphere(r) if *r > 0. => Ball::new(*r).to_trimesh(64, 32),
            Geometry::Capsule { radius, length } if *radius > 0. && *length >= 2. * radius => {
                if *length == 2. * radius {
                    Ball::new(*radius).to_trimesh(64, 32)
                } else {
                    Capsule::new_z(length / 2. - radius, *radius).to_trimesh(64, 32)
                }
            }
            _ => return Err("Use a supported primitive or a prepared mesh.".into()),
        };
        Self::new(
            positions
                .into_iter()
                .map(|v| DVec3::from_array(v.to_array()))
                .collect(),
            indices,
        )
    }

    /// The six patches share identical coordinates on the twelve seams.
    pub fn rounded_box(size: [f64; 3], radius: f64) -> Result<Self, String> {
        let half = DVec3::from_array(size) * 0.5;
        if !radius.is_finite() || radius <= 0. || !half.is_finite() || radius >= half.min_element()
        {
            return Err("Use a radius smaller than half the shortest side.".into());
        }
        let core = half - DVec3::splat(radius);
        let divisions = 6;
        let count = 2 * divisions + 2;
        let mut points = Vec::new();
        let mut faces = Vec::new();
        for n in 0..3 {
            for dir in [-1., 1.] {
                let first = points.len() as u32;
                for u in 0..count {
                    for v in 0..count {
                        let mut p = DVec3::ZERO;
                        p[n] = dir * half[n];
                        for (axis, i) in [((n + 1) % 3, u), ((n + 2) % 3, v)] {
                            let (sign, k) = if i <= divisions {
                                (-1., i)
                            } else {
                                (1., count - 1 - i)
                            };
                            p[axis] = sign
                                * if k == 0 {
                                    half[axis]
                                } else {
                                    core[axis]
                                        + radius * f64::from(divisions - k) / f64::from(divisions)
                                };
                        }
                        let closest = p.clamp(-core, core);
                        points.push(closest + (p - closest).normalize() * radius);
                        if u > 0 && v > 0 {
                            let id = first + u * count + v;
                            let (a, b, c, d) = (id - count - 1, id - 1, id, id - count);
                            if dir > 0. {
                                faces.extend([[a, b, c], [c, d, a]]);
                            } else {
                                faces.extend([[a, c, b], [c, a, d]]);
                            }
                        }
                    }
                }
            }
        }
        Self::new(points, faces)
    }

    pub fn volume(&self) -> f64 {
        let origin = self.vertices[0];
        self.faces
            .iter()
            .map(|face| {
                let [a, b, c] = face.map(|i| self.vertices[i as usize] - origin);
                a.dot(b.cross(c)) / 6.
            })
            .sum()
    }
    pub fn transformed(mut self, pose: Pose) -> Result<Self, String> {
        let rotation = DQuat::from_array(pose.rotation);
        let translation = DVec3::from_array(pose.position);
        if !rotation.is_normalized() || !translation.is_finite() {
            return Err("Invalid tool placement.".into());
        }
        for v in &mut self.vertices {
            *v = rotation * *v + translation;
            if !v.is_finite() || v.abs().max_element() > 1e4 {
                return Err("Move the tool closer to the target.".into());
            }
        }
        Ok(self)
    }
    fn manifold(&self) -> Result<Manifold, String> {
        let points = self
            .vertices
            .iter()
            .flat_map(|p| p.to_array())
            .collect::<Vec<_>>();
        let indices = self
            .faces
            .iter()
            .flatten()
            .map(|&id| id as usize)
            .collect::<Vec<_>>();
        Manifold::new(&points, &indices)
    }
    pub fn combine(
        &self,
        other: &Self,
        operation: Operation,
        cancel: &AtomicBool,
    ) -> Result<Self, String> {
        check(cancel)?;
        self.check_intersections()?;
        other.check_intersections()?;
        check(cancel)?;
        let op = match operation {
            Operation::Merge => OpType::Add,
            Operation::Cut => OpType::Subtract,
            Operation::Intersect => OpType::Intersect,
        };
        let empty = match operation {
            Operation::Merge => "Overlap the shapes to merge them into one solid.",
            Operation::Cut => "The cut must leave some material. Reduce the cutter or move it.",
            Operation::Intersect => "The solids must share some volume to intersect.",
        };
        let output = std::panic::catch_unwind(|| {
            let a = self.manifold()?;
            let b = other.manifold()?;
            compute_boolean(&a, &b, op)
        })
        .map_err(|_| "Could not combine these shapes. Move the tool away from a coincident edge.")?
        .map_err(|error| {
            if error.starts_with("empty") {
                empty.to_string()
            } else {
                format!("Could not combine these shapes. {error}")
            }
        })?;
        check(cancel)?;
        if output.nf == 0 {
            return Err(empty.into());
        }
        if output.nf > MAX_FACES || !output.is_manifold() {
            return Err(
                "Simplify the operands or move the tool so the result is one closed solid.".into(),
            );
        }
        let vertices = output
            .ps
            .iter()
            .map(|p| DVec3::from_array(p.to_array()))
            .collect();
        let faces = output
            .hs
            .as_chunks::<3>()
            .0
            .iter()
            .map(|edges| {
                [
                    edges[0].tail as u32,
                    edges[1].tail as u32,
                    edges[2].tail as u32,
                ]
            })
            .collect();
        let result = Self::new(vertices, faces)?;
        if (result.volume() - self.volume()).abs() <= self.volume() * 1e-9 {
            return Err(match operation {
                Operation::Cut => "The cut missed the solid. Move the cutter into the material.",
                _ => "This operation leaves the solid unchanged. Adjust the placement.",
            }
            .into());
        }
        Ok(result)
    }

    /// Author a standard Y-up, +Z-forward GLB. The same decoder, scale and
    /// axis conversion are used for preview, reopening and physics.
    pub fn asset(&self, cancel: &AtomicBool) -> Result<Asset, String> {
        check(cancel)?;
        let mut min = glam::Vec3::splat(f32::INFINITY);
        let mut max = -min;
        let mut data = Vec::new();
        for v in &self.vertices {
            let p = DVec3::new(v.y, v.z, v.x).as_vec3();
            min = min.min(p);
            max = max.max(p);
            for f in p.to_array() {
                data.extend_from_slice(&f.to_le_bytes());
            }
        }
        let offset = data.len();
        for index in self.faces.iter().flatten() {
            data.extend_from_slice(&index.to_le_bytes());
        }
        let json = serde_json::json!({
            "asset":{"version":"2.0","generator":"Phoxal Studio"},
            "scene":0, "scenes":[{"nodes":[0]}],"nodes":[{"mesh":0}],
            "meshes":[{"primitives":[{"attributes":{"POSITION":0},"indices":1}]}],
            "buffers":[{"byteLength":data.len()}],
            "bufferViews":[{"buffer":0,"byteLength":offset,"target":34962},{"buffer":0,"byteOffset":offset,"byteLength":data.len()-offset,"target":34963}],
            "accessors":[{"bufferView":0,"componentType":5126,"count":self.vertices.len(),"type":"VEC3","min":min.to_array(),"max":max.to_array()},
                {"bufferView":1,"componentType":5125,"count":self.faces.len()*3,"type":"SCALAR"}]
        });
        let mut bytes = serde_json::to_vec(&json).map_err(|e| e.to_string())?;
        bytes.resize(bytes.len().next_multiple_of(4), b' ');
        let mut glb = Vec::new();
        for word in [
            0x46546c67,
            2,
            (28 + data.len() + bytes.len()) as u32,
            bytes.len() as u32,
            0x4e4f534a,
        ] {
            glb.extend_from_slice(&word.to_le_bytes());
        }
        glb.extend(bytes);
        glb.extend_from_slice(&(data.len() as u32).to_le_bytes());
        glb.extend_from_slice(&0x004e4942_u32.to_le_bytes());
        glb.extend(data);
        let asset = imported::decode(glb.into(), GltfSettings::default(), cancel)?;
        // Validate the actual f32 mesh, including any loss at small dimensions.
        let saved = asset.surface()?;
        if (saved.volume() - self.volume()).abs() > self.volume() * 1e-4 {
            return Err("This shape is too fine to preserve at the current scale.".into());
        }
        Ok(asset)
    }
}
