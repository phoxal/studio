#[path = "../../../tests/support/test_data.rs"]
mod test_data;

use phoxal_tooling::source::{Definition, Edit, Kind, SourceDocument};
use std::{fs, path::Path};
fn fixtures() -> &'static Path {
    Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/workbench"
    ))
}

#[test]
fn scalar_controls_are_unsupported_source_elements() {
    for (source, expected) in [
        (
            r#"<system schema="1" uid="uid://2bvtoaklbfeoxh2jjscvw5vh5u">
              <include id="child" ownership="owned" path="component.xml"/>
              <api id="public" child="child" api="lamp"/>
            </system>"#,
            &["api"][..],
        ),
        (
            r#"<scene schema="1" uid="uid://2bvtoaklbfeoxh2jjscvw5vh5u">
              <input id="shortcut" occurrence="robot" api="lamp" command="set" device="keyboard">
                <contribution binding="KeyW" argument="level" scale="1"/>
              </input>
            </scene>"#,
            &["input", "contribution"][..],
        ),
    ] {
        let document = SourceDocument::parse(source).unwrap();
        assert!(!document.is_valid());
        let unsupported = document
            .issues()
            .iter()
            .filter(|issue| {
                issue
                    .diagnostic
                    .message
                    .starts_with("unsupported source element <")
            })
            .map(|issue| document.syntax().elements()[issue.element].name())
            .collect::<Vec<_>>();
        assert_eq!(unsupported.as_slice(), expected);
    }
}

#[test]
fn replacing_a_revolved_solid_preserves_its_axis_and_expressions() {
    let source = SourceDocument::parse(
        r#"<component schema="1" uid="uid://2bvtoaklbfeoxh2jjscvw5vh5u">
          <cad_parameter name="hub_axis" value="3 mm"/>
          <sketch id="outline" plane="yz">
            <profile id="main"><rectangle x="hub_axis + 4 mm" width="2 mm" height="5 mm"/></profile>
          </sketch>
          <solid id="part" geometry="cad">
            <cad>
              <revolve id="stock" sketch="outline" profile="main" axis="z" axis_offset="hub_axis" angle="360 deg / 2"/>
              <revolve id="close" sketch="outline" profile="main" axis="z" axis_offset="hub_axis" mode="add"/>
            </cad>
          </solid>
          <primary body="part"/>
        </component>"#,
    )
    .unwrap();
    assert!(source.is_valid(), "{:?}", source.issues());
    let Definition::Assembly(assembly) = source.definition() else {
        panic!("Expected assembly data");
    };
    let mut solid = assembly.solids[0].clone();
    solid.visual.color = Some([0.1, 0.2, 0.3, 1.]);
    let edited = source.apply(&Edit::ReplaceSolid(solid.clone())).unwrap();
    let Definition::Assembly(assembly) = edited.definition() else {
        panic!("Expected edited assembly data");
    };
    assert_eq!(assembly.solids[0].geometry, solid.geometry);
    assert_eq!(assembly.solids[0].visual.color, solid.visual.color);
}

#[test]
fn imported_color_override_round_trips_without_changing_geometry_or_physics() {
    let template = r#"<component schema="1" uid="uid://2bvtoaklbfeoxh2jjscvw5vh5u">
  <solid id="part" geometry="glb" asset="part.glb" color="1 1 1 1" collider="convex" mass="1" inertia="0.01 0.01 0.01 0 0 0"/>
</component>"#;
    for (geometry, asset) in [("glb", "part.glb"), ("step", "part.step")] {
        let authored = template.replace("glb", geometry);
        let source = SourceDocument::parse(&authored).unwrap();
        assert!(source.is_valid(), "{asset}: {:?}", source.issues());
        let Definition::Assembly(component) = source.definition() else {
            panic!("expected Component");
        };
        let original = &component.solids[0];
        assert_eq!(original.visual.import_color, None);
        let mut override_solid = original.clone();
        override_solid.visual.import_color = Some([0.13, 0.48, 0.41]);
        let edited = source
            .apply(&Edit::ReplaceSolid(override_solid.clone()))
            .unwrap();
        assert!(edited.is_valid(), "{asset}: {:?}", edited.issues());
        assert!(
            edited
                .source()
                .contains("color_override=\"0.13 0.48 0.41\"")
        );
        let Definition::Assembly(component) = edited.definition() else {
            panic!("expected Component");
        };
        assert_eq!(component.solids[0], override_solid);
        let reset = edited.apply(&Edit::ReplaceSolid(original.clone())).unwrap();
        assert!(!reset.source().contains("color_override"));
    }

    for source in [
        template.replace("color=\"1 1 1 1\"", "color_override=\"0.1 0.2 0.3 1\""),
        template.replace("color=\"1 1 1 1\"", "color_override=\"0.1 2.0 0.3\""),
        template.replace(
            "geometry=\"glb\" asset=\"part.glb\"",
            "geometry=\"box\" size=\"0.4 0.3 0.2\" color_override=\"0.1 0.2 0.3\"",
        ),
    ] {
        assert!(
            !SourceDocument::parse(&source).unwrap().is_valid(),
            "{source}"
        );
    }
}

#[test]
fn integrated_component_owns_physical_resources_and_rejects_child_composition() {
    let authored = &std::fs::read_to_string(crate::test_data::path(
        "examples/getting-started/light-strip/emitter/component.xml",
    ))
    .unwrap();
    let component = SourceDocument::parse(authored).unwrap();
    assert!(component.is_valid(), "{:?}", component.issues());
    assert_eq!(component.kind(), Kind::Component);
    let Definition::Assembly(assembly) = component.definition() else {
        panic!("Expected physical assembly data");
    };
    assert_eq!(assembly.lights.len(), 3);
    assert!(assembly.integration.driver.is_some());
    assert_eq!(assembly.simulation_mappings[0].port.as_str(), "light.set");
    assert_eq!(assembly.simulation_mappings[0].provider.targets().len(), 3);
    let removal_error = component
        .apply(&Edit::Remove(
            assembly.simulation_mappings[0].provider.targets()[0].clone(),
        ))
        .unwrap_err();
    assert!(
        removal_error
            .to_string()
            .contains("Light is mapped to light.set")
    );
    assert!(
        component
            .apply(&Edit::SetDriver(None))
            .unwrap_err()
            .to_string()
            .contains("Remove the simulation mappings")
    );
    let system = SourceDocument::parse(
        &std::fs::read_to_string(crate::test_data::path(
            "examples/getting-started/light-strip/system.xml",
        ))
        .unwrap(),
    )
    .unwrap();
    assert!(system.is_valid(), "{:?}", system.issues());
    let child = system.definition().children()[0].clone();
    assert!(component.apply(&Edit::AddInclude(child)).is_err());

    let illegal = authored.replace(
        "</component>",
        r#"<include id="child" path="another.xml" ownership="owned"/></component>"#,
    );
    let draft = SourceDocument::parse(&illegal).unwrap();
    assert!(draft.issues().iter().any(|issue| {
        issue
            .diagnostic
            .message
            .contains("A composite Component contains only Component occurrences")
    }));
}

#[test]
fn component_simulation_requires_unique_ports_and_local_lights() {
    let authored = &std::fs::read_to_string(crate::test_data::path(
        "examples/getting-started/light-strip/emitter/component.xml",
    ))
    .unwrap();
    for (source, expected) in [
        (
            authored.replace(
                "</simulation>",
                r#"<map_light port="light.set" targets="left"/></simulation>"#,
            ),
            "port already has a simulation provider",
        ),
        (
            authored.replace(
                "</simulation>",
                r#"<map_light port="other.set" targets="left"/></simulation>"#,
            ),
            "Light can have only one simulation mapping",
        ),
        (
            authored.replace("left center right", "left center case"),
            "each target must be a local Light",
        ),
        (
            authored.replace("port=\"light.set\"", "port=\"light;set\""),
            "use a named Rust port path",
        ),
    ] {
        let draft = SourceDocument::parse(&source).unwrap();
        assert!(!draft.is_valid());
        assert!(
            draft
                .issues()
                .iter()
                .any(|issue| issue.diagnostic.to_string().contains(expected)),
            "{:?}",
            draft.issues(),
        );
    }
}

#[test]
fn mapped_button_requires_a_local_sensor_and_reserves_its_port() {
    let authored = &std::fs::read_to_string(crate::test_data::path(
        "examples/getting-started/button-indicator/component/component.xml",
    ))
    .unwrap();
    let component = SourceDocument::parse(authored).unwrap();
    assert!(component.is_valid(), "{:?}", component.issues());
    let Definition::Assembly(assembly) = component.definition() else {
        panic!("Expected Component capabilities");
    };
    let button = &assembly.contact_sensors[0];
    let blocked = component
        .apply(&Edit::Remove(button.id.clone()))
        .unwrap_err();
    assert!(
        blocked
            .to_string()
            .contains("Button contact is mapped to button.pressed")
    );

    for (changed, diagnostic) in [
        (
            authored.replace("target=\"switch\"", "target=\"indicator\""),
            "choose a local paired binary contact sensor for the Button port",
        ),
        (
            authored.replace("port=\"light.set\"", "port=\"button.pressed\""),
            "port already has a simulation provider",
        ),
    ] {
        let component = SourceDocument::parse(&changed).unwrap();
        assert!(
            component
                .issues()
                .iter()
                .any(|issue| issue.diagnostic.to_string().contains(diagnostic)),
            "{:?}",
            component.issues()
        );
    }
}

#[test]
fn system_connection_edits_preserve_source_and_protect_attached_behavior() {
    use phoxal_tooling::{
        model::identity::ObjectId,
        source::{Connection, PortReference, Reference},
    };

    let authored = SourceDocument::parse(
        r#"
<system schema="1" uid="uid://2bvtoaklbfeoxh2jjscvw5vh5u">
  <!-- Keep this Component reference. -->
  <include id="emitters" ownership="owned" path="emitter/component.xml"/>
</system>"#,
    )
    .unwrap();
    let behavior = ObjectId::new("blinker").unwrap();
    let attach = Edit::AddBehavior {
        id: behavior.clone(),
        source: Reference::External("behaviors/blinker/behavior.xml".into()),
    };
    let attached = authored.apply(&attach).unwrap();
    assert!(attached.is_valid());
    assert!(attached.apply(&attach).is_err());
    let mut wire = Connection {
        id: ObjectId::new("signal").unwrap(),
        from: PortReference::parse("blinker.light.set").unwrap(),
        to: PortReference::parse("emitters.light.set").unwrap(),
        confirmation: Some(123),
    };
    let connected = attached.apply(&Edit::SetConnection(wire.clone())).unwrap();
    assert!(connected.is_valid());
    assert!(connected.apply(&Edit::Remove(behavior.clone())).is_err());
    assert!(connected.source().contains(r#"confirmation="123""#));
    let other = Connection {
        id: ObjectId::new("second_signal").unwrap(),
        from: PortReference::parse("blinker.alternate").unwrap(),
        to: PortReference::parse("emitters/other.light.set").unwrap(),
        confirmation: None,
    };
    let paired = connected
        .apply(&Edit::SetConnection(other.clone()))
        .unwrap();
    let conflict = paired.apply(&Edit::SetConnection(Connection {
        to: other.to,
        ..wire.clone()
    }));
    assert!(
        conflict
            .unwrap_err()
            .to_string()
            .contains("this input already has a producer")
    );
    let invalid = connected.apply(&Edit::SetConnection(Connection {
        from: PortReference::parse("missing.light.set").unwrap(),
        ..wire.clone()
    }));
    assert!(
        invalid
            .unwrap_err()
            .to_string()
            .contains("must name a local Behavior")
    );

    wire.to = PortReference::parse("emitters/lamp.light.set").unwrap();
    wire.confirmation = None;
    let retargeted = connected.apply(&Edit::SetConnection(wire.clone())).unwrap();
    assert!(retargeted.is_valid());
    assert_eq!(
        retargeted.definition().integration().unwrap().connections,
        [wire.clone()]
    );
    assert_eq!(
        retargeted.source(),
        connected
            .source()
            .replace("emitters.light.set", "emitters/lamp.light.set")
            .replace(r#"confirmation="123""#, "")
    );

    let disconnected = retargeted.apply(&Edit::Remove(wire.id)).unwrap();
    assert!(
        disconnected
            .apply(&Edit::Remove(behavior))
            .unwrap()
            .is_valid()
    );
}

#[test]
fn system_connection_owns_both_names_and_admits_one_producer_per_input() {
    let authored = &std::fs::read_to_string(crate::test_data::path(
        "examples/getting-started/light-strip/blinker/system.xml",
    ))
    .unwrap();
    let valid = SourceDocument::parse(authored).unwrap();
    assert!(valid.is_valid(), "{:?}", valid.issues());
    let integration = valid.definition().integration().unwrap();
    assert_eq!(
        integration.behaviors[0].code,
        phoxal_tooling::source::ProgramCode::Behavior(phoxal_tooling::source::Reference::External(
            "behaviors/blinker/behavior.xml".into()
        ))
    );
    assert_eq!(
        integration.connections[0].from.to_string(),
        "blinker.light.set"
    );
    let error = valid
        .apply(&Edit::Remove(integration.behaviors[0].id.clone()))
        .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("Connection blinker.light.set to emitters.light.set")
    );
    let qualified = authored.replace("emitters.light.set", "emitters/lamp.light.set");
    let valid = SourceDocument::parse(&qualified).unwrap();
    assert!(valid.is_valid(), "{:?}", valid.issues());
    let integration = valid.definition().integration().unwrap();
    assert_eq!(
        integration.connections[0].to.to_string(),
        "emitters/lamp.light.set"
    );
    let occurrence = phoxal_tooling::model::identity::ObjectId::new("emitters").unwrap();
    let error = valid.apply(&Edit::Remove(occurrence)).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("Connection blinker.light.set to emitters/lamp.light.set")
    );

    for (text, expected) in [
        (
            authored.replace(
                "</system>",
                r#"<connection id="other" from="blinker.other" to="emitters.light.set"/></system>"#,
            ),
            "input already has a producer",
        ),
        (
            authored.replace("blinker.light.set", "missing.light.set"),
            "must name a local Behavior, Controller, or Component occurrence",
        ),
        (
            authored.replace("blinker.light.set", "blinker/child.light.set"),
            "must name a local Behavior, Controller, or Component occurrence",
        ),
        (
            authored.replace("blinker.light.set", "blinker..set"),
            "use a local owner and a named port",
        ),
        (
            authored.replace("emitters.light.set", "emitters//lamp.light.set"),
            "use a local owner and a named port",
        ),
    ] {
        let draft = SourceDocument::parse(&text).unwrap();
        assert!(!draft.is_valid());
        assert!(
            draft
                .issues()
                .iter()
                .any(|issue| issue.diagnostic.to_string().contains(expected)),
            "{:?}",
            draft.issues()
        );
    }
}
#[test]
fn source_fixture_vocabulary_and_removed_owner_roles() {
    fn visit(path: &Path) -> usize {
        let mut count = 0;
        for item in fs::read_dir(path).unwrap() {
            let path = item.unwrap().path();
            if path.file_name().unwrap() == "target" || path.file_name().unwrap() == "invalid" {
                continue;
            }
            if path.is_dir() {
                count += visit(&path);
            } else if path.extension().is_some_and(|s| s == "xml") {
                let text = fs::read_to_string(&path).unwrap();
                let doc = phoxal_tooling::source::SourceDocument::parse(&text)
                    .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
                assert!(doc.is_valid(), "{}: {:?}", path.display(), doc.issues());
                count += 1;
            }
        }
        count
    }
    assert!(visit(fixtures()) >= 12);
    for file in fs::read_dir(fixtures().join("invalid")).unwrap() {
        let path = file.unwrap().path();
        match phoxal_tooling::source::SourceDocument::parse(&fs::read_to_string(&path).unwrap()) {
            Ok(doc) => assert!(!doc.is_valid(), "invalid draft was admitted"),
            Err(error) => assert!(error.line > 0 && error.column > 0),
        }
    }
}
