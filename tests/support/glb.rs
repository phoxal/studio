pub(crate) fn two_part_glb(edit: impl FnOnce(&mut serde_json::Value)) -> Vec<u8> {
    let bytes = include_bytes!("../fixtures/workbench/imported/assets/cube.glb");
    let length = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    let mut json: serde_json::Value = serde_json::from_slice(&bytes[20..20 + length]).unwrap();
    json["materials"] = serde_json::json!([
        {"name":"low_friction","pbrMetallicRoughness":{"baseColorFactor":[0.1,0.4,0.9,1.]}},
        {"name":"high_friction","pbrMetallicRoughness":{"baseColorFactor":[0.9,0.3,0.1,1.]}}
    ]);
    json["meshes"][0]["primitives"][0]["material"] = serde_json::json!(0);
    let mut second = json["meshes"][0].clone();
    second["primitives"][0]["material"] = serde_json::json!(1);
    json["meshes"].as_array_mut().unwrap().push(second);
    json["nodes"] = serde_json::json!([{"mesh":0,"translation":[-0.1,0.,0.]},{"mesh":1,"translation":[0.1,0.,0.]}]);
    json["scenes"][0]["nodes"] = serde_json::json!([0, 1]);
    edit(&mut json);
    let mut json = serde_json::to_vec(&json).unwrap();
    while !json.len().is_multiple_of(4) {
        json.push(b' ');
    }
    let tail = &bytes[20 + length..];
    let mut out = b"glTF".to_vec();
    out.extend(2u32.to_le_bytes());
    out.extend(((20 + json.len() + tail.len()) as u32).to_le_bytes());
    out.extend((json.len() as u32).to_le_bytes());
    out.extend(b"JSON");
    out.extend(json);
    out.extend(tail);
    out
}

/// One hollow Solid decomposed into disjoint, closed convex wedges for collision.
pub(crate) fn wheel_glb(bore_radius: f32) -> Vec<u8> {
    use serde_json::json;
    const SIDES: u16 = 32;
    let faces: [[u16; 3]; 12] = [
        [0, 2, 1],
        [0, 3, 2],
        [4, 5, 6],
        [4, 6, 7],
        [0, 1, 5],
        [0, 5, 4],
        [1, 2, 6],
        [1, 6, 5],
        [2, 3, 7],
        [2, 7, 6],
        [3, 0, 4],
        [3, 4, 7],
    ];
    let mut binary = Vec::new();
    let mut views = Vec::new();
    let mut accessors = Vec::new();
    let mut primitives = Vec::new();
    let point = |i: u16, radius: f32, z| {
        let (sin, cos) =
            (std::f32::consts::TAU * f32::from(i % SIDES) / f32::from(SIDES)).sin_cos();
        [radius * cos, radius * sin, z]
    };
    for side in 0..SIDES {
        let a = side;
        let b = side + 1;
        let positions = [-0.006, 0.006].into_iter().flat_map(|z| {
            [
                point(a, bore_radius, z),
                point(a, 0.032, z),
                point(b, 0.032, z),
                point(b, bore_radius, z),
            ]
        });
        let mut min = [f32::INFINITY; 3];
        let mut max = [f32::NEG_INFINITY; 3];
        let start = binary.len();
        for position in positions {
            for (axis, value) in position.into_iter().enumerate() {
                min[axis] = min[axis].min(value);
                max[axis] = max[axis].max(value);
                binary.extend(value.to_le_bytes());
            }
        }
        let view = views.len();
        views.push(json!({"buffer":0,"byteOffset":start,"byteLength":binary.len()-start}));
        let positions = accessors.len();
        accessors.push(json!({"bufferView":view,"componentType":5126,"type":"VEC3","count":8,"min":min,"max":max}));
        let start = binary.len();
        for index in faces.into_iter().flatten() {
            binary.extend(index.to_le_bytes());
        }
        let view = views.len();
        views.push(json!({"buffer":0,"byteOffset":start,"byteLength":binary.len()-start}));
        let indices = accessors.len();
        accessors.push(json!({"bufferView":view,"componentType":5123,"type":"SCALAR","count":36}));
        primitives
            .push(json!({"attributes":{"POSITION":positions},"indices":indices,"material":0}));
    }
    let mut metadata = serde_json::to_vec(&json!({
        "asset":{"version":"2.0"},"scene":0,"scenes":[{"nodes":[0]}],"nodes":[{"mesh":0}],
        "buffers":[{"byteLength":binary.len()}],"bufferViews":views,"accessors":accessors,
        "meshes":[{"primitives":primitives}],"materials":[{"name":"wheel"}]
    }))
    .unwrap();
    while !metadata.len().is_multiple_of(4) {
        metadata.push(b' ');
    }
    let mut glb = b"glTF".to_vec();
    glb.extend(2u32.to_le_bytes());
    glb.extend(((28 + metadata.len() + binary.len()) as u32).to_le_bytes());
    glb.extend((metadata.len() as u32).to_le_bytes());
    glb.extend(b"JSON");
    glb.extend(metadata);
    glb.extend((binary.len() as u32).to_le_bytes());
    glb.extend(b"BIN\0");
    glb.extend(binary);
    glb
}
