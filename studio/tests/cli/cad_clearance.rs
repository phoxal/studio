use std::fs;

use serde_json::Value;

#[test]
#[ignore = "requires the Open Cascade worker"]
fn clearance_classifies_exact_parts_without_an_attachment() {
    let directory = tempfile::tempdir().unwrap();
    let source = directory.path().join("component.xml");
    let xml = r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae" name="Clearance Fixture">
  <solid id="base" geometry="box" size="0.04 0.04 0.04"/>
  <solid id="rotated" geometry="box" size="0.02 0.06 0.03" position="0.057 0 0"
    rotation="0 0 0.7071067811865475 0.7071067811865475"/>
  <solid id="touching" geometry="cad" position="0 0.04 0">
    <cad><box id="stock" size="0.04 0.04 0.04"/></cad>
  </solid>
  <solid id="overlapping" geometry="box" size="0.04 0.04 0.04" position="0 0 0.035"/>
  <solid id="contained" geometry="sphere" radius="0.005"/>
  <primary body="base"/>
</component>"#;
    fs::write(&source, xml).unwrap();
    let measure = |other| {
        super::cli()
            .current_dir(directory.path())
            .env("PHOXAL_STATE_DIR", directory.path().join("state"))
            .env("PHOXAL_LIBRARY_CACHE", directory.path().join("library"))
            .args([
                "cad",
                "clearance",
                source.to_str().unwrap(),
                "--between",
                "base",
                other,
            ])
            .output()
            .unwrap()
    };
    let report = |other| {
        let output = measure(other);
        assert!(output.status.success(), "{output:?}");
        let report: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(report["frame"], "root");
        assert_eq!(report["solids"][0]["address"], "base");
        assert_eq!(report["solids"][1]["address"], other);
        assert_eq!(report["solids"][0]["owner"], report["root"]);
        report
    };

    let gap = report("rotated");
    assert_eq!(gap["status"], "separated");
    near(&gap["minimum_m"], 0.007, 1e-10);
    near(&gap["witnesses_m"][0][0], 0.02, 1e-10);
    near(&gap["witnesses_m"][1][0], 0.027, 1e-10);

    let contact = report("touching");
    assert_eq!(contact["status"], "contact");
    assert_eq!(contact["witnesses_m"][0], contact["witnesses_m"][1]);
    near(&contact["witnesses_m"][0][1], 0.02, 1e-10);

    let overlap = report("overlapping");
    assert_eq!(overlap["status"], "interference");
    near(&overlap["overlap_mm3"], 8000., 1e-6);
    near(&overlap["centre_m"][2], 0.0175, 1e-10);

    let contained = report("contained");
    assert_eq!(contained["status"], "interference");
    near(
        &contained["overlap_mm3"],
        std::f64::consts::PI * 500. / 3.,
        1e-6,
    );
    for axis in 0..3 {
        near(&contained["centre_m"][axis], 0., 1e-10);
    }

    for (other, diagnostic) in [
        ("base", "two distinct Solids"),
        ("missing", "Unknown Solid missing"),
    ] {
        let output = measure(other);
        assert!(!output.status.success(), "{output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(diagnostic),
            "{output:?}"
        );
    }
    assert_eq!(fs::read_to_string(source).unwrap(), xml);
}

fn near(value: &Value, expected: f64, tolerance: f64) {
    let value = value
        .as_f64()
        .unwrap_or_else(|| panic!("Expected a number, got {value}"));
    assert!(
        (value - expected).abs() <= tolerance,
        "{value} != {expected}"
    );
}
