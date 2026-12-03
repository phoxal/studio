//! Inert authoring checks for System-local programs and links.
use super::{Issue, Reader, Result, cad_parameter_name, collect};
use crate::{
    model::identity::{InstanceId, MAX_INSTANCE_DEPTH},
    source::{
        Connection, Controller, DesignSetting, Endpoint, Integration, PROGRAM_SETTING_VALUE_FIELDS,
        PortExport, PortPath, PortReference, Program, ProgramCode, ProgramKind, ProgramSetting,
        Reference, Scenario, ScenarioConnection, types::rust_identifier,
    },
};
use alloc::{
    collections::{BTreeMap, BTreeSet},
    format,
};

pub(super) fn entry(r: &Reader<'_>, element: usize) -> Result<String> {
    let entry = r.req(element, "entry")?;
    if entry.len() > 128 || !entry.split("::").all(rust_identifier) {
        return Err(r.error(
            element,
            Some("entry"),
            "use a public Rust type path such as Blinker or user::Blinker",
        ));
    }
    Ok(entry.into())
}

fn program(r: &Reader<'_>, element: usize, kind: ProgramKind) -> Result<Program> {
    let code = match kind {
        ProgramKind::Controller => ProgramCode::Controller(entry(r, element)?),
        ProgramKind::Behavior => ProgramCode::Behavior(
            match (r.attr(element, "path"), r.attr(element, "dependency")) {
                (Some(path), None) => Reference::External(path.into()),
                (None, Some(_)) => Reference::Library(r.instance(element, "dependency")?),
                _ => {
                    return Err(r.error(
                        element,
                        None,
                        "choose a Behavior definition path or Project Library dependency",
                    ));
                }
            },
        ),
    };
    let mut settings = BTreeMap::new();
    let mut size = 0_usize;
    for setting in r.children(element) {
        if r.0.elements()[setting].name() != "setting" {
            continue;
        }
        let name = r.req(setting, "name")?;
        size = size.saturating_add(
            r.0.elements()[setting]
                .attributes()
                .iter()
                .map(|attr| attr.value().len())
                .sum(),
        );
        if !rust_identifier(name) || name.len() > 64 || settings.contains_key(name) {
            return Err(r.error(
                setting,
                Some("name"),
                "use a unique Rust settings field name",
            ));
        }
        if settings.len() >= 64 || size > 4096 {
            return Err(r.error(setting, None, "settings exceed 64 fields or 4096 bytes"));
        }
        settings.insert(name.into(), setting_value(r, setting)?);
    }
    Ok(Program {
        kind,
        id: r.id(element, "id")?,
        code,
        settings,
        memory_bytes: r.integer(element, "memory_bytes", Some(131_072), true)?,
        fuel_per_callback: r.integer(element, "fuel_per_callback", Some(100_000), true)?,
    })
}

fn setting_value(r: &Reader<'_>, element: usize) -> Result<ProgramSetting> {
    let descendant = |field| {
        let endpoint = r.solid_endpoint(element, field)?;
        if matches!(&endpoint, Endpoint::Body { path, .. } if (1..=MAX_INSTANCE_DEPTH).contains(&path.len()))
        {
            Ok(endpoint)
        } else {
            Err(r.error(
                element,
                Some(field),
                "design settings require a Solid in a descendant Component",
            ))
        }
    };
    let region_name = |field, name: &str| {
        if name.trim().is_empty() || name.len() > 128 {
            return Err(r.error(
                element,
                Some(field),
                "use a collision cylinder region name of 1 to 128 bytes",
            ));
        }
        Ok(name.to_owned())
    };
    let fields = PROGRAM_SETTING_VALUE_FIELDS.map(|field| r.attr(element, field));
    let design = match fields {
        [Some(value), None, None, None, None, None, None, None, None] => {
            serde_json::from_str::<serde_json::Value>(value).map_err(|error| {
                r.error(element, Some("value"), &format!("expected a JSON value: {error}"))
            })?;
            return Ok(ProgramSetting::Literal(value.into()));
        }
        [None, Some(_), Some(name), None, None, None, None, None, None] => {
            if !cad_parameter_name(name) {
                return Err(r.error(element, Some("parameter"), "name a local CAD parameter"));
            }
            DesignSetting::CadParameter { solid: descendant("solid")?, name: name.into() }
        }
        [None, Some(_), None, Some("cylinder_radius"), None, None, region, None, None] => {
            DesignSetting::CylinderRadius {
                solid: descendant("solid")?,
                region: region.map(|name| region_name("region", name)).transpose()?,
            }
        }
        [None, None, None, Some("origin_distance"), Some(_), Some(_), None, None, None] => {
            DesignSetting::OriginDistance { a: descendant("a")?, b: descendant("b")? }
        }
        [None, None, None, Some("cylinder_center_distance"), Some(_), Some(_), None, Some(a), Some(b)] => {
            DesignSetting::CylinderCenterDistance {
                a: descendant("a")?,
                a_region: region_name("a_region", a)?,
                b: descendant("b")?,
                b_region: region_name("b_region", b)?,
            }
        }
        _ => return Err(r.error(element, None, "choose one setting source: JSON value, CAD parameter, cylinder radius, Solid origin distance, or collision cylinder center distance")),
    };
    Ok(ProgramSetting::Design(design))
}

pub(super) fn parse_scenario(r: &Reader<'_>, scenario: &mut Scenario, issues: &mut Vec<Issue>) {
    let mut ports = BTreeSet::new();
    let mut command_targets = BTreeSet::new();
    for element in r.children(0) {
        if r.0.elements()[element].name() != "connection" {
            continue;
        }
        let result = (|| {
            let id = r.id(element, "id")?;
            if r.attr(element, "confirmation").is_some() {
                return Err(r.error(
                    element,
                    Some("confirmation"),
                    "use the Controller's shared payload type for Scenario ports",
                ));
            }
            let from = r.req(element, "from")?.strip_prefix("scenario.");
            let to = r.req(element, "to")?.strip_prefix("scenario.");
            let (path, other, observes) = match (from, to) {
                (Some(path), None) => (path, "to", false),
                (None, Some(path)) => (path, "from", true),
                _ => {
                    return Err(r.error(
                        element,
                        None,
                        "connect one scenario.port to a Scene System port",
                    ));
                }
            };
            let scenario_port = PortPath::new(path)
                .ok_or_else(|| r.error(element, None, "use a named port after scenario."))?;
            let controller = PortReference::parse_with(r.req(element, other)?, |owner| {
                InstanceId::new(owner).ok()
            })
            .ok_or_else(|| {
                r.error(
                    element,
                    Some(other),
                    "use a Scene System occurrence and a named Controller port",
                )
            })?;
            if scenario.program.is_none() {
                return Err(r.error(
                    element,
                    None,
                    "a Scenario connection requires a Rust program",
                ));
            }
            if scenario.connections.len() >= phoxal::scenario::MAX_PUBLIC_CALLS {
                return Err(r.error(element, None, "too many Scenario connections"));
            }
            if ports.contains(&scenario_port)
                || (!observes && command_targets.contains(&controller))
            {
                return Err(r.error(
                    element,
                    None,
                    "connect each Scenario port and Controller command input once",
                ));
            }
            ports.insert(scenario_port.clone());
            if !observes {
                command_targets.insert(controller.clone());
            }
            Ok(ScenarioConnection {
                id,
                scenario_port,
                controller,
                observes,
            })
        })();
        collect(result, &mut scenario.connections, issues);
    }
}

fn system_reference(r: &Reader<'_>, element: usize, field: &str) -> Result<PortReference> {
    PortReference::parse(r.req(element, field)?).ok_or_else(|| {
        r.error(
            element,
            Some(field),
            "use a local owner and a named port, such as blinker.light.set or arm/shoulder.motor.set",
        )
    })
}

pub(super) fn parse(r: &Reader<'_>, integration: &mut Integration, issues: &mut Vec<Issue>) {
    let elements = r.children(0);
    let mut controller_element = None;
    for &element in &elements {
        let name = r.0.elements()[element].name();
        match name {
            "behavior" => collect(
                program(r, element, ProgramKind::Behavior),
                &mut integration.behaviors,
                issues,
            ),
            "controller" if integration.controller.is_some() => {
                issues.push(r.error(element, None, "a System owns one public Controller"));
            }
            "controller" => match controller(r, element) {
                Ok(controller) => {
                    integration.controller = Some(controller);
                    controller_element = Some(element);
                }
                Err(issue) => issues.push(issue),
            },
            _ => {}
        }
    }

    let behaviors = &integration.behaviors;
    let children = &integration.children;
    let controller_program = match &integration.controller {
        Some(Controller::Program(program)) => Some(program),
        _ => None,
    };
    let owns_port = |reference: &PortReference| {
        reference.owner.direct().is_some_and(|owner| {
            behaviors
                .iter()
                .chain(controller_program)
                .any(|program| program.id.as_str() == owner.as_str())
        }) || children
            .iter()
            .any(|child| &child.id == reference.owner.first())
    };
    if let (Some(Controller::Exports(exports)), Some(controller)) =
        (&integration.controller, controller_element)
    {
        for (export, element) in exports.iter().zip(r.children(controller)) {
            if !owns_port(&export.target) {
                issues.push(r.error(
                    element,
                    Some("target"),
                    &format!("Controller port {} must expose a local Behavior or Component port, found {}", export.port, export.target),
                ));
            }
        }
    }
    let mut receivers = BTreeSet::new();
    for element in elements {
        if r.0.elements()[element].name() != "connection" {
            continue;
        }
        let connection = (|| {
            let id = r.id(element, "id")?;
            let from = system_reference(r, element, "from")?;
            let to = system_reference(r, element, "to")?;
            for (field, reference) in [("from", &from), ("to", &to)] {
                if !owns_port(reference) {
                    return Err(r.error(
                        element,
                        Some(field),
                        &format!(
                            "{} must name a local Behavior, Controller, or Component occurrence",
                            reference.owner
                        ),
                    ));
                }
                if controller_program.is_some_and(|controller| {
                    reference
                        .owner
                        .direct()
                        .is_some_and(|owner| controller.id.as_str() == owner.as_str())
                        && reference.port.as_str().split('.').next() == Some("public")
                }) {
                    return Err(r.error(
                        element,
                        Some(field),
                        "connect this Controller's internal ports here; its public ports are for callers of the System",
                    ));
                }
            }
            if from == to {
                return Err(r.error(element, Some("to"), "connect distinct ports"));
            }
            if !receivers.insert(to.clone()) {
                return Err(r.error(element, Some("to"), "this input already has a producer"));
            }
            let confirmation = r
                .attr(element, "confirmation")
                .map(|value| {
                    value.parse::<u128>().map_err(|_| {
                        r.error(
                            element,
                            Some("confirmation"),
                            "expected the decimal revision from Phoxal's contract check",
                        )
                    })
                })
                .transpose()?;
            Ok(Connection {
                id,
                from,
                to,
                confirmation,
            })
        })();
        collect(connection, &mut integration.connections, issues);
    }
}

fn controller(r: &Reader<'_>, element: usize) -> Result<Controller> {
    let children = r.children(element);
    if r.attr(element, "entry").is_some() {
        if children
            .iter()
            .any(|&i| r.0.elements()[i].name() == "export_port")
        {
            return Err(r.error(
                element,
                None,
                "an executable Controller declares its public ports in Rust",
            ));
        }
        return program(r, element, ProgramKind::Controller).map(Controller::Program);
    }
    for field in ["id", "memory_bytes", "fuel_per_callback"] {
        if r.attr(element, field).is_some() {
            return Err(r.error(
                element,
                Some(field),
                "this field requires an executable Controller entry",
            ));
        }
    }
    let mut exports: Vec<PortExport> = Vec::new();
    for child in children {
        if r.0.elements()[child].name() != "export_port" {
            return Err(r.error(
                child,
                None,
                "a Controller without an entry only declares exported ports",
            ));
        }
        let port = PortPath::new(r.req(child, "port")?)
            .ok_or_else(|| r.error(child, Some("port"), "use a named public port"))?;
        let target = system_reference(r, child, "target")?;
        if exports.len() >= 64 {
            return Err(r.error(child, None, "a Controller supports up to 64 exported ports"));
        }
        if exports.iter().any(|export| {
            let existing = export.port.as_str();
            let new = port.as_str();
            existing == new
                || existing
                    .strip_prefix(new)
                    .is_some_and(|suffix| suffix.starts_with('.'))
                || new
                    .strip_prefix(existing)
                    .is_some_and(|suffix| suffix.starts_with('.'))
                || export.target == target
        }) {
            return Err(r.error(
                child,
                Some("port"),
                "export each public port and internal endpoint once",
            ));
        }
        exports.push(PortExport { port, target });
    }
    if exports.is_empty() {
        return Err(r.error(
            element,
            None,
            "declare an executable entry or at least one exported port",
        ));
    }
    Ok(Controller::Exports(exports))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        model::identity::ObjectId,
        source::{Edit, SourceDocument},
    };

    #[test]
    fn replacing_a_cylinder_binding_updates_and_removes_its_region_fields() {
        let document = SourceDocument::parse(
            r#"<system schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae" name="Drive">
<behavior id="motion" path="behavior.xml">
  <setting name="dimension" measure="cylinder_radius" solid="left.solid:wheel" region="Tread"/>
</behavior>
</system>"#,
        )
        .unwrap();
        let replace = |document: &SourceDocument, value| {
            let document = document
                .apply(&Edit::SetProgramSetting {
                    program: ObjectId::new("motion").unwrap(),
                    name: "dimension".into(),
                    value: Some(value),
                })
                .unwrap();
            assert!(document.is_valid(), "{:?}", document.issues());
            document
        };
        let expect = |document: &SourceDocument, expected| {
            assert_eq!(
                document.definition().integration().unwrap().behaviors[0].settings["dimension"],
                expected,
            );
        };
        let a = Endpoint::parse("left.solid:wheel").unwrap();
        let b = Endpoint::parse("right.solid:wheel").unwrap();
        let radius = ProgramSetting::Design(DesignSetting::CylinderRadius {
            solid: a.clone(),
            region: Some("Other & shoulder".into()),
        });
        let document = replace(&document, radius.clone());
        expect(&document, radius);
        let distance = ProgramSetting::Design(DesignSetting::CylinderCenterDistance {
            a,
            a_region: "Tread".into(),
            b,
            b_region: "Shoulder".into(),
        });
        let document = replace(&document, distance.clone());
        expect(&document, distance);
        let literal = ProgramSetting::Literal("0.373".into());
        let document = replace(&document, literal.clone());
        expect(&document, literal);
        assert!(!document.syntax().source().contains("region="));
    }
}
