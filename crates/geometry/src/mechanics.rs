//! Canonical rigid transforms and geometry qualification. No execution world lives here.
use glam::{DQuat, DVec3};
use phoxal_tooling::{
    model::GeometryFormat,
    source::{
        Collider, Geometry, MassProperties, MaterialDefinition, Pose, ResolvedMaterial, Solid,
    },
};
use rapier3d::prelude::{
    MassProperties as Inertia, Matrix, Pose as RigidPose, Rotation, SharedShape, Vector,
};

pub fn rigid(p: Pose) -> RigidPose {
    RigidPose::from_parts(
        Vector::from_array(p.position),
        Rotation::from_array(p.rotation),
    )
}
pub fn source(p: RigidPose) -> Pose {
    Pose {
        position: p.translation.to_array(),
        rotation: p.rotation.to_array(),
    }
}
pub fn compose(a: Pose, b: Pose) -> Pose {
    source(rigid(a) * rigid(b))
}
pub fn relative(parent: Pose, world: Pose) -> Pose {
    source(rigid(parent).inverse() * rigid(world))
}
/// Match two Solid-local frames at one Component-local anchor and zero travel.
pub fn joint_frames(a: Pose, b: Pose, anchor: [f64; 3]) -> Result<[Pose; 2], String> {
    if !anchor.iter().all(|value| value.is_finite()) {
        return Err("Enter a finite value for each Joint anchor coordinate.".into());
    }
    let common = Pose {
        position: anchor,
        ..Pose::default()
    };
    Ok([relative(a, common), relative(b, common)])
}
pub fn point(p: Pose, local: [f64; 3]) -> [f64; 3] {
    (DVec3::from_array(p.position) + DQuat::from_array(p.rotation) * DVec3::from_array(local))
        .to_array()
}
pub fn primitive(g: &Geometry) -> Result<(SharedShape, RigidPose), String> {
    let cylinder = g
        .solid_cylinder()
        .map(|(radius, length)| Geometry::Cylinder { radius, length });
    let g = cylinder.as_ref().unwrap_or(g);
    let dimensions = match g {
        Geometry::Box(s) => s.to_vec(),
        Geometry::Sphere(r) => vec![*r],
        Geometry::Cylinder { radius, length } | Geometry::Capsule { radius, length } => {
            vec![*radius, *length]
        }
        _ => Vec::new(),
    };
    if dimensions
        .iter()
        .any(|v| !v.is_finite() || !(1e-9..=1e6).contains(v))
    {
        return Err(
            "Geometry exceeds the qualified primitive length range 1e-9 to 1e6 metres".into(),
        );
    }
    let mut pose = RigidPose::IDENTITY;
    let shape = match g {
        Geometry::Box(s) => SharedShape::cuboid(s[0] * 0.5, s[1] * 0.5, s[2] * 0.5),
        Geometry::Sphere(r) => SharedShape::ball(*r),
        Geometry::Cylinder { radius, length } => {
            pose.rotation = Rotation::from_rotation_x(std::f64::consts::FRAC_PI_2);
            SharedShape::cylinder(length * 0.5, *radius)
        }
        Geometry::Capsule { radius, length } if *length >= 2. * radius => {
            SharedShape::capsule_z((length - 2. * radius) * 0.5, *radius)
        }
        _ => return Err("geometry requires prepared imported collision data".into()),
    };
    Ok((shape, pose))
}
#[derive(Clone, Default)]
pub struct SolidMaterials {
    pub primary: ResolvedMaterial,
    pub regions: std::collections::BTreeMap<String, ResolvedMaterial>,
}

impl SolidMaterials {
    pub fn capture(
        solid: &Solid,
        definitions: &std::collections::BTreeMap<
            phoxal::model::identity::ObjectId,
            MaterialDefinition,
        >,
    ) -> Result<Self, String> {
        let primary = solid
            .physical
            .resolve(definitions)
            .ok_or("Solid references a missing physical material")?;
        let regions = solid
            .regions
            .iter()
            .map(|region| {
                let material = match &region.physical {
                    phoxal_tooling::source::MaterialRef::Default => primary.clone(),
                    reference => reference
                        .resolve(definitions)
                        .ok_or("Region references a missing physical material")?,
                };
                Ok::<_, String>((region.material.clone(), material))
            })
            .collect::<Result<_, _>>()?;
        Ok(Self { primary, regions })
    }

    pub fn for_region(&self, region: Option<&str>) -> &ResolvedMaterial {
        region
            .and_then(|name| self.regions.get(name))
            .unwrap_or(&self.primary)
    }
}

pub fn mass(
    s: &Solid,
    materials: &SolidMaterials,
    asset: Option<&crate::imported::Asset>,
) -> Result<(Inertia, &'static str), String> {
    match s.mass {
        MassProperties::Manual {
            mass,
            center,
            inertia: [x, y, z, a, b, c],
        } => Ok((
            Inertia::with_inertia_matrix(
                Vector::from_array(center),
                mass,
                Matrix::from_cols_array(&[x, a, b, a, y, c, b, c, z]),
            ),
            "Manual override",
        )),
        MassProperties::Derived => {
            if s.geometry.requires_preparation() && s.geometry.solid_cylinder().is_none() {
                let asset = asset.ok_or("Imported geometry is still unprepared")?;
                return imported_mass(s, materials, asset);
            }
            let (shape, pose) = primitive(&s.geometry)?;
            Ok((
                shape
                    .mass_properties(materials.primary.properties.density)
                    .transform_by(&pose),
                "Calculated from exact primitive",
            ))
        }
    }
}

fn imported_mass(
    s: &Solid,
    materials: &SolidMaterials,
    asset: &crate::imported::Asset,
) -> Result<(Inertia, &'static str), String> {
    if matches!(s.collider, Collider::StaticMesh | Collider::Cylinders) {
        return Err("This collision policy requires manual mass properties".into());
    }
    if asset.source_format() == GeometryFormat::Step {
        let mass = asset
            .step_mass
            .filter(|_| s.regions.is_empty())
            .ok_or("Automatic STEP mass requires one closed solid with a uniform material. Enter validated manual mass, center and inertia.")?;
        return Ok((
            mass.at_density(materials.primary.properties.density)?,
            "Calculated from the closed STEP solid and its physical material",
        ));
    }
    if s.collider == Collider::Surface {
        return Ok((
            asset
                .surface()?
                .at_density(materials.primary.properties.density)?,
            "Calculated from the closed mesh and its physical material",
        ));
    }
    if s.collider != Collider::Compound {
        return Err(
            "Imported mass unavailable: enter validated manual mass, center and inertia".into(),
        );
    }
    validate_regions(s, asset)?;
    let volumes = asset.volumes.as_ref().map_err(Clone::clone)?;
    let mass = volumes
        .iter()
        .map(|volume| {
            let mut part = volume.unit_mass;
            part.set_mass(
                part.mass()
                    * materials
                        .for_region(asset.materials[volume.material].name.as_deref())
                        .properties
                        .density,
                true,
            );
            part
        })
        .sum();
    Ok((mass, "Calculated from validated source material volumes"))
}
pub fn manual_mass(properties: Inertia) -> MassProperties {
    let tensor = properties.reconstruct_inertia_matrix();
    MassProperties::Manual {
        mass: properties.mass(),
        center: properties.local_com.to_array(),
        inertia: [
            tensor.x_axis.x,
            tensor.y_axis.y,
            tensor.z_axis.z,
            tensor.y_axis.x,
            tensor.z_axis.x,
            tensor.z_axis.y,
        ],
    }
}

fn validate_regions(s: &Solid, asset: &crate::imported::Asset) -> Result<(), String> {
    for region in &s.regions {
        let matches = asset
            .materials
            .iter()
            .enumerate()
            .filter(|(_, material)| material.name.as_ref() == Some(&region.material))
            .map(|(i, _)| i)
            .collect::<Vec<_>>();
        if matches.len() != 1
            || !asset
                .primitives
                .iter()
                .any(|p| matches.first() == Some(&p.material))
        {
            return Err(format!(
                "Physical material region '{}' must name one unique used GLB material. Choose a current compatible material or rename it in the external editor.",
                region.material
            ));
        }
    }
    Ok(())
}
#[derive(Clone)]
pub struct CollisionPart {
    pub shape: SharedShape,
    pub pose: RigidPose,
    pub region: Option<String>,
    pub triangle_regions: Option<TriangleRegions>,
}
#[derive(Clone)]
pub struct TriangleRegions {
    names: Vec<String>,
    triangles: Vec<u8>,
}

impl TriangleRegions {
    pub fn name(&self, triangle: u32) -> Option<&str> {
        let region = *self.triangles.get(triangle as usize)? as usize;
        self.names.get(region.checked_sub(1)?).map(String::as_str)
    }
}
pub const MAX_TERRAIN_TRIANGLES: usize = 250_000;

pub fn terrain_triangle_count(asset: &crate::imported::Asset) -> usize {
    asset
        .primitives
        .iter()
        .map(|primitive| primitive.triangles.len())
        .sum()
}

fn triangle_key(vertices: [Vector; 3]) -> [[u64; 3]; 3] {
    let mut key = vertices.map(|point| {
        point
            .to_array()
            .map(|value| if value == 0. { 0 } else { value.to_bits() })
    });
    key.sort_unstable();
    key
}

fn static_mesh(solid: &Solid, asset: &crate::imported::Asset) -> Result<CollisionPart, String> {
    use rapier3d::parry::shape::TriMeshFlags;
    let triangles = terrain_triangle_count(asset);
    if !(1..=MAX_TERRAIN_TRIANGLES).contains(&triangles) {
        return Err(format!(
            "Fixed triangle mesh must contain 1 to {MAX_TERRAIN_TRIANGLES} triangles"
        ));
    }
    let mut vertices = Vec::new();
    let mut indices = Vec::with_capacity(triangles);
    validate_regions(solid, asset)?;
    let names: Vec<_> = solid
        .regions
        .iter()
        .map(|region| region.material.clone())
        .collect();
    let mut authored = std::collections::HashMap::new();
    for primitive in &asset.primitives {
        let base = vertices.len() as u32;
        vertices.extend(
            primitive
                .vertices
                .iter()
                .map(|vertex| Vector::from_array(vertex.position)),
        );
        indices.extend(
            primitive
                .triangles
                .iter()
                .map(|index| index.map(|id| base + id)),
        );
        if !names.is_empty() {
            let region = asset.materials[primitive.material]
                .name
                .as_ref()
                .and_then(|name| names.iter().position(|region| region == name))
                .map_or(0, |index| (index + 1) as u8);
            for face in &primitive.triangles {
                let key = triangle_key(
                    face.map(|id| Vector::from_array(primitive.vertices[id as usize].position)),
                );
                if authored
                    .insert(key, region)
                    .is_some_and(|previous| previous != region)
                {
                    return Err(
                        "Coincident fixed-mesh triangles have different physical regions".into(),
                    );
                }
            }
        }
    }
    let shape = SharedShape::trimesh_with_flags(
        vertices,
        indices,
        TriMeshFlags::FIX_INTERNAL_EDGES_TWO_SIDED
            | TriMeshFlags::DELETE_DEGENERATE_TRIANGLES
            | TriMeshFlags::DELETE_DUPLICATE_TRIANGLES,
    )
    .map_err(|error| format!("Invalid fixed triangle mesh: {error}"))?;
    // Welding and overlaid-triangle removal can renumber faces. Use final mesh geometry
    // to carry the assigned material with each surviving solver face.
    let triangle_regions = if names.is_empty() {
        None
    } else {
        let mesh = shape.as_trimesh().expect("fixed triangle mesh");
        let triangles = mesh
            .indices()
            .iter()
            .map(|face| {
                let key = triangle_key(face.map(|id| mesh.vertices()[id as usize]));
                authored
                    .get(&key)
                    .copied()
                    .ok_or("Fixed mesh repair changed an authored material face")
            })
            .collect::<Result<Vec<_>, _>>()?;
        Some(TriangleRegions { names, triangles })
    };
    Ok(CollisionPart {
        shape,
        pose: RigidPose::IDENTITY,
        region: None,
        triangle_regions,
    })
}

pub fn collision_parts(
    s: &Solid,
    asset: Option<&crate::imported::Asset>,
) -> Result<(Vec<CollisionPart>, &'static str), String> {
    if s.collider == Collider::Cylinders {
        let parts = s
            .regions
            .iter()
            .map(|region| {
                let cylinder = region
                    .cylinder
                    .ok_or("Missing collision cylinder dimensions")?;
                let length = cylinder.max_z - cylinder.min_z;
                let (shape, mut pose) = primitive(&Geometry::Cylinder {
                    radius: cylinder.radius,
                    length,
                })?;
                pose.translation.z = cylinder.min_z + length * 0.5;
                Ok(CollisionPart {
                    shape,
                    pose,
                    region: Some(region.material.clone()),
                    triangle_regions: None,
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        if parts.is_empty() {
            return Err("Collision cylinders require one or more regions".into());
        }
        return Ok((parts, "Authored contact cylinders on one rigid Solid"));
    }
    if s.collider == Collider::Surface {
        let asset = asset.ok_or("Mesh is still unprepared")?;
        if !s.regions.is_empty() {
            return Err("A closed mesh needs a single physical material.".into());
        }
        return Ok((
            vec![CollisionPart {
                shape: asset.surface()?.shape.clone(),
                pose: rapier3d::prelude::Pose::IDENTITY,
                region: None,
                triangle_regions: None,
            }],
            "Closed triangle surface",
        ));
    }
    if s.collider == Collider::StaticMesh {
        let asset = asset.ok_or("Imported geometry is still unprepared")?;
        return Ok((
            vec![static_mesh(s, asset)?],
            "Continuous fixed triangle mesh",
        ));
    }
    let (shape, pose, label) = if !s.geometry.requires_preparation()
        || s.geometry.solid_cylinder().is_some()
    {
        let (shape, pose) = primitive(&s.geometry)?;
        (shape, pose, "Exact analytic primitive")
    } else {
        let asset = asset.ok_or("Imported geometry is still unprepared")?;
        if s.collider == Collider::Compound {
            validate_regions(s, asset)?;
            let volumes = asset.volumes.as_ref().map_err(Clone::clone)?;
            return Ok((
                volumes
                    .iter()
                    .map(|volume| CollisionPart {
                        shape: volume.shape.clone(),
                        pose: volume.pose,
                        region: asset.materials[volume.material].name.clone(),
                        triangle_regions: None,
                    })
                    .collect(),
                "Validated closed convex source parts; per-region contact materials",
            ));
        }
        if s.collider != Collider::Convex || !s.regions.is_empty() {
            return Err("Imported dynamic geometry requires explicit Convex approximation or qualified Compound source parts".into());
        }
        let points = asset
            .primitives
            .iter()
            .flat_map(|p| p.vertices.iter().map(|v| Vector::from_array(v.position)))
            .collect::<Vec<_>>();
        let shape = SharedShape::convex_hull(&points)
            .ok_or("Imported geometry has no volumetric convex hull")?;
        (
            shape,
            RigidPose::IDENTITY,
            "Convex hull approximation; original geometry retained for visual display",
        )
    };
    Ok((
        vec![CollisionPart {
            shape,
            pose,
            region: None,
            triangle_regions: None,
        }],
        label,
    ))
}
/// The same contact parts combined only for authoring overlap and read-only diagnostics.
pub fn collision(
    s: &Solid,
    asset: Option<&crate::imported::Asset>,
) -> Result<(SharedShape, RigidPose, &'static str), String> {
    let (mut parts, label) = collision_parts(s, asset)?;
    if parts.len() == 1 {
        let part = parts.pop().unwrap();
        return Ok((part.shape, part.pose, label));
    }
    Ok((
        SharedShape::compound(parts.into_iter().map(|p| (p.pose, p.shape)).collect()),
        RigidPose::IDENTITY,
        label,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use phoxal::model::identity::ObjectId;
    use phoxal_tooling::source::*;
    fn solid(g: Geometry) -> Solid {
        Solid {
            id: ObjectId::new("body").unwrap(),
            pose: Pose::default(),
            geometry: g,
            visual: VisualMaterial {
                color: Some([1.; 4]),
                import_color: None,
            },
            physical: MaterialRef::Default,
            regions: Vec::new(),
            collider: Collider::Exact,
            mass: MassProperties::Derived,
            manual_mass_review: false,
            linear_damping: 0.,
            angular_damping: 0.,
            rolling_resistance_m: 0.,
        }
    }
    #[test]
    fn primitive_mass_uses_geometry_and_canonical_axis_not_collider_fallback() {
        let mut s = solid(Geometry::Box([0.2, 0.3, 0.4]));
        let (m, _) = mass(&s, &SolidMaterials::default(), None).unwrap();
        assert!((m.mass() - 24.).abs() < 1e-10);
        assert!((m.principal_inertia().x - 0.5).abs() < 1e-10);
        s.geometry = Geometry::Cylinder {
            radius: 0.1,
            length: 0.4,
        };
        let (m, _) = mass(&s, &SolidMaterials::default(), None).unwrap();
        let matrix = m.reconstruct_inertia_matrix();
        assert!(matrix.z_axis.z < matrix.x_axis.x);
        s.geometry = Geometry::Imported {
            asset: "mesh.glb".into(),
            scale: 1.,
            up: phoxal_tooling::model::Axis::PositiveY,
            forward: phoxal_tooling::model::Axis::PositiveZ,
        };
        s.collider = Collider::Convex;
        assert!(mass(&s, &SolidMaterials::default(), None).is_err());
    }
    #[test]
    fn local_joint_frames_preserve_world_anchor_under_rotated_bodies() {
        let a = Pose {
            position: [1., 2., 3.],
            rotation: DQuat::from_rotation_z(0.7).to_array(),
        };
        let b = Pose {
            position: [-1., 1., 4.],
            rotation: DQuat::from_rotation_x(-0.4).to_array(),
        };
        let anchor = Pose {
            position: [0.2, 0.3, 0.4],
            rotation: DQuat::from_rotation_y(0.8).to_array(),
        };
        for body in [a, b] {
            let world = compose(body, relative(body, anchor));
            assert!(
                (DVec3::from_array(world.position) - DVec3::from_array(anchor.position)).length()
                    < 1e-12
            );
            assert!(
                DQuat::from_array(world.rotation)
                    .dot(DQuat::from_array(anchor.rotation))
                    .abs()
                    > 1. - 1e-12
            );
        }
    }
}
