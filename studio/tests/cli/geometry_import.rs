use std::{fs, process::Output};

use serde_json::Value;

#[test]
fn reviewed_glb_import_saves_the_original_bytes_and_selected_axes() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path();
    let source = root.join("component.xml");
    let original =
        r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae" name="Chassis"/>"#;
    fs::write(&source, original).unwrap();
    let model = super::test_data::path(
        "library/components/power-and-safety/makita-bl1860b/assets/model.glb",
    );
    let input = root.join("source.glb");
    let model = fs::read(model).unwrap();
    fs::write(&input, &model).unwrap();
    let import = |options: &[&str]| {
        super::cli()
            .env("PHOXAL_STATE_DIR", root.join("state"))
            .args(["geometry", "import"])
            .arg(&source)
            .args(["--solid", "chassis", "--with"])
            .arg(&input)
            .args(options)
            .output()
            .unwrap()
    };
    let success = |output: Output| {
        assert!(output.status.success(), "{output:?}");
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    let reject = |output: Output, diagnostic: &str| {
        assert!(!output.status.success(), "{output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(diagnostic),
            "{output:?}"
        );
        assert_eq!(fs::read_to_string(&source).unwrap(), original);
        assert!(!root.join("assets").exists());
    };
    reject(
        import(&["--up", "+Y", "--forward", "-Y"]),
        "must use different coordinate axes",
    );
    reject(import(&["--scale", "0"]), "unit scale must be positive");
    reject(import(&[]), "Imported mass unavailable");
    let reviewed = |mass, forward, token: Option<&str>| {
        let mut options = vec![
            "--mass-kg",
            mass,
            "--inertia-kg-m2",
            "1.2",
            "1.2",
            "1.2",
            "0",
            "0",
            "0",
            "--forward",
            forward,
            "--scale",
            "2",
        ];
        if let Some(token) = token {
            options.extend(["--accept", token]);
        }
        import(&options)
    };
    let preview = success(reviewed("35", "+X", None));
    assert_eq!(preview["format"], "glb");
    assert_eq!(preview["applied"], false);
    assert_eq!(preview["mass_kg"], 35.);
    assert_eq!(preview["mass_source"], "Manual override");
    assert_eq!(fs::read_to_string(&source).unwrap(), original);
    assert!(!root.join("assets").exists());
    let token = preview["review_token"].as_str().unwrap();
    reject(
        reviewed("35", "-X", Some(token)),
        "GLB import review is stale",
    );
    reject(
        reviewed("36", "+X", Some(token)),
        "GLB import review is stale",
    );
    let other_model =
        super::test_data::path("library/components/sensing/bno085-imu/assets/model.glb");
    fs::copy(other_model, &input).unwrap();
    reject(
        reviewed("35", "+X", Some(token)),
        "GLB import review is stale",
    );
    fs::write(&input, &model).unwrap();
    reject(
        import(&[
            "--mass-kg",
            "35",
            "--inertia-kg-m2",
            "1.2",
            "1.2",
            "4",
            "0",
            "0",
            "0",
        ]),
        "valid inertia tensor",
    );
    let saved = success(reviewed("35", "+X", Some(token)));
    assert_eq!(saved["applied"], true);
    assert_eq!(saved["candidate_revision"], preview["candidate_revision"]);
    assert_eq!(
        fs::read(root.join(saved["asset"].as_str().unwrap())).unwrap(),
        model
    );
    let xml = fs::read_to_string(source).unwrap();
    assert!(xml.contains(r#"geometry="glb""#), "{xml}");
    for attribute in [
        r#"scale="2""#,
        r#"up="+Y""#,
        r#"forward="+X""#,
        r#"mass="35""#,
    ] {
        assert!(xml.contains(attribute), "{xml}");
    }
    assert!(xml.contains(r#"<primary body="chassis"/>"#), "{xml}");
}
