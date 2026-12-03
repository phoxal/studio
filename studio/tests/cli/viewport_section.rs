use serde_json::{Value, json};
use std::{fs, path::Path, process::Output};

fn render(source: &Path, output: &Path, options: &[&str]) -> Output {
    super::cli()
        .args(["viewport", "render"])
        .arg(source)
        .arg("--output")
        .arg(output)
        .args(options)
        .output()
        .unwrap()
}

fn report(output: Output) -> Value {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn viewport_section_options_require_a_plane() {
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("component.xml");
    let output = temp.path().join("unwritten.png");
    for options in [&["--section-flip"][..], &["--section-offset-mm", "-5"][..]] {
        let result = render(&source, &output, options);
        assert_eq!(result.status.code(), Some(2));
        assert!(String::from_utf8_lossy(&result.stderr).contains("--section <SECTION>"));
        assert!(!output.exists());
    }
    for (options, expected) in [
        (&["--section-face", "stock"][..], "--section-origin"),
        (&["--section-origin", "0", "0", "0.1"][..], "--section-face"),
        (
            &[
                "--section",
                "xy",
                "--section-face",
                "stock",
                "--section-origin",
                "0",
                "0",
                "0.1",
                "--section-direction",
                "0",
                "0",
                "-1",
            ][..],
            "cannot be used with",
        ),
    ] {
        let result = render(&source, &output, options);
        let diagnostic = String::from_utf8_lossy(&result.stderr);
        assert_eq!(result.status.code(), Some(2), "{diagnostic}");
        assert!(diagnostic.contains(expected), "{diagnostic}");
        assert!(!output.exists());
    }
}

#[test]
#[ignore = "requires an offscreen graphics adapter"]
fn saved_section_render_preserves_source_and_shows_caps_from_either_side() {
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("component.xml");
    let original = r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae" name="Section review"><solid id="stock" geometry="box" size="0.08 0.06 0.04" position="0 0 0.04" color="0.15 0.25 0.85 1"/><primary body="stock"/></component>"#;
    fs::write(&source, original).unwrap();
    let full = temp.path().join("full.png");
    let baseline = report(render(&source, &full, &["--view", "top"]));
    assert!(baseline.get("section").is_none());
    let is_amber = |path: &Path| {
        let image = image::open(path).unwrap().into_rgb8();
        assert_eq!(image.dimensions(), (1280, 960));
        let [red, green, blue] = image.get_pixel(640, 480).0.map(i16::from);
        red > green + 10 && green > blue + 10
    };
    assert!(!is_amber(&full));
    let initial = temp.path().join("initial.png");
    let auto = report(render(
        &source,
        &initial,
        &["--view", "top", "--section", "xy"],
    ));
    assert!((auto["section"]["offset_mm"].as_f64().unwrap() - 40.).abs() < 0.001);
    assert!(is_amber(&initial));
    for (view, flipped) in [("top", false), ("bottom", true)] {
        let output = temp.path().join(format!("{view}.png"));
        let mut options = vec![
            "--view",
            view,
            "--section",
            "xy",
            "--section-offset-mm",
            "34",
            "--target",
            "stock",
            "--isolate",
        ];
        if flipped {
            options.push("--section-flip");
        }
        let section = report(render(&source, &output, &options));
        assert_eq!(
            section["section"],
            json!({"plane":"xy","offset_mm":34.0,"flipped":flipped})
        );
        assert_eq!(section["document_revision"], baseline["document_revision"]);
        assert!(is_amber(&output), "missing cap from {view}");
    }
    let hidden = temp.path().join("hidden.png");
    let rejected = render(
        &source,
        &hidden,
        &["--section", "xy", "--section-offset-mm", "-30"],
    );
    assert!(!rejected.status.success());
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("hides all visible Solids"));
    assert!(!hidden.exists());
    assert_eq!(fs::read_to_string(source).unwrap(), original);
}

#[test]
#[ignore = "requires an offscreen graphics adapter"]
fn saved_section_from_a_face_reports_the_rotated_occurrence_frame() {
    let temp = tempfile::tempdir().unwrap();
    let component = temp.path().join("component.xml");
    let source = temp.path().join("system.xml");
    let component_xml = r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae" name="Section review"><solid id="stock" geometry="box" size="0.08 0.06 0.04" color="0.15 0.25 0.85 1"/><primary body="stock"/></component>"#;
    let system_xml = r#"<system schema="1" uid="uid://aibaeaqcaibaeaqcaibaeaqcai" name="Rotated section review"><include id="part" ownership="owned" path="component.xml" position="0.13 -0.04 0.07" rotation="0 0.3826834323650898 0 0.9238795325112867"/><primary child="part"/></system>"#;
    fs::write(&component, component_xml).unwrap();
    fs::write(&source, system_xml).unwrap();
    let output = temp.path().join("face.png");
    let section = report(render(
        &source,
        &output,
        &[
            "--view",
            "top",
            "--section-face",
            "part/stock",
            "--section-origin",
            "0",
            "0",
            "0.1",
            "--section-direction",
            "0",
            "0",
            "-1",
            "--section-offset-mm",
            "-20",
        ],
    ));
    let section = &section["section"];
    assert_eq!(section["offset_mm"], -20.);
    assert_eq!(section["flipped"], false);
    let face = &section["plane"];
    assert_eq!(face["solid"], "part/stock");
    assert_eq!(face["ray_origin_m"], json!([0., 0., 0.1]));
    let diagonal = std::f64::consts::FRAC_1_SQRT_2;
    for (name, expected) in [
        (
            "origin_m",
            [0.13 + 0.02 * diagonal, -0.04, 0.07 + 0.02 * diagonal],
        ),
        ("normal", [diagonal, 0., diagonal]),
    ] {
        for (index, coordinate) in expected.into_iter().enumerate() {
            let actual = face["root_plane"][name][index].as_f64().unwrap();
            assert!(
                (actual - coordinate).abs() < 1e-8,
                "{name}: {actual} instead of {coordinate}"
            );
        }
    }
    let image = image::open(output).unwrap().into_rgb8();
    let mut amber_pixels = 0;
    let (mut left, mut right) = (image.width(), 0);
    for (x, _, pixel) in image.enumerate_pixels() {
        let [red, green, blue] = pixel.0.map(i16::from);
        let amber = red > green + 10 && green > blue + 10;
        amber_pixels += usize::from(amber);
        if amber || blue > red + 20 {
            left = left.min(x);
            right = right.max(x);
        }
    }
    assert!(
        amber_pixels > 500,
        "The face-relative cut must render an amber cap"
    );
    assert!(
        left.abs_diff(image.width() - 1 - right) < 70,
        "The camera must frame the cut geometry: {left}..={right}"
    );
    assert_eq!(fs::read_to_string(source).unwrap(), system_xml);
    assert_eq!(fs::read_to_string(component).unwrap(), component_xml);
}

#[test]
#[ignore = "requires the Open Cascade worker"]
fn saved_section_rejects_a_curved_face_without_writing_an_image() {
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("component.xml");
    let original = r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae" name="Section review"><solid id="ball" geometry="sphere" radius="0.01"/><primary body="ball"/></component>"#;
    fs::write(&source, original).unwrap();
    let output = temp.path().join("curved.png");
    let rejected = render(
        &source,
        &output,
        &[
            "--section-face",
            "ball",
            "--section-origin",
            "0",
            "0",
            "0.1",
            "--section-direction",
            "0",
            "0",
            "-1",
        ],
    );
    let diagnostic = String::from_utf8_lossy(&rejected.stderr);
    assert!(!rejected.status.success(), "{diagnostic}");
    assert!(
        diagnostic.contains("ball: Choose the interior of a visible flat face"),
        "{diagnostic}"
    );
    assert!(!output.exists());
    assert_eq!(fs::read_to_string(source).unwrap(), original);
}
