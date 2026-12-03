//! Exercise the product STEP worker on independent CAD fixtures.
#[path = "../../../tests/support/test_data.rs"]
mod test_data;

use phoxal_geometry::{
    fastener::Inspection,
    imported,
    mechanics::{self, SolidMaterials},
    step_worker,
};
use phoxal_tooling::{
    model::{Axis, GltfSettings},
    source::{Collider, Definition, MassProperties, SourceDocument},
};
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::AtomicBool,
    time::Duration,
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn inspect(worker: &Path, files: &[PathBuf]) -> Result<Inspection> {
    let dir = tempfile::tempdir()?;
    let output = dir.path().join("report");
    let mut command = Command::new(worker);
    command.arg("--inspect").arg(&output);
    for file in files {
        command
            .arg(file)
            .args(["1", "0", "0", "0", "0", "1", "0", "0", "0", "0", "1", "0"]);
    }
    step_worker::run(
        command,
        dir.path(),
        Duration::from_secs(10),
        &AtomicBool::new(false),
    )?;
    Ok(Inspection::parse(
        &std::fs::read_to_string(output)?,
        files.len(),
    )?)
}

#[derive(Debug, PartialEq, Eq)]
enum ParentEvidence {
    Insufficient,
    Unique(usize),
    Ambiguous,
}

fn parent(
    inspection: &Inspection,
    head_side: usize,
    candidates: &[usize],
    screws: &[usize],
) -> Result<ParentEvidence> {
    let mut supported = None;
    for candidate in candidates.iter().copied() {
        if inspection.seated_locations(head_side, candidate, screws)? >= 2
            && supported.replace(candidate).is_some()
        {
            return Ok(ParentEvidence::Ambiguous);
        }
    }
    Ok(supported.map_or(ParentEvidence::Insufficient, ParentEvidence::Unique))
}

#[test]
#[ignore = "requires the Open Cascade STEP importer and fixture generator"]
fn production_step_worker_qualifies_fastener_evidence() -> Result<()> {
    let worker = PathBuf::from(std::env::var_os("PHOXAL_STEP_IMPORTER").ok_or("Missing importer")?);
    let generator = std::env::var_os("PHOXAL_STEP_FIXTURES").ok_or("Missing fixture generator")?;
    let dir = tempfile::tempdir()?;
    if !Command::new(generator)
        .arg(dir.path())
        .stdout(Stdio::null())
        .status()?
        .success()
    {
        return Err("Could not generate STEP qualification fixtures".into());
    }
    let camera = crate::test_data::path(
        "library/components/sensing/realsense-d435/assets/realsense-d435.step",
    );
    qualify_mass(&worker, dir.path())?;
    qualify_step_base(&worker, dir.path())?;
    qualify(&worker, dir.path(), &camera)
}

fn qualify_step_base(worker: &Path, fixtures: &Path) -> Result<()> {
    let recipe = fixtures.join("feature-model");
    let mesh = fixtures.join("evaluated.glb");
    let report = fixtures.join("evaluated.mass");
    let step = fixtures.join("evaluated.step");
    let evaluate = |stock: &str, x: f64, y: f64, diameter: f64| -> Result<_> {
        fs::write(
            &recipe,
            format!("cad-v9\nstep stock\nhole mount +Z {x} {y} {diameter} through\n"),
        )?;
        let input = fixtures.join(stock);
        let before = fs::read(&input)?;
        let mut command = Command::new(worker);
        command
            .arg("--evaluate")
            .args([&recipe, &mesh, &report, &step, &input]);
        let output = step_worker::run(
            command,
            fixtures,
            Duration::from_secs(10),
            &AtomicBool::new(false),
        );
        assert_eq!(fs::read(input)?, before);
        Ok(output)
    };
    let expected = (40. * 24. - std::f64::consts::PI * (2. * 1.5 * 1.5 + 2. * 2.)) * 5.;
    for stock in ["bracket.step", "bracket-inch.step"] {
        evaluate(stock, 0., 0., 4.)??;
        let mass = fs::read_to_string(&report)?;
        let volume = mass
            .split_ascii_whitespace()
            .nth(1)
            .ok_or("Missing volume")?
            .parse::<f64>()?;
        assert!(
            (volume - expected).abs() < 1e-6,
            "{volume} versus {expected}"
        );
    }
    for (stock, x, y, diameter, diagnostic) in [
        ("bracket.step", 12., 0., 2., "CAD feature 'mount'"),
        ("bracket.step", 11., 0., 4., "CAD feature 'mount'"),
        ("bracket.step", 19., 0., 4., "CAD feature 'mount'"),
        ("bracket-rotated.step", 27., -43., 1., "CAD feature 'mount'"),
        ("open-face.step", 0., 0., 4., "CAD base 'stock'"),
        ("bracket-with-screws.step", 0., 0., 4., "CAD base 'stock'"),
    ] {
        let message =
            evaluate(stock, x, y, diameter)?.expect_err("invalid stock or bore must fail");
        assert!(message.contains(diagnostic), "{message}");
    }
    Ok(())
}

fn qualify_mass(worker: &Path, fixtures: &Path) -> Result<()> {
    let document = SourceDocument::parse(
        r#"<component schema="1" uid="uid://fivcukrkfivcukrkfivcukrkfi" name="Bracket mass">
          <solid id="body" geometry="step" asset="bracket.step" collider="convex"
                 scale="2" up="+X" forward="+Y"/>
        </component>"#,
    )?;
    let Definition::Assembly(assembly) = document.definition() else {
        return Err("Expected a System".into());
    };
    let mut body = assembly.solids[0].clone();
    let materials = SolidMaterials::default();
    let density = materials.primary.properties.density;
    let mesh = fixtures.join("mesh.glb");
    let report = fixtures.join("mass");
    let settings = GltfSettings {
        source_forward: Axis::PositiveY,
        source_up: Axis::PositiveX,
        unit_scale: 2.,
    };
    let cancel = AtomicBool::new(false);
    let imported_asset = |file: &str| -> Result<imported::Asset> {
        let path = fixtures.join(file);
        let mut command = Command::new(worker);
        command.arg("--prepare").args([&path, &mesh, &report]);
        step_worker::run(command, fixtures, Duration::from_secs(10), &cancel)?;
        Ok(imported::decode_step(
            fs::read(path)?.into(),
            fs::read(&mesh)?.into(),
            &fs::read_to_string(&report)?,
            &fs::read_to_string(mesh.with_extension("glb.edges"))?,
            settings,
            &cancel,
        )?)
    };
    let millimeter = imported_asset("bracket.step")?;
    let inch = imported_asset("bracket-inch.step")?;
    let volume_mm3 = (40. * 24. - 2. * std::f64::consts::PI * 1.5f64.powi(2)) * 5.;
    for asset in [&millimeter, &inch] {
        // Twelve stock edges plus both rims of each bore. Tessellation diagonals and
        // the periodic seams of the cylindrical faces are absent.
        let stock_edges = asset
            .display_edges
            .iter()
            .filter(|[a, b]| (0..3).any(|axis| (a[axis] - b[axis]).abs() > 0.008))
            .count();
        assert_eq!(stock_edges, 12);
        assert!(asset.display_edges.len() > stock_edges);
        let (mass, _) = mechanics::mass(&body, &materials, Some(asset))?;
        let expected = volume_mm3 * 0.002f64.powi(3) * density;
        assert!((mass.mass() - expected).abs() < expected * 1e-8);
        assert!((mass.local_com.y + 0.005).abs() < 1e-8);
        let inertia = mass.reconstruct_inertia_matrix();
        assert!(inertia.y_axis.y > inertia.x_axis.x);
        assert!(inertia.x_axis.x > inertia.z_axis.z);
    }
    body.collider = Collider::StaticMesh;
    assert!(mechanics::mass(&body, &materials, Some(&millimeter)).is_err());
    body.collider = Collider::Convex;
    let multi_solid = imported_asset("bracket-with-screws.step")?;
    let open_face = imported_asset("open-face.step")?;
    assert!(mechanics::mass(&body, &materials, Some(&open_face)).is_err());
    assert!(mechanics::mass(&body, &materials, Some(&multi_solid)).is_err());
    body.mass = MassProperties::Manual {
        mass: 0.47,
        center: [0.01, 0.02, 0.03],
        inertia: [0.001, 0.001, 0.001, 0., 0., 0.],
    };
    let (mass, _) = mechanics::mass(&body, &materials, Some(&multi_solid))?;
    assert!((mass.mass() - 0.47).abs() < 1e-12);
    Ok(())
}

fn qualify(kernel: &Path, directory: &Path, camera: &Path) -> Result<()> {
    let mut report = io::stdout().lock();
    let fixture = |names: &[&str]| {
        names
            .iter()
            .map(|name| directory.join(format!("{name}.step")))
            .collect::<Vec<_>>()
    };
    let cases: &[(&str, &[&str], usize)] = &[
        (
            "seated two-screw mount",
            &["camera", "bracket", "left", "right"],
            2,
        ),
        (
            "both screws in the placed STEP asset",
            &["camera-with-screws", "bracket"],
            2,
        ),
        (
            "both screws in the parent STEP asset",
            &["camera", "bracket-with-screws"],
            2,
        ),
        (
            "one raised screw in the placed asset",
            &["camera-with-raised-screw", "bracket"],
            1,
        ),
        (
            "duplicate screw in the placed asset",
            &["camera-with-duplicate-screw", "bracket"],
            1,
        ),
        (
            "embedded screws bridge a gap",
            &["camera-with-screws", "gap"],
            0,
        ),
        ("single screw", &["camera", "bracket", "left"], 1),
        (
            "camera-to-bracket gap",
            &["camera", "gap", "left", "right"],
            0,
        ),
        (
            "undersized bracket holes",
            &["camera", "undersized", "left", "right"],
            0,
        ),
        (
            "raised screw head",
            &["camera", "bracket", "left", "raised"],
            1,
        ),
        (
            "unseated screw",
            &["camera", "bracket", "left", "unseated"],
            1,
        ),
        (
            "loose screw shank",
            &["camera", "bracket", "left", "loose"],
            1,
        ),
        (
            "off-axis screw",
            &["camera", "bracket", "left", "offset"],
            1,
        ),
        ("headless boss", &["camera", "bracket", "left", "boss"], 1),
        (
            "duplicate screw location",
            &["camera", "bracket", "left", "left"],
            1,
        ),
        (
            "inch-authored bracket",
            &["camera", "bracket-inch", "left", "right"],
            2,
        ),
        (
            "rotated assembly",
            &[
                "camera-rotated",
                "bracket-rotated",
                "left-rotated",
                "right-rotated",
            ],
            2,
        ),
    ];
    for (name, files, expected) in cases {
        let probe = inspect(kernel, &fixture(files))?;
        let screws = (2..files.len()).collect::<Vec<_>>();
        let matched = probe.seated_locations(0, 1, &screws)?;
        if matched != *expected {
            return Err(
                format!("{name}: expected {expected} screw locations, measured {matched}").into(),
            );
        }
        let expected_parent = if *expected == 2 {
            ParentEvidence::Unique(1)
        } else {
            ParentEvidence::Insufficient
        };
        if parent(&probe, 0, &[1], &screws)? != expected_parent {
            return Err(format!("{name}: incorrect parent decision").into());
        }
        writeln!(&mut report, "{name}: {matched} unambiguous screw locations")?;
    }
    let probe = inspect(
        kernel,
        &fixture(&["camera", "bracket", "bracket", "left", "right"]),
    )?;
    let parents = [1, 2]
        .into_iter()
        .map(|parent| probe.seated_locations(0, parent, &[3, 4]))
        .collect::<std::result::Result<Vec<_>, _>>()?;
    if parents != [2, 2] || parent(&probe, 0, &[1, 2], &[3, 4])? != ParentEvidence::Ambiguous {
        return Err("Competing brackets did not both produce the expected evidence".into());
    }
    writeln!(
        &mut report,
        "competing brackets: both candidates fit, manual parent selection required"
    )?;

    let real = inspect(
        kernel,
        &[
            directory.join("realsense-support.step"),
            camera.to_owned(),
            directory.join("realsense-screw.step"),
        ],
    )?;
    let (solids, faces) = real.topology(1).unwrap();
    let bores = real.bore_count(1);
    if bores == 0
        || real.seated_locations(0, 1, &[2])? != 1
        || parent(&real, 0, &[1], &[2])? != ParentEvidence::Insufficient
    {
        return Err(
            "The repository camera's central bore did not produce the expected single fastener fit"
                .into(),
        );
    }
    writeln!(
        &mut report,
        "repository RealSense STEP: {solids} solids, {faces} faces, {bores} complete bores (OCCT {})",
        real.kernel()
    )?;
    writeln!(
        &mut report,
        "repository RealSense central bore: 1 seated fastener, manual parent selection required"
    )?;
    Ok(())
}
