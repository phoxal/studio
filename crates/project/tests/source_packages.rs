#[path = "../../../tests/support/test_data.rs"]
mod test_data;

use phoxal_project::{self as documents, ConflictChoice, DocumentSession, DraftKey, Selection};
use phoxal_tooling::{
    model::identity::{DefinitionUid, InstanceId, ObjectId},
    resolution,
    resources::Plan,
    source::{
        Battery, CadLength, CadPlane, CadProfile, CadSketchPlane, ChargeStorage, ComponentSketch,
        Computing, ConfigurationValue, Definition, Driver, DriverConfiguration, Edit, Environment,
        Geometry, Kind, LightBeam, MaterialRef, Reference, RelativeOccurrencePath, ResourceTarget,
        SketchConstructionLine, SketchProfile, SourceDocument, TestProgram, WorldLighting,
    },
};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};
static NEXT: AtomicU64 = AtomicU64::new(0);
struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "phoxal-source-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path.canonicalize().unwrap())
    }
    fn put(&self, path: &str, text: &str) -> PathBuf {
        let path = self.0.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, text).unwrap();
        path
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn uid(n: u8) -> DefinitionUid {
    DefinitionUid::from_bytes([n; 16]).unwrap()
}

#[test]
fn a_library_customization_keeps_version_and_exact_upstream_identity() {
    let library = documents::library_directory().unwrap();
    let source = library.join("components/sensing/gnss-active-antenna/component.xml");
    let mut session = DocumentSession::open(&source).unwrap();
    let upstream = session.root().header().clone();
    assert!(!session.files()[&source].editable);

    let scratch = Temp::new();
    let target = scratch.0.join("custom-antenna");
    let copy = session
        .plan_extract(&source, &target, uid(91))
        .unwrap()
        .commit(&mut session)
        .unwrap();
    let mut customized = DocumentSession::open(&copy).unwrap();
    let header = customized.root().header();
    assert_eq!(header.uid, Some(uid(91)));
    assert_eq!(header.version, upstream.version);
    let origin = header.origin.as_ref().unwrap();
    assert_eq!(Some(&origin.uid), upstream.uid.as_ref());
    assert_eq!(origin.version, upstream.version);
    assert!(customized.files()[&copy].editable);
    customized
        .apply(&copy, &[Edit::RenameRoot("My antenna".into())])
        .unwrap();
    customized.save().unwrap();
    assert_eq!(session.root().header(), &upstream);
    assert_eq!(
        resolution::resolve(&copy).unwrap().root().header().name,
        "My antenna"
    );
}

#[test]
fn independent_occurrences_can_resolve_two_versions_of_one_definition() {
    let scratch = Temp::new();
    let component = root(
        "component",
        92,
        r#"<solid id="body" geometry="box" size="1 1 1"/><primary body="body"/>"#,
    );
    let first = scratch.put(
        "first.xml",
        &component.replace("schema=\"1\"", "schema=\"1\" version=\"1.0.0\""),
    );
    let second = scratch.put(
        "second.xml",
        &component.replace("schema=\"1\"", "schema=\"1\" version=\"2.0.0\""),
    );
    let scene = scratch.put(
        "scene.xml",
        &root(
            "scene",
            93,
            r#"
        <include id="first" ownership="owned" path="first.xml"/>
        <include id="second" ownership="owned" path="second.xml"/>
    "#,
        ),
    );

    let resolved = resolution::resolve(scene).unwrap();
    resolved.require_valid().unwrap();
    assert_eq!(
        resolved
            .occurrences
            .iter()
            .filter(|occurrence| !occurrence.path.instances.is_empty())
            .count(),
        2
    );
    for (path, version) in [(first, "1.0.0"), (second, "2.0.0")] {
        let header = resolved.definitions[&path].document.header();
        assert_eq!(header.uid, Some(uid(92)));
        assert_eq!(header.version.to_string(), version);
    }
}
fn root(kind: &str, n: u8, body: &str) -> String {
    format!(
        "<{kind} schema=\"1\" uid=\"{}\" name=\"Root {n}\">{body}</{kind}>\n",
        uid(n)
    )
}
fn cube(id: &str) -> String {
    format!("<solid id=\"{id}\" geometry=\"box\" size=\"0.1 0.1 0.1\"/>")
}

#[test]
fn project_workspace_root_admission_requires_an_allowed_local_declaration() {
    let folder = Temp::new();
    let system = folder.put("system.xml", &root("system", 11, ""));
    let scene = folder.put("scene.xml", &root("scene", 12, "<environment/>"));
    let behavior = folder.put(
        "behaviors/controller/behavior.xml",
        &format!(r#"<behavior schema="1" uid="{}" entry="Logic"/>"#, uid(13)),
    );
    folder.put(
        "project.xml",
        &format!(
            r#"<project schema="1" uid="{}" name="Workspace targets" entry="system.xml">
                <definition path="system.xml"/>
                <definition path="scene.xml"/>
                <definition path="behaviors/controller/behavior.xml"/>
            </project>"#,
            uid(14)
        ),
    );
    let undeclared = folder.put("undeclared.xml", &root("scene", 15, "<environment/>"));
    let foreign = Temp::new();
    let external = foreign.put("scene.xml", &root("scene", 16, "<environment/>"));
    let mut session = DocumentSession::open(&system).unwrap();

    for (path, kinds) in [
        (&scene, [Kind::System]),
        (&undeclared, [Kind::Scene]),
        (&external, [Kind::Scene]),
    ] {
        assert!(session.select_project_root(path, &kinds).is_err());
        assert_eq!(session.entry, system);
        assert!(!session.files().contains_key(path));
    }
    let world = session
        .select_project_root(&scene, &[Kind::Scenario, Kind::Scene])
        .unwrap();
    assert_eq!(world.root().kind(), Kind::Scene);
    assert_eq!(session.entry, scene);
    assert!(session.files()[&system].editable);
    assert!(session.files()[&scene].editable);

    assert!(
        session
            .select_project_root(&behavior, &[Kind::System])
            .is_err()
    );
    let software = session
        .select_project_root(&behavior, &[Kind::System, Kind::Behavior])
        .unwrap();
    assert_eq!(software.root().kind(), Kind::Behavior);
    assert_eq!(session.entry, behavior);
    assert_eq!(session.project_roots().count(), 3);
}

#[test]
fn catalog_perception_models_round_trip_and_reject_invalid_calibration() {
    let components = [
        ("tfmini-s", "delay_ns=\"2000000\"", "delay_ns=\"30000000\""),
        (
            "rplidar-a1",
            "field_of_view_deg=\"360\"",
            "field_of_view_deg=\"361\"",
        ),
        (
            "realsense-d435",
            "stereo=\"0.05 446.802773119 0.03125\"",
            "stereo=\"0 446.802773119 0.03125\"",
        ),
    ];
    for (component, valid_field, invalid_field) in components {
        let path = crate::test_data::path("library/components/sensing")
            .join(component)
            .join("hardware.component.xml");
        let text = fs::read_to_string(path).unwrap();
        let parsed = SourceDocument::parse(&text).unwrap();
        assert!(parsed.is_valid(), "{component}");
        let Definition::Assembly(system) = parsed.definition() else {
            panic!("{component}")
        };
        for sensor in &system.perception_sensors {
            let updated = parsed
                .apply(&Edit::SetPerceptionSensor(sensor.clone()))
                .unwrap();
            let Definition::Assembly(reparsed) = updated.definition() else {
                panic!("{component}")
            };
            assert!(updated.is_valid(), "{component}");
            assert_eq!(system.perception_sensors, reparsed.perception_sensors);
        }
        assert!(text.contains(valid_field));
        let invalid = SourceDocument::parse(&text.replace(valid_field, invalid_field)).unwrap();
        assert!(!invalid.is_valid(), "{component} accepted {invalid_field}");
    }
}

#[test]
fn source_creation_and_parsing_use_schema_one() {
    let temp = Temp::new();
    for (kind, name) in [
        (Kind::System, "System"),
        (Kind::Scene, "Scene"),
        (Kind::Scenario, "Scenario"),
    ] {
        let directory = temp.0.join(name);
        fs::create_dir(&directory).unwrap();
        let session = DocumentSession::create(directory, kind, uid(194), name).unwrap();
        let source = session.root().source();
        assert!(source.contains(r#"schema="1""#));
        assert_eq!(SourceDocument::parse(source).unwrap().kind(), kind);
        for invalid in ["0", "2", "3", "01"] {
            let unsupported = source.replace(r#"schema="1""#, &format!(r#"schema="{invalid}""#));
            assert!(SourceDocument::parse(&unsupported).is_err());
        }
        assert!(SourceDocument::parse(&source.replace(r#" schema="1""#, "")).is_err());
    }
}

#[test]
fn named_material_updates_all_assignments_in_one_undoable_transaction() {
    let temp = Temp::new();
    let path = temp.put(
        "component.xml",
        &root(
            "component",
            198,
            r#"
        <solid id="first" geometry="box" size="1 1 1" physical_material="rubber"/>
        <solid id="second" geometry="glb" collider="compound" asset="shape.glb">
          <material_region material="tread" physical_material="rubber"/>
        </solid>
        <physical_material id="rubber" name="Rubber" density="1100" friction="1.1"/>
    "#,
        ),
    );
    let id = ObjectId::new("rubber").unwrap();
    let mut session = DocumentSession::open(&path).unwrap();
    let before = session.root().source().to_owned();
    assert_eq!(
        session.root().material_users(&id),
        ["first", "second / tread"]
    );
    let mut material = session.root().materials()[&id].clone();
    material.properties.density = 1150.;
    material.name = "Rubber & tread".into();
    assert!(session.apply(&path, &[Edit::Remove(id.clone())]).is_err());
    session
        .apply(&path, &[Edit::SetMaterial(material.clone())])
        .unwrap();
    let check = |source: &SourceDocument| {
        let Definition::Assembly(component) = source.definition() else {
            panic!("expected Component")
        };
        assert!(source.is_valid(), "{:?}", source.issues());
        assert_eq!(component.solids[1].physical, MaterialRef::Default);
        for selection in [
            &component.solids[0].physical,
            &component.solids[1].regions[0].physical,
        ] {
            assert_eq!(selection, &MaterialRef::Local(id.clone()));
            assert_eq!(
                selection
                    .resolve(source.materials())
                    .unwrap()
                    .properties
                    .density,
                1150.
            );
        }
        assert!(source.source().contains("Rubber &amp; tread"));
    };
    check(session.root());
    assert!(session.undo().unwrap());
    assert_eq!(session.root().source(), before);
    assert!(session.redo().unwrap());
    session.save().unwrap();
    check(DocumentSession::open(&path).unwrap().root());
}

#[test]
fn replacing_assignments_and_removing_a_material_is_one_undoable_transaction() {
    let temp = Temp::new();
    let path = temp.put("component.xml", &root("component", 197, r#"
        <physical_material id="rubber" name="Rubber"/>
        <physical_material id="polymer" name="Polymer"/>
        <solid id="wheel" geometry="box" size="1 1 1" physical_material="rubber"/>
        <solid id="tire" geometry="glb" collider="cylinders" asset="tire.glb" physical_material="polymer" mass="1" inertia="1 1 1 0 0 0">
            <collision_cylinder region="Tread" radius="0.1" min_z="0" max_z="0.1" physical_material="rubber"/>
        </solid>
        <solid id="shoe" geometry="glb" collider="compound" asset="shape.glb">
            <material_region material="tread" physical_material="rubber"/>
        </solid>
    "#));
    let mut session = DocumentSession::open(&path).unwrap();
    let source = session.root().source().to_owned();
    let rubber = ObjectId::new("rubber").unwrap();
    let polymer = ObjectId::new("polymer").unwrap();
    assert!(
        session
            .apply(&path, &[Edit::Remove(rubber.clone())])
            .is_err()
    );
    session
        .apply(
            &path,
            &[
                Edit::ReplaceMaterialUses {
                    from: rubber.clone(),
                    to: MaterialRef::Local(polymer.clone()),
                },
                Edit::Remove(rubber.clone()),
            ],
        )
        .unwrap();
    assert!(session.root().is_valid());
    assert!(!session.root().materials().contains_key(&rubber));
    assert_eq!(
        session.root().material_users(&polymer),
        ["wheel", "tire", "tire / Tread", "shoe / tread"]
    );
    assert!(session.undo().unwrap());
    assert_eq!(session.root().source(), source);
    session
        .apply(
            &path,
            &[
                Edit::ReplaceMaterialUses {
                    from: rubber.clone(),
                    to: MaterialRef::Default,
                },
                Edit::Remove(rubber),
            ],
        )
        .unwrap();
    let document = session.root();
    assert!(document.is_valid());
    assert!(!document.source().contains("<material_region"));
    assert!(
        document
            .source()
            .contains("<collision_cylinder region=\"Tread\"")
    );
}

#[test]
fn physical_material_validation_reports_the_field_and_owner() {
    let definition = r#"<physical_material id="rubber" name="Rubber" density="1100"/>"#;
    for (payload, field) in [
        (format!("{definition}{definition}"), "id"),
        (definition.replace("1100", "NaN"), "density"),
        (
            definition.replace("1100\"", "1100\" friction=\"5\""),
            "friction",
        ),
        (
            r#"<solid id="body" geometry="box" size="1 1 1" physical_material="missing"/>"#.into(),
            "physical_material",
        ),
        (
            format!(
                r#"{definition}<solid id="body" geometry="box" size="1 1 1" physical_material="rubber" density="900"/>"#
            ),
            "density",
        ),
    ] {
        let document = SourceDocument::parse(&root("component", 198, &payload)).unwrap();
        assert!(
            document
                .issues()
                .iter()
                .any(|issue| issue.field.as_deref() == Some(field)),
            "{:?}",
            document.issues()
        );
    }
    let source =
        SourceDocument::parse(&root("scene", 199, r#"<environment restitution="-1"/>"#)).unwrap();
    assert!(
        source
            .issues()
            .iter()
            .any(|issue| issue.field.as_deref() == Some("restitution"))
    );
}

#[test]
fn scenario_program_is_one_undoable_edit_and_never_replaces_another_kind() {
    let temp = Temp::new();
    let entry = temp.put(
        "scenario.xml",
        &root("scenario", 233, "<!-- retain authored context -->"),
    );
    let mut session = DocumentSession::open(&entry).unwrap();
    let before = session.root().source().to_owned();
    let mut case = TestProgram {
        id: ObjectId::new("settle").unwrap(),
        manifest: "tests/a&b/Cargo.toml".into(),
        timeout_ns: 2_000_000_000,
    };
    session
        .apply(&entry, &[Edit::SetProgram(case.clone())])
        .unwrap();
    assert!(session.root().source().contains("a&amp;b"));
    assert!(
        session
            .root()
            .source()
            .contains("<!-- retain authored context -->")
    );
    assert!(
        matches!(session.root().definition(), Definition::Scenario(scenario) if scenario.program.as_ref() == Some(&case))
    );
    case.timeout_ns = 3_000_000_000;
    session
        .apply(&entry, &[Edit::SetProgram(case.clone())])
        .unwrap();
    assert!(
        matches!(session.root().definition(), Definition::Scenario(scenario) if scenario.program.as_ref() == Some(&case))
    );
    session.undo().unwrap();
    session.undo().unwrap();
    assert_eq!(session.root().source(), before);
    session.redo().unwrap();
    session.save().unwrap();
    assert!(
        matches!(DocumentSession::open(&entry).unwrap().root().definition(), Definition::Scenario(scenario) if scenario.program.is_some())
    );
    for kind in ["system", "scene"] {
        assert!(
            SourceDocument::parse(&root(kind, 234, ""))
                .unwrap()
                .apply(&Edit::SetProgram(case.clone()))
                .is_err()
        );
    }
    let occupied = SourceDocument::parse(&root(
        "scenario",
        235,
        r#"<include id="settle" ownership="owned" path="cube/system.xml"/>"#,
    ))
    .unwrap();
    assert!(occupied.apply(&Edit::SetProgram(case)).is_err());
}

#[test]
fn optional_scenario_paths_keep_scene_ownership_without_requiring_test_code_for_free_play() {
    let folder = Temp::new();
    let component = root("component", 237, &cube("body"));
    let system = root(
        "system",
        231,
        &format!(
            "{}<primary child=\"body\"/>",
            include("body", "owned", "component.xml")
        ),
    );
    folder.put("cube/component.xml", &component);
    folder.put("cube/system.xml", &system);
    let scene = folder.put("scene.xml", &root("scene", 236, ""));
    let scenario = folder.put(
        "scenario.xml",
        &root("scenario", 232, &format!(
            r#"<template path="scene.xml" uid="{}"/><include id="cube" ownership="owned" path="cube/system.xml" uid="{}"/><program id="test" manifest="tests/missing/Cargo.toml" timeout_ns="1000000000"/>"#,
            uid(236), uid(231),
        )),
    );
    let missing = resolution::resolve(&scenario).unwrap();
    missing.require_valid().unwrap();
    let revision = phoxal_tooling::bindings::scenario_revision(&missing).unwrap();
    // Checkout location is not part of the generated Scene contract.
    let other = Temp::new();
    other.put("cube/component.xml", &component);
    other.put("cube/system.xml", &system);
    other.put("scene.xml", &fs::read_to_string(&scene).unwrap());
    let other_scenario = other.put("scenario.xml", &fs::read_to_string(&scenario).unwrap());
    assert_eq!(
        revision,
        phoxal_tooling::bindings::scenario_revision(&resolution::resolve(other_scenario).unwrap())
            .unwrap()
    );
    let original = fs::read_to_string(&scenario).unwrap();
    for path in [
        "../escape/Cargo.toml",
        "tests/../../../escape/Cargo.toml",
        "/tmp/Cargo.toml",
    ] {
        fs::write(
            &scenario,
            original.replace("tests/missing/Cargo.toml", path),
        )
        .unwrap();
        assert!(
            resolution::resolve(&scenario)
                .unwrap()
                .require_valid()
                .unwrap_err()
                .contains("Scenario manifest requires an owned relative Cargo path")
        );
    }
    #[cfg(unix)]
    {
        fs::create_dir(folder.0.join("tests")).unwrap();
        std::os::unix::fs::symlink(&other.0, folder.0.join("tests/foreign")).unwrap();
        fs::write(
            &scenario,
            original.replace(
                "tests/missing/Cargo.toml",
                "tests/foreign/missing/Cargo.toml",
            ),
        )
        .unwrap();
        assert!(
            resolution::resolve(&scenario)
                .unwrap()
                .require_valid()
                .unwrap_err()
                .contains("Scenario manifest requires an owned relative Cargo path")
        );
    }
}

#[test]
fn actuator_total_power_includes_its_idle_load() {
    let component = root(
        "component",
        193,
        &format!(
            r#"{}{}<primary body="housing"/>
<joint id="axle" kind="rotational" a="housing" b="shaft">
<actuation max_torque="1" max_speed="100" idle_w="2" max_w="1"/></joint>"#,
            cube("housing"),
            cube("shaft")
        ),
    );
    let invalid = SourceDocument::parse(&component).unwrap();
    assert!(invalid.issues().iter().any(|issue| {
        issue.field.as_deref() == Some("idle_w")
            && issue
                .diagnostic
                .to_string()
                .contains("idle_w must not exceed max_w")
    }));
    assert!(
        SourceDocument::parse(&component.replace("idle_w=\"2\"", "idle_w=\"1\""))
            .unwrap()
            .issues()
            .is_empty(),
        "an idle-only actuator with no activity headroom is valid"
    );
}

#[test]
fn removal_refuses_local_solid_and_capability_dependents_without_mutating_source() {
    let temp = Temp::new();
    let body = format!(
        r#"{}{}<primary body="housing"/>
<joint id="axle" label="Output axis" kind="rotational" a="housing" b="shaft" axis="0 0 1"/>
<battery id="cell" body="housing" capacity_j="1000" initial_j="1000" max_w="60" voltage="12"/>
<computing id="cpu" body="housing" profile="phoxal.virtual.v1"/>
<power battery="cell"/>"#,
        cube("housing"),
        cube("shaft")
    );
    let entry = temp.put("component.xml", &root("component", 196, &body));
    let mut session = DocumentSession::open(&entry).unwrap();
    let before = session.root().source().to_owned();
    for (selected, expected) in [
        (
            "housing",
            vec![
                "Joint Output axis",
                "Battery cell",
                "Computing cpu",
                "primary interface",
            ],
        ),
        ("cell", vec!["Selected Component power supply"]),
    ] {
        let result = session.apply(
            &entry,
            &[
                Edit::RenameRoot("Must roll back".into()),
                Edit::Remove(ObjectId::new(selected).unwrap()),
            ],
        );
        let error =
            result.expect_err("destructive ambiguous dependencies require an explicit repair");
        for expected in expected {
            assert!(error.contains(expected), "{expected}: {error}");
        }
        assert!(error.contains("Remove or retarget"), "{error}");
        assert_eq!(session.root().source(), before);
    }
}

#[test]
fn removing_a_driver_requires_repairing_containing_typed_ports() {
    let temp = Temp::new();
    let unit = temp.put(
        "unit/component.xml",
        &root(
            "component",
            190,
            &format!(
                r#"{}<primary body="body"/><driver manifest="driver/Cargo.toml" tick_ns="10000000" memory_bytes="65536" fuel_per_callback="100000"/>"#,
                cube("body")
            ),
        ),
    );
    temp.put(
        "unit/driver/Cargo.toml",
        "[package]\nname=\"unit\"\nversion=\"0.0.0\"\nedition=\"2024\"\n",
    );
    let controller =
        r#"<controller><export_port port="manual" target="part.manual"/></controller>"#;
    let system = temp.put(
        "system.xml",
        &root(
            "system",
            191,
            &format!(
                r#"<include id="part" ownership="owned" path="unit/component.xml"/>
<include id="peer" ownership="owned" path="unit/component.xml" position="1 0 0"/>
<connection id="sample_link" from="part.sample" to="peer.set"/>
{controller}"#,
            ),
        ),
    );
    let scene = temp.put(
        "scene.xml",
        &root(
            "scene",
            192,
            r#"<include id="robot" ownership="owned" path="system.xml"/>"#,
        ),
    );
    let mut session = DocumentSession::open(&scene).unwrap();
    let before_unit = session.files()[&unit].document.source().to_owned();
    let before_system = session.files()[&system].document.source().to_owned();
    let error = session
        .apply(
            &unit,
            &[
                Edit::RenameRoot("Must roll back".into()),
                Edit::SetDriver(None),
            ],
        )
        .expect_err("removing a Driver must preserve its containing typed links");
    for dependency in ["Connection sample_link", "Controller port manual"] {
        assert!(error.contains(dependency), "{error}");
    }
    assert!(error.contains(system.to_str().unwrap()), "{error}");
    assert_eq!(session.files()[&unit].document.source(), before_unit);
    assert_eq!(session.files()[&system].document.source(), before_system);
    session
        .apply(
            &system,
            &[Edit::Remove(ObjectId::new("sample_link").unwrap())],
        )
        .unwrap();
    let source = session.files()[&system]
        .document
        .source()
        .replace(controller, "");
    session.replace_source(&system, &source).unwrap();
    session.apply(&unit, &[Edit::SetDriver(None)]).unwrap();
    assert!(
        session.files()[&unit]
            .document
            .definition()
            .integration()
            .unwrap()
            .driver
            .is_none()
    );
    assert!(session.undo().unwrap());
    assert_eq!(session.files()[&unit].document.source(), before_unit);
}

#[test]
fn execution_boundaries_are_rejected_in_component_and_system_source() {
    for kind in ["component", "system"] {
        for (tag, target) in [
            ("requirement", "self.driver"),
            ("provider", "cpu.execution"),
        ] {
            let draft = SourceDocument::parse(&root(
                kind,
                189,
                &format!(r#"<{tag} id="boundary" kind="execution" target="{target}"/>"#),
            ))
            .unwrap();
            assert!(draft.issues().iter().any(|issue| {
                issue.field.as_deref() == Some("kind")
                    && issue
                        .diagnostic
                        .to_string()
                        .contains("Execution aliases are unsupported")
            }));
        }
    }
}

#[test]
fn former_component_execution_assignments_are_rejected_at_the_authored_field() {
    use phoxal_tooling::source::Assignment;

    let body = r#"<computing id="cpu" profile="phoxal.virtual.v1"/>
<driver manifest="driver/Cargo.toml" tick_ns="10000000" memory_bytes="65536" fuel_per_callback="100000"/>"#;
    let document = SourceDocument::parse(&root("component", 189, body)).unwrap();
    for (requirement, message, field) in [
        (
            "self.driver",
            "Execution uses the System Host",
            "requirement",
        ),
        (
            "dock.storage",
            "Execution aliases are unsupported",
            "provider",
        ),
    ] {
        let source = root(
            "component",
            189,
            &format!(r#"{body}<assign requirement="{requirement}" provider="cpu.execution"/>"#,),
        );
        let draft = document.replace_source(&source).unwrap();
        assert_eq!(draft.write(), source);
        assert!(draft.issues().iter().any(|issue| {
            issue.field.as_deref() == Some(field) && issue.diagnostic.to_string().contains(message)
        }));
    }
    let edit = Edit::SetAssignment(Assignment {
        requirement: ResourceTarget::Local {
            object: ObjectId::new("dock").unwrap(),
            member: "storage".into(),
        },
        provider: ResourceTarget::Local {
            object: ObjectId::new("cpu").unwrap(),
            member: "execution".into(),
        },
    });
    assert!(
        document
            .apply(&edit)
            .unwrap_err()
            .to_string()
            .contains("Execution aliases are unsupported")
    );
}

#[test]
fn removing_a_component_resource_boundary_refuses_known_system_assignments_and_exports() {
    let temp = Temp::new();
    let battery = temp.put(
        "battery/component.xml",
        &root(
            "component",
            197,
            r#"<battery id="cell" capacity_j="1000" initial_j="0" max_w="60" voltage="12"/>
<provider id="storage" kind="charging_storage" target="cell.storage"/>"#,
        ),
    );
    let receiver = temp.put(
        "receiver/component.xml",
        &root(
            "component",
            198,
            &format!(
                r#"{}
<charge_port id="port" body="body" storage="integrated" role="receiver" max_w="3" reach="0.03"/>
<requirement id="charge" kind="charging_storage" target="port.storage"/>"#,
                cube("body"),
            ),
        ),
    );
    let entry = temp.put(
        "system.xml",
        &root(
            "system",
            199,
            r#"<include id="battery" ownership="owned" path="battery/component.xml"/>
<include id="receiver" ownership="owned" path="receiver/component.xml"/>
<assign requirement="receiver.charge" provider="battery.storage"/>
<provider id="public_storage" kind="charging_storage" target="battery.storage"/>"#,
        ),
    );
    let mut session = DocumentSession::open(&entry).unwrap();
    let before = session.files()[&battery].document.source().to_owned();
    for (path, selected) in [(&battery, "storage"), (&receiver, "charge")] {
        let original = session.files()[path].document.digest();
        let error = session
            .apply(path, &[Edit::Remove(ObjectId::new(selected).unwrap())])
            .expect_err("known parent integrations cannot be invalidated silently");
        assert!(error.contains("receiver.charge"), "{error}");
        assert!(error.contains(entry.to_str().unwrap()), "{error}");
        if selected == "storage" {
            assert!(error.contains("public_storage"), "{error}");
        }
        assert_eq!(session.files()[path].document.digest(), original);
    }
    session
        .apply(
            &entry,
            &[
                Edit::RemoveAssignment(ResourceTarget::Child {
                    child: InstanceId::new("receiver").unwrap().into(),
                    member: ObjectId::new("charge").unwrap(),
                }),
                Edit::Remove(ObjectId::new("public_storage").unwrap()),
            ],
        )
        .unwrap();
    session
        .apply(&battery, &[Edit::Remove(ObjectId::new("storage").unwrap())])
        .unwrap();
    assert!(
        session.files()[&battery]
            .document
            .definition()
            .integration()
            .unwrap()
            .providers
            .is_empty()
    );
    session.undo().unwrap();
    assert_eq!(session.files()[&battery].document.source(), before);
    session.resolve().unwrap().require_valid().unwrap();
}

#[test]
fn nested_occurrence_removal_protects_typed_connections_in_each_shared_use() {
    let temp = Temp::new();
    temp.put(
        "unit/driver/Cargo.toml",
        "[package]\nname=\"cell\"\nversion=\"0.0.0\"\nedition=\"2024\"\n",
    );
    temp.put(
        "unit/cell.component.xml",
        &root(
            "component",
            200,
            &format!(
                r#"{}<primary body="body"/><driver manifest="driver/Cargo.toml" tick_ns="10000000" memory_bytes="65536" fuel_per_callback="100000"/>"#,
                cube("body")
            ),
        ),
    );
    let unit = temp.put(
        "unit/component.xml",
        &root(
            "component",
            201,
            r#"<include id="cell" ownership="owned" path="cell.component.xml"/><primary child="cell"/>"#,
        ),
    );
    let system = temp.put(
        "system.xml",
        &root(
            "system",
            202,
            r#"<include id="left" ownership="owned" path="unit/component.xml"/>
<include id="right" ownership="owned" path="unit/component.xml" position="1 0 0"/>
<connection id="left_signal" from="left/cell.sample" to="right/cell.set"/>
<connection id="right_signal" from="right/cell.sample" to="left/cell.set"/>"#,
        ),
    );
    let mut session = DocumentSession::open(&system).unwrap();
    let before = session.files()[&unit].document.source().to_owned();
    let edits = [
        Edit::ClearPrimary,
        Edit::Remove(ObjectId::new("cell").unwrap()),
    ];
    let error = session
        .apply(&unit, &edits)
        .expect_err("a child edit must preserve the containing System's typed ports");
    assert!(
        error.contains("Connection left_signal") && error.contains("Connection right_signal"),
        "{error}"
    );
    assert!(error.contains(system.to_str().unwrap()), "{error}");
    assert_eq!(session.files()[&unit].document.source(), before);
    session
        .apply(
            &system,
            &[
                Edit::Remove(ObjectId::new("left_signal").unwrap()),
                Edit::Remove(ObjectId::new("right_signal").unwrap()),
            ],
        )
        .unwrap();
    session.apply(&unit, &edits).unwrap();
    session.undo().unwrap();
    assert_eq!(session.files()[&unit].document.source(), before);
}

#[test]
fn captured_rust_configuration_round_trips_undoes_and_copies_as_quantity_values() {
    let temp = Temp::new();
    temp.put(
        "part/driver/Cargo.toml",
        "[package]\nname=\"drive\"\nversion=\"0.0.0\"\nedition=\"2024\"\n",
    );
    temp.put("part/driver/src/lib.rs", "#![no_std]\n");
    let part = temp.put("part/component.xml", &root("component", 155, &cube("body")));
    let entry = temp.put(
        "system.xml",
        &root(
            "system",
            156,
            "<include id=\"part\" ownership=\"owned\" path=\"part/component.xml\"/>",
        ),
    );
    let mut session = DocumentSession::open(&entry).unwrap();
    let configuration = DriverConfiguration {
        type_id: "drive::Settings".into(),
        values: vec![ConfigurationValue {
            name: "initial_effort".into(),
            value: 0.375,
            unit: "N m".into(),
        }],
    };
    session
        .apply(
            &part,
            &[Edit::SetDriver(Some(Driver {
                manifest: "driver/Cargo.toml".into(),
                tick_ns: 10_000_000,
                memory_bytes: 65536,
                fuel_per_callback: 2_000_000,
                configuration: Some(configuration.clone()),
                hardware_requirements: Vec::new(),
            }))],
        )
        .unwrap();
    assert!(session.files()[&part].document.is_valid());
    session.undo().unwrap();
    assert!(
        session.files()[&part]
            .document
            .definition()
            .integration()
            .unwrap()
            .driver
            .is_none()
    );
    session.redo().unwrap();
    session.save().unwrap();
    let copied = session
        .plan_make_unique(
            &[InstanceId::new("part").unwrap()],
            &temp.0.join("copy"),
            uid(157),
        )
        .unwrap()
        .commit(&mut session)
        .unwrap();
    session.save().unwrap();
    let copied = SourceDocument::parse(&fs::read_to_string(copied).unwrap()).unwrap();
    assert_eq!(
        copied
            .definition()
            .integration()
            .unwrap()
            .driver
            .as_ref()
            .unwrap()
            .configuration
            .as_ref(),
        Some(&configuration)
    );
    let reopened = DocumentSession::open(&entry).unwrap();
    assert!(reopened.root().is_valid());
    let malformed = SourceDocument::parse(
        &fs::read_to_string(part)
            .unwrap()
            .replace("si=\"0.375\"", "si=\"NaN\""),
    )
    .unwrap();
    assert!(!malformed.is_valid());
}

#[test]
fn system_driver_settings_follow_each_resolved_occurrence() {
    let temp = Temp::new();
    temp.put(
        "arm/motor/driver/Cargo.toml",
        "[package]\nname=\"drive\"\nversion=\"0.1.0\"",
    );
    let motor = temp.put(
        "arm/motor/component.xml",
        &root(
            "component",
            171,
            r#"<driver manifest="driver/Cargo.toml" tick_ns="10000000" memory_bytes="65536" fuel_per_callback="2000000">
              <configuration type="drive::Settings">
                <value name="torque" si="0.25" unit="N m"/>
                <value name="gain" si="1" unit="1"/>
              </configuration>
            </driver>"#,
        ),
    );
    temp.put(
        "arm/component.xml",
        &root(
            "component",
            172,
            r#"<include id="shoulder" ownership="owned" path="motor/component.xml"/>"#,
        ),
    );
    let system = temp.put(
        "system.xml",
        &root(
            "system",
            173,
            r#"<include id="left" ownership="owned" path="arm/component.xml"/>
               <include id="right" ownership="owned" path="arm/component.xml"/>"#,
        ),
    );
    let scene = temp.put(
        "scene.xml",
        &root(
            "scene",
            174,
            r#"<include id="first" ownership="owned" path="system.xml"/>
               <include id="second" ownership="owned" path="system.xml"/>"#,
        ),
    );
    let edit = |path, torque| Edit::SetDriverConfiguration {
        component: RelativeOccurrencePath::parse(path).unwrap(),
        configuration: Some(DriverConfiguration {
            type_id: "drive::Settings".into(),
            values: vec![ConfigurationValue {
                name: "torque".into(),
                value: torque,
                unit: "N m".into(),
            }],
        }),
    };
    let mut session = DocumentSession::open(&scene).unwrap();
    session
        .apply(
            &system,
            &[edit("left/shoulder", 0.5), edit("right/shoulder", 0.75)],
        )
        .unwrap();
    assert!(session.undo().unwrap());
    assert!(
        session.files()[&system]
            .document
            .definition()
            .integration()
            .unwrap()
            .driver_configurations
            .is_empty()
    );
    assert!(session.redo().unwrap());
    let error = session.apply(&motor, &[Edit::SetDriver(None)]).unwrap_err();
    assert!(
        error.contains("Driver configuration for left/shoulder"),
        "{error}"
    );
    let default_source = fs::read(&motor).unwrap();
    session.save().unwrap();
    assert_eq!(fs::read(&motor).unwrap(), default_source);
    let resolved = resolution::resolve(&scene).unwrap();
    resolved.require_valid().unwrap();
    let plan = Plan::resolve(&resolved, 2_000_000);
    assert_eq!(plan.drivers.len(), 4);
    for (driver, (system, arm, torque)) in plan.drivers.iter().zip([
        ("first", "left", 0.5),
        ("first", "right", 0.75),
        ("second", "left", 0.5),
        ("second", "right", 0.75),
    ]) {
        assert_eq!(driver.source, motor);
        let expected = [system, arm, "shoulder"];
        assert!(driver.scope.iter().map(InstanceId::as_str).eq(expected));
        let configuration = driver.configuration.configuration.as_ref().unwrap();
        assert_eq!(configuration.values[0].value, torque);
        assert_eq!(configuration.values[1].value, 1.0);
    }
    let invalid = fs::read_to_string(&system)
        .unwrap()
        .replace("left/shoulder", "left");
    fs::write(&system, invalid).unwrap();
    let error = resolution::resolve(&scene)
        .unwrap()
        .require_valid()
        .unwrap_err();
    assert!(
        error.contains("must target an integrated Component Driver"),
        "{error}"
    );
}

#[test]
fn driver_authoring_is_scoped_to_integrated_components() {
    let component = SourceDocument::parse(&root("component", 130, "")).unwrap();
    let driver = Driver {
        manifest: "driver/Cargo.toml".into(),
        tick_ns: 10_000_000,
        memory_bytes: 65536,
        fuel_per_callback: 2_000_000,
        configuration: None,
        hardware_requirements: Vec::new(),
    };
    let next = component
        .apply(&Edit::SetDriver(Some(driver.clone())))
        .unwrap();
    assert!(next.is_valid());
    assert_eq!(
        next.definition().integration().unwrap().driver.as_ref(),
        Some(&driver)
    );
    assert_eq!(
        next.apply(&Edit::SetDriver(None))
            .unwrap()
            .definition()
            .integration()
            .unwrap()
            .driver,
        None
    );
    let record = r#"<driver manifest="driver/Cargo.toml" tick_ns="10000000" memory_bytes="65536" fuel_per_callback="2000000"/>"#;
    for (kind, body, diagnostic) in [
        ("system", "", "element is illegal in this owner"),
        ("scene", "", "element is illegal in this owner"),
        (
            "component",
            r#"<include id="part" ownership="owned" path="part/component.xml"/>"#,
            "A composite Component contains only Component occurrences",
        ),
    ] {
        let owner = SourceDocument::parse(&root(kind, 131, body)).unwrap();
        assert!(
            owner
                .apply(&Edit::SetDriver(Some(driver.clone())))
                .unwrap_err()
                .to_string()
                .contains("Only an integrated Component can own a Driver")
        );
        let text = root(kind, 131, &format!("{body}{record}"));
        let draft = SourceDocument::parse(&text).unwrap();
        assert_eq!(draft.source(), text);
        assert!(
            draft
                .issues()
                .iter()
                .any(|issue| issue.diagnostic.to_string().contains(diagnostic))
        );
        assert!(
            draft
                .definition()
                .integration()
                .is_none_or(|integration| integration.driver.is_none())
        );
    }
}

#[test]
fn extracted_owned_geometry_closure_opens_after_original_files_are_removed() {
    let temp = Temp::new();
    let fixture =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/workbench/imported");
    let part = temp.put(
        "part/component.xml",
        &fs::read_to_string(fixture.join("component.xml"))
            .unwrap()
            .replace(
                "</component>",
                r#"<solid id="bracket" geometry="cad"><cad>
                <step id="stock" asset="assets/bracket.step"/>
                <hole id="mount" center="0 0" diameter="0.01" depth="through"/>
            </cad></solid><joint id="mount" kind="fixed" a="body" b="bracket"/></component>"#,
            ),
    );
    fs::create_dir(temp.0.join("part/assets")).unwrap();
    let asset = temp.0.join("part/assets/cube.glb");
    let bytes = fs::read(fixture.join("assets/cube.glb")).unwrap();
    fs::write(&asset, &bytes).unwrap();
    temp.put("part/assets/cube.step", "matching CAD source");
    let step = temp.put("part/assets/bracket.step", "authored CAD base");
    let entry = temp.put("system.xml", &root("system", 125,
        "<include id=\"left\" ownership=\"owned\" path=\"part/component.xml\"/><include id=\"right\" ownership=\"owned\" path=\"part/component.xml\"/>"));
    let mut session = DocumentSession::open(&entry).unwrap();
    let original = session.root().write();
    let copy = session
        .plan_extract(&entry, &temp.0.join("extracted"), uid(126))
        .unwrap()
        .commit(&mut session)
        .unwrap();
    assert_eq!(session.root().source(), original);
    fs::remove_file(entry).unwrap();
    fs::remove_file(part).unwrap();
    fs::remove_file(asset).unwrap();
    fs::remove_file(step).unwrap();
    let resolved = resolution::resolve(copy).unwrap();
    resolved.require_valid().unwrap();
    assert_eq!(resolved.definitions.len(), 3);
    let mut identities = std::collections::BTreeSet::new();
    for definition in resolved.definitions.values() {
        assert!(identities.insert(definition.document.header().uid.clone()));
        if let Definition::Assembly(component) = definition.document.definition()
            && !component.solids.is_empty()
        {
            let Geometry::Imported { asset, .. } = &component.solids[0].geometry else {
                panic!("copied GLB expected")
            };
            let asset = definition.path.parent().unwrap().join(asset);
            assert_eq!(fs::read(&asset).unwrap(), bytes);
            assert!(!asset.with_extension("step").exists());
            let bracket = &component.solids[1];
            let asset = bracket.geometry.external_asset().unwrap();
            let asset = definition.path.parent().unwrap().join(asset);
            assert_eq!(fs::read_to_string(asset).unwrap(), "authored CAD base");
        }
    }
}

#[test]
fn published_copy_refuses_stale_source_and_external_copy_edits_before_adoption() {
    for edit_copy in [false, true] {
        let temp = Temp::new();
        temp.put("part/component.xml", &root("component", 127, &cube("body")));
        let entry = temp.put(
            "system.xml",
            &root(
                "system",
                128,
                "<include id=\"part\" ownership=\"owned\" path=\"part/component.xml\"/>",
            ),
        );
        let mut session = DocumentSession::open(&entry).unwrap();
        let published = session
            .plan_make_unique(
                &[InstanceId::new("part").unwrap()],
                &temp.0.join("copy"),
                uid(129),
            )
            .unwrap()
            .publish()
            .unwrap();
        let copied = published.entry().to_path_buf();
        if edit_copy {
            fs::write(
                &copied,
                fs::read_to_string(&copied)
                    .unwrap()
                    .replace("Root 127", "Later external edit"),
            )
            .unwrap();
        } else {
            session
                .apply(&entry, &[Edit::RenameRoot("Later authored edit".into())])
                .unwrap();
        }
        let before = session.root().write();
        assert!(published.apply(&mut session).is_err());
        assert_eq!(session.root().source(), before);
        assert!(copied.exists());
        assert!(
            session
                .root()
                .source()
                .contains("path=\"part/component.xml\"")
        );
        if edit_copy {
            assert!(
                fs::read_to_string(copied)
                    .unwrap()
                    .contains("Later external edit")
            );
        }
    }
}

#[test]
fn make_unique_copies_authored_driver_files_without_generating_bindings() {
    let temp = Temp::new();
    temp.put(
        "part/component.xml",
        &root(
            "component",
            127,
            &format!(
                r#"{}<primary body="body"/><driver manifest="driver/Cargo.toml" tick_ns="10000000" memory_bytes="65536" fuel_per_callback="100000"/>"#,
                cube("body")
            ),
        ),
    );
    temp.put(
        "part/driver/Cargo.toml",
        "[package]\nname=\"copy-driver\"\nversion=\"0.0.0\"\nedition=\"2024\"\n",
    );
    let rust = "#[phoxal::driver]\nimpl Driver for Controller {}\n";
    let original = temp.put("part/driver/src/lib.rs", rust);
    let owner = temp.put(
        "system.xml",
        &root(
            "system",
            128,
            r#"<include id="part" ownership="owned" path="part/component.xml"/>"#,
        ),
    );
    let mut session = DocumentSession::open(&owner).unwrap();
    let selected = [InstanceId::new("part").unwrap()];
    let copy = session
        .plan_make_unique(&selected, &temp.0.join("unique"), uid(129))
        .unwrap()
        .commit(&mut session)
        .unwrap();
    let driver = copy.parent().unwrap().join("driver");
    assert_eq!(fs::read_to_string(driver.join("src/lib.rs")).unwrap(), rust);
    assert_eq!(fs::read_to_string(original).unwrap(), rust);
    assert!(!driver.join("src/physical.rs").exists());
    assert!(!driver.join("target").exists());
    assert!(
        session
            .resolve()
            .unwrap()
            .occurrences
            .iter()
            .any(|occurrence| {
                occurrence.path.instances == selected && occurrence.source == copy
            })
    );
}

#[test]
fn deep_make_unique_copies_shared_owned_ancestors_and_undo_retains_later_copy_edits() {
    let temp = Temp::new();
    let leaf = temp.put(
        "assembly/leaf/component.xml",
        &root(
            "component",
            101,
            &format!("{}<primary body=\"body\"/>", cube("body")),
        ),
    );
    let assembly=temp.put("assembly/component.xml",&root("component",102,"<include id=\"a\" ownership=\"owned\" path=\"leaf/component.xml\"/><include id=\"b\" ownership=\"owned\" path=\"leaf/component.xml\"/><primary child=\"a\"/>"));
    let entry=temp.put("system.xml",&root("system",103,"<include id=\"left\" ownership=\"owned\" path=\"assembly/component.xml\"/><include id=\"right\" ownership=\"owned\" path=\"assembly/component.xml\"/>"));
    let mut session = DocumentSession::open(&entry).unwrap();
    let selected = [
        InstanceId::new("left").unwrap(),
        InstanceId::new("a").unwrap(),
    ];
    let destination = temp.0.join("unique");
    let plan = session
        .plan_make_unique(&selected, &destination, uid(104))
        .unwrap();
    assert_eq!(plan.copied_from(), &selected[..1]);
    assert_eq!(
        plan.definitions(),
        3,
        "each copied owned branch has isolated source"
    );
    assert!(!destination.exists(), "preview must remain inert");
    let copied = plan.commit(&mut session).unwrap();
    let resolved = session.resolve().unwrap();
    resolved.require_valid().unwrap();
    let at = |path: &[&str]| {
        resolved
            .occurrences
            .iter()
            .find(|o| {
                o.path
                    .instances
                    .iter()
                    .map(InstanceId::as_str)
                    .eq(path.iter().copied())
            })
            .unwrap()
            .source
            .clone()
    };
    let left_a = at(&["left", "a"]);
    let left_b = at(&["left", "b"]);
    assert_ne!(left_a, left_b);
    assert_ne!(left_a, leaf);
    assert_eq!(at(&["right"]), assembly);
    assert_eq!(at(&["right", "a"]), leaf);
    session
        .apply(&left_a, &[Edit::RenameRoot("Isolated leaf".into())])
        .unwrap();
    assert_ne!(
        session.files()[&left_a].document.header().name,
        session.files()[&left_b].document.header().name
    );
    assert_eq!(
        fs::read_to_string(&leaf).unwrap(),
        root(
            "component",
            101,
            &format!("{}<primary body=\"body\"/>", cube("body"))
        )
    );
    session.undo().unwrap();
    fs::write(
        &left_b,
        fs::read_to_string(&left_b)
            .unwrap()
            .replace("Root 101", "External copied edit"),
    )
    .unwrap();
    session.undo().unwrap();
    assert!(copied.is_file());
    assert!(
        session
            .resolve()
            .unwrap()
            .occurrences
            .iter()
            .filter(|o| o.path.instances.len() == 1)
            .all(|o| o.source == assembly)
    );
    assert!(
        fs::read_to_string(&left_b)
            .unwrap()
            .contains("External copied edit")
    );
    session.redo().unwrap();
    session.save().unwrap();
    let reopened = DocumentSession::open(&entry).unwrap();
    assert_eq!(
        reopened.files()[&left_b].document.header().name,
        "External copied edit"
    );
}

#[test]
fn linked_ancestors_require_explicit_copy_but_selected_linked_leaf_can_be_isolated() {
    let temp = Temp::new();
    let leaf = temp.put(
        "leaf/component.xml",
        &root(
            "component",
            105,
            &format!("{}<primary body=\"body\"/>", cube("body")),
        ),
    );
    temp.put("wrapper/component.xml",&root("component",106,"<include id=\"a\" ownership=\"external\" path=\"../leaf/component.xml\"/><include id=\"b\" ownership=\"external\" path=\"../leaf/component.xml\"/><primary child=\"a\"/>"));
    let entry=temp.put("system.xml",&root("system",107,"<include id=\"left\" ownership=\"external\" path=\"wrapper/component.xml\"/><include id=\"right\" ownership=\"external\" path=\"wrapper/component.xml\"/>"));
    let mut session = DocumentSession::open(&entry).unwrap();
    let selected = [
        InstanceId::new("left").unwrap(),
        InstanceId::new("a").unwrap(),
    ];
    assert!(
        session
            .plan_make_unique(&selected, &temp.0.join("denied"), uid(108))
            .err()
            .unwrap()
            .contains("linked ancestor")
    );
    assert!(!temp.0.join("denied").exists());
    let text = session
        .root()
        .source()
        .replace("ownership=\"external\"", "ownership=\"owned\"");
    session.replace_source(&entry, &text).unwrap();
    session
        .plan_make_unique(&selected, &temp.0.join("unique"), uid(109))
        .unwrap()
        .commit(&mut session)
        .unwrap();
    let resolved = session.resolve().unwrap();
    resolved.require_valid().unwrap();
    let selected_source = &resolved
        .occurrences
        .iter()
        .find(|o| o.path.instances == selected)
        .unwrap()
        .source;
    assert_ne!(selected_source, &leaf);
    assert_eq!(
        resolved
            .occurrences
            .iter()
            .filter(|o| o.source == leaf)
            .count(),
        3,
        "unselected intentional external references remain shared"
    );
}

#[test]
fn copy_preview_detects_asset_edits_and_existing_destinations_without_mutating_references() {
    let temp = Temp::new();
    let imported =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/workbench/imported");
    let source = temp.put(
        "component.xml",
        &fs::read_to_string(imported.join("component.xml")).unwrap(),
    );
    fs::create_dir(temp.0.join("assets")).unwrap();
    let asset = temp.0.join("assets/cube.glb");
    fs::copy(imported.join("assets/cube.glb"), &asset).unwrap();
    let mut session = DocumentSession::open(&source).unwrap();
    let original = session.root().write();
    let destination = temp.0.join("extracted");
    let preview = session
        .plan_extract(&source, &destination, uid(110))
        .unwrap();
    assert_eq!(preview.definitions(), 1);
    assert_eq!(preview.file_count(), 2);
    assert!(!destination.exists());
    let bytes = fs::read(&asset).unwrap();
    fs::write(&asset, b"later external asset bytes").unwrap();
    assert!(
        preview
            .commit(&mut session)
            .err()
            .unwrap()
            .contains("changed after copy preview")
    );
    assert!(!destination.exists());
    assert_eq!(session.root().source(), original);
    fs::write(&asset, bytes).unwrap();
    let preview = session
        .plan_extract(&source, &destination, uid(111))
        .unwrap();
    fs::create_dir(&destination).unwrap();
    fs::write(destination.join("keep.txt"), b"user file").unwrap();
    assert!(preview.commit(&mut session).is_err());
    assert_eq!(
        fs::read(destination.join("keep.txt")).unwrap(),
        b"user file"
    );
    assert_eq!(session.root().source(), original);
}

#[test]
fn copied_cargo_packages_and_owned_dependencies_compile_beside_the_original_with_external_paths_preserved()
 {
    let temp = Temp::new();
    temp.put(
        "external/Cargo.toml",
        "[package]\nname=\"external\"\nversion=\"0.0.0\"\nedition=\"2024\"\n",
    );
    temp.put(
        "external/src/lib.rs",
        "#![no_std]\npub fn value()->u32{3}\n",
    );
    temp.put(
        "part/helper/Cargo.toml",
        "[package]\nname=\"helper\"\nversion=\"0.0.0\"\nedition=\"2024\"\n",
    );
    temp.put(
        "part/helper/src/lib.rs",
        "#![no_std]\npub fn value()->u32{5}\n",
    );
    temp.put("part/driver/Cargo.toml","# Authored comment\n[package]\nname=\"drive\"\nversion=\"0.0.0\"\nedition=\"2024\"\n[dependencies]\nexternal={path=\"../../external\"}\n[target.'cfg(all())'.dependencies]\nhelper={path=\"../helper\"}\n");
    temp.put(
        "part/driver/src/lib.rs",
        "#![no_std]\npub fn value()->u32{helper::value()+external::value()}\npub fn identity()->&'static str{module_path!()}\n",
    );
    let part=temp.put("part/component.xml",&root("component",112,&format!("{}<primary body=\"body\"/><driver manifest=\"driver/Cargo.toml\" tick_ns=\"10000000\" memory_bytes=\"65536\" fuel_per_callback=\"1000000\"/>",cube("body"))));
    let entry=temp.put("system.xml",&root("system",113,"<include id=\"left\" ownership=\"owned\" path=\"part/component.xml\"/><include id=\"right\" ownership=\"owned\" path=\"part/component.xml\"/>"));
    let mut session = DocumentSession::open(&entry).unwrap();
    let destination = temp.0.join("unique");
    let preview = session
        .plan_make_unique(&[InstanceId::new("left").unwrap()], &destination, uid(114))
        .unwrap();
    assert!(
        preview
            .external_references()
            .contains(&temp.0.join("external"))
    );
    assert!(
        !preview
            .external_references()
            .contains(&temp.0.join("part/helper")),
        "local owned helper is copied"
    );
    preview.commit(&mut session).unwrap();
    session.save().unwrap();
    let copied = fs::read_to_string(destination.join("driver/Cargo.toml")).unwrap();
    assert!(copied.contains("# Authored comment"));
    let parsed = copied.parse::<toml_edit::DocumentMut>().unwrap();
    let name = parsed["package"]["name"].as_str().unwrap();
    let manifest=temp.put("check/Cargo.toml",&format!("[package]\nname=\"check-copy\"\nversion=\"0.0.0\"\nedition=\"2024\"\n[dependencies]\noriginal={{package=\"drive\",path=\"../part/driver\"}}\ncopied={{package=\"{name}\",path=\"../unique/driver\"}}\n"));
    temp.put(
        "check/src/main.rs",
        "fn main(){assert_eq!(original::value(),copied::value());assert_eq!(copied::value(),8);assert_eq!(original::identity(),copied::identity(),\"copied Rust API identities must remain stable\");}\n",
    );
    let output = std::process::Command::new("cargo")
        .args(["run", "--offline", "--quiet", "--manifest-path"])
        .arg(&manifest)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(part.exists());
    assert!(destination.join("helper/src/lib.rs").exists());
    assert!(
        !destination.join("external").exists(),
        "external Cargo dependency is preserved, never silently vendored"
    );
    let reopened = resolution::resolve(&entry).unwrap();
    reopened.require_valid().unwrap();
}

#[test]
fn resource_authoring_is_one_undoable_source_transaction_and_never_creates_execution() {
    let temp = Temp::new();
    let path = temp.put("component.xml", &root("component", 81, &cube("body")));
    let mut session = DocumentSession::open(&path).unwrap();
    let id = |s: &str| ObjectId::new(s).unwrap();
    session
        .apply(
            &path,
            &[
                Edit::SetBattery(Battery {
                    id: id("cell"),
                    body: Some(id("body")),
                    capacity_j: 100.,
                    initial_j: 80.,
                    maximum_w: 2.,
                    voltage: 12.,
                    configurable: false,
                }),
                Edit::SetComputing(Computing {
                    id: id("computer"),
                    body: Some(id("body")),
                    profile: "phoxal.virtual.v1".into(),
                    target: None,
                }),
                Edit::SetPower(phoxal_tooling::source::Power {
                    source: phoxal_tooling::source::PowerSource::Battery(id("cell")),
                }),
                Edit::SetDriver(Some(Driver {
                    manifest: "driver/Cargo.toml".into(),
                    tick_ns: 10_000_000,
                    memory_bytes: 65536,
                    fuel_per_callback: 2_000_000,
                    configuration: None,
                    hardware_requirements: Vec::new(),
                })),
            ],
        )
        .unwrap();
    assert!(
        !temp.0.join("driver").exists(),
        "Source editing must not build or manufacture code"
    );
    let Definition::Assembly(component) = session.root().definition() else {
        panic!()
    };
    assert_eq!(
        component.power.source,
        phoxal_tooling::source::PowerSource::Battery(id("cell"))
    );
    assert_eq!(component.batteries[0].initial_j, 80.);
    session.undo().unwrap();
    let Definition::Assembly(component) = session.root().definition() else {
        panic!()
    };
    assert!(
        component.batteries.is_empty()
            && component.computing.is_empty()
            && component.integration.driver.is_none()
            && component.power == phoxal_tooling::source::Power::default()
    );
    session.redo().unwrap();
    session.save().unwrap();
    let reopened = DocumentSession::open(&path).unwrap();
    let Definition::Assembly(component) = reopened.root().definition() else {
        panic!()
    };
    assert_eq!(
        component.power.source,
        phoxal_tooling::source::PowerSource::Battery(id("cell"))
    );
}
fn include(id: &str, ownership: &str, path: &str) -> String {
    format!("<include id=\"{id}\" ownership=\"{ownership}\" path=\"{path}\"/>")
}
fn assert_invalid(path: &Path, expected: &str) {
    let resolved = resolution::resolve(path).unwrap();
    assert!(!resolved.is_valid());
    assert!(
        resolved
            .diagnostics
            .iter()
            .any(|d| d.to_string().contains(expected)),
        "expected {expected}: {:?}",
        resolved.diagnostics
    );
    for d in &resolved.diagnostics {
        assert!(d.issue.diagnostic.line > 0 && d.issue.diagnostic.column > 0);
    }
}

#[test]
fn all_root_kinds_save_reopen_and_preserve_semantic_drafts() {
    for (n, kind) in Kind::ALL.into_iter().enumerate() {
        let temp = Temp::new();
        let mut session =
            DocumentSession::create(&temp.0, kind, uid(n as u8 + 1), "Example").unwrap();
        assert!(!session.entry.exists(), "creating source must remain inert");
        session.save().unwrap();
        let entry = session.entry.clone();
        let mut reopened = DocumentSession::open(&temp.0).unwrap();
        assert_eq!(reopened.root().kind(), kind);
        assert_eq!(
            reopened.resolve().unwrap().is_valid(),
            !matches!(kind, Kind::Scenario | Kind::Behavior)
        );
        if kind == Kind::Scene {
            let text = root("scene", n as u8 + 1, &cube("illegal"));
            reopened.replace_source(&entry, &text).unwrap();
            assert!(!reopened.root().is_valid());
            reopened.save().unwrap();
            assert_eq!(fs::read_to_string(&entry).unwrap(), text);
            assert!(!DocumentSession::open(&entry).unwrap().root().is_valid());
        }
    }
}

#[test]
fn source_round_trip_locations_and_component_only_mechanics() {
    let text = root(
        "component",
        1,
        &format!(
            "<!-- preserve -->\n{}<joint id=\"bad\" kind=\"rotational\" a=\"body\" b=\"child.private\"/>",
            cube("body")
        ),
    );
    let doc = SourceDocument::parse(&text).unwrap();
    assert_eq!(doc.write(), text);
    assert!(!doc.is_valid());
    assert!(
        doc.issues()
            .iter()
            .any(|i| i.object.as_deref() == Some("bad") && i.field.as_deref() == Some("b"))
    );
    for text in [r#"<project schema="1"/>"#, r#"<driver schema="1"/>"#] {
        assert!(SourceDocument::parse(text).is_err());
    }
    let invalid = root("scene", 2, "<driver manifest=\"Cargo.toml\"/>");
    assert!(!SourceDocument::parse(&invalid).unwrap().is_valid());
    let duplicates = root("component", 3, &format!("{}{}", cube("same"), cube("same")));
    assert!(!SourceDocument::parse(&duplicates).unwrap().is_valid());
}

#[test]
fn system_programs_reject_legacy_host_attributes() {
    for (program, id) in [
        (
            r#"<behavior id="task" path="behaviors/task/behavior.xml" host="board.host"/>"#,
            "task",
        ),
        (
            r#"<controller id="control" entry="Controller" host="board.host"/>"#,
            "control",
        ),
    ] {
        let source = root("system", 1, program);
        let document = SourceDocument::parse(&source).unwrap();
        assert_eq!(document.write(), source);
        assert!(
            document.issues().iter().any(|issue| {
                issue.object.as_deref() == Some(id)
                    && issue.field.as_deref() == Some("host")
                    && issue
                        .diagnostic
                        .to_string()
                        .contains("unsupported field on this element")
            }),
            "{:?}",
            document.issues()
        );
    }
}

#[test]
fn systems_use_component_geometry_and_reject_local_mechanics() {
    let temp = Temp::new();
    temp.put("component.xml", &root("component", 2, &cube("body")));
    let body = format!(
        r#"{}{}<primary child="left"/><attachment id="join" a="left.solid:body" b="right.solid:body"/>"#,
        include("left", "owned", "component.xml"),
        include("right", "owned", "component.xml"),
    );
    let system = temp.put("system.xml", &root("system", 1, &body));
    let resolved = resolution::resolve(&system).unwrap();
    resolved.require_valid().unwrap();
    assert_eq!(resolved.occurrences.len(), 3);

    for (invalid, object, field, message) in [
        (
            format!("{body}{}", cube("local")),
            Some("local"),
            None,
            "element is illegal in this owner",
        ),
        (
            format!(r#"{body}<joint id="local" kind="fixed" a="base" b="load"/>"#),
            Some("local"),
            None,
            "element is illegal in this owner",
        ),
        (
            body.replace(r#"child="left""#, r#"body="body""#),
            None,
            Some("body"),
            "A System chooses its primary body from an included Component",
        ),
        (
            body.replace("left.solid:body", "solid:body"),
            Some("join"),
            Some("a"),
            "Choose a Solid in an included Component",
        ),
    ] {
        let source = root("system", 1, &invalid);
        let document = SourceDocument::parse(&source).unwrap();
        assert_eq!(document.write(), source);
        assert!(
            document.issues().iter().any(|issue| {
                issue.object.as_deref() == object
                    && issue.field.as_deref() == field
                    && issue.diagnostic.to_string().contains(message)
            }),
            "{message}: {:?}",
            document.issues()
        );
    }
}

#[test]
fn joint_evaluation_preserves_opt_out_of_pair_contacts() {
    let text = root(
        "component",
        1,
        &format!(
            "{}{}<joint id=\"axle\" kind=\"rotational\" a=\"housing\" b=\"shaft\"/>",
            cube("housing"),
            cube("shaft")
        ),
    );
    let original = SourceDocument::parse(&text).unwrap();
    let Definition::Assembly(component) = original.definition() else {
        panic!("Expected Component");
    };
    assert!(component.joints[0].collide);
    let mut axle = component.joints[0].clone();
    axle.collide = false;
    let updated = original.apply(&Edit::ReplaceJoint(axle)).unwrap();
    assert!(updated.is_valid());
    assert!(updated.write().contains("collide=\"false\""));
}

#[test]
fn reuse_has_distinct_occurrences_and_moving_internal_source_preserves_identity() {
    let temp = Temp::new();
    let child = temp.put(
        "parts/old/component.xml",
        &root("component", 2, &cube("body")),
    );
    let parent = temp.put(
        "system.xml",
        &root(
            "system",
            1,
            &format!(
                "{}{}",
                include("left", "owned", "parts/old/component.xml"),
                include("right", "owned", "parts/old/component.xml")
            ),
        ),
    );
    let before = resolution::resolve(&parent).unwrap();
    before.require_valid().unwrap();
    assert_eq!(before.definitions.len(), 2);
    assert_eq!(before.occurrences.len(), 3);
    assert_ne!(before.occurrences[1].path, before.occurrences[2].path);
    assert_eq!(
        before.occurrences[1].definition,
        before.occurrences[2].definition
    );
    fs::rename(child.parent().unwrap(), temp.0.join("parts/new")).unwrap();
    let mut session = DocumentSession::open(&parent).unwrap();
    let edits: Vec<_> = session
        .root()
        .definition()
        .children()
        .iter()
        .cloned()
        .map(|mut child| {
            child.reference = Reference::Owned("parts/new/component.xml".into());
            Edit::ReplaceInclude(child)
        })
        .collect();
    session.apply(&parent, &edits).unwrap();
    session.save().unwrap();
    let after = resolution::resolve(&parent).unwrap();
    after.require_valid().unwrap();
    assert_eq!(after.occurrences[1].definition, uid(2));
    assert_eq!(before.occurrences[1].path, after.occurrences[1].path);
}

#[test]
fn linked_sources_are_explicit_readonly_and_opening_does_not_execute_cargo() {
    let temp = Temp::new();
    let external=temp.put("external/component.xml",&root("component",2,&format!("{}<driver manifest=\"driver/Cargo.toml\" tick_ns=\"10000000\" memory_bytes=\"16384\" fuel_per_callback=\"100\"/>",cube("body"))));
    temp.put(
        "external/driver/Cargo.toml",
        "[package]\nname='must-not-build'\nversion='0.0.0'\n",
    );
    temp.put(
        "external/driver/build.rs",
        "compile_error!(\"opening source executed Cargo\");\n",
    );
    let parent = temp.put(
        "owner/system.xml",
        &root(
            "system",
            1,
            &include("linked", "external", "../external/component.xml"),
        ),
    );
    let mut session = DocumentSession::open(&parent).unwrap();
    assert!(session.resolve().unwrap().is_valid());
    assert!(!session.files()[&external].editable);
    assert!(
        session
            .apply(&external, &[Edit::RenameRoot("Forbidden".into())])
            .is_err()
    );
    let mut direct = DocumentSession::open(&external).unwrap();
    direct
        .apply(&external, &[Edit::RenameRoot("Explicit".into())])
        .unwrap();
    direct.save().unwrap();
    assert!(!external.parent().unwrap().join("driver/target").exists());
}

#[test]
fn resolver_rejects_missing_wrong_kind_cycles_collisions_and_owned_escape() {
    let temp = Temp::new();
    temp.put(
        "outside/component.xml",
        &root("component", 5, &cube("body")),
    );
    let parent = temp.put(
        "owned/system.xml",
        &root(
            "system",
            1,
            &include("part", "owned", "../outside/component.xml"),
        ),
    );
    assert_invalid(&parent, "escapes");
    fs::write(
        &parent,
        root("system", 1, &include("part", "external", "absent.xml")),
    )
    .unwrap();
    assert_invalid(&parent, "missing");
    temp.put("owned/parts/scene.xml", &root("scene", 3, ""));
    fs::write(
        &parent,
        root("system", 1, &include("part", "owned", "parts/scene.xml")),
    )
    .unwrap();
    assert_invalid(
        &parent,
        "an occurrence must reference a Component or System",
    );
    let a = temp.put(
        "a/component.xml",
        &root(
            "component",
            2,
            &include("b", "external", "../b/component.xml"),
        ),
    );
    temp.put(
        "b/component.xml",
        &root(
            "component",
            3,
            &include("a", "external", "../a/component.xml"),
        ),
    );
    assert_invalid(&a, "cycle");
    temp.put(
        "owned/a/component.xml",
        &root("component", 8, &cube("body")),
    );
    temp.put(
        "owned/b/component.xml",
        &root("component", 8, &cube("body")),
    );
    fs::write(
        &parent,
        root(
            "system",
            1,
            &format!(
                "{}{}",
                include("a", "owned", "a/component.xml"),
                include("b", "owned", "b/component.xml")
            ),
        ),
    )
    .unwrap();
    assert_invalid(&parent, "duplicate definition identity");
}

#[cfg(unix)]
#[test]
fn owned_reference_cannot_escape_through_symlink() {
    let temp = Temp::new();
    let outside = temp.put(
        "external/component.xml",
        &root("component", 2, &cube("body")),
    );
    fs::create_dir(temp.0.join("owner")).unwrap();
    std::os::unix::fs::symlink(outside, temp.0.join("owner/link.xml")).unwrap();
    let parent = temp.put(
        "owner/system.xml",
        &root("system", 1, &include("part", "owned", "link.xml")),
    );
    assert_invalid(&parent, "escapes");
}

#[test]
fn occurrence_parameters_are_explicit_and_geometry_override_is_rejected() {
    let temp = Temp::new();
    temp.put("part/component.xml",&root("component",2,&format!("{}{}<joint id=\"hinge\" kind=\"rotational\" a=\"a\" b=\"b\" min=\"-1\" max=\"1\"/><expose name=\"start\" joint=\"hinge\"/>",cube("a"),cube("b"))));
    let source = |name: &str, value: &str| {
        root(
            "system",
            1,
            &format!(
                "<include id=\"part\" ownership=\"owned\" path=\"part/component.xml\"><parameter name=\"{name}\" value=\"{value}\"/></include>"
            ),
        )
    };
    let parent = temp.put("system.xml", &source("start", "0.25"));
    resolution::resolve(&parent)
        .unwrap()
        .require_valid()
        .unwrap();
    fs::write(&parent, source("start", "2")).unwrap();
    assert_invalid(&parent, "outside limits");
    fs::write(&parent, source("density", "300")).unwrap();
    assert_invalid(&parent, "not exposed");
    fs::write(
        &parent,
        root(
            "system",
            1,
            "<include id=\"part\" ownership=\"owned\" path=\"part/component.xml\" geometry=\"box\"/>",
        ),
    )
    .unwrap();
    assert_invalid(&parent, "unsupported field");
}

#[test]
fn transactions_are_atomic_and_selection_survives_reorder_rename_undo() {
    let temp = Temp::new();
    let path = temp.put(
        "component.xml",
        &root("component", 1, &format!("{}{}", cube("a"), cube("b"))),
    );
    let mut session = DocumentSession::open(&path).unwrap();
    let a = ObjectId::new("a").unwrap();
    let b = ObjectId::new("b").unwrap();
    let selection = Selection {
        source: path.clone(),
        object: a.clone(),
    };
    session.selection = Some(selection.clone());
    session
        .apply(
            &path,
            &[
                Edit::Reorder {
                    id: b.clone(),
                    before: Some(a.clone()),
                },
                Edit::RenameRoot("Renamed".into()),
            ],
        )
        .unwrap();
    assert_eq!(session.selection, Some(selection.clone()));
    assert_eq!(session.root().header().uid, Some(uid(1)));
    assert!(session.undo().unwrap());
    assert_eq!(session.root().header().name, "Root 1");
    assert!(session.redo().unwrap());
    let before = session.root().write();
    assert!(
        session
            .apply(
                &path,
                &[
                    Edit::RenameRoot("Must roll back".into()),
                    Edit::Remove(ObjectId::new("missing").unwrap())
                ]
            )
            .is_err()
    );
    assert_eq!(session.root().source(), before);
    session.apply(&path, &[Edit::Remove(a)]).unwrap();
    assert_eq!(session.selection, None);
    session.undo().unwrap();
    assert_eq!(session.selection, Some(selection));
}

#[test]
fn component_sketch_edits_save_and_reopen_without_a_solid() {
    let temp = Temp::new();
    let initial = root("component", 1, "<!-- keep this note -->");
    let path = temp.put("component.xml", &initial);
    let manifest_text = format!(
        r#"<project schema="1" uid="{}" name="Bracket Project" entry="component.xml">
            <definition path="component.xml"/>
        </project>"#,
        uid(2),
    );
    let manifest = temp.put("project.xml", &manifest_text);
    let mut session = DocumentSession::open(&path).unwrap();
    let model = |document: &SourceDocument| match document.definition() {
        Definition::Assembly(assembly) => {
            assert!(assembly.solids.is_empty());
            assembly.sketches.clone()
        }
        _ => panic!("expected Component"),
    };
    let length = |m| CadLength::literal_metres(m).unwrap();
    let id = ObjectId::new("bracket").unwrap();
    let mut sketch = ComponentSketch {
        id: id.clone(),
        label: "Bracket & jig".into(),
        plane: CadSketchPlane::Principal(CadPlane::Xz),
        face_reference: None,
        offset: length(0.002),
        profiles: vec![],
        construction_lines: vec![],
        open_paths: vec![],
        points: Vec::new(),
        point_symmetries: Vec::new(),
        equal_diameters: Vec::new(),
        line_constraints: Vec::new(),
        offsets: Vec::new(),
        tangent_arcs: Vec::new(),
    };
    session
        .apply(&path, &[Edit::UpsertSketch(sketch.clone())])
        .unwrap();
    assert_eq!(model(session.root()), [sketch.clone()]);
    assert_eq!(fs::read_to_string(&path).unwrap(), initial);
    assert!(session.undo().unwrap());
    assert!(model(session.root()).is_empty());
    assert!(session.redo().unwrap());

    sketch.construction_lines.push(SketchConstructionLine {
        id: ObjectId::new("centerline").unwrap(),
        start: [length(-0.02), length(0.)],
        end: [length(0.02), length(0.)],
    });
    session
        .apply(&path, &[Edit::UpsertSketch(sketch.clone())])
        .unwrap();
    assert_eq!(model(session.root()), [sketch.clone()]);
    assert!(session.undo().unwrap());
    assert!(model(session.root())[0].construction_lines.is_empty());
    assert!(session.redo().unwrap());

    let mut profile = SketchProfile {
        id: ObjectId::new("outer").unwrap(),
        exterior: CadProfile::Rectangle {
            center: [length(0.), length(0.)],
            size: [length(0.04), length(0.02)],
        },
        cutouts: vec![CadProfile::Circle {
            center: [length(0.), length(0.)],
            diameter: length(0.005),
        }],
        section: None,
        source_paths: Vec::new(),
    };
    sketch.profiles.push(profile.clone());
    profile.id = ObjectId::new("other").unwrap();
    profile.cutouts.clear();
    sketch.profiles.push(profile);
    let mut invalid = sketch.clone();
    invalid.profiles[1].id = invalid.profiles[0].id.clone();
    assert!(
        session
            .apply(&path, &[Edit::UpsertSketch(invalid)])
            .is_err()
    );
    assert!(model(session.root())[0].profiles.is_empty());
    session
        .apply(&path, &[Edit::UpsertSketch(sketch.clone())])
        .unwrap();
    assert_eq!(model(session.root()), [sketch.clone()]);
    assert!(session.undo().unwrap());
    assert!(model(session.root())[0].profiles.is_empty());
    assert!(session.redo().unwrap());
    sketch.label = "Revised bracket".into();
    session
        .apply(
            &path,
            &[Edit::Rename {
                id: id.clone(),
                label: sketch.label.clone(),
            }],
        )
        .unwrap();
    session.save().unwrap();
    let xml = fs::read_to_string(&path).unwrap();
    assert!(xml.contains("<!-- keep this note -->"));
    assert!(xml.contains("<construction_line id=\"centerline\""));
    assert!(!xml.contains("<solid"));
    assert_eq!(fs::read_to_string(manifest).unwrap(), manifest_text);
    drop(session);
    let mut reopened = DocumentSession::open(&path).unwrap();
    assert_eq!(model(reopened.root()), [sketch.clone()]);
    reopened.apply(&path, &[Edit::Remove(id)]).unwrap();
    assert!(model(reopened.root()).is_empty());
    assert!(reopened.undo().unwrap());
    assert_eq!(model(reopened.root()), [sketch]);
}

#[test]
fn a_shared_sketch_updates_both_solids_in_one_project_undo() {
    let temp = Temp::new();
    let initial = root(
        "component",
        1,
        r#"
        <cad_parameter name="width" value="40 mm"/>
        <sketch id="outer" plane="xy">
            <profile id="plate"><rectangle width="width" height="30 mm"/></profile>
        </sketch>
        <solid id="first" geometry="cad"><cad>
            <extrude id="base" sketch="outer" profile="plate" depth="3 mm"/>
        </cad></solid>
        <solid id="second" geometry="cad" position="0.1 0 0"><cad>
            <extrude id="base" sketch="outer" profile="plate" depth="4 mm"/>
        </cad></solid>
    "#,
    );
    let path = temp.put("component.xml", &initial);
    temp.put(
        "project.xml",
        &format!(
            r#"<project schema="1" uid="{}" name="Shared Sketch Project" entry="component.xml">
            <definition path="component.xml"/>
        </project>"#,
            uid(2),
        ),
    );
    let mut session = DocumentSession::open(&path).unwrap();
    let widths = |document: &SourceDocument| {
        let Definition::Assembly(assembly) = document.definition() else {
            panic!("expected Component");
        };
        assert_eq!(assembly.sketches.len(), 1);
        assembly
            .solids
            .iter()
            .map(|solid| {
                let Geometry::Cad(cad) = &solid.geometry else {
                    panic!("expected CAD");
                };
                let sweep = cad.sweep(cad.base.id()).unwrap();
                let CadProfile::Rectangle { size, .. } = &sweep.evaluated_sketch().profile else {
                    panic!("expected plate profile");
                };
                size[0].metres()
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(widths(session.root()), [0.04, 0.04]);
    session
        .apply(
            &path,
            &[Edit::SetComponentCadParameter {
                name: "width".into(),
                expression: "60 mm".into(),
            }],
        )
        .unwrap();
    assert_eq!(widths(session.root()), [0.06, 0.06]);
    assert!(session.undo().unwrap());
    assert_eq!(session.root().source(), initial);
    assert!(session.redo().unwrap());
    session.save().unwrap();
    let reopened = DocumentSession::open(&path).unwrap();
    assert_eq!(widths(reopened.root()), [0.06, 0.06]);
    assert_eq!(reopened.root().source().matches("<sketch id=").count(), 1);
}

#[test]
fn external_conflicts_preserve_drafts_and_malformed_dependency_does_not_erase_parent() {
    let temp = Temp::new();
    let child = temp.put("part/component.xml", &root("component", 2, &cube("body")));
    let path = temp.put(
        "system.xml",
        &root("system", 1, &include("part", "owned", "part/component.xml")),
    );
    let mut session = DocumentSession::open(&path).unwrap();
    session
        .apply(&path, &[Edit::RenameRoot("Unsaved".into())])
        .unwrap();
    session
        .set_draft(
            &path,
            DraftKey {
                object: None,
                field: "name".into(),
            },
            "Draft".into(),
        )
        .unwrap();
    fs::write(&child, "<component broken").unwrap();
    let resolved = session.resolve().unwrap();
    assert!(!resolved.is_valid());
    assert_eq!(session.root().header().name, "Unsaved");
    assert_eq!(session.files()[&path].drafts.len(), 1);
    session.save().unwrap();
    assert!(fs::read_to_string(&path).unwrap().contains("Unsaved"));
    assert_eq!(fs::read_to_string(&child).unwrap(), "<component broken");
    session
        .apply(&path, &[Edit::RenameRoot("Local".into())])
        .unwrap();
    fs::write(&path, root("system", 1, "<!-- external edit -->")).unwrap();
    assert!(session.save().is_err());
    assert_eq!(session.root().header().name, "Local");
    session
        .resolve_conflict(&path, ConflictChoice::UseDisk)
        .unwrap();
    assert!(session.files()[&path].drafts.is_empty());
    assert!(session.root().source().contains("external edit"));
}

#[test]
fn assembly_occurrences_only_resolve_component_children() {
    let temp = Temp::new();
    temp.put("scene.xml", &root("scene", 2, ""));
    let path = temp.put(
        "system.xml",
        &root(
            "system",
            1,
            r#"<include id="part" ownership="owned" path="scene.xml"/>"#,
        ),
    );
    assert_invalid(&path, "an occurrence must reference a Component or System");
    temp.put("child/system.xml", &root("system", 3, ""));
    for (owner, id) in [("system", 1), ("component", 4)] {
        for ownership in ["owned", "external"] {
            fs::write(
                &path,
                root(owner, id, &include("part", ownership, "child/system.xml")),
            )
            .unwrap();
            assert_invalid(&path, "An assembly can include only Components");
        }
    }
    fs::write(
        &path,
        root(
            "system",
            1,
            r#"<include id="part" ownership="registry" path="system.xml"/>"#,
        ),
    )
    .unwrap();
    assert_invalid(&path, "expected owned or external");
    let with_kind = r#"<include id="part" kind="system" ownership="owned" path="scene.xml"/>"#;
    let source = SourceDocument::parse(&root("system", 1, with_kind)).unwrap();
    assert!(
        source
            .issues()
            .iter()
            .any(|issue| issue.field.as_deref() == Some("kind"))
    );
}

#[test]
fn changing_a_reference_to_linked_revokes_editing_and_undo_restores_the_draft() {
    let temp = Temp::new();
    let child = temp.put("part/component.xml", &root("component", 2, &cube("body")));
    let path = temp.put(
        "system.xml",
        &root("system", 1, &include("part", "owned", "part/component.xml")),
    );
    let mut session = DocumentSession::open(&path).unwrap();
    session
        .apply(&child, &[Edit::RenameRoot("Pending child edit".into())])
        .unwrap();
    let mut reference = session.root().definition().children()[0].clone();
    reference.reference = Reference::External("part/component.xml".into());
    session
        .apply(&path, &[Edit::ReplaceInclude(reference)])
        .unwrap();
    assert!(!session.files()[&child].editable);
    assert!(session.files()[&child].conflict.is_some());
    assert!(
        session
            .apply(&child, &[Edit::RenameRoot("Forbidden".into())])
            .is_err()
    );
    assert!(!session.resolve().unwrap().is_valid());
    session.undo().unwrap();
    assert!(session.files()[&child].editable);
    assert_eq!(
        session.files()[&child].document.header().name,
        "Pending child edit"
    );
    assert!(session.files()[&child].conflict.is_none());
}

#[test]
fn deleted_owned_source_requires_explicit_keep_draft_before_restore() {
    let temp = Temp::new();
    let path = temp.put("component.xml", &root("component", 1, &cube("body")));
    let mut session = DocumentSession::open(&path).unwrap();
    session
        .apply(&path, &[Edit::RenameRoot("Keep me".into())])
        .unwrap();
    fs::remove_file(&path).unwrap();
    assert!(session.save().is_err());
    session
        .resolve_conflict(&path, ConflictChoice::KeepDraft)
        .unwrap();
    session.save().unwrap();
    assert!(fs::read_to_string(&path).unwrap().contains("Keep me"));
}

fn hash(value: &str) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(value.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
fn interrupted_save(temp: &Temp, new_content: &str) -> PathBuf {
    let path = temp.put("system.xml", new_content);
    temp.put(".phoxal-old-test", "old source");
    temp.put(".phoxal-new-test", "new source");
    temp.put(
        ".phoxal-save-journal/manifest",
        &format!(
            "PHOXAL-SAVE-1\nsystem.xml\t.phoxal-new-test\t.phoxal-old-test\t{}\t{}\n",
            hash("old source"),
            hash("new source")
        ),
    );
    path
}
#[test]
fn interrupted_save_rolls_back_and_refuses_to_overwrite_a_later_edit() {
    let temp = Temp::new();
    let path = interrupted_save(&temp, "new source");
    documents::recover(&temp.0).unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), "old source");
    assert!(!temp.0.join(".phoxal-save-journal").exists());
    let path = interrupted_save(&temp, "later unrelated edit");
    assert!(documents::recover(&temp.0).is_err());
    assert_eq!(fs::read_to_string(&path).unwrap(), "later unrelated edit");
    assert!(temp.0.join(".phoxal-save-journal/manifest").exists());
}

#[test]
fn multi_document_save_and_conflict_preflight_leave_other_files_intact() {
    let temp = Temp::new();
    let child = temp.put("part/component.xml", &root("component", 2, &cube("body")));
    let path = temp.put(
        "system.xml",
        &root("system", 1, &include("part", "owned", "part/component.xml")),
    );
    let mut session = DocumentSession::open(&path).unwrap();
    session
        .apply(&path, &[Edit::RenameRoot("Parent saved".into())])
        .unwrap();
    session
        .apply(&child, &[Edit::RenameRoot("Child saved".into())])
        .unwrap();
    session.save().unwrap();
    assert!(fs::read_to_string(&child).unwrap().contains("Child saved"));
    assert!(fs::read_to_string(&path).unwrap().contains("Parent saved"));
    let old = fs::read_to_string(&path).unwrap();
    session
        .apply(&path, &[Edit::RenameRoot("Do not write".into())])
        .unwrap();
    session
        .apply(
            &child,
            &[Edit::RenameRoot("Do not overwrite external".into())],
        )
        .unwrap();
    fs::write(&child, root("component", 2, "<!-- external -->")).unwrap();
    assert!(session.save().is_err());
    assert_eq!(fs::read_to_string(&path).unwrap(), old);
    assert!(fs::read_to_string(&child).unwrap().contains("external"));
}

#[test]
fn fixture_rover_and_scene_resolve_without_builds_or_physics() {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/workbench");
    for entry in [
        "rover/system.xml",
        "free-scene/scene.xml",
        "drive-wrapper/component.xml",
        "imported/component.xml",
    ] {
        let resolved = resolution::resolve(base.join(entry)).unwrap();
        resolved.require_valid().unwrap();
        if entry == "rover/system.xml" {
            let drives = resolved
                .occurrences
                .iter()
                .filter(|o| o.source.ends_with("drive/component.xml"))
                .collect::<Vec<_>>();
            assert_eq!(drives.len(), 2);
            assert_ne!(drives[0].path, drives[1].path);
            assert_eq!(drives[0].definition, drives[1].definition);
        }
    }
}

#[test]
fn typed_geometry_replacement_preserves_identity_label_and_manual_mass_validation() {
    let text = root(
        "component",
        23,
        "<solid id=\"body\" label=\"Housing &amp; frame\" geometry=\"box\" size=\"0.1 0.2 0.3\"/><primary body=\"body\"/>",
    );
    let document = SourceDocument::parse(&text).unwrap();
    let Definition::Assembly(c) = document.definition() else {
        panic!("component expected")
    };
    let mut solid = c.solids[0].clone();
    solid.geometry = Geometry::Cylinder {
        radius: 0.04,
        length: 0.3,
    };
    let next = document.apply(&Edit::ReplaceSolid(solid)).unwrap();
    assert!(next.is_valid());
    let e = &next.syntax().elements()[next.object_element("body").unwrap()];
    assert_eq!(e.attribute("label").unwrap().value(), "Housing & frame");
    assert!(next.write().contains("radius=\"0.04\""));
    assert!(next.write().contains("<primary body=\"body\"/>"));
    for tensor in ["1 1 3 0 0 0", "1 1 1 2 0 0", "0 1 1 0 0 0"] {
        let source = root(
            "component",
            23,
            &format!(
                "<solid id=\"body\" geometry=\"sphere\" radius=\"0.1\" mass=\"1\" inertia=\"{tensor}\"/>"
            ),
        );
        let draft = SourceDocument::parse(&source).unwrap();
        assert!(!draft.is_valid(), "invalid inertia {tensor}");
        assert_eq!(draft.write(), source);
    }
    let valid=SourceDocument::parse(&root("component",23,"<solid id=\"body\" geometry=\"sphere\" radius=\"0.1\" mass=\"1\" center=\"0.01 0 0\" inertia=\"2 3 4 0.1 0.2 0.3\"/>")).unwrap();
    assert!(valid.is_valid());
}
#[test]
fn import_axes_and_scene_environment_use_the_same_source_validation() {
    let invalid = SourceDocument::parse(&root(
        "component",
        24,
        "<solid id=\"mesh\" geometry=\"glb\" asset=\"part.glb\" up=\"+Y\" forward=\"-Y\"/>",
    ))
    .unwrap();
    assert!(!invalid.is_valid());
    let scene = SourceDocument::parse(&root("scene", 25, "")).unwrap();
    let environment = Environment {
        ground: false,
        gravity: [0., 0., -1.],
        lighting: WorldLighting {
            sun_lux: 2400.,
            azimuth_deg: 30.,
            elevation_deg: 18.,
            shadows: false,
            ambient: 20.,
            background: 0.1,
            exposure_ev: 10.,
        },
        ..Default::default()
    };
    let changed = scene
        .apply(&Edit::SetEnvironment(environment.clone()))
        .unwrap();
    assert!(changed.is_valid());
    let Definition::Scene(read) = changed.definition() else {
        panic!("Scene expected")
    };
    assert_eq!(read.environment, environment);
    assert!(invalid.apply(&Edit::SetEnvironment(environment)).is_err());
}
#[test]
fn unfinished_save_journal_blocks_admission_without_preventing_draft_opening() {
    let temp = Temp::new();
    let path = temp.put("system.xml", &root("system", 26, ""));
    fs::create_dir(temp.0.join(".phoxal-save-journal")).unwrap();
    let mut session = DocumentSession::open(&path).unwrap();
    assert!(!session.resolve().unwrap().is_valid());
    assert!(
        session
            .resolve()
            .unwrap()
            .require_valid()
            .unwrap_err()
            .contains("unfinished package save")
    );
    documents::recover(&temp.0).unwrap();
    assert!(session.resolve().unwrap().is_valid());
}

#[test]
fn qualified_dock_port_is_owned_by_a_local_solid_and_battery() {
    let text = root(
        "component",
        211,
        &format!(
            "{}<primary body=\"body\"/><battery id=\"cell\" body=\"body\" capacity_j=\"10\" initial_j=\"1\" max_w=\"5\" voltage=\"12\"/><charge_port id=\"dock\" body=\"body\" battery=\"cell\" role=\"source\" max_w=\"2\" reach=\"0.01\" alignment=\"0.1\" max_speed=\"0.02\"/>",
            cube("body")
        ),
    );
    let document = SourceDocument::parse(&text).unwrap();
    assert!(document.is_valid(), "{:?}", document.issues());
}

#[test]
fn dock_port_limits_targets_and_deletion_dependencies_are_explicit() {
    let port = "<charge_port id=\"dock\" body=\"body\" battery=\"cell\" role=\"receiver\" max_w=\"2\" reach=\"0.01\" alignment=\"0.1\" max_speed=\"0.02\"/>";
    let text = root(
        "component",
        212,
        &format!(
            "{}<battery id=\"cell\" body=\"body\" capacity_j=\"10\" initial_j=\"0\" max_w=\"5\" voltage=\"12\"/>{port}",
            cube("body")
        ),
    );
    let document = SourceDocument::parse(&text).unwrap();
    assert!(document.is_valid(), "{:?}", document.issues());
    for (from, to, message) in [
        (
            "body=\"body\" battery",
            "body=\"missing\" battery",
            "local Solid",
        ),
        (
            "battery=\"cell\"",
            "battery=\"other.output\"",
            "invalid local object",
        ),
        ("battery=\"cell\"", "battery=\"missing\"", "local Battery"),
        (
            "role=\"receiver\"",
            "role=\"virtual\"",
            "source or receiver",
        ),
        ("reach=\"0.01\"", "reach=\"0\"", "positive"),
        ("reach=\"0.01\"", "reach=\"2\"", "Qualified dock limits"),
        (
            "alignment=\"0.1\"",
            "alignment=\"3\"",
            "Qualified dock limits",
        ),
        (
            "max_speed=\"0.02\"",
            "max_speed=\"2\"",
            "Qualified dock limits",
        ),
        ("max_w=\"2\"", "max_w=\"NaN\"", "finite"),
    ] {
        let invalid = SourceDocument::parse(&text.replace(from, to)).unwrap();
        assert!(!invalid.is_valid(), "{from} -> {to}");
        assert!(
            invalid
                .issues()
                .iter()
                .any(|i| i.diagnostic.to_string().contains(message)),
            "{:?}",
            invalid.issues()
        );
    }
    let duplicate = text.replace(
        "</component>",
        &format!(
            "{}</component>",
            port.replace("id=\"dock\"", "id=\"second\"")
        ),
    );
    assert!(
        SourceDocument::parse(&duplicate)
            .unwrap()
            .issues()
            .iter()
            .any(|i| i
                .diagnostic
                .to_string()
                .contains("one port per local Battery"))
    );
    for target in ["cell", "body"] {
        let error = document
            .apply(&Edit::Remove(ObjectId::new(target).unwrap()))
            .unwrap_err();
        assert!(error.to_string().contains("dock port dock"), "{error}");
    }
    let folder = Temp::new();
    let path = folder.put("component.xml", &text);
    let mut session = DocumentSession::open(&path).unwrap();
    session
        .apply(
            &path,
            &[
                Edit::Remove(ObjectId::new("dock").unwrap()),
                Edit::Remove(ObjectId::new("cell").unwrap()),
            ],
        )
        .unwrap();
    assert!(
        !session.files()[&path]
            .document
            .source()
            .contains("<charge_port")
    );
    session.undo().unwrap();
    assert_eq!(session.files()[&path].document.source(), text);
    session.save().unwrap();
    assert_eq!(
        DocumentSession::open(&path).unwrap().files()[&path]
            .document
            .source(),
        text
    );
    let Definition::Assembly(component) = document.definition() else {
        panic!()
    };
    let mut changed = component.charge_ports[0].clone();
    changed.maximum_w = 3.;
    changed.pose.position = [0., 0., 0.05];
    let changed = document
        .apply(&Edit::SetChargePort(changed.clone()))
        .unwrap();
    assert!(changed.is_valid(), "{:?}", changed.issues());
    let Definition::Assembly(component) = changed.definition() else {
        panic!()
    };
    assert_eq!(component.charge_ports[0].pose.position, [0., 0., 0.05]);
    assert_eq!(component.charge_ports[0].maximum_w, 3.);
}

#[test]
fn contact_sensor_edits_preserve_local_dependencies_and_undo() {
    let text = root(
        "component",
        218,
        &format!(
            "{}{}<contact_sensor id=\"touch\" body=\"body\" period_ns=\"2000000\" freshness_ns=\"6000000\" power_w=\"0.5\"/>",
            cube("body"),
            cube("peer")
        ),
    );
    let doc = SourceDocument::parse(&text).unwrap();
    assert!(doc.is_valid(), "{:?}", doc.issues());
    let Definition::Assembly(component) = doc.definition() else {
        panic!()
    };
    let mut sensor = component.contact_sensors[0].clone();
    sensor.power_w = 0.;
    sensor.against = Some(ObjectId::new("peer").unwrap());
    let changed = doc.apply(&Edit::SetContactSensor(sensor.clone())).unwrap();
    let Definition::Assembly(component) = changed.definition() else {
        panic!()
    };
    assert_eq!(component.contact_sensors, vec![sensor]);
    let error = changed
        .apply(&Edit::Remove(ObjectId::new("peer").unwrap()))
        .unwrap_err();
    assert!(error.to_string().contains("ContactSensor touch"), "{error}");
    for target in ["body", "missing"] {
        let invalid = text.replace(
            "power_w=\"0.5\"",
            &format!("power_w=\"0.5\" against=\"{target}\""),
        );
        assert!(!SourceDocument::parse(&invalid).unwrap().is_valid());
    }
    let excluded = text
        .replace("power_w=\"0.5\"", "power_w=\"0.5\" against=\"peer\"")
        .replace("</component>", "<joint id=\"slide\" kind=\"linear\" a=\"body\" b=\"peer\" axis=\"0 0 1\" collide=\"false\"/></component>");
    let invalid = SourceDocument::parse(&excluded).unwrap();
    assert!(invalid.issues().iter().any(|issue| {
        issue
            .diagnostic
            .message
            .contains("enable collision on the Joint")
    }));
    let error = doc
        .apply(&Edit::Remove(ObjectId::new("body").unwrap()))
        .unwrap_err();
    assert!(error.to_string().contains("ContactSensor touch"), "{error}");
    for invalid in ["power_w=\"-1\"", "power_w=\"NaN\""] {
        assert!(
            !SourceDocument::parse(&text.replace("power_w=\"0.5\"", invalid))
                .unwrap()
                .is_valid()
        );
    }
    assert!(
        !SourceDocument::parse(&text.replace("freshness_ns=\"6000000\"", "freshness_ns=\"1\""))
            .unwrap()
            .is_valid()
    );
    let folder = Temp::new();
    let path = folder.put("component.xml", &text);
    let mut session = DocumentSession::open(&path).unwrap();
    session
        .apply(
            &path,
            &[
                Edit::Remove(ObjectId::new("touch").unwrap()),
                Edit::Remove(ObjectId::new("body").unwrap()),
            ],
        )
        .unwrap();
    assert!(
        !session.files()[&path]
            .document
            .source()
            .contains("contact_sensor")
    );
    session.undo().unwrap();
    assert_eq!(session.files()[&path].document.source(), text);
}

#[test]
fn integrated_dock_storage_round_trips_and_preserves_known_owner_dependencies() {
    let temp = Temp::new();
    let chassis = temp.put(
        "chassis.component.xml",
        &root(
            "component",
            220,
            &format!(
                r#"{}<primary body="body"/>
<charge_port id="dock" body="body" storage="integrated" role="receiver" max_w="3" reach="0.03"/>
<requirement id="charge" kind="charging_storage" target="dock.storage"/>"#,
                cube("body")
            ),
        ),
    );
    let battery = temp.put(
        "battery.component.xml",
        &root(
            "component",
            221,
            &format!(
                r#"{}<primary body="body"/>
<battery id="cell" body="body" capacity_j="20" initial_j="0" max_w="5" voltage="12"/>
<provider id="storage" kind="charging_storage" target="cell.storage"/>"#,
                cube("body")
            ),
        ),
    );
    temp.put(
        "electronics.component.xml",
        &root(
            "component",
            222,
            r#"<include id="battery" ownership="owned" path="battery.component.xml"/><primary child="battery"/>"#,
        ),
    );
    let entry = temp.put(
        "system.xml",
        &root(
            "system",
            223,
            r#"<include id="chassis" ownership="owned" path="chassis.component.xml"/>
<include id="electronics" ownership="owned" path="electronics.component.xml" position="0.2 0 0"/>
<attachment id="ce" a="chassis.solid:body" b="electronics.battery.solid:body" frame_a="0.2 0 0"/>
<assign requirement="chassis.charge" provider="electronics/battery.storage"/>"#,
        ),
    );
    let mut session = DocumentSession::open(&entry).unwrap();
    let resolved = session.resolve().unwrap();
    resolved.require_valid().unwrap();
    phoxal_tooling::resources::Plan::resolve(&resolved, 2_000_000)
        .require_valid()
        .unwrap();
    let doc = &session.files()[&chassis].document;
    let Definition::Assembly(component) = doc.definition() else {
        panic!()
    };
    assert_eq!(component.charge_ports[0].storage, ChargeStorage::Integrated);
    let mut port = component.charge_ports[0].clone();
    port.maximum_w = 2.;
    let edited = doc.apply(&Edit::SetChargePort(port.clone())).unwrap();
    assert!(edited.is_valid());
    let Definition::Assembly(component) = edited.definition() else {
        panic!()
    };
    assert_eq!(component.charge_ports[0], port);
    let before = doc.source().to_owned();
    assert!(
        doc.apply(&Edit::Remove(ObjectId::new("dock").unwrap()))
            .unwrap_err()
            .to_string()
            .contains("requirement charge")
    );
    assert!(
        session.files()[&battery]
            .document
            .apply(&Edit::Remove(ObjectId::new("cell").unwrap()))
            .unwrap_err()
            .to_string()
            .contains("provider storage")
    );
    for (path, id) in [(&battery, "storage"), (&chassis, "charge")] {
        let error = session
            .apply(path, &[Edit::Remove(ObjectId::new(id).unwrap())])
            .unwrap_err();
        assert!(error.contains("chassis.charge"), "{error}");
        assert!(error.contains(entry.to_str().unwrap()), "{error}");
    }
    session
        .apply(
            &entry,
            &[Edit::RemoveAssignment(ResourceTarget::Child {
                child: InstanceId::new("chassis").unwrap().into(),
                member: ObjectId::new("charge").unwrap(),
            })],
        )
        .unwrap();
    session
        .apply(
            &chassis,
            &[
                Edit::Remove(ObjectId::new("charge").unwrap()),
                Edit::Remove(ObjectId::new("dock").unwrap()),
            ],
        )
        .unwrap();
    assert!(
        !session.files()[&chassis]
            .document
            .source()
            .contains("<charge_port")
    );
    session.undo().unwrap();
    assert_eq!(session.files()[&chassis].document.source(), before);
    for replacement in [
        "battery=\"cell\" storage=\"integrated\"",
        "storage=\"virtual\"",
    ] {
        let invalid = before.replace("storage=\"integrated\"", replacement);
        assert!(
            SourceDocument::parse(&invalid)
                .unwrap()
                .issues()
                .iter()
                .any(|i| i.diagnostic.to_string().contains("Use the System battery"))
        );
    }
    let default = before.replace("storage=\"integrated\"", "");
    let default = SourceDocument::parse(&default).unwrap();
    let Definition::Assembly(system) = default.definition() else {
        panic!()
    };
    assert_eq!(
        system.charge_ports[0].storage,
        phoxal_tooling::source::ChargeStorage::SystemPower
    );
}

#[test]
fn imu_source_frame_model_and_owner_removal_are_explicit_and_undoable() {
    let text = root(
        "component",
        224,
        &format!(
            r#"{}<imu id="inertial" body="body" model="ideal" position="0.01 0 0" rotation="0 0 1 0" period_ns="2000000" freshness_ns="6000000" power_w="0.5"/>"#,
            cube("body")
        ),
    );
    let doc = SourceDocument::parse(&text).unwrap();
    assert!(doc.is_valid(), "{:?}", doc.issues());
    let Definition::Assembly(c) = doc.definition() else {
        panic!()
    };
    let mut sensor = c.imus[0].clone();
    sensor.pose.position = [0., 0.02, 0.];
    let changed = doc.apply(&Edit::SetImu(sensor.clone())).unwrap();
    let Definition::Assembly(c) = changed.definition() else {
        panic!()
    };
    assert_eq!(c.imus, vec![sensor]);
    let error = doc
        .apply(&Edit::Remove(ObjectId::new("body").unwrap()))
        .unwrap_err();
    assert!(error.to_string().contains("IMU inertial"), "{error}");
    for (old, new) in [
        ("model=\"ideal\"", "model=\"compass\""),
        ("body=\"body\"", "body=\"missing\""),
        ("power_w=\"0.5\"", "power_w=\"NaN\""),
        ("freshness_ns=\"6000000\"", "freshness_ns=\"1\""),
        ("rotation=\"0 0 1 0\"", "rotation=\"0 0 2 0\""),
    ] {
        assert!(
            !SourceDocument::parse(&text.replace(old, new))
                .unwrap()
                .is_valid(),
            "{new}"
        );
    }
    let folder = Temp::new();
    let path = folder.put("component.xml", &text);
    let mut session = DocumentSession::open(&path).unwrap();
    session
        .apply(
            &path,
            &[
                Edit::Remove(ObjectId::new("inertial").unwrap()),
                Edit::Remove(ObjectId::new("body").unwrap()),
            ],
        )
        .unwrap();
    session.undo().unwrap();
    assert_eq!(session.files()[&path].document.source(), text);
}

#[test]
fn indicator_light_is_a_local_typed_output_with_explicit_model_and_owner_dependencies() {
    let text = root(
        "component",
        225,
        &format!(
            r#"{}<light id="led" body="body" model="indicator" position="0 0 0.06" color="0.1 1 0.2" power_w="0.02"/>"#,
            cube("body")
        ),
    );
    let doc = SourceDocument::parse(&text).unwrap();
    assert!(doc.is_valid(), "{:?}", doc.issues());
    let Definition::Assembly(c) = doc.definition() else {
        panic!()
    };
    let mut light = c.lights[0].clone();
    assert!(light.beam.is_none());
    light.color = [1., 0., 0.];
    light.beam = Some(LightBeam {
        peak_cd: 4.5,
        half_intensity_deg: 10.,
        range_m: 0.5,
        emitter_radius_m: 0.00055,
    });
    let changed = doc.apply(&Edit::SetLight(light.clone())).unwrap();
    let Definition::Assembly(c) = changed.definition() else {
        panic!()
    };
    assert_eq!(c.lights, vec![light]);
    for (old, new) in [
        ("model=\"indicator\"", "model=\"light_sensor\""),
        ("body=\"body\"", "body=\"missing\""),
        ("color=\"0.1 1 0.2\"", "color=\"1.1 0 0\""),
        ("power_w=\"0.02\"", "power_w=\"0\""),
        ("power_w=\"0.02\"", "power_w=\"NaN\""),
        ("power_w=\"0.02\"", "power_w=\"0.02\" peak_cd=\"4.5\""),
        (
            "power_w=\"0.02\"",
            "power_w=\"0.02\" peak_cd=\"4.5\" half_intensity_deg=\"41\" range_m=\"0.5\"",
        ),
    ] {
        assert!(
            !SourceDocument::parse(&text.replace(old, new))
                .unwrap()
                .is_valid(),
            "{new}"
        );
    }
    let error = doc
        .apply(&Edit::Remove(ObjectId::new("body").unwrap()))
        .unwrap_err();
    assert!(error.to_string().contains("Light led"), "{error}");
    let folder = Temp::new();
    let path = folder.put("component.xml", &text);
    let mut session = DocumentSession::open(&path).unwrap();
    session
        .apply(
            &path,
            &[
                Edit::Remove(ObjectId::new("led").unwrap()),
                Edit::Remove(ObjectId::new("body").unwrap()),
            ],
        )
        .unwrap();
    session.undo().unwrap();
    assert_eq!(session.files()[&path].document.source(), text);
}

#[test]
fn brake_mode_never_approximates_commanded_holding_with_passive_viscosity() {
    for (kind, effort) in [("rotational", "max_torque"), ("linear", "max_force")] {
        let text = root(
            "component",
            226,
            &format!(
                r#"{}{}<joint id="joint" kind="{kind}" a="a" b="b"><brake mode="viscous" damping="0.1" {effort}="1"/></joint><primary body="a"/>"#,
                cube("a"),
                cube("b")
            ),
        );
        let doc = SourceDocument::parse(&text).unwrap();
        assert!(doc.is_valid(), "{:?}", doc.issues());
        let held =
            SourceDocument::parse(&text.replace("mode=\"viscous\"", "mode=\"holding\"")).unwrap();
        assert!(!held.is_valid());
        assert!(
            held.issues().iter().any(|i| i
                .diagnostic
                .to_string()
                .contains("commanded holding control is unavailable")),
            "{:?}",
            held.issues()
        );
        let Definition::Assembly(c) = doc.definition() else {
            panic!()
        };
        assert!(c.joints[0].actuation.is_none());
        assert!(c.integration.driver.is_none());
    }
}

#[test]
fn attachment_geometry_acknowledgments_are_strict_and_round_trip_without_frame_changes() {
    let source = root(
        "system",
        212,
        &format!(
            r#"{}{}<primary child="left"/>
<attachment id="join" a="left.solid:body" b="right.solid:body" frame_a="0.01 0.02 0.03" geometry_a="{}"/>"#,
            include("left", "owned", "component.xml"),
            include("right", "owned", "component.xml"),
            "ab".repeat(32)
        ),
    );
    let document = SourceDocument::parse(&source).unwrap();
    assert!(document.is_valid(), "{:?}", document.issues());
    let Definition::Assembly(component) = document.definition() else {
        panic!()
    };
    let mut attachment = component.integration.attachments[0].clone();
    assert_eq!(attachment.geometry_a, Some([0xab; 32]));
    assert_eq!(attachment.geometry_b, None);
    attachment.geometry_b = Some([0xcd; 32]);
    let next = document
        .apply(&Edit::ReplaceAttachment(attachment.clone()))
        .unwrap();
    assert!(next.is_valid());
    let Definition::Assembly(component) = next.definition() else {
        panic!()
    };
    assert_eq!(component.integration.attachments[0], attachment);
    assert!(
        next.source()
            .contains(&format!("geometry_b=\"{}\"", "cd".repeat(32)))
    );
    for invalid in [
        "ab".repeat(31),
        "AB".repeat(32),
        format!("{}g", "a".repeat(63)),
    ] {
        let broken = source.replace(&"ab".repeat(32), &invalid);
        let parsed = SourceDocument::parse(&broken).unwrap();
        assert!(
            parsed
                .issues()
                .iter()
                .any(|i| i.field.as_deref() == Some("geometry_a"))
        );
    }
}

#[test]
fn physical_material_regions_round_trip_undo_and_extract_with_their_solid() {
    let temp = Temp::new();
    let body = r#"<solid id="body" geometry="glb" asset="shape.glb" scale="1" up="+Z" forward="+X" collider="compound"><material_region material="rubber &amp; grip" physical_material="rubber"/><material_region material="metal" physical_material="metal"/></solid><primary body="body"/><physical_material id="rubber" name="Rubber" density="1200" friction="1.3" restitution="0.2"/><physical_material id="metal" name="Metal" density="7800" friction="0.4" restitution="0"/>"#;
    let entry = temp.put("component.xml", &root("component", 223, body));
    fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/workbench/imported/assets/cube.glb"),
        temp.0.join("shape.glb"),
    )
    .unwrap();
    let mut session = DocumentSession::open(&entry).unwrap();
    let original = session.root().source().to_owned();
    let Definition::Assembly(c) = session.root().definition() else {
        panic!()
    };
    let solid = c.solids[0].clone();
    assert_eq!(solid.regions[0].material, "rubber & grip");
    let MaterialRef::Local(id) = &solid.regions[0].physical else {
        panic!()
    };
    let mut material = session.root().materials()[id].clone();
    material.properties.density = 1300.;
    session
        .apply(&entry, &[Edit::SetMaterial(material)])
        .unwrap();
    assert!(session.root().is_valid());
    let Definition::Assembly(c) = session.root().definition() else {
        panic!()
    };
    assert_eq!(c.solids[0], solid);
    session.undo().unwrap();
    assert_eq!(session.root().source(), original);
    session.redo().unwrap();
    session.save().unwrap();
    let copy = session
        .plan_extract(&entry, &temp.0.join("copied"), uid(224))
        .unwrap()
        .commit(&mut session)
        .unwrap();
    let copied = resolution::resolve(copy).unwrap();
    copied.require_valid().unwrap();
    let Definition::Assembly(c) = copied.root().definition() else {
        panic!()
    };
    assert_eq!(c.solids[0].regions, solid.regions);
    for bad in [
        body.replace("collider=\"compound\"", "collider=\"convex\""),
        body.replace("friction=\"1.3\"", "friction=\"5\""),
        body.replace("density=\"1200\"", "density=\"0\""),
        body.replace("material=\"metal\"", "material=\"rubber &amp; grip\""),
    ] {
        assert!(
            !SourceDocument::parse(&root("component", 225, &bad))
                .unwrap()
                .is_valid()
        );
    }
}

#[test]
fn driver_packages_have_one_fixed_definition_owned_location() {
    let source = format!(
        r#"<component schema="1" uid="{}" name="Fixed Driver"/>"#,
        DefinitionUid::from_bytes([239; 16]).unwrap()
    );
    let document = SourceDocument::parse(&source).unwrap();
    let driver = phoxal_tooling::source::Driver {
        manifest: phoxal_tooling::source::DRIVER_MANIFEST.into(),
        tick_ns: 10_000_000,
        memory_bytes: 65536,
        fuel_per_callback: 100000,
        configuration: None,
        hardware_requirements: Vec::new(),
    };
    let authored = document
        .apply(&Edit::SetDriver(Some(driver.clone())))
        .unwrap();
    assert!(authored.issues().is_empty());
    for manifest in [
        "Cargo.toml",
        "other/Cargo.toml",
        "../driver/Cargo.toml",
        "/driver/Cargo.toml",
    ] {
        let mut invalid = driver.clone();
        invalid.manifest = manifest.into();
        assert!(
            document
                .apply(&Edit::SetDriver(Some(invalid)))
                .unwrap_err()
                .to_string()
                .contains("driver/Cargo.toml")
        );
        let text = authored.source().replace("driver/Cargo.toml", manifest);
        let draft = SourceDocument::parse(&text).unwrap();
        assert!(
            draft
                .issues()
                .iter()
                .any(|issue| issue.field.as_deref() == Some("manifest")
                    && issue.diagnostic.to_string().contains("driver/Cargo.toml"))
        );
        assert!(draft.definition().integration().unwrap().driver.is_none());
    }
    assert_eq!(document.source(), source);
}

#[test]
fn scenario_places_its_own_system_beside_an_independent_occurrence_of_the_same_system() {
    let folder = Temp::new();
    folder.put("part/component.xml", &root("component", 65, &cube("body")));
    let body = folder.put(
        "system.xml",
        &root(
            "system",
            61,
            &include("body", "owned", "part/component.xml"),
        ),
    );
    let template = folder.put(
        "environment/scene.xml",
        &root("scene", 62, &format!(
            r#"<environment seed="31"/><include id="peer" ownership="external" path="../project.xml" uid="{part}" position="1 0 0"/>"#,
            part = uid(61),
        )),
    );
    let scenario = folder.put(
        "experiment/scenario.xml",
        &root(
            "scenario",
            63,
            &format!(
                r#"<template path="../environment/scene.xml" uid="{}"/>
<include id="installed" ownership="owned" path="../system.xml" uid="{}" position="0 0 1"/>
<override occurrence="peer" position="2 0 0"/>"#,
                uid(62),
                uid(61),
            ),
        ),
    );
    folder.put(
        "project.xml",
        &format!(
            r#"<project schema="1" uid="{}" name="Fixture" entry="system.xml">
                <definition path="system.xml"/>
                <definition path="experiment/scenario.xml"/>
                <definition path="environment/scene.xml"/>
            </project>"#,
            uid(66)
        ),
    );
    let baseline = fs::read(&scenario).unwrap();
    let resolved = resolution::resolve(&scenario).unwrap();
    resolved.require_valid().unwrap();
    let world = resolved.world.as_ref().unwrap();
    assert_eq!(world.environment.seed, 31);
    assert_eq!(world.primary.as_ref().unwrap().as_str(), "installed");
    let occurrence = |id: &str| {
        resolved
            .occurrences
            .iter()
            .find(|occurrence| occurrence.path.instances == [InstanceId::new(id).unwrap()])
            .unwrap()
    };
    let installed = occurrence("installed");
    assert_eq!(installed.source, body);
    assert_eq!(installed.pose.position, [0., 0., 1.]);
    assert_eq!(installed.declaration.as_ref().unwrap().0, scenario);
    let peer = occurrence("peer");
    assert_eq!(peer.definition, installed.definition);
    assert_eq!(peer.pose.position, [2., 0., 0.]);
    assert_eq!(peer.declaration.as_ref().unwrap().0, template);
    assert!(installed.source_editable);
    assert!(!peer.source_editable);
    for (top, editable) in [("installed", true), ("peer", false)] {
        let path = [
            InstanceId::new(top).unwrap(),
            InstanceId::new("body").unwrap(),
        ];
        let child = resolved
            .occurrences
            .iter()
            .find(|occurrence| occurrence.path.instances == path)
            .unwrap();
        assert_eq!(child.source_editable, editable);
    }
    assert!(resolved.definitions[&body].editable);
    assert!(!resolved.definitions[&template].editable);

    let text = fs::read_to_string(&template).unwrap().replace("31", "17");
    fs::write(&template, &text).unwrap();
    let refreshed = resolution::resolve(&scenario).unwrap();
    assert_eq!(refreshed.world.unwrap().environment.seed, 17);
    assert_eq!(fs::read(&scenario).unwrap(), baseline);

    fs::write(&template, text.replace("id=\"peer\"", "id=\"installed\"")).unwrap();
    assert_invalid(&scenario, "duplicate occurrence identity");
    fs::write(&template, &text).unwrap();

    let invalid = fs::read_to_string(&scenario)
        .unwrap()
        .replace("<override ", "<environment seed=\"13\"/><override ");
    fs::write(&scenario, invalid).unwrap();
    assert_invalid(&scenario, "element is illegal in this owner");
    fs::write(&scenario, &baseline).unwrap();

    fs::write(&template, text.replace(uid(62).as_str(), uid(64).as_str())).unwrap();
    assert_invalid(&scenario, "linked Scene does not match");
    assert_eq!(fs::read(scenario).unwrap(), baseline);
}

#[test]
fn scene_uses_the_external_project_system_and_keeps_its_occurrences_read_only() {
    let folder = Temp::new();
    let chassis = folder.put(
        "robot/components/chassis.xml",
        &root("component", 70, &cube("body")),
    );
    let system = folder.put(
        "robot/system.xml",
        &root(
            "system",
            71,
            &format!(
                "{}<primary child=\"chassis\"/>",
                include("chassis", "owned", "components/chassis.xml")
            ),
        ),
    );
    let startup = folder.put("robot/start.scene.xml", &root("scene", 72, ""));
    let manifest_text = format!(
        r#"<project schema="1" uid="{}" name="Robot" entry="start.scene.xml">
            <definition path="start.scene.xml"/>
            <definition path="system.xml"/>
        </project>"#,
        uid(73)
    );
    let manifest = folder.put("robot/project.xml", &manifest_text);
    let scene = folder.put("environment/scene.xml", &root("scene", 74, &format!(
        r#"<include id="first" ownership="external" path="../robot/project.xml" uid="{system_uid}"/>
           <include id="second" ownership="external" path="../robot" uid="{system_uid}" position="1 0 0"/>"#,
        system_uid = uid(71)
    )));

    let closure = resolution::resolve(&scene).unwrap();
    closure.require_valid().unwrap();
    assert_eq!(
        closure.project_manifests[&manifest],
        phoxal_tooling::project::revision(&manifest).unwrap()
    );
    assert!(!closure.definitions.contains_key(&startup));
    assert!(!closure.definitions[&system].editable);
    assert!(!closure.definitions[&chassis].editable);
    let placements = closure
        .occurrences
        .iter()
        .filter(|entry| entry.source == system)
        .collect::<Vec<_>>();
    assert_eq!(placements.len(), 2);
    assert_eq!(placements[0].definition, placements[1].definition);
    assert_ne!(placements[0].path, placements[1].path);
    assert_eq!(placements[1].pose.position, [1., 0., 0.]);
    for placement in &placements {
        let mut chassis_scope = placement.path.instances.clone();
        chassis_scope.push(InstanceId::new("chassis").unwrap());
        assert_eq!(
            closure.occurrence_package_entry(&chassis_scope),
            Some(system.clone())
        );
    }

    let mut session = DocumentSession::open(&scene).unwrap();
    let error = session
        .apply(&system, &[Edit::RenameRoot("Read-only source".into())])
        .unwrap_err();
    assert!(error.contains("read-only"));

    fs::write(
        &manifest,
        manifest_text.replace("<definition path=\"system.xml\"/>", ""),
    )
    .unwrap();
    assert_invalid(&scene, "does not declare a System");
}

#[test]
fn a_declared_nested_scene_saves_its_owned_root_system_in_the_project_journal() {
    let folder = Temp::new();
    folder.put("robot/chassis.xml", &root("component", 75, &cube("body")));
    let system = folder.put(
        "robot/system.xml",
        &root(
            "system",
            76,
            &format!(
                "{}<primary child=\"chassis\"/>",
                include("chassis", "owned", "chassis.xml")
            ),
        ),
    );
    let scene = folder.put(
        "robot/scenes/scene.xml",
        &root("scene", 77, &include("robot", "owned", "../system.xml")),
    );
    let manifest = folder.put(
        "robot/project.xml",
        &format!(
            r#"<project schema="1" uid="{}" name="Robot" entry="scenes/scene.xml">
            <definition path="scenes/scene.xml"/>
            <definition path="system.xml"/>
        </project>"#,
            uid(78)
        ),
    );
    let project = manifest.parent().unwrap();

    let mut session = DocumentSession::open(&scene).unwrap();
    assert_eq!(session.package, project);
    session.resolve().unwrap().require_valid().unwrap();
    session
        .apply(&scene, &[Edit::RenameRoot("New scene".into())])
        .unwrap();
    session
        .apply(&system, &[Edit::RenameRoot("New robot".into())])
        .unwrap();
    session.save().unwrap();
    assert!(!session.has_pending_save());
    assert_eq!(
        resolution::read_source(&scene).unwrap().header().name,
        "New scene"
    );
    assert_eq!(
        resolution::read_source(&system).unwrap().header().name,
        "New robot"
    );

    let independent = folder.put(
        "robot/scenes/other.xml",
        &root("scene", 79, &include("robot", "owned", "../system.xml")),
    );
    assert_invalid(&independent, "owned reference escapes its package");
}

#[test]
fn linked_owned_component_requires_the_declared_containing_package() {
    let folder = Temp::new();
    let entry = folder.put(
        "owner/system.xml",
        &root(
            "system",
            97,
            &include("child", "owned", "child/component.xml"),
        ),
    );
    let child = folder.put(
        "owner/child/component.xml",
        &root("component", 98, &include("body", "owned", "body.xml")),
    );
    folder.put(
        "owner/child/body.xml",
        &root("component", 100, &cube("body")),
    );
    let reference = folder.put(
        "experiment/scene.xml",
        &root("scene", 99, &format!(
            r#"<include id="installed" ownership="external" path="../owner/child/component.xml" package="../owner/system.xml" uid="{}"/>"#,
            uid(98),
        )),
    );
    let resolved = resolution::resolve(&reference).unwrap();
    resolved.require_valid().unwrap();
    assert_eq!(
        resolved.definitions[&child].package,
        entry.parent().unwrap()
    );
    assert!(!resolved.definitions[&child].editable);
    let nested = [
        InstanceId::new("installed").unwrap(),
        InstanceId::new("body").unwrap(),
    ];
    assert_eq!(
        resolved.occurrence_package_entry(&nested),
        Some(entry.clone())
    );
    fs::write(&entry, root("system", 97, "")).unwrap();
    assert_invalid(&reference, "no longer owned by the declared package");
}

#[test]
fn invalid_solid_reports_its_field_and_preserves_independent_joint_diagnostics() {
    let body = r#"<solid id="broken" geometry="sphere" radius="-0.1"/>"#;
    let joints = r#"
        <joint id="dependent" kind="fixed" a="broken" b="valid"/>
        <joint id="wrong" kind="fixed" a="broken" b="missing"/>
    "#;
    let source = root(
        "component",
        218,
        &format!("{body}{}{joints}", cube("valid")),
    );
    let document = SourceDocument::parse(&source).unwrap();
    assert!(
        document
            .issues()
            .iter()
            .any(|issue| issue.field.as_deref() == Some("radius"))
    );
    assert!(
        !document
            .issues()
            .iter()
            .any(|issue| issue.object.as_deref() == Some("dependent"))
    );
    assert!(
        document
            .issues()
            .iter()
            .any(|issue| issue.object.as_deref() == Some("wrong"))
    );
}
