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
