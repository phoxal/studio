use super::{Budget, MAX_DEPTH, MAX_NODES, MAX_SOURCE_BYTES, MAX_VERTICES, Result};
use gltf::{Gltf, accessor::Dimensions, buffer::View};

const UNLIT: &str = "KHR_materials_unlit";
const CLEARCOAT: &str = "KHR_materials_clearcoat";

pub(super) fn open(bytes: &[u8]) -> Result<Gltf> {
    if bytes.len() > MAX_SOURCE_BYTES {
        return Err("GLB exceeds the 32 MiB source budget".into());
    }
    if bytes.len() < 20 || &bytes[..4] != b"glTF" {
        return Err("Choose a binary glTF 2.0 (.glb) file".into());
    }
    let word = |offset| u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap()) as usize;
    if word(4) != 2 || word(8) != bytes.len() {
        return Err("GLB version or declared file length is invalid".into());
    }
    let mut offset = 12;
    let mut json = None;
    let mut bin = false;
    let mut chunk = 0;
    while offset < bytes.len() {
        if offset + 8 > bytes.len() {
            return Err("GLB has a truncated chunk header".into());
        }
        let length = word(offset);
        let kind = word(offset + 4);
        let start = offset + 8;
        let end = start
            .checked_add(length)
            .filter(|n| *n <= bytes.len())
            .ok_or("GLB chunk exceeds the file")?;
        if length % 4 != 0 {
            return Err("GLB chunks require four-byte alignment".into());
        }
        match kind {
            0x4e4f534a if chunk == 0 => json = Some(&bytes[start..end]),
            0x004e4942 if chunk == 1 && !bin => bin = true,
            0x4e4f534a | 0x004e4942 => {
                return Err("GLB JSON/BIN chunks are repeated or out of order".into());
            }
            _ if chunk == 0 => return Err("GLB must start with its JSON chunk".into()),
            _ => {} // The GLB container permits ignorable application chunks after its core chunks.
        }
        offset = end;
        chunk += 1;
    }
    let json: serde_json::Value = serde_json::from_slice(json.ok_or("GLB JSON chunk is missing")?)
        .map_err(|e| format!("GLB JSON: {e}"))?;
    if json.pointer("/asset/version").and_then(|v| v.as_str()) != Some("2.0")
        || json
            .pointer("/asset/minVersion")
            .is_some_and(|v| v.as_str() != Some("2.0"))
    {
        return Err(
            "GLB requires glTF asset version 2.0; newer minimum versions are unsupported".into(),
        );
    }
    if !bin {
        return Err("GLB needs one embedded binary chunk".into());
    }
    let nodes = json
        .get("nodes")
        .and_then(|v| v.as_array())
        .map_or(0, Vec::len);
    if nodes > MAX_NODES {
        return Err("GLB exceeds 4096 source nodes".into());
    }
    for field in ["extensionsUsed", "extensionsRequired"] {
        if let Some(used) = json.get(field).and_then(|v| v.as_array()) {
            for extension in used {
                let supported = match extension.as_str() {
                    Some(UNLIT) => true,
                    // The core base material is a valid fallback for an optional clearcoat.
                    Some(CLEARCOAT) => field == "extensionsUsed",
                    _ => false,
                };
                if !supported {
                    return Err(format!(
                        "Unsupported GLB extension {extension}; export core static glTF materials"
                    ));
                }
            }
        }
    }
    if let Some(nodes) = json.get("nodes").and_then(|v| v.as_array()) {
        for node in nodes {
            if node.get("matrix").is_some()
                && ["translation", "rotation", "scale"]
                    .iter()
                    .any(|k| node.get(k).is_some())
            {
                return Err("GLB node cannot combine a matrix with TRS transform fields".into());
            }
            if let Some(q) = node.get("rotation").and_then(|v| v.as_array()) {
                let length = q
                    .iter()
                    .filter_map(|v| v.as_f64())
                    .map(|n| n * n)
                    .sum::<f64>();
                if q.len() != 4 || !length.is_finite() || (length - 1.).abs() > 1e-3 {
                    return Err("GLB node rotation requires a normalized quaternion".into());
                }
            }
        }
    }
    let mut pending = vec![(&json, false)];
    while let Some((value, material)) = pending.pop() {
        match value {
            serde_json::Value::Object(fields) => {
                if let Some(extensions) = fields.get("extensions") {
                    let extensions = extensions
                        .as_object()
                        .ok_or("GLB extensions must be objects")?;
                    for (name, value) in extensions {
                        let supported = material
                            && match name.as_str() {
                                UNLIT => value.as_object().is_some_and(|object| object.is_empty()),
                                CLEARCOAT => value.is_object(),
                                _ => false,
                            };
                        if !supported {
                            return Err(format!(
                                "Unsupported GLB extension '{name}' at this location"
                            ));
                        }
                    }
                }
                for (name, child) in fields {
                    if name == "extras" {
                        continue;
                    } // Application metadata does not alter static geometry.
                    if name == "materials" && std::ptr::eq(value, &json) {
                        if let Some(items) = child.as_array() {
                            pending.extend(items.iter().map(|v| (v, true)));
                        }
                    } else {
                        pending.push((child, false));
                    }
                }
            }
            serde_json::Value::Array(items) => pending.extend(items.iter().map(|v| (v, false))),
            _ => {}
        }
    }
    Gltf::from_slice(bytes).map_err(|e| format!("Invalid GLB: {e}"))
}

fn range(view: &View<'_>, offset: usize, count: usize, stride: usize, size: usize) -> Result<()> {
    let length = count
        .saturating_sub(1)
        .checked_mul(stride)
        .and_then(|n| n.checked_add(size))
        .and_then(|n| n.checked_add(offset))
        .ok_or("GLB accessor range overflow")?;
    if count == 0 || stride < size || length > view.length() {
        return Err("GLB accessor exceeds its embedded buffer view".into());
    }
    Ok(())
}
pub(super) fn validate(doc: &gltf::Document, bin: &[u8], budget: &Budget<'_>) -> Result<()> {
    let buffers = doc.buffers().collect::<Vec<_>>();
    if buffers.len() != 1
        || !matches!(buffers[0].source(), gltf::buffer::Source::Bin)
        || buffers[0].length() > bin.len()
        || bin.len() - buffers[0].length() > 3
    {
        return Err("GLB must own exactly one embedded buffer; external files and data URIs are unsupported".into());
    }
    if bin[buffers[0].length()..].iter().any(|b| *b != 0) {
        return Err("GLB binary padding must be zero".into());
    }
    for view in doc.views() {
        budget.check()?;
        if view.offset() % 4 != 0
            || view
                .offset()
                .checked_add(view.length())
                .is_none_or(|n| n > buffers[0].length())
        {
            return Err("GLB buffer view is misaligned or exceeds its buffer".into());
        }
        if view
            .stride()
            .is_some_and(|n| !(4..=252).contains(&n) || n % 4 != 0)
        {
            return Err("GLB vertex stride must be a multiple of four from 4 to 252".into());
        }
    }
    for accessor in doc.accessors() {
        budget.check()?;
        if accessor.count() == 0 || accessor.count() > MAX_VERTICES * 3 {
            return Err("GLB accessor exceeds its element budget".into());
        }
        let component = accessor.data_type().size();
        let (rows, columns) = match accessor.dimensions() {
            Dimensions::Mat2 => (2, 2),
            Dimensions::Mat3 => (3, 3),
            Dimensions::Mat4 => (4, 4),
            _ => (accessor.dimensions().multiplicity(), 1),
        };
        let row_bytes = rows * component;
        let size = if columns > 1 {
            row_bytes.div_ceil(4) * 4 * columns
        } else {
            row_bytes
        };
        if accessor.offset() % component != 0 {
            return Err("GLB accessor has a misaligned component offset".into());
        }
        if let Some(view) = accessor.view() {
            range(
                &view,
                accessor.offset(),
                accessor.count(),
                view.stride().unwrap_or(size),
                size,
            )?;
        } else if accessor.offset() != 0 {
            return Err("GLB accessor without a buffer view cannot have an offset".into());
        }
        if let Some(sparse) = accessor.sparse() {
            if sparse.count() == 0 || sparse.count() > accessor.count() {
                return Err("GLB sparse accessor count is invalid".into());
            }
            let indices = sparse.indices();
            let values = sparse.values();
            let view = indices.view();
            let width = indices.index_type().size();
            if view.stride().is_some()
                || values.view().stride().is_some()
                || indices.offset() % width != 0
                || values.offset() % component != 0
            {
                return Err("GLB sparse accessor storage is misaligned or interleaved".into());
            }
            range(&view, indices.offset(), sparse.count(), width, width)?;
            range(&values.view(), values.offset(), sparse.count(), size, size)?;
            let start = view.offset() + indices.offset();
            let mut previous = None;
            for (i, bytes) in bin[start..start + sparse.count() * width]
                .chunks_exact(width)
                .enumerate()
            {
                if i % 4096 == 0 {
                    budget.check()?;
                }
                let mut value = [0; 4];
                value[..width].copy_from_slice(bytes);
                let index = u32::from_le_bytes(value) as usize;
                if index >= accessor.count() || previous.is_some_and(|p| index <= p) {
                    return Err(
                        "GLB sparse indices must increase strictly within their accessor".into(),
                    );
                }
                previous = Some(index);
            }
        }
    }
    let nodes = doc.nodes().collect::<Vec<_>>();
    if nodes.len() > MAX_NODES {
        return Err("GLB exceeds 4096 source nodes".into());
    }
    let mut parents = vec![None; nodes.len()];
    for node in &nodes {
        for child in node.children() {
            if parents[child.index()].replace(node.index()).is_some() {
                return Err("GLB node has repeated or multiple parents".into());
            }
        }
    }
    for scene in doc.scenes() {
        let mut roots = std::collections::BTreeSet::new();
        for root in scene.nodes() {
            if parents[root.index()].is_some() || !roots.insert(root.index()) {
                return Err("GLB scene roots must be unique hierarchy roots".into());
            }
        }
    }
    let mut visited = 0;
    let mut pending = nodes
        .iter()
        .filter(|n| parents[n.index()].is_none())
        .map(|n| (n.clone(), 0))
        .collect::<Vec<_>>();
    while let Some((node, depth)) = pending.pop() {
        budget.check()?;
        if depth > MAX_DEPTH {
            return Err("GLB hierarchy exceeds 128 levels".into());
        }
        visited += 1;
        for child in node.children() {
            pending.push((child, depth + 1));
        }
    }
    if visited != nodes.len() {
        return Err("GLB node hierarchy contains a cycle".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn binary(document: &Value) -> Vec<u8> {
        let mut json = serde_json::to_vec(document).unwrap();
        json.resize(json.len().next_multiple_of(4), b' ');
        let mut glb = b"glTF".to_vec();
        for word in [2, 28 + json.len() as u32, json.len() as u32, 0x4e4f534a] {
            glb.extend(word.to_le_bytes());
        }
        glb.extend(json);
        glb.extend(0_u32.to_le_bytes());
        glb.extend(0x004e4942_u32.to_le_bytes());
        glb
    }

    #[test]
    fn accepts_base_material_fallback_for_optional_material_clearcoat() {
        let optional = json!({
            "asset": { "version": "2.0" },
            "extensionsUsed": [CLEARCOAT],
            "materials": [{
                "extensions": { (CLEARCOAT): {"clearcoatRoughnessFactor": 0.01} },
                "pbrMetallicRoughness": { "roughnessFactor": 0.25 }
            }]
        });
        let glb = open(&binary(&optional)).unwrap();
        assert_eq!(
            glb.document
                .materials()
                .next()
                .unwrap()
                .pbr_metallic_roughness()
                .roughness_factor(),
            0.25
        );

        let mut required = optional.clone();
        required["extensionsRequired"] = json!([CLEARCOAT]);
        assert!(
            open(&binary(&required))
                .err()
                .unwrap()
                .contains("Unsupported GLB extension")
        );

        let mut misplaced = optional;
        misplaced["extensions"] = json!({ (CLEARCOAT): {} });
        assert!(
            open(&binary(&misplaced))
                .err()
                .unwrap()
                .contains("at this location")
        );
    }
}
