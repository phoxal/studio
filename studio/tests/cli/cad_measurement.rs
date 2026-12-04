use serde_json::{Value, json};
use std::fs;

#[test]
#[ignore = "requires the Open Cascade worker"]
fn plane_capture_uses_the_editing_frame_and_rejects_curved_faces() {
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path();
    let component =
        r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae" name="Bracket"/>"#;
    let stock = r#"<component schema="1" uid="uid://fivcukrkfivcukrkfivcukrkfi" name="Stock">
  <solid id="plate" geometry="box" size="0.02 0.02 0.02"/>
  <solid id="ball" geometry="sphere" radius="0.005" position="0 0.04 0"/>
  <primary body="plate"/>
</component>"#;
    let system = r#"<system schema="1" uid="uid://mmjljon26etxb7l5y4yhc2n7um" name="Reference">
  <include id="stock" ownership="owned" path="stock.xml" position="0.01 0 0.02"
    rotation="0 0.7071067811865475 0 0.7071067811865475"/>
</system>"#;
    for (path, xml) in [
        ("component.xml", component),
        ("stock.xml", stock),
        ("system.xml", system),
    ] {
        fs::write(root.join(path), xml).unwrap();
    }
    let capture = |solid| {
        let face = json!({
            "face":{"solid":solid,"origin_m":[0,0,0.1],"direction":[0,0,-1]},
            "reference":{"source":"system.xml", "position_m":[0.1,0,0],
                "rotation_xyzw":[0,0,std::f64::consts::FRAC_1_SQRT_2,std::f64::consts::FRAC_1_SQRT_2]}
        });
        fs::write(root.join("face.json"), face.to_string()).unwrap();
        super::cli()
            .current_dir(root)
            .env("PHOXAL_STATE_DIR", root.join("state"))
            .args(["cad", "plane", "component.xml", "--input", "face.json"])
            .output()
            .unwrap()
    };
    let output = capture("stock/plate");
    assert!(output.status.success(), "{output:?}");
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["frame"], "root");
    assert_eq!(report["solid"], "stock/plate");
    assert_eq!(report["plane"]["kind"], "custom");
    assert_eq!(
        report["owner"]["entry"],
        json!(root.join("stock.xml").canonicalize().unwrap())
    );
    assert_eq!(
        report["reference"]["root"]["entry"],
        json!(root.join("system.xml").canonicalize().unwrap())
    );
    let near = |value: &Value, want: f64| {
        let actual = value.as_f64().unwrap();
        assert!((actual - want).abs() < 1e-10, "{actual} != {want}");
    };
    for (axis, coordinate) in [0.1, 0.02, 0.02].into_iter().enumerate() {
        near(&report["plane"]["position_m"][axis], coordinate);
    }
    for (axis, coordinate) in [0., 1., 0.].into_iter().enumerate() {
        near(&report["normal"][axis], coordinate);
    }
    let rotation = &report["plane"]["rotation_xyzw"];
    near(&rotation[1], 0.);
    near(&rotation[2], 0.);
    assert!((rotation[0].as_f64().unwrap() * rotation[3].as_f64().unwrap() + 0.5).abs() < 1e-10);

    let curved = capture("stock/ball");
    assert!(!curved.status.success(), "{curved:?}");
    assert!(
        String::from_utf8_lossy(&curved.stderr).contains("flat face"),
        "{curved:?}"
    );
    for (path, xml) in [
        ("component.xml", component),
        ("stock.xml", stock),
        ("system.xml", system),
    ] {
        assert_eq!(fs::read_to_string(root.join(path)).unwrap(), xml);
    }
}

#[test]
fn exact_distance_can_measure_saved_references_in_an_editing_frame() {
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path();
    fs::create_dir(root.join("input")).unwrap();
    let component = r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae">
  <solid id="plate" geometry="box" size="0.02 0.02 0.02"/>
  <primary body="plate"/>
</component>"#;
    let reference = r#"<system schema="1" uid="uid://mmjljon26etxb7l5y4yhc2n7um">
  <include id="stock" ownership="owned" path="stock.xml" position="0.01 0 0.02"/>
</system>"#;
    fs::write(root.join("component.xml"), component).unwrap();
    let stock = component.replace("aeaqcaibaeaqcaibaeaqcaibae", "fivcukrkfivcukrkfivcukrkfi");
    fs::write(root.join("stock.xml"), &stock).unwrap();
    fs::write(root.join("system.xml"), reference).unwrap();

    let measure = |rays: &Value| {
        fs::write(root.join("input/rays.json"), rays.to_string()).unwrap();
        super::cli()
            .current_dir(root)
            .env("PHOXAL_STATE_DIR", root.join("state"))
            .args([
                "cad",
                "measure",
                "component.xml",
                "--input",
                "input/rays.json",
            ])
            .output()
            .unwrap()
    };
    let ray = |solid| json!({"solid":solid,"origin_m":[0,0,0.1],"direction":[0,0,-1]});
    let read = |rays: &Value| -> Value {
        let output = measure(rays);
        assert!(output.status.success(), "{output:?}");
        serde_json::from_slice(&output.stdout).unwrap()
    };
    let near = |value: &Value, expected: f64| {
        let actual = value.as_f64().unwrap();
        assert!((actual - expected).abs() < 1e-12, "{actual} != {expected}");
    };
    let root_only = read(&json!({"from":ray("plate"),"to":ray("plate")}));
    assert_eq!(root_only["distance_m"], 0.0);
    assert!(root_only["to"].get("reference").is_none());

    let mut rays = json!({
        "from":ray("plate"), "to":ray("stock/plate"),
        "to_reference":{
            "source":"../system.xml", "position_m":[0.1,0,0],
            "rotation_xyzw":[0,0,std::f64::consts::FRAC_1_SQRT_2,std::f64::consts::FRAC_1_SQRT_2]
        }
    });
    let external = read(&rays);
    assert_eq!(external["frame"], "root");
    assert_eq!(external["root"], root_only["root"]);
    assert_eq!(external["from"]["owner"], root_only["root"]);
    assert_eq!(
        external["to"]["reference"]["root"]["entry"],
        json!(root.join("system.xml").canonicalize().unwrap())
    );
    assert_eq!(
        external["to"]["owner"]["entry"],
        json!(root.join("stock.xml").canonicalize().unwrap())
    );
    near(&external["to"]["local_point_m"][2], 0.01);
    near(&external["to"]["root_point_m"][0], 0.1);
    near(&external["to"]["root_point_m"][1], 0.01);
    near(&external["to"]["root_point_m"][2], 0.03);
    near(&external["distance_m"], 0.0105_f64.sqrt());

    rays["from"] = ray("stock/plate");
    rays["from_reference"] = rays["to_reference"].clone();
    rays["from_reference"]["position_m"][0] = json!(0.08);
    let pair = read(&rays);
    near(&pair["distance_m"], 0.02);
    assert_eq!(
        pair["from"]["reference"]["root"],
        pair["to"]["reference"]["root"]
    );

    rays["to_reference"]["rotation_xyzw"] = json!([0, 0, 0, 2]);
    let rejected = measure(&rays);
    assert!(!rejected.status.success());
    assert!(
        String::from_utf8_lossy(&rejected.stderr).contains("to: Use a finite reference position")
    );
    assert_eq!(
        fs::read_to_string(root.join("component.xml")).unwrap(),
        component
    );
    assert_eq!(fs::read_to_string(root.join("stock.xml")).unwrap(), stock);
    assert_eq!(
        fs::read_to_string(root.join("system.xml")).unwrap(),
        reference
    );
}
