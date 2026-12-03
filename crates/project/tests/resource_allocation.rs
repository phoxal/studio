#[path = "../../../tests/support/test_data.rs"]
mod test_data;

use phoxal_tooling::{
    resolution::{self, Overlay},
    resources::{Consumer, Plan},
};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    sync::Arc,
};
const ROVER_HOST: &str = r#"<host component="electronics/computing" computing="computer"/>"#;

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/workbench/rover")
}
fn overlay(
    root: &resolution::ResolvedRoot,
    suffix: &str,
    from: &str,
    to: &str,
    edits: &mut Overlay,
) {
    let path = if suffix == root.root().kind().entry() {
        root.entry.clone()
    } else {
        root.definitions
            .keys()
            .find(|p| p.ends_with(suffix))
            .unwrap()
            .clone()
    };
    let old = edits
        .get(&path)
        .unwrap_or(&root.definitions[&path].document);
    assert!(
        old.source().contains(from),
        "missing replacement input {from}"
    );
    let changed = old.replace_source(&old.source().replace(from, to)).unwrap();
    assert!(changed.is_valid(), "{:?}", changed.issues());
    edits.insert(path, Arc::new(changed));
}
fn plan(edits: &Overlay) -> Plan {
    let root = resolution::resolve_with(fixture(), edits).unwrap();
    root.require_valid().unwrap();
    Plan::resolve(&root, 2_000_000)
}
#[test]
fn unsupported_computing_is_diagnosed_at_its_owner_without_a_driver() {
    let path = fixture().join("components/electronics/components/computing");
    let base = resolution::resolve(&path).unwrap();
    let mut edits = Overlay::new();
    overlay(
        &base,
        "component.xml",
        "phoxal.virtual.v1",
        "unqualified.physical.board",
        &mut edits,
    );
    let root = resolution::resolve_with(&path, &edits).unwrap();
    root.require_valid().unwrap();
    let plan = Plan::resolve(&root, 2_000_000);
    assert!(plan.drivers.is_empty());
    assert!(plan.require_valid().is_err());
    assert!(plan.issues.iter().any(|issue| {
        issue.source == root.entry
            && issue.scope.is_empty()
            && matches!(
                &issue.kind,
                phoxal_tooling::resources::IssueKind::ComputingCapacity(id) if id.as_str() == "computer"
            )
            && issue
                .message
                .contains("Unsupported virtual Board Profile unqualified.physical.board")
    }));
    assert!(
        !plan
            .demand_w
            .keys()
            .any(|consumer| matches!(consumer, Consumer::Computing(_))),
        "an unsupported Board cannot silently receive the generic virtual power model"
    );
}
#[test]
fn system_selects_the_battery_and_host_through_composite_electronics() {
    let p = plan(&Overlay::new());
    p.require_valid().unwrap();
    assert_eq!(p.drivers.len(), 2);
    assert_eq!(p.execution.values().collect::<BTreeSet<_>>().len(), 1);
    assert_eq!(p.power.values().collect::<BTreeSet<_>>().len(), 1);
    assert!(p.execution.values().all(|host| {
        host.scope
            .iter()
            .map(|id| id.as_str())
            .eq(["electronics", "computing"])
    }));
    assert!(p.power.values().all(|supply| {
        supply
            .scope
            .iter()
            .map(|id| id.as_str())
            .eq(["electronics", "battery"])
    }));
    assert_eq!(
        p.power.len(),
        3,
        "two physical consumers plus Computing, counted once"
    );
    assert_eq!(p.computing.len(), 1);
    assert_eq!(
        p.used_memory.values().next().copied(),
        Some(256 * 1024 + 2 * 16384)
    );
    assert_eq!(p.drivers[0].source, p.drivers[1].source);
    assert_ne!(p.drivers[0].scope, p.drivers[1].scope);
    assert_eq!(
        p.demand_w
            .iter()
            .filter(|(c, _)| matches!(c, Consumer::Computing(_)))
            .map(|(_, w)| w)
            .sum::<f64>(),
        2.75
    );
}

#[test]
fn system_driver_without_a_host_is_fatal_even_in_a_scenario() {
    let root = resolution::resolve(fixture()).unwrap();
    let mut edits = Overlay::new();
    overlay(&root, "system.xml", ROVER_HOST, "", &mut edits);
    let mut plan = plan(&edits);
    plan.allow_unassigned_drivers();
    let issue = plan
        .issues
        .iter()
        .find(|issue| issue.kind == phoxal_tooling::resources::IssueKind::RequiredExecution)
        .unwrap();
    assert!(issue.scope.is_empty());
    assert!(
        issue
            .message
            .contains("Choose a Computing Host for this executable System")
    );
    assert!(!issue.warning_in_scenario());
    assert!(plan.execution.is_empty());
    assert!(plan.require_valid().is_err());
}

#[test]
fn system_host_edits_allocate_drivers_only_inside_the_system() {
    use phoxal::model::identity::{InstanceId, ObjectId};
    use phoxal_tooling::source::{Edit, RelativeOccurrencePath, SystemHost};

    let mut session = phoxal_project::DocumentSession::open(fixture()).unwrap();
    let source = session.entry.clone();
    let selected = SystemHost {
        component: RelativeOccurrencePath::parse("electronics/computing").unwrap(),
        computing: ObjectId::new("computer").unwrap(),
    };
    session
        .apply(&source, &[Edit::SetSystemHost(None)])
        .unwrap();
    session
        .apply(&source, &[Edit::SetSystemHost(Some(selected.clone()))])
        .unwrap();
    assert!(session.undo().unwrap());
    assert!(session.resolve().unwrap().system_host(&[]).is_none());
    assert!(session.redo().unwrap());
    let root = session.resolve().unwrap();
    root.require_valid().unwrap();
    let host = root.system_host(&[]).unwrap();
    assert_eq!(host.capability, selected.computing);
    assert!(
        host.scope
            .iter()
            .map(InstanceId::as_str)
            .eq(["electronics", "computing"])
    );

    let mut edits = Overlay::new();
    overlay(
        &root,
        "components/drive/component.xml",
        "</component>",
        r#"<battery id="local_cell" body="housing" capacity_j="100" max_w="20" voltage="12"/>
           <computing id="local_cpu" body="housing" profile="phoxal.virtual.v1"/>
           </component>"#,
        &mut edits,
    );
    let drive = edits.keys().next().unwrap();
    let standalone = resolution::resolve_with(drive, &edits).unwrap();
    standalone.require_valid().unwrap();
    let mut inactive = Plan::resolve(&standalone, 2_000_000);
    assert!(inactive.execution.is_empty());
    assert!(
        inactive
            .require_valid()
            .unwrap_err()
            .contains("selected Computing Host")
    );
    inactive.allow_unassigned_drivers();
    inactive.require_valid().unwrap();
    assert!(
        inactive
            .warnings
            .iter()
            .any(|issue| issue.kind == phoxal_tooling::resources::IssueKind::Execution)
    );

    // Keep the local Computing on each installed Driver, but let the System's
    // sole Battery supply both occurrences.
    overlay(
        &root,
        "components/drive/component.xml",
        r#"<battery id="local_cell" body="housing" capacity_j="100" max_w="20" voltage="12"/>"#,
        "",
        &mut edits,
    );
    edits.insert(source.clone(), root.definitions[&source].document.clone());
    let configured = resolution::resolve_with(&source, &edits).unwrap();
    configured.require_valid().unwrap();
    let plan = Plan::resolve(&configured, 2_000_000);
    plan.require_valid().unwrap();
    assert_eq!(plan.execution.len(), 2);
    assert!(plan.execution.values().all(|origin| origin == host));

    overlay(
        &root,
        "system.xml",
        r#"computing="computer""#,
        r#"computing="missing""#,
        &mut edits,
    );
    let invalid = resolution::resolve_with(&source, &edits).unwrap();
    assert!(
        invalid
            .require_valid()
            .unwrap_err()
            .contains("has no Computing capability named missing")
    );
    assert!(Plan::resolve(&invalid, 2_000_000).execution.is_empty());

    let computing = root
        .definitions
        .keys()
        .find(|path| path.ends_with("electronics/components/computing/component.xml"))
        .unwrap();
    let error = session
        .apply(computing, &[Edit::Remove(selected.computing)])
        .unwrap_err();
    assert!(
        error.contains("System Host electronics/computing.computer"),
        "{error}"
    );
}

#[test]
fn system_execution_assignments_are_rejected_even_without_a_host_selection() {
    let root = resolution::resolve(fixture()).unwrap();
    let mut edits = Overlay::new();
    for host in [ROVER_HOST, ""] {
        let source = root.root().source().replace(ROVER_HOST, host).replace(
            "</system>",
            r#"<assign requirement="self.driver" provider="electronics/computing.host"/></system>"#,
        );
        let system = root.root().replace_source(&source).unwrap();
        edits.insert(root.entry.clone(), Arc::new(system));
        let resolved = resolution::resolve_with(fixture(), &edits).unwrap();
        let error = resolved.require_valid().unwrap_err();
        assert!(
            error.contains("Execution uses the System Host. Remove the execution assignment."),
            "{error}"
        );
    }
}

#[test]
fn removing_a_nested_computing_occurrence_requires_repairing_the_system_host() {
    use phoxal::model::identity::ObjectId;
    use phoxal_tooling::source::Edit;

    let mut session = phoxal_project::DocumentSession::open(fixture()).unwrap();
    let electronics = session
        .files()
        .keys()
        .find(|path| path.ends_with("components/electronics/component.xml"))
        .unwrap()
        .clone();
    let original = session.files()[&electronics].document.digest();
    let error = session
        .apply(
            &electronics,
            &[
                Edit::Remove(ObjectId::new("board_to_battery").unwrap()),
                Edit::Remove(ObjectId::new("computing").unwrap()),
            ],
        )
        .unwrap_err();
    assert!(
        error.contains("System Host electronics/computing.computer"),
        "{error}"
    );
    assert_eq!(session.files()[&electronics].document.digest(), original);
}

#[test]
fn scene_assignments_cannot_wire_independent_physical_occurrences() {
    let base = resolution::resolve(fixture().join("../passive-scene")).unwrap();
    let drive = "../rover/components/drive/component.xml";
    let electronics = "../rover/components/electronics/component.xml";
    let scene = format!(
        r#"<scene schema="1" uid="{}" name="No invisible wiring">
<include id="drive" ownership="external" path="{}"/>
<include id="electronics" ownership="external" path="{}" position="1 0 0"/>
<assign requirement="drive.execution" provider="electronics/computing.host"/>
</scene>"#,
        base.root().header().uid.as_ref().unwrap(),
        drive,
        electronics
    );
    let document = base.definitions[&base.entry]
        .document
        .replace_source(&scene)
        .unwrap();
    let edits = Overlay::from([(base.entry.clone(), Arc::new(document))]);
    let root = resolution::resolve_with(&base.entry, &edits).unwrap();
    let diagnostic = root.require_valid().unwrap_err();
    assert!(diagnostic.contains("element is illegal in this owner"));
    let standalone = scene
        .replace(
            &format!(r#"<include id="drive" ownership="external" path="{drive}"/>"#),
            "",
        )
        .replace(
            r#"<assign requirement="drive.execution" provider="electronics/computing.host"/>"#,
            "",
        );
    let mut edits = edits;
    edits.insert(
        base.entry.clone(),
        Arc::new(
            root.definitions[&base.entry]
                .document
                .replace_source(&standalone)
                .unwrap(),
        ),
    );
    let root = resolution::resolve_with(&base.entry, &edits).unwrap();
    root.require_valid().unwrap();
    Plan::resolve(&root, 2_000_000).require_valid().unwrap();
}
#[test]
fn due_callback_capacity_is_independent_of_memory_slots_and_instruction_capacity() {
    let root = resolution::resolve(fixture()).unwrap();
    let mut edits = Overlay::new();
    overlay(
        &root,
        "components/battery/component.xml",
        "max_w=\"60\"",
        "max_w=\"10000\"",
        &mut edits,
    );
    let entry = root.entry.clone();
    let document = &root.definitions[&entry].document;
    let extra = (0..31)
        .map(|index| format!(r#"<include id="extra_{index}" ownership="owned" path="components/drive/component.xml"/>"#))
        .collect::<String>();
    edits.insert(
        entry,
        Arc::new(
            document
                .replace_source(
                    &document
                        .source()
                        .replace("</system>", &format!("{extra}</system>")),
                )
                .unwrap(),
        ),
    );
    let plan = plan(&edits);
    assert_eq!(plan.drivers.len(), 33);
    assert_eq!(plan.issues.len(), 1, "{:?}", plan.issues);
    assert!(matches!(
        plan.issues[0].kind,
        phoxal_tooling::resources::IssueKind::ComputingCapacity(_)
    ));
}
#[test]
fn legacy_power_assignments_are_invalid_in_schema_one() {
    let source = r#"<component schema="1" uid="uid://mmjljon26etxb7l5y4yhc2n7um" name="Old">
        <battery id="cell" capacity_j="100" max_w="10" voltage="12"/>
        <assign requirement="self.physical_power" provider="cell.output"/>
        <provider id="output" kind="power" target="cell.output"/>
    </component>"#;
    let doc = phoxal_tooling::source::SourceDocument::parse(source).unwrap();
    assert_eq!(doc.issues().len(), 2);
}

#[test]
fn board_profile_and_driver_limits_fail_at_the_real_owner() {
    let root = resolution::resolve(fixture()).unwrap();
    for (suffix, from, to, expected) in [
        (
            "components/computing/component.xml",
            "phoxal.virtual.v1",
            "unqualified.board",
            "Unsupported virtual Board Profile",
        ),
        (
            "components/drive/component.xml",
            "tick_ns=\"10000000\"",
            "tick_ns=\"3000000\"",
            "positive multiple",
        ),
        (
            "components/drive/component.xml",
            "fuel_per_callback=\"100000\"",
            "fuel_per_callback=\"4294967296\"",
            "representable callback/tick fuel",
        ),
    ] {
        let mut edits = Overlay::new();
        overlay(&root, suffix, from, to, &mut edits);
        let p = plan(&edits);
        let error = p.require_valid().unwrap_err();
        assert!(error.contains(expected), "expected {expected}: {error}");
        assert!(p.issues.iter().all(|i| i.source.is_absolute()));
    }
}

#[test]
fn system_host_must_name_an_integrated_component() {
    let root = resolution::resolve(fixture()).unwrap();
    let mut edits = Overlay::new();
    overlay(
        &root,
        "system.xml",
        r#"component="electronics/computing""#,
        r#"component="left/computing""#,
        &mut edits,
    );
    let invalid = resolution::resolve_with(fixture(), &edits).unwrap();
    assert!(
        invalid
            .require_valid()
            .unwrap_err()
            .contains("The System Host path left/computing must name an integrated Component")
    );
}
#[test]
fn reusing_computing_source_creates_distinct_origins_without_copying_source() {
    let root = resolution::resolve(fixture()).unwrap();
    let mut edits = Overlay::new();
    overlay(
        &root,
        "system.xml",
        "</system>",
        r#"<include id="computing2" ownership="owned" path="components/electronics/components/computing/component.xml"/></system>"#,
        &mut edits,
    );
    let p = plan(&edits);
    p.require_valid().unwrap();
    assert_eq!(p.computing.len(), 2);
    assert_eq!(p.batteries.len(), 1);
    assert_eq!(p.used_w.len(), 1);
    assert_eq!(
        p.demand_w
            .iter()
            .filter(|(c, _)| matches!(c, Consumer::Computing(_)))
            .map(|(_, w)| w)
            .sum::<f64>(),
        3.0
    );
    assert!(p.demand_w.iter().any(|(consumer, watts)| {
        matches!(consumer, Consumer::Computing(origin) if origin.scope[0].as_str() == "computing2")
            && (*watts - 0.25).abs() < 1e-9
    }));
}

#[test]
fn peak_warning_names_the_sole_battery_and_multiple_batteries_block_a_system() {
    let base = resolution::resolve(fixture()).unwrap();
    let mut edits = Overlay::new();
    overlay(
        &base,
        "electronics/components/battery/component.xml",
        "max_w=\"60\"",
        "max_w=\"25\"",
        &mut edits,
    );
    let sole = plan(&edits);
    sole.require_valid().unwrap();
    assert_eq!(sole.batteries.len(), 1);
    let issues = sole
        .warnings
        .iter()
        .filter(|i| {
            matches!(
                i.kind,
                phoxal_tooling::resources::IssueKind::BatteryCapacity(_)
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(issues.len(), 1);
    assert!(
        matches!(&issues[0].kind,phoxal_tooling::resources::IssueKind::BatteryCapacity(id) if id.as_str()=="cell")
    );
    assert!(
        issues[0]
            .source
            .ends_with("electronics/components/battery/component.xml")
    );
    overlay(
        &base,
        "electronics/components/battery/component.xml",
        "</component>",
        r#"<battery id="reserve" body="case" capacity_j="72000" initial_j="72000" max_w="60" voltage="12"/></component>"#,
        &mut edits,
    );
    let ambiguous = plan(&edits);
    assert_eq!(ambiguous.batteries.len(), 2);
    assert!(ambiguous.issues.iter().any(|issue| {
        issue.kind == phoxal_tooling::resources::IssueKind::PowerSelection
            && issue.scope.is_empty()
            && issue.source == base.entry
            && issue.message.contains("only one modeled Battery")
    }));
    assert!(ambiguous.power.is_empty());
    assert!(ambiguous.system_power.is_empty());
    assert!(ambiguous.external_power.is_empty());
}

#[test]
fn a_component_battery_cannot_power_independent_scene_peers() {
    let base = resolution::resolve(fixture().join("../passive-scene")).unwrap();
    let scene = format!(
        r#"<scene schema="1" uid="{}" name="Independent">
        <include id="source" ownership="external" path="../rover/components/electronics/component.xml"/>
        <include id="peer" ownership="external" path="../rover/components/drive/component.xml"/>
    </scene>"#,
        base.root().header().uid.as_ref().unwrap()
    );
    let doc = base.root().replace_source(&scene).unwrap();
    let edits = Overlay::from([(base.entry.clone(), Arc::new(doc))]);
    let root = resolution::resolve_with(&base.entry, &edits).unwrap();
    root.require_valid().unwrap();
    let plan = Plan::resolve(&root, 2_000_000);
    assert!(plan.external_power.is_empty());
    assert!(
        plan.system_power
            .keys()
            .all(|scope| scope[0].as_str() == "source")
    );
    assert!(plan.issues.iter().any(|issue| matches!(
        issue.kind,
        phoxal_tooling::resources::IssueKind::PhysicalPower
    )));
}

#[test]
fn configurable_packs_keep_independent_system_energy_and_shared_source_unchanged() {
    use phoxal::model::identity::{DefinitionUid, InstanceId};
    use phoxal_tooling::source::{BATTERY_CAPACITY_PARAMETER, BATTERY_CHARGE_PARAMETER, Edit};
    let folder = tempfile::tempdir().unwrap();
    let entry = folder.path().join("main.system.xml");
    let relative = "pack/component.xml";
    let pack = folder.path().join(relative);
    std::fs::create_dir(pack.parent().unwrap()).unwrap();
    std::fs::copy(
        crate::test_data::path(
            "library/components/power-and-safety/battery-pack-12v/component.xml",
        ),
        &pack,
    )
    .unwrap();
    let before = std::fs::read_to_string(&pack).unwrap();
    let uid = |id| DefinitionUid::from_bytes([id; 16]).unwrap();
    let system = |id, name| {
        format!(
            r#"<system schema="1" uid="{}" name="{name}"><include id="pack" ownership="external" path="{relative}"/></system>"#,
            uid(id),
        )
    };
    let original = system(77, "Main");
    std::fs::write(&entry, &original).unwrap();
    std::fs::write(folder.path().join("spare.system.xml"), system(78, "Spare")).unwrap();
    let scene = folder.path().join("scene.xml");
    std::fs::write(
        &scene,
        format!(
            r#"<scene schema="1" uid="{}" name="Independent packs">
        <include id="main" ownership="owned" path="main.system.xml"/>
        <include id="spare" ownership="owned" path="spare.system.xml" position="1 0 0"/>
        </scene>"#,
            uid(79),
        ),
    )
    .unwrap();
    let mut session = phoxal_project::DocumentSession::open(&entry).unwrap();
    let entry = session.entry.clone();
    let parameter = |name: &str, value: &str| Edit::SetOccurrenceParameter {
        child: InstanceId::new("pack").unwrap(),
        name: name.into(),
        value: Some(value.into()),
    };
    session
        .apply(
            &entry,
            &[
                parameter(BATTERY_CHARGE_PARAMETER, "0.25"),
                parameter(BATTERY_CAPACITY_PARAMETER, "36000"),
            ],
        )
        .unwrap();
    session.undo().unwrap();
    assert_eq!(session.root().source(), original);
    session.redo().unwrap();
    session.save().unwrap();
    let root = resolution::resolve(&scene).unwrap();
    root.require_valid().unwrap();
    let plan = Plan::resolve(&root, 2_000_000);
    plan.require_valid().unwrap();
    let active = &plan.system_power[&vec![InstanceId::new("main").unwrap()]];
    let spare = &plan.system_power[&vec![InstanceId::new("spare").unwrap()]];
    assert_eq!(active.scope[0].as_str(), "main");
    assert_eq!(spare.scope[0].as_str(), "spare");
    assert_eq!(plan.batteries[active].initial_j, 9_000.);
    assert_eq!(plan.batteries[active].capacity_j, 36_000.);
    assert_eq!(plan.batteries[spare].initial_j, 72_000.);
    assert_eq!(std::fs::read_to_string(&pack).unwrap(), before);
}

#[test]
fn a_battery_disabled_for_standalone_power_still_supplies_its_system() {
    let root = resolution::resolve(fixture()).unwrap();
    let mut edits = Overlay::new();
    let battery = "components/electronics/components/battery/component.xml";
    overlay(
        &root,
        battery,
        "</component>",
        r#"<power inherit="true"/></component>"#,
        &mut edits,
    );
    let standalone = resolution::resolve_with(fixture().join(battery), &edits).unwrap();
    standalone.require_valid().unwrap();
    let standalone = Plan::resolve(&standalone, 2_000_000);
    standalone.require_valid().unwrap();
    assert_eq!(standalone.batteries.len(), 1);
    assert!(!standalone.has_modeled_power(&[]));
    assert!(standalone.external_power.is_empty());

    let resolved = plan(&edits);
    resolved.require_valid().unwrap();
    let supply = &resolved.system_power[&Vec::new()];
    assert!(resolved.power.values().all(|origin| origin == supply));
    assert_eq!(resolved.batteries.len(), 1);
    assert_eq!(resolved.power.len(), 3);
    assert!(resolved.external_power.is_empty());
}
