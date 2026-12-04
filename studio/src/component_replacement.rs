//! Preserve authored occurrence contracts when retargeting a Component.

use crate::{
    assembly::{Address, Graph},
    resolution::{DefinitionSource, ResolvedRoot},
    resources::{Origin, virtual_profile},
    source::{
        Assembly, Attachment, Controller, Definition, DefinitionOrigin, DesignSetting, Edit,
        Endpoint, Kind, Primary, ProgramSetting, Reference, RelativeOccurrencePath, ResourceTarget,
        SimulationProvider, SourceDocument,
    },
};
use phoxal::model::identity::{InstanceId, ObjectId, SourceDigest};
use std::{
    collections::{BTreeMap, BTreeSet},
    mem::discriminant,
    path::PathBuf,
};

pub(crate) struct Target {
    pub(crate) path: PathBuf,
    pub(crate) revision: SourceDigest,
}

pub(crate) struct DesignMeasurement {
    pub(crate) program: ObjectId,
    pub(crate) name: String,
    pub(crate) metres: f64,
}

#[derive(Clone)]
pub(crate) enum Candidates {
    Any,
    EditableCopy(DefinitionOrigin),
    RequiresNamedMounts,
}

pub(crate) fn candidates(root: &ResolvedRoot, child: &InstanceId) -> Candidates {
    let Definition::Assembly(system) = root.root().definition() else {
        return Candidates::RequiresNamedMounts;
    };
    if !system
        .integration
        .attachments
        .iter()
        .any(|attachment| solid_endpoints(attachment, child).next().is_some())
    {
        return Candidates::Any;
    }
    let installed =
        system.integration.children.iter().any(|include| {
            &include.id == child && matches!(include.reference, Reference::Library(_))
        });
    if installed
        && let Some(source) = root
            .occurrences
            .iter()
            .find(|occurrence| occurrence.path.instances == std::slice::from_ref(child))
    {
        let header = root.definitions[&source.source].document.header();
        return Candidates::EditableCopy(DefinitionOrigin {
            uid: source.definition.clone(),
            version: header.version.clone(),
        });
    }
    Candidates::RequiresNamedMounts
}

pub(crate) fn edit(
    owner: &SourceDocument,
    child: &InstanceId,
    reference: Reference,
) -> Result<Edit, String> {
    if owner.kind() != Kind::System {
        return Err("Choose a direct Component in the editable System.".into());
    }
    let mut occurrence = owner
        .definition()
        .children()
        .iter()
        .find(|include| &include.id == child)
        .cloned()
        .ok_or_else(|| format!("The System has no direct Component named {child}."))?;
    occurrence.reference = reference;
    occurrence.expected_uid = None;
    occurrence.package_entry = None;
    Ok(Edit::ReplaceInclude(occurrence))
}

pub(crate) fn validate(
    current: &ResolvedRoot,
    replacement: &ResolvedRoot,
    graph: &Graph,
    child: &InstanceId,
    target: &Target,
    measurements: Option<&mut Vec<DesignMeasurement>>,
) -> Result<bool, String> {
    current.require_valid()?;
    replacement.require_valid()?;
    let resolved = replacement
        .occurrences
        .iter()
        .find(|occurrence| occurrence.path.instances.as_slice() == std::slice::from_ref(child))
        .filter(|occurrence| occurrence.source == target.path);
    if resolved.is_none_or(|occurrence| {
        replacement.definitions[&occurrence.source]
            .document
            .digest()
            != target.revision
    }) {
        return Err("The replacement source changed. Review the exact Component again.".into());
    }
    let Definition::Assembly(system) = current.root().definition() else {
        return Err("Choose a direct Component in the editable System.".into());
    };
    let Definition::Assembly(candidate) = replacement.root().definition() else {
        return Err("The replacement has no owning System.".into());
    };
    let previous = supported_subtree(current, child)?;
    let incoming = supported_subtree(replacement, child)?;
    let requires_virtual_software = previous
        .values()
        .chain(incoming.values())
        .any(|component| component.integration.driver.is_some());
    if requires_virtual_software {
        require_virtual_host(current, replacement, child)?;
        require_virtual_contract(system, candidate, child)?;
        require_simulation_mappings(&previous, &incoming)?;
    } else {
        require_passive_contract(system, child)?;
        require_passive_contract(candidate, child)?;
    }
    if matches!(&candidate.primary, Some(Primary::Child(primary)) if primary == child) {
        graph.primary(&[]).map_err(|error| {
            format!("The replacement must preserve the System primary through {child}. {error}")
        })?;
    }
    graph.require_valid()?;
    require_design_settings(system, graph, child, None)?;
    require_design_settings(candidate, graph, child, measurements)?;
    Ok(requires_virtual_software)
}

/// Direct Solid endpoints identify a particular design, unlike published Mounts.
/// A Library derivative may retain those endpoints when their geometry and poses are verified.
pub(crate) fn retained_solid_endpoints(
    current: &ResolvedRoot,
    replacement: &ResolvedRoot,
    child: &InstanceId,
) -> Result<BTreeSet<Address>, String> {
    let Definition::Assembly(system) = current.root().definition() else {
        return Err("Choose a direct Component in the editable System.".into());
    };
    let Definition::Assembly(candidate) = replacement.root().definition() else {
        return Err("The replacement has no owning System.".into());
    };
    let selection = candidates(current, child);
    let derivative = if let Candidates::EditableCopy(origin) = selection {
        replacement
            .occurrences
            .iter()
            .find(|occurrence| occurrence.path.instances == std::slice::from_ref(child))
            .is_some_and(|after| {
                after.source_editable
                    && replacement.definitions[&after.source]
                        .document
                        .header()
                        .origin
                        .as_ref()
                        == Some(&origin)
            })
    } else {
        false
    };
    let mut solids = BTreeSet::new();
    for attachment in &system.integration.attachments {
        for (endpoint, path, solid) in solid_endpoints(attachment, child) {
            if !derivative {
                return Err(format!(
                    "Attachment {} connects directly to {endpoint}. Choose an editable copy of the installed Library Component or connect through named Mounts.",
                    attachment.id
                ));
            }
            if !candidate.integration.attachments.contains(attachment) {
                return Err(format!(
                    "Keep attachment {} unchanged when replacing {child} through a Solid endpoint.",
                    attachment.id
                ));
            }
            solids.insert(Address {
                scope: path.to_vec(),
                object: solid.clone(),
            });
        }
    }
    Ok(solids)
}

fn solid_endpoints<'a>(
    attachment: &'a Attachment,
    child: &'a InstanceId,
) -> impl Iterator<Item = (&'a Endpoint, &'a [InstanceId], &'a ObjectId)> {
    [&attachment.a, &attachment.b]
        .into_iter()
        .filter_map(|endpoint| match endpoint {
            Endpoint::Body { path, solid } if path.first() == Some(child) => {
                Some((endpoint, path.as_slice(), solid))
            }
            _ => None,
        })
}

type Subtree<'a> = BTreeMap<&'a [InstanceId], &'a Assembly>;

fn supported_subtree<'a>(
    root: &'a ResolvedRoot,
    child: &InstanceId,
) -> Result<Subtree<'a>, String> {
    let mut components = BTreeMap::new();
    for occurrence in &root.occurrences {
        if occurrence.path.instances.first() != Some(child) {
            continue;
        }
        let document = &root.definitions[&occurrence.source].document;
        let Definition::Assembly(component) = document.definition() else {
            return Err(format!("{child} must resolve to a Component."));
        };
        if document.kind() != Kind::Component || !supported(component) {
            return Err(format!(
                "{child} includes {} with a hardware or software contract. This replacement supports passive Components and eligible Virtual Host Drivers.",
                document.header().name
            ));
        }
        components.insert(occurrence.path.instances.as_slice(), component.as_ref());
    }
    (!components.is_empty())
        .then_some(components)
        .ok_or_else(|| format!("The System has no resolved Component named {child}."))
}

fn supported(component: &Assembly) -> bool {
    let integration = &component.integration;
    !component.has_physical_connectivity()
        && integration.requirements.is_empty()
        && integration.providers.is_empty()
        && integration.assignments.is_empty()
        && component.batteries.is_empty()
        && component.computing.is_empty()
        && component.charge_ports.is_empty()
        && integration.driver.as_ref().map_or_else(
            || has_only_passive_geometry(component),
            |driver| driver.hardware_requirements.is_empty(),
        )
}

fn has_only_passive_geometry(component: &Assembly) -> bool {
    component.contact_sensors.is_empty()
        && component.perception_sensors.is_empty()
        && component.imus.is_empty()
        && component.lights.is_empty()
        && component.vacuums.is_empty()
        && component.joints.iter().all(|joint| {
            joint.actuation.is_none() && joint.encoder.is_none() && joint.brake.is_none()
        })
        && component.simulation_mappings.is_empty()
}

fn require_virtual_host(
    current: &ResolvedRoot,
    replacement: &ResolvedRoot,
    child: &InstanceId,
) -> Result<(), String> {
    let (before, before_source) = virtual_host(current, child)?;
    let (after, after_source) = virtual_host(replacement, child)?;
    if before != after
        || before_source.path != after_source.path
        || before_source.document.digest() != after_source.document.digest()
    {
        return Err("Driver replacements must keep the same selected Virtual Host.".into());
    }
    Ok(())
}

fn virtual_host<'a>(
    root: &'a ResolvedRoot,
    child: &InstanceId,
) -> Result<(&'a Origin, &'a DefinitionSource), String> {
    let error =
        "Driver replacements require a selected Virtual Host outside the replaced Component.";
    let host = root
        .system_host(&[])
        .filter(|host| host.scope.first().is_some_and(|owner| owner != child))
        .ok_or(error)?;
    let occurrence = root
        .occurrences
        .iter()
        .find(|occurrence| occurrence.path.instances == host.scope)
        .ok_or(error)?;
    let source = &root.definitions[&occurrence.source];
    let Definition::Assembly(component) = source.document.definition() else {
        return Err(error.into());
    };
    if component.has_physical_connectivity()
        || !component.computing.iter().any(|computing| {
            computing.id == host.capability
                && computing.target.is_none()
                && virtual_profile(&computing.profile).is_ok()
        })
    {
        return Err(error.into());
    }
    Ok((host, source))
}

fn require_virtual_contract(
    current: &Assembly,
    replacement: &Assembly,
    child: &InstanceId,
) -> Result<(), String> {
    let uses_child = |target: &ResourceTarget| matches!(target, ResourceTarget::Child { child: owner, .. } if owner.first() == child);
    for system in [current, replacement] {
        if system.has_physical_connectivity()
            || system.integration.assignments.iter().any(|assignment| {
                uses_child(&assignment.requirement) || uses_child(&assignment.provider)
            })
        {
            return Err(
                "Driver replacement is available only for virtual software contracts.".into(),
            );
        }
        if matches!(&system.integration.controller, Some(Controller::Exports(exports)) if exports.iter().any(|export| export.target.owner.first() == child))
        {
            return Err(format!(
                "A public Controller export targets {child}. Choose a Component whose Driver ports are wired inside the System."
            ));
        }
    }

    let before = &current.integration;
    let after = &replacement.integration;
    for wire in &before.connections {
        if (wire.from.owner.first() == child || wire.to.owner.first() == child)
            && !after.connections.contains(wire)
        {
            return Err(format!(
                "The replacement must preserve connection {}.",
                wire.id
            ));
        }
    }
    for (owner, configuration) in &before.driver_configurations {
        if owner.first() == child && after.driver_configurations.get(owner) != Some(configuration) {
            return Err(format!(
                "The replacement must preserve the Driver configuration for {owner}."
            ));
        }
    }
    Ok(())
}

fn require_simulation_mappings(
    previous: &Subtree<'_>,
    incoming: &Subtree<'_>,
) -> Result<(), String> {
    for (scope, component) in previous {
        if component.integration.driver.is_none() {
            continue;
        }
        let path = RelativeOccurrencePath::from_instances(scope)
            .ok_or("The replaced Driver has no admitted Component path.")?;
        let target = incoming
            .get(scope)
            .filter(|target| target.integration.driver.is_some())
            .ok_or_else(|| format!("The replacement must preserve the Driver at {path}."))?;
        for mapping in &component.simulation_mappings {
            if !target.simulation_mappings.iter().any(|next| {
                next.port == mapping.port && same_provider(&mapping.provider, &next.provider)
            }) {
                return Err(format!(
                    "The replacement must preserve the {} simulation mapping for {path}.{}.",
                    mapping.provider.label(),
                    mapping.port,
                ));
            }
        }
    }
    Ok(())
}

fn same_provider(previous: &SimulationProvider, next: &SimulationProvider) -> bool {
    match (previous, next) {
        (
            SimulationProvider::Light {
                continuous: previous,
                ..
            },
            SimulationProvider::Light {
                continuous: next, ..
            },
        ) => previous == next,
        _ => discriminant(previous) == discriminant(next),
    }
}

fn require_passive_contract(system: &Assembly, child: &InstanceId) -> Result<(), String> {
    let integration = &system.integration;
    let used = integration.connections.iter().any(|connection| {
        connection.from.owner.first() == child || connection.to.owner.first() == child
    }) || matches!(&integration.controller, Some(Controller::Exports(exports)) if exports.iter().any(|export| export.target.owner.first() == child))
        || integration
            .driver_configurations
            .keys()
            .any(|owner| owner.first() == child)
        || integration
            .system_host
            .as_ref()
            .is_some_and(|host| host.component.first() == child);
    if used {
        return Err(format!(
            "The System uses {child} in a hardware or software contract. This replacement supports passive Components."
        ));
    }
    Ok(())
}

fn require_design_settings(
    system: &Assembly,
    graph: &Graph,
    child: &InstanceId,
    mut measurements: Option<&mut Vec<DesignMeasurement>>,
) -> Result<(), String> {
    for program in system.integration.programs() {
        for (name, setting) in &program.settings {
            let ProgramSetting::Design(design) = setting else {
                continue;
            };
            let uses_child = match design {
                DesignSetting::CadParameter { solid, .. }
                | DesignSetting::CylinderRadius { solid, .. } => solid.child() == Some(child),
                DesignSetting::OriginDistance { a, b }
                | DesignSetting::CylinderCenterDistance { a, b, .. } => {
                    a.child() == Some(child) || b.child() == Some(child)
                }
            };
            if !uses_child {
                continue;
            }
            let metres =
                phoxal_geometry::design_settings::resolve(graph, &[], design).map_err(|error| {
                    format!(
                        "The replacement must preserve {} {} setting {name}. {error}",
                        program.kind.name(),
                        program.id,
                    )
                })?;
            if let Some(measurements) = measurements.as_deref_mut() {
                measurements.push(DesignMeasurement {
                    program: program.id.clone(),
                    name: name.clone(),
                    metres,
                });
            }
        }
    }
    Ok(())
}
