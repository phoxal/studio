//! Write bounded, watertight manufacturing meshes from the CAD worker's tessellation.
use crate::{imported, model::GeometryFormat};
use glam::DVec3;
use std::{
    collections::{HashMap, hash_map::Entry},
    fs::File,
    io::{BufWriter, Write},
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};
use zip::{ZipWriter, write::SimpleFileOptions};

const MAX_TRIANGLES: usize = 250_000;
const MODEL_PATH: &str = "3D/3dmodel.model";
const CONTENT_TYPES: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="model" ContentType="application/vnd.ms-package.3dmanufacturing-3dmodel+xml"/>
</Types>"#;
const RELATIONSHIPS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="model" Target="/3D/3dmodel.model" Type="http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel"/>
</Relationships>"#;

#[derive(Clone, Copy)]
pub(super) enum Format {
    Stl,
    ThreeMf,
}

impl Format {
    pub(super) fn from_path(path: &Path) -> Option<Self> {
        let extension = path.extension()?.to_str()?;
        if extension.eq_ignore_ascii_case("stl") {
            Some(Self::Stl)
        } else if extension.eq_ignore_ascii_case("3mf") {
            Some(Self::ThreeMf)
        } else {
            None
        }
    }
}

pub(super) fn write(
    format: Format,
    glb: Vec<u8>,
    output: &mut File,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let asset = imported::decode(glb.into(), GeometryFormat::Step.settings(), cancel)?;
    let mesh = Mesh::from_asset(&asset, cancel)?;
    match format {
        Format::Stl => {
            let mut buffered = BufWriter::new(output);
            mesh.write_stl(&mut buffered)
                .and_then(|()| buffered.flush())
        }
        Format::ThreeMf => mesh.write_3mf(output).map_err(std::io::Error::other),
    }
    .map_err(|error| format!("Could not write the manufacturing mesh: {error}"))
}

struct Mesh {
    vertices: Vec<[f32; 3]>,
    triangles: Vec<[u32; 3]>,
}

impl Mesh {
    fn from_asset(asset: &imported::Asset, cancel: &AtomicBool) -> Result<Self, String> {
        let count: usize = asset.primitives.iter().map(|p| p.triangles.len()).sum();
        if count == 0 || count > MAX_TRIANGLES {
            return Err(format!(
                "Manufacturing export requires 1 to {MAX_TRIANGLES} triangles"
            ));
        }
        let mut mesh = Self {
            vertices: Vec::new(),
            triangles: Vec::with_capacity(count),
        };
        let mut vertex_ids = HashMap::new();
        // Shared CAD edges can have slightly different tessellated coordinates
        // at their face boundaries. Weld at 10 nm before encoding either format.
        // Put the lower bounds at the origin without changing the Solid axes.
        let quantize = |value: f64| (value * 100_000_000.).round();
        let origin = asset.bounds.0.map(quantize);
        for primitive in &asset.primitives {
            for triangle in &primitive.triangles {
                if mesh.triangles.len().is_multiple_of(4096) && cancel.load(Ordering::Acquire) {
                    return Err("CAD export cancelled".into());
                }
                let indices = triangle.map(|index| {
                    let position = primitive.vertices[index as usize].position;
                    let mm = std::array::from_fn(|axis| {
                        ((quantize(position[axis]) - origin[axis]) / 100_000.) as f32
                    });
                    let key = mm.map(|value| if value == 0. { 0 } else { value.to_bits() });
                    *vertex_ids.entry(key).or_insert_with(|| {
                        let index = mesh.vertices.len() as u32;
                        mesh.vertices.push(mm);
                        index
                    })
                });
                mesh.triangles.push(indices);
            }
        }
        mesh.require_closed()?;
        Ok(mesh)
    }

    fn corners(&self, triangle: [u32; 3]) -> [DVec3; 3] {
        triangle.map(|index| DVec3::from_array(self.vertices[index as usize].map(f64::from)))
    }

    fn require_closed(&self) -> Result<(), String> {
        let mut edges = HashMap::new();
        let mut volume = 0.;
        for &triangle in &self.triangles {
            let [p, q, r] = self.corners(triangle);
            let normal = (q - p).cross(r - p);
            if !normal.is_finite() || normal.length_squared() == 0. {
                return Err("Tessellation collapsed a face at manufacturing mesh precision".into());
            }
            volume += p.dot(q.cross(r));
            let [a, b, c] = triangle;
            for (start, end, opposite) in [(a, b, c), (b, c, a), (c, a, b)] {
                match edges.entry((start.min(end), start.max(end))) {
                    Entry::Vacant(edge) => {
                        edge.insert(Some((start < end, opposite)));
                    }
                    Entry::Occupied(mut edge)
                        if edge.get().is_some_and(|(forward, other)| {
                            forward != (start < end) && other != opposite
                        }) =>
                    {
                        edge.insert(None);
                    }
                    Entry::Occupied(_) => {
                        return Err("Tessellation is non-manifold or inconsistently wound".into());
                    }
                }
            }
        }
        if edges.values().any(Option::is_some) || !volume.is_finite() || volume <= 0. {
            return Err("Tessellation does not enclose a consistently oriented volume".into());
        }
        Ok(())
    }

    fn write_stl(&self, output: &mut impl Write) -> std::io::Result<()> {
        let mut header = [0; 80];
        let label = b"Phoxal Studio binary STL, millimetres";
        header[..label.len()].copy_from_slice(label);
        output.write_all(&header)?;
        output.write_all(&(self.triangles.len() as u32).to_le_bytes())?;
        for &triangle in &self.triangles {
            let [p, q, r] = self.corners(triangle);
            let normal = (q - p).cross(r - p).normalize().as_vec3().to_array();
            for value in normal.into_iter().chain(
                triangle
                    .into_iter()
                    .flat_map(|index| self.vertices[index as usize]),
            ) {
                output.write_all(&value.to_le_bytes())?;
            }
            output.write_all(&[0; 2])?;
        }
        Ok(())
    }

    fn write_3mf(&self, output: &mut File) -> zip::result::ZipResult<()> {
        let mut archive = ZipWriter::new(output);
        let options = SimpleFileOptions::default();
        archive.start_file("[Content_Types].xml", options)?;
        archive.write_all(CONTENT_TYPES.as_bytes())?;
        archive.start_file("_rels/.rels", options)?;
        archive.write_all(RELATIONSHIPS.as_bytes())?;
        archive.start_file(MODEL_PATH, options)?;
        {
            let mut model = BufWriter::new(&mut archive);
            model.write_all(
                br#"<?xml version="1.0" encoding="UTF-8"?>
<model unit="millimeter" xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02">
<resources><object id="1" type="model"><mesh><vertices>
"#,
            )?;
            for [x, y, z] in &self.vertices {
                writeln!(model, r#"<vertex x="{x}" y="{y}" z="{z}"/>"#)?;
            }
            model.write_all(b"</vertices><triangles>\n")?;
            for [a, b, c] in &self.triangles {
                writeln!(model, r#"<triangle v1="{a}" v2="{b}" v3="{c}"/>"#)?;
            }
            model.write_all(
                br#"</triangles></mesh></object></resources>
<build><item objectid="1"/></build>
</model>
"#,
            )?;
            model.flush()?;
        }
        archive.finish()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::Mesh;

    #[test]
    fn rejects_open_reversed_and_duplicate_faces() {
        let mut mesh = Mesh {
            vertices: vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
            triangles: vec![[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]],
        };
        assert!(mesh.require_closed().is_ok());

        let face = mesh.triangles.pop().unwrap();
        assert!(mesh.require_closed().is_err(), "an opening must fail");
        mesh.triangles.push(face);
        mesh.triangles[3].swap(0, 1);
        assert!(mesh.require_closed().is_err(), "a reversed face must fail");
        mesh.triangles[3] = face;
        mesh.triangles.push(face);
        assert!(mesh.require_closed().is_err(), "a duplicate face must fail");
    }
}
