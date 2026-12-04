use super::{cli, fs};
use serde_json::{Value, json};

#[test]
fn headless_run_exports_only_fresh_sampled_camera_pixels() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    fs::write(
        root.join("camera.xml"),
        r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae" name="Bench camera">
  <solid id="housing" geometry="box" size="0.04 0.04 0.04"/>
  <primary body="housing"/>
  <battery id="supply" body="housing" voltage="5" max_w="10" capacity_j="100" initial_j="100"/>
  <camera id="depth" body="housing" position="0 0 0.02" format="depth" width="3" height="3" intrinsics="2 2 1.5 1.5" min_m="0.02" max_m="5" period_ns="20000000" freshness_ns="40000000" power_w="0.3"/>
  <camera id="color" body="housing" position="0 0 0.02" format="rgb" width="3" height="3" intrinsics="2 2 1.5 1.5" min_m="0.02" max_m="5" period_ns="20000000" freshness_ns="40000000" power_w="0.3"/>
</component>"#,
    )
    .unwrap();
    fs::write(
        root.join("target.xml"),
        r#"<component schema="1" uid="uid://aibaeaqcaibaeaqcaibaeaqcai" name="Optical target">
  <solid id="panel" geometry="box" size="1 1 0.2"/>
  <primary body="panel"/>
</component>"#,
    )
    .unwrap();
    let scene = root.join("scene.xml");
    fs::write(
        &scene,
        r#"<scene schema="1" uid="uid://ambqgaydambqgaydambqgaydam" name="Camera bench">
  <environment gravity="0 0 0" ground="false" step_ns="2000000"/>
  <include id="bench" path="camera.xml" ownership="owned" placement="fixed"><anchor endpoint="primary"/></include>
  <include id="target" path="target.xml" ownership="owned" placement="fixed" position="0 0 2"><anchor endpoint="primary"/></include>
</scene>"#,
    )
    .unwrap();
    let run = |sensor: &str, filename: &str, steps: &str| {
        cli()
            .arg("run")
            .arg(&scene)
            .args(["--steps", steps, "--camera", sensor, "--camera-output"])
            .arg(root.join(filename))
            .env("PHOXAL_STATE_DIR", root.join("state"))
            .output()
            .unwrap()
    };
    for (sensor, filename, format) in [
        ("bench/depth", "depth.png", "depth_mm_u16_zero_is_no_return"),
        ("bench/color", "color.png", "rgb8_srgb"),
    ] {
        let output = run(sensor, filename, "17");
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let result: Value = serde_json::from_slice(&output.stdout).unwrap();
        let image = &result["camera_capture"];
        assert_eq!(result["tick"], 17);
        assert_eq!(image["sensor"], sensor);
        assert_eq!(image["path"], json!(root.join(filename)));
        assert_eq!(image["pixel_format"], format);
        assert_eq!(image["validity"], "Fresh");
        assert_eq!(image["sampled_at_ns"], 20_000_000);
        assert_eq!(image["delivered_at_ns"], 20_000_000);
        assert_eq!(image["valid_until_ns"], 60_000_000);
        assert_eq!(
            image["intrinsics_fx_fy_cx_cy_px"],
            json!([2., 2., 1.5, 1.5])
        );
        if sensor == "bench/depth" {
            assert_eq!(
                image["depth_returns"],
                json!({"valid_pixels": 1, "total_pixels": 9})
            );
        } else {
            assert!(image.get("depth_returns").is_none());
        }
    }

    let depth_path = root.join("depth.png");
    let depth = image::open(&depth_path).unwrap();
    let depth = depth.as_luma16().expect("raw 16-bit depth PNG");
    assert_eq!(depth.dimensions(), (3, 3));
    assert_eq!(depth.get_pixel(1, 1).0, [1880]);
    assert_eq!(depth.get_pixel(0, 0).0, [0]);
    let rgb = image::open(root.join("color.png")).unwrap();
    let rgb = rgb.as_rgb8().expect("8-bit RGB PNG");
    assert_eq!(rgb.dimensions(), (3, 3));
    assert_ne!(rgb.get_pixel(1, 1), rgb.get_pixel(0, 0));

    let rejected = run("bench/depth", "before-first-sample.png", "2");
    assert!(!rejected.status.success());
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("No fresh camera frame"));
    assert!(!root.join("before-first-sample.png").exists());
    let original = fs::read(&depth_path).unwrap();
    let rejected = run("bench/depth", "depth.png", "17");
    assert!(!rejected.status.success());
    let diagnostic = String::from_utf8_lossy(&rejected.stderr);
    assert!(diagnostic.contains("already exists"));
    assert!(!diagnostic.contains("Running simulation"));
    assert_eq!(fs::read(depth_path).unwrap(), original);
}
