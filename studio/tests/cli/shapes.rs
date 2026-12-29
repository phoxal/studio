//! Use the same on-disk files and process boundary an agent uses.
use serde_json::{Value, json};
use std::{fs, path::Path, process::Output};

struct Component(tempfile::TempDir);
impl Component {
    fn new(contents: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("component.xml"),format!(r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae" name="Bench">{contents}</component>"#)).unwrap();
        Self(dir)
    }
    fn root(&self) -> &Path {
        self.0.path()
    }
    fn source(&self) -> String {
        fs::read_to_string(self.root().join("component.xml")).unwrap()
    }
    fn run(&self, args: &[&str]) -> Output {
        super::cli()
            .current_dir(self.root())
            .env("PHOXAL_STATE_DIR", self.root().join("state"))
            .arg("geometry")
            .args(args)
            .output()
            .unwrap()
    }
    fn shape(&self, op: &Value, token: Option<&str>) -> Output {
        fs::write(
            self.root().join("shape.json"),
            serde_json::to_vec(op).unwrap(),
        )
        .unwrap();
        let mut args = vec!["shape", "component.xml", "--input", "shape.json"];
        if let Some(token) = token {
            args.extend(["--accept", token]);
        }
        self.run(&args)
    }
    fn preview(&self, op: &Value) -> Value {
        let before = self.source();
        let review = success(self.shape(op, None));
        assert_eq!(review["applied"], false);
        assert_eq!(self.source(), before);
        review
    }
    fn apply(&self, op: &Value) -> Value {
        let review = self.preview(op);
        let saved = success(self.shape(op, Some(review["review_token"].as_str().unwrap())));
        assert_eq!(saved["applied"], true);
        assert_eq!(review["mass_kg"], saved["mass_kg"]);
        saved
    }
}

fn success(output: Output) -> Value {
    assert!(output.status.success(), "{output:?}");
    serde_json::from_slice(&output.stdout).unwrap()
}

fn rejected(output: Output, expected: &str) {
    assert!(
        !output.status.success() && String::from_utf8_lossy(&output.stderr).contains(expected),
        "{output:?}"
    );
}

#[test]
fn the_same_saved_tray_reopens_after_a_missed_cut_and_rejects_stale_reviews() {
    let doc = Component::new("");
    let stock = json!({"solid":"tray","name":"Parts tray","position_m":[0,0,0.04],"action":{"op":"box","size_m":[0.12,0.10,0.08]}});
    let token = doc.preview(&stock);
    let mut changed = stock.clone();
    changed["action"]["size_m"][0] = json!(0.16);
    rejected(doc.shape(&changed, token["review_token"].as_str()), "stale");
    assert!(!doc.source().contains("<solid"));
    let base = doc.apply(&stock);
    assert!((base["mass_kg"].as_f64().unwrap() - 0.96).abs() < 1e-8);
    let cut = |tool| json!({"solid":"tray","action":{"op":"combine","tool":tool,"mode":"cut"}});
    doc.apply(&json!({"solid":"probe","position_m":[0.4,0,0.04],"action":{"op":"sphere","radius_m":0.01}}));
    let before = doc.source();
    rejected(doc.shape(&cut("probe"), None), "missed");
    rejected(
        doc.shape(
            &json!({"solid":"probe","action":{"op":"combine","tool":"tray","mode":"merge"}}),
            None,
        ),
        "primary body",
    );
    assert_eq!(doc.source(), before);
    assert!(!doc.root().join("assets").exists());
    doc.apply(&json!({"solid":"inside","position_m":[0,0,0.055],"action":{"op":"box","size_m":[0.1,0.08,0.09]}}));
    let review = doc.preview(&cut("inside"));
    assert!(!doc.root().join("assets").exists());
    let saved = doc.apply(&cut("inside"));
    assert!((saved["mass_kg"].as_f64().unwrap() - 0.4).abs() < 1e-7);
    let after = doc.source();
    assert!(
        after.contains("Parts tray")
            && after.contains("collider=\"surface\"")
            && !after.contains("inside")
    );
    let opened = success(doc.run(&["inspect", "component.xml", "--solid", "tray"]));
    assert_eq!(opened["solid"]["collider"], "surface");
    let simulation = &opened["solid"]["simulation"];
    assert_eq!(simulation["mass_kg"], saved["mass_kg"]);
    assert_eq!(simulation["primary_material"]["density_kg_m3"], 1000.);
    assert_eq!(simulation["primary_material"]["friction"], 0.7);
    assert!(simulation["center_m"][2].as_f64().unwrap() < 0.);
    assert_eq!(simulation["inertia_kg_m2"].as_array().unwrap().len(), 6);
    assert!(simulation["inertia_kg_m2"][0].as_f64().unwrap() > 0.);
    let path = opened["solid"]["geometry"]["asset"].as_str().unwrap();
    assert!(path.contains(simulation["mesh_sha256"].as_str().unwrap()));
    let bytes = fs::read(doc.root().join(path)).unwrap();
    // A user returning with just a GLB should still get the open cavity.
    let other = Component::new("");
    let mesh = doc.root().join(path);
    let args = [
        "import",
        "component.xml",
        "--solid",
        "bin",
        "--with",
        mesh.to_str().unwrap(),
    ];
    let preview = success(other.run(&args));
    assert!((preview["mass_kg"].as_f64().unwrap() - 0.4).abs() < 1e-7);
    let imported = success(
        other.run(
            &[
                &args[..],
                &["--accept", preview["review_token"].as_str().unwrap()],
            ]
            .concat(),
        ),
    );
    assert_eq!(imported["applied"], true);
    assert!(other.source().contains("collider=\"surface\""));
    assert_eq!(
        fs::read(other.root().join(imported["asset"].as_str().unwrap())).unwrap(),
        bytes
    );
    assert_eq!(&bytes[..4], b"glTF");
    rejected(
        doc.shape(&cut("inside"), review["review_token"].as_str()),
        "Choose a second solid",
    );
    rejected(doc.shape(&cut("probe"), None), "missed");
    assert_eq!(doc.source(), after);
    assert_eq!(fs::read(doc.root().join(path)).unwrap(), bytes);
}

#[test]
fn rounding_checks_the_limit_and_preserves_a_manual_override_for_review() {
    let doc = Component::new(
        r#"<solid id="body" label="Base" geometry="box" size="0.12 0.06 0.04" position="0.25 0 0" mass="0.3" inertia="0.001 0.001 0.001 0 0 0"/><primary body="body"/>"#,
    );
    let op = |radius| json!({"solid":"body","action":{"op":"round_edges","radius_m":radius}});
    let before = doc.source();
    rejected(doc.shape(&op(0.02), None), "smaller than half");
    assert_eq!(doc.source(), before);
    let applied = doc.apply(&op(0.004));
    assert_eq!(applied["review_manual_mass"], true);
    assert!((applied["mass_kg"].as_f64().unwrap() - 0.3).abs() < 1e-8);
    let saved = success(doc.run(&["inspect", "component.xml", "--solid", "body"]));
    assert_eq!(saved["solid"]["physics"]["manual_mass_review"], true);
    assert_eq!(saved["solid"]["name"], "Base");
    assert_eq!(
        saved["solid"]["local_pose"]["position_metres"],
        json!([0.25, 0., 0.])
    );
}

#[test]
fn obsolete_features_are_diagnosed_without_rewriting_their_owner() {
    for (legacy, reference) in [
        (
            r#"<solid id="fender" geometry="cad"><cad/></solid>"#,
            "fender",
        ),
        (
            r#"<solid id="arm" geometry="step" asset="arm.step"/>"#,
            "arm",
        ),
        (r#"<sketch id="face" plane="xy"/>"#, "face"),
    ] {
        let doc = Component::new(legacy);
        let before = doc.source();
        let result = doc.shape(
            &json!({"solid":"new","action":{"op":"sphere","radius_m":0.01}}),
            None,
        );
        let message = String::from_utf8_lossy(&result.stderr);
        assert!(
            !result.status.success()
                && message.contains("component.xml")
                && message.contains(reference),
            "{message}"
        );
        assert_eq!(doc.source(), before);
    }
}

#[test]
fn capsule_length_includes_both_caps_and_shorter_inputs_are_recoverable() {
    let doc = Component::new("");
    let shape = |length| json!({"solid":"handle","action":{"op":"capsule","radius_m":0.015,"length_m":length}});
    let before = doc.source();
    rejected(doc.shape(&shape(0.01), None), "twice the radius");
    assert_eq!(doc.source(), before);
    let corrected = doc.apply(&shape(0.03));
    let sphere = 1000. * (4. / 3.) * std::f64::consts::PI * 0.015_f64.powi(3);
    assert!((corrected["mass_kg"].as_f64().unwrap() - sphere).abs() < 1e-8);
}
