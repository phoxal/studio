//! Compile System connections against the original Rust port declarations.
use super::{
    CargoOutput, CheckedInputs, cargo_metadata_on, generated_package, lease,
    linked_application_manifest,
    linux_environment::{CheckEnvironment, Profile},
    port_inventory_artifact::{Section, read_section},
    read_manifest, rust_field_path, workspace,
};
use crate::{
    resolution::{Occurrence, ResolvedRoot},
    resources::{Origin, Plan, Scope},
    source::{
        Controller, Definition, Driver, Kind, PortPath, PortReference, Program, ProgramKind,
        RelativeOccurrencePath,
    },
};
use phoxal::{model::identity::InstanceId, port::Direction};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write as _,
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};

const CONTRACTS: &str = include_str!("composition/contracts.rs");
pub(super) const RUNTIME: &str = include_str!("composition/runtime.rs");

mod compatibility;
mod inventory;
mod semantic;
pub(crate) use compatibility::compatible_inputs;
pub(crate) use inventory::{
    Inventory, Payload as CheckedPayload, PayloadShape, Port as CheckedPort,
    Setting as CheckedSetting, SettingShape,
};
pub(crate) use semantic::{
    ContractSource, PairDecision, PairDetails, PairMismatch, PairReview, review_pair,
};

pub(crate) struct CheckedSoftware {
    pub output: CargoOutput,
    pub inventory: Option<Result<Inventory, String>>,
    pub inputs: Option<CheckedInputs>,
}

impl CheckedSoftware {
    fn completed(
        output: CargoOutput,
        inventory: Option<Result<Inventory, String>>,
        inputs: Option<CheckedInputs>,
    ) -> Result<Option<Self>, String> {
        if inputs.as_ref().is_some_and(CheckedInputs::changed) {
            return Err("Rust inputs changed during validation. Validate again.".into());
        }
        Ok(Some(Self {
            output,
            inventory,
            inputs,
        }))
    }
}

enum CheckMode {
    Contracts,
    Studio { inventory: bool },
}

pub(super) fn rust_type_path(entry: &str) -> String {
    entry
        .split("::")
        .map(|part| format!("::r#{part}"))
        .collect()
}

pub(super) fn program_ports(entry: &str) -> String {
    format!("<{entry} as phoxal::behavior::Behavior>::Ports")
}

#[derive(Clone)]
pub(in crate::powered) struct Link {
    pub from: usize,
    pub output: PortPath,
    pub to: usize,
    pub input: PortPath,
    location: String,
    confirmation: Option<u128>,
    identity: String,
}

fn connection_identity(
    document: &crate::source::SourceDocument,
    link: &crate::source::Connection,
) -> String {
    format!(
        "{}:{}:{}:{}",
        document
            .header()
            .uid
            .as_ref()
            .expect("validated System identity"),
        link.id,
        link.from,
        link.to
    )
}

pub(super) struct ExternalPort {
    pub slot: usize,
    pub port: PortPath,
    pub id: String,
}

#[derive(Default)]
pub(crate) struct Routing {
    pub(super) links: Vec<Link>,
    pub(super) readers: Vec<ExternalPort>,
    pub(super) writers: Vec<ExternalPort>,
    pub(super) live_ports: Vec<(usize, Option<PortPath>)>,
}

struct ResolvedPort<'a> {
    scope: Scope,
    source: &'a Path,
    port: PortPath,
    owner: Owner<'a>,
}

enum Owner<'a> {
    Program(&'a Program),
    Component(&'a Driver),
}

fn endpoint<'a>(
    root: &'a ResolvedRoot,
    occurrence: &'a Occurrence,
    reference: &PortReference,
) -> Result<ResolvedPort<'a>, String> {
    let local = &root.definitions[&occurrence.source].document;
    let mut scope = occurrence.path.instances.clone();
    scope.extend(reference.owner.instances().cloned());
    if let Some(owner) = reference.owner.direct()
        && let Some(program) = local.definition().integration().and_then(|integration| {
            integration
                .programs()
                .find(|program| program.id.as_str() == owner.as_str())
        })
    {
        return Ok(ResolvedPort {
            scope,
            source: &occurrence.source,
            port: reference.port.clone(),
            owner: Owner::Program(program),
        });
    }
    let child = root
        .occurrences
        .iter()
        .find(|candidate| candidate.path.instances == scope)
        .ok_or_else(|| {
            format!(
                "{}: unresolved endpoint {reference}",
                occurrence.source.display()
            )
        })?;
    let document = &root.definitions[&child.source].document;
    let driver = document
        .definition()
        .integration()
        .filter(|_| document.kind() == Kind::Component)
        .and_then(|integration| integration.driver.as_ref())
        .ok_or_else(|| format!("{reference} requires a Component Driver"))?;
    Ok(ResolvedPort {
        scope,
        source: &child.source,
        port: reference.port.clone(),
        owner: Owner::Component(driver),
    })
}

fn public_port<'a>(
    root: &'a ResolvedRoot,
    occurrence: &'a Occurrence,
    port: &PortPath,
) -> Result<ResolvedPort<'a>, String> {
    match root.definitions[&occurrence.source]
        .document
        .definition()
        .integration()
        .and_then(|integration| integration.controller.as_ref())
    {
        Some(Controller::Program(controller)) => {
            let mut scope = occurrence.path.instances.clone();
            scope.push(InstanceId::new(controller.id.as_str()).map_err(|error| error.to_string())?);
            let port = PortPath::new(&format!("public.{port}"))
                .ok_or_else(|| format!("{port} exceeds the Controller port path limit"))?;
            Ok(ResolvedPort {
                scope,
                source: &occurrence.source,
                port,
                owner: Owner::Program(controller),
            })
        }
        Some(Controller::Exports(exports)) => {
            let export = exports
                .iter()
                .find(|export| export.port == *port)
                .ok_or_else(|| {
                    format!(
                        "{}: no public Controller port {port}",
                        occurrence.source.display()
                    )
                })?;
            endpoint(root, occurrence, &export.target)
        }
        None => Err(format!(
            "{}: {port} requires a public Controller",
            occurrence.source.display()
        )),
    }
}

pub(crate) struct LivePort {
    pub target: String,
    pub scope: Scope,
    pub path: String,
    pub contract: phoxal_host::management::hardware::PublicControllerPort,
}

pub(in crate::powered) fn live_catalog(
    root: &ResolvedRoot,
    hosts: &BTreeMap<Origin, crate::powered::Artifact>,
) -> Vec<LivePort> {
    use phoxal::port::Delivery;
    use phoxal_host::management::hardware::{
        ControllerDelivery, ControllerPortKind, PublicControllerPort,
    };

    let mut catalog = Vec::new();
    for occurrence in &root.occurrences {
        let Some(address) = RelativeOccurrencePath::from_instances(&occurrence.path.instances)
        else {
            continue;
        };
        let document = &root.definitions[&occurrence.source].document;
        let Some(integration) = document.definition().integration() else {
            continue;
        };
        let mut add = |name: &str, scope: &Scope, path: &str| {
            let Some((artifact, port)) = hosts.values().find_map(|host| {
                let port = host
                    .live_ports
                    .get(scope)?
                    .iter()
                    .find(|port| port.reference.port.as_str() == path)?;
                Some((host, port))
            }) else {
                return;
            };
            let kind = match (port.kind, port.direction) {
                ("Command", Direction::Input) => ControllerPortKind::Command,
                ("State", Direction::Output) => ControllerPortKind::State,
                ("Event", Direction::Output) => ControllerPortKind::Event,
                _ => return,
            };
            let delivery = match port.command_delivery {
                Some(Delivery::Command) => Some(ControllerDelivery::Discrete),
                Some(Delivery::Continuous) => Some(ControllerDelivery::Continuous),
                _ => None,
            };
            if kind == ControllerPortKind::Command {
                let Some(slot) = artifact
                    .slots
                    .iter()
                    .position(|slot| &slot.driver.scope == scope)
                else {
                    return;
                };
                if delivery.is_none()
                    || artifact
                        .local_links
                        .iter()
                        .any(|link| link.to == slot && link.input.as_str() == path)
                {
                    return;
                }
            }
            if matches!(
                port.payload.shape,
                PayloadShape::Camera { .. } | PayloadShape::Unknown
            ) {
                return;
            }
            catalog.push(LivePort {
                target: format!("{address}.{name}"),
                scope: scope.clone(),
                path: path.into(),
                contract: PublicControllerPort {
                    name: name.into(),
                    kind,
                    delivery,
                    payload: port.payload.shape.controller_schema(),
                },
            });
        };
        match &integration.controller {
            Some(Controller::Program(program)) => {
                let mut scope = occurrence.path.instances.clone();
                let Ok(id) = InstanceId::new(program.id.as_str()) else {
                    continue;
                };
                scope.push(id);
                for port in hosts
                    .values()
                    .filter_map(|host| host.live_ports.get(&scope))
                    .flatten()
                {
                    let path = port.reference.port.as_str();
                    if port.public
                        && let Some(name) = path.strip_prefix("public.")
                    {
                        add(name, &scope, path);
                    }
                }
            }
            Some(Controller::Exports(exports)) => {
                for export in exports {
                    if let Ok(endpoint) = public_port(root, occurrence, &export.port) {
                        add(
                            export.port.as_str(),
                            &endpoint.scope,
                            endpoint.port.as_str(),
                        );
                    }
                }
            }
            None if document.kind() == Kind::Component => {
                let Definition::Assembly(component) = document.definition() else {
                    continue;
                };
                for mapping in &component.simulation_mappings {
                    for port in hosts
                        .values()
                        .filter_map(|host| host.live_ports.get(&occurrence.path.instances))
                        .flatten()
                    {
                        if port.public && port.reference.port == mapping.port {
                            add(
                                mapping.port.as_str(),
                                &occurrence.path.instances,
                                mapping.port.as_str(),
                            );
                        }
                    }
                }
            }
            None => {}
        }
    }
    catalog
}

/// Captured destinations for the public links admitted by one Scenario.
pub(in crate::powered) fn scenario_ports(
    root: &ResolvedRoot,
) -> Result<BTreeMap<phoxal::model::identity::ObjectId, crate::powered::ScenarioPort>, String> {
    let Definition::Scenario(scenario) = root.root().definition() else {
        return Ok(BTreeMap::new());
    };
    scenario
        .connections
        .iter()
        .map(|connection| {
            let target = root.scene_controller(connection.controller.owner.as_str())?;
            let endpoint = public_port(root, target, &connection.controller.port)?;
            Ok((
                connection.id.clone(),
                crate::powered::ScenarioPort {
                    scope: endpoint.scope,
                    path: endpoint.port,
                    definition: target.definition.clone(),
                },
            ))
        })
        .collect()
}

fn mapped_endpoint(root: &ResolvedRoot, endpoint: &ResolvedPort<'_>, direction: Direction) -> bool {
    if !matches!(endpoint.owner, Owner::Component(_)) {
        return true;
    }
    matches!(
        root.definitions[endpoint.source].document.definition(),
        Definition::Assembly(component)
            if component.simulation_mappings.iter().any(|mapping| {
                mapping.port == endpoint.port
                    && mapping.provider.direction().is_none_or(|actual| actual == direction)
            })
    )
}

/// Resolve authored links to individual slots in the captured Hosts.
pub(in crate::powered) fn runtime_links(
    root: &ResolvedRoot,
    plan: &Plan,
    free: bool,
) -> Result<BTreeMap<Origin, Routing>, String> {
    let mut slots = BTreeMap::new();
    let mut counts = BTreeMap::<&Origin, usize>::new();
    for driver in &plan.drivers {
        if let Some(host) = plan.execution.get(&driver.scope) {
            let next = counts.entry(host).or_default();
            slots.insert(driver.scope.clone(), (host, *next));
            *next += 1;
        }
    }
    let mut hosts = BTreeMap::<Origin, Routing>::new();
    let mut inputs = BTreeSet::new();
    for occurrence in &root.occurrences {
        let document = &root.definitions[&occurrence.source].document;
        let Some(integration) = document.definition().integration() else {
            continue;
        };
        for connection in &integration.connections {
            let element = document.object_element(connection.id.as_str()).unwrap_or(0);
            let line = document.syntax().diagnostic(element, "").line;
            let location = format!(
                "{} to {} in {:?}:{line}",
                connection.from, connection.to, occurrence.source
            );
            let from = endpoint(root, occurrence, &connection.from)?;
            let to = endpoint(root, occurrence, &connection.to)?;
            if !inputs.insert((to.scope.clone(), to.port.clone())) {
                return Err(format!("{location} has a second producer for {}", to.port));
            }
            let (from_host, from_slot) = slots
                .get(&from.scope)
                .copied()
                .ok_or_else(|| format!("{location} needs an allocated source program"))?;
            let (to_host, to_slot) = slots
                .get(&to.scope)
                .copied()
                .ok_or_else(|| format!("{location} needs an allocated destination program"))?;
            if from_host != to_host {
                return Err(format!(
                    "{location} must use one System Host. The source uses {from_host} and the destination uses {to_host}."
                ));
            }
            for (endpoint, direction, label) in [
                (&from, Direction::Output, "output"),
                (&to, Direction::Input, "input"),
            ] {
                if !mapped_endpoint(root, endpoint, direction) {
                    return Err(format!(
                        "{location} needs a mapped Component {label} at {}",
                        endpoint.port
                    ));
                }
            }
            let links = &mut hosts.entry(from_host.clone()).or_default().links;
            if links.len() == 256 {
                return Err(format!("Host {from_host} exceeds 256 captured links"));
            }
            links.push(Link {
                from: from_slot,
                output: from.port,
                to: to_slot,
                input: to.port,
                location,
                confirmation: connection.confirmation,
                identity: connection_identity(document, connection),
            });
        }
    }
    if !free && let Definition::Scenario(scenario) = root.root().definition() {
        for connection in &scenario.connections {
            let occurrence = root.scene_controller(connection.controller.owner.as_str())?;
            let endpoint = public_port(root, occurrence, &connection.controller.port)?;
            let direction = if connection.observes {
                Direction::Output
            } else {
                Direction::Input
            };
            if !mapped_endpoint(root, &endpoint, direction) {
                return Err(format!(
                    "{} needs a mapped Component endpoint at {}",
                    connection.controller, endpoint.port
                ));
            }
            if !connection.observes
                && !inputs.insert((endpoint.scope.clone(), endpoint.port.clone()))
            {
                return Err(format!(
                    "{} has a second producer for {}",
                    connection.controller, endpoint.port
                ));
            }
            let &(host, slot) = slots.get(&endpoint.scope).ok_or_else(|| {
                format!("{} needs an allocated Controller", connection.controller)
            })?;
            let routes = hosts.entry(host.clone()).or_default();
            if routes.links.len() + routes.readers.len() + routes.writers.len() >= 256 {
                return Err(format!("Host {host} exceeds 256 captured links"));
            }
            let external = ExternalPort {
                slot,
                port: endpoint.port,
                id: connection.id.to_string(),
            };
            if connection.observes {
                routes.readers.push(external);
            } else {
                routes.writers.push(external);
            }
        }
    } else if root.root().kind().is_world() {
        for occurrence in &root.occurrences {
            let document = &root.definitions[&occurrence.source].document;
            let definition = document.definition();
            let Some(integration) = definition.integration() else {
                continue;
            };
            let Some(controller) = &integration.controller else {
                if root.definitions[&occurrence.source].document.kind() == Kind::Component
                    && let Definition::Assembly(component) = definition
                    && let Some(&(host, slot)) = slots.get(&occurrence.path.instances)
                {
                    let live = &mut hosts.entry(host.clone()).or_default().live_ports;
                    for mapping in &component.simulation_mappings {
                        let route = (slot, Some(mapping.port.clone()));
                        if !live.contains(&route) {
                            live.push(route);
                        }
                    }
                }
                continue;
            };
            match controller {
                Controller::Program(controller) => {
                    let mut scope = occurrence.path.instances.clone();
                    scope.push(
                        InstanceId::new(controller.id.as_str())
                            .map_err(|error| error.to_string())?,
                    );
                    if let Some(&(host, slot)) = slots.get(&scope) {
                        hosts
                            .entry(host.clone())
                            .or_default()
                            .live_ports
                            .push((slot, None));
                    }
                }
                Controller::Exports(exports) => {
                    for export in exports {
                        let endpoint = public_port(root, occurrence, &export.port)?;
                        if let Some(&(host, slot)) = slots.get(&endpoint.scope)
                            && (mapped_endpoint(root, &endpoint, Direction::Input)
                                || mapped_endpoint(root, &endpoint, Direction::Output))
                        {
                            hosts
                                .entry(host.clone())
                                .or_default()
                                .live_ports
                                .push((slot, Some(endpoint.port)));
                        }
                    }
                }
            }
        }
    }
    for routes in hosts.values_mut() {
        routes.live_ports.sort();
        routes.live_ports.dedup();
    }
    Ok(hosts)
}

pub(super) struct RuntimeInventory(Vec<inventory::Declaration<'static>>);

impl RuntimeInventory {
    pub(super) fn append(code: &mut String, types: &[Option<String>], routes: &Routing) -> Self {
        let declarations = types
            .iter()
            .enumerate()
            .filter_map(|(slot, ty)| {
                if !routes.live_ports.iter().any(|(index, _)| *index == slot) {
                    return None;
                }
                Some(inventory::Declaration {
                    owner: RelativeOccurrencePath::parse(&format!("slot-{slot}")).unwrap(),
                    rust_ports: ty.clone()?,
                    rust_program: None,
                    mappings: None,
                })
            })
            .collect::<Vec<_>>();
        if !declarations.is_empty() {
            inventory::append(code, &declarations);
        }
        Self(declarations)
    }

    pub(super) fn read(
        self,
        bytes: &[u8],
        drivers: &[crate::resources::DriverInstance],
    ) -> Result<BTreeMap<Scope, Vec<CheckedPort>>, String> {
        if self.0.is_empty() {
            return Ok(BTreeMap::new());
        }
        let section = super::port_inventory_artifact::read_executable_ports(bytes)?;
        let inventory = inventory::parse(&section, &self.0)?;
        let mut result = BTreeMap::<_, Vec<_>>::new();
        for port in inventory.ports {
            let slot = port
                .reference
                .owner
                .first()
                .as_str()
                .strip_prefix("slot-")
                .and_then(|index| index.parse::<usize>().ok())
                .and_then(|index| drivers.get(index))
                .ok_or("Unknown Controller slot in the captured Host.")?;
            result.entry(slot.scope.clone()).or_default().push(port);
        }
        Ok(result)
    }

    pub(super) fn retained(&self) -> bool {
        !self.0.is_empty()
    }
}

pub(super) fn public_contract(code: &mut String, ports: &str) {
    writeln!(
        code,
        "const _: fn(&{ports}) = |ports| {{
    fn require_public<T: phoxal::port::Ports>(_: &T) {{}}
    require_public(&ports.public);
}};"
    )
    .unwrap();
}

pub(super) fn runtime_contracts(code: &mut String, links: &[Link], ports: &[Option<String>]) {
    if links.is_empty() {
        return;
    }
    code.push_str(CONTRACTS);
    link_checks(code, "check_host_links", links, ports);
}

fn link_checks(code: &mut String, name: &str, links: &[Link], ports: &[Option<String>]) {
    let mut fan_out = BTreeSet::new();
    let mut checks = String::new();
    let used = links
        .iter()
        .flat_map(|link| [link.from, link.to])
        .collect::<BTreeSet<_>>();
    let declaration = |slot: usize| ports[slot].as_deref().expect("linked slot has typed ports");
    writeln!(code, "#[allow(dead_code)]\nfn {name}(").unwrap();
    for slot in used {
        writeln!(code, "slot_{slot}: &{},", declaration(slot)).unwrap();
    }
    code.push_str(") {\n");
    for link in links {
        let output = format!("&slot_{}{}", link.from, rust_field_path(&link.output));
        let input = format!("&slot_{}{}", link.to, rust_field_path(&link.input));
        let location = &link.location;
        if !fan_out.insert((link.from, &link.output)) {
            writeln!(code, "require_fan_out({output}); // {location:?}").unwrap();
        }
        let Some(confirmation) = link.confirmation else {
            writeln!(code, "connect({output}, {input}); // {location:?}").unwrap();
            continue;
        };
        writeln!(
            code,
            "connect_confirmed({output}, {input}); // {location:?}"
        )
        .unwrap();
        writeln!(
            checks,
            "const _: SemanticConfirmation<{confirmation}> = SemanticConfirmation::<{{ \
             confirmed_revision(<{} as phoxal::port::Ports>::PORTS, {:?}, \
             <{} as phoxal::port::Ports>::PORTS, {:?}, {:?}) \
             }}>; // {location:?}",
            declaration(link.from),
            link.output.as_str(),
            declaration(link.to),
            link.input.as_str(),
            link.identity
        )
        .unwrap();
    }
    code.push_str("}\n");
    code.push_str(&checks);
}

struct Dependencies {
    packages: BTreeMap<PathBuf, (String, workspace::Package)>,
}

impl Dependencies {
    fn add(&mut self, manifest: PathBuf) -> Result<&str, String> {
        let number = self.packages.len();
        let package = match self.packages.entry(manifest.clone()) {
            std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::btree_map::Entry::Vacant(entry) => {
                let authored = read_manifest(&manifest)?;
                let name = authored["package"]["name"].as_str().ok_or_else(|| {
                    format!("{} must define its own Cargo package", manifest.display())
                })?;
                entry.insert((
                    format!("program_{number}"),
                    workspace::Package {
                        manifest,
                        name: name.into(),
                    },
                ))
            }
        };
        Ok(&package.0)
    }

    fn ports(
        &mut self,
        root: &ResolvedRoot,
        endpoint: &ResolvedPort<'_>,
    ) -> Result<String, String> {
        match endpoint.owner {
            Owner::Program(program) => {
                let (manifest, entry) = root.program_code(endpoint.source, program)?;
                let alias = self.add(manifest)?;
                Ok(program_ports(&format!("{alias}{}", rust_type_path(entry))))
            }
            Owner::Component(driver) => {
                let manifest = manifest_in(endpoint.source, &driver.manifest)?;
                if !workspace::declared(&read_manifest(&manifest)?) {
                    return Err(format!(
                        "{}: {} requires a Driver workspace with a shared API",
                        endpoint.source.display(),
                        endpoint.port
                    ));
                }
                let alias = self.add(manifest)?;
                Ok(format!("{alias}::Ports"))
            }
        }
    }
}

pub(crate) fn scenario_application(
    root: &ResolvedRoot,
    entry: &Path,
) -> Result<(toml_edit::DocumentMut, String), String> {
    let Definition::Scenario(scenario) = root.root().definition() else {
        return Err("Scenario Rust compilation requires a Scenario document".into());
    };
    let mut dependencies = Dependencies {
        packages: BTreeMap::new(),
    };
    let mut code = String::from("fn main() -> std::io::Result<()> {\n");
    code.push_str("    let mut input = std::io::stdin().lock();\n    let mut setup = [0u8];\n    std::io::Read::read_exact(&mut input, &mut setup)?;\n    if setup != [0] { return Err(std::io::Error::other(\"unexpected Scenario VM startup byte\")); }\n");
    code.push_str(r#"
let mut application = phoxal::scenario::Application::new(
    test_program::__phoxal_scenario_instance, test_program::__phoxal_scenario_revision());
phoxal::native::serve(input, std::io::stdout().lock(), |bytes| {
    let invalid = |error| std::io::Error::new(std::io::ErrorKind::InvalidData, format!("{error:?}"));
    let request = phoxal::scenario::decode_request(bytes).map_err(invalid)?;
    phoxal::scenario::encode_reply(&application.invoke(&request)).map_err(invalid)
})
}
"#);
    if !scenario.connections.is_empty() {
        code.push_str(CONTRACTS);
    }
    for (index, link) in scenario.connections.iter().enumerate() {
        let target = root.scene_controller(link.controller.owner.as_str())?;
        let resolved = public_port(root, target, &link.controller.port)?;
        let declaration = dependencies.ports(root, &resolved)?;
        let authored = format!("scenario.{}", link.scenario_port);
        let scenario = format!("&scenario{}", rust_field_path(&link.scenario_port));
        let endpoint = format!("&controller{}", rust_field_path(&resolved.port));
        let expression = if link.observes {
            format!(
                "observe({endpoint}, {scenario}); // {} to {authored}",
                link.controller
            )
        } else {
            format!(
                "connect_command({scenario}, {endpoint}); // {authored} to {}",
                link.controller
            )
        };
        writeln!(
            code,
            "#[allow(dead_code)]\nfn connection_{index}(scenario: &test_program::__PhoxalScenarioPorts, controller: &{declaration}) {{\n    {expression}\n}}",
        )
        .unwrap();
    }
    let mut manifest = linked_application_manifest(
        "scenario",
        std::iter::once(("test_program", entry, None)).chain(
            dependencies
                .packages
                .iter()
                .map(|(path, (alias, package))| (alias.as_str(), path.as_path(), Some(package))),
        ),
        &super::program_bindings(root),
    )?;
    manifest["dependencies"]["phoxal"]["features"] =
        toml_edit::value(toml_edit::Array::from_iter(["std"]));
    Ok((manifest, code))
}

pub(super) fn manifest_in(source: &Path, relative: &str) -> Result<PathBuf, String> {
    let owner = source.parent().ok_or("Source has no package directory")?;
    let manifest = owner.join(relative);
    let resolved = manifest
        .canonicalize()
        .map_err(|error| format!("{}: {error}", manifest.display()))?;
    if !resolved.starts_with(owner) {
        return Err(format!(
            "{} must remain inside its owning source directory",
            manifest.display()
        ));
    }
    Ok(resolved)
}

fn check_system(
    root: &ResolvedRoot,
    occurrence: &Occurrence,
    assembly: &crate::source::Assembly,
    index: usize,
    dependencies: &mut Dependencies,
    code: &mut String,
    mut inventory: Option<&mut Vec<inventory::Declaration<'_>>>,
) -> Result<(), String> {
    let owner = &occurrence.source;
    let mut ports = BTreeMap::new();
    for program in assembly.integration.programs() {
        let (manifest, entry) = root.program_code(owner, program)?;
        let alias = dependencies.add(manifest)?;
        let entry = format!("{alias}{}", rust_type_path(entry));
        writeln!(code, "const _: fn() = || require_behavior::<{entry}>();").unwrap();
        super::settings::contract(code, &entry, program);
        if let Some(declarations) = &mut inventory {
            declarations.push(inventory::Declaration {
                owner: RelativeOccurrencePath::parse(program.id.as_str())
                    .expect("validated System program identity"),
                rust_ports: program_ports(&entry),
                rust_program: Some(entry.clone()),
                mappings: None,
            });
        }
        if program.kind == ProgramKind::Controller {
            public_contract(code, &program_ports(&entry));
        }
    }
    if let Some(Controller::Exports(exports)) = &assembly.integration.controller {
        for export in exports {
            let target = endpoint(root, occurrence, &export.target)?;
            let declaration = dependencies.ports(root, &target)?;
            let location = format!(
                "Controller port {} in {owner:?} must expose a Rust leaf port",
                export.port
            );
            writeln!(
                code,
                "const _: () = assert!(phoxal::port::endpoint_contract(<{declaration} as phoxal::port::Ports>::PORTS, {:?}).is_some(), {location:?});",
                target.port.as_str(),
            )
            .unwrap();
        }
    }

    let connections = system_connections(root, occurrence, assembly)?;
    for (_, from, to) in &connections {
        for endpoint in [from, to] {
            if ports.contains_key(&endpoint.scope) {
                continue;
            }
            let declaration = dependencies.ports(root, endpoint)?;
            ports.insert(endpoint.scope.clone(), declaration);
        }
    }

    let arguments = ports
        .keys()
        .enumerate()
        .map(|(index, owner)| (owner.clone(), index))
        .collect::<BTreeMap<_, _>>();
    let declarations = ports.into_values().map(Some).collect::<Vec<_>>();
    let document = &root.definitions[owner].document;
    let links = connections
        .into_iter()
        .map(|(connection, from, to)| {
            let (from_slot, to_slot) = (arguments[&from.scope], arguments[&to.scope]);
            system_link((owner, document), connection, from, to, from_slot, to_slot)
        })
        .collect::<Vec<_>>();
    link_checks(code, &format!("system_{index}"), &links, &declarations);
    Ok(())
}

fn driver_inventory<'a>(
    root: &'a ResolvedRoot,
    dependencies: &mut Dependencies,
    code: &mut String,
    mut inventory: Option<&mut Vec<inventory::Declaration<'a>>>,
) -> Result<bool, String> {
    let mut shared = BTreeMap::<&Path, Option<String>>::new();
    let mut has_contracts = false;
    for occurrence in &root.occurrences {
        let Some(owner) = RelativeOccurrencePath::from_instances(&occurrence.path.instances) else {
            continue;
        };
        let document = &root.definitions[&occurrence.source].document;
        let Definition::Assembly(component) = document.definition() else {
            continue;
        };
        let Some(driver) = component.integration.driver.as_ref() else {
            continue;
        };
        let mappings = &component.simulation_mappings;
        if mappings.is_empty() {
            continue;
        }
        let ports = match shared.entry(occurrence.source.as_path()) {
            std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::btree_map::Entry::Vacant(entry) => {
                let manifest = manifest_in(&occurrence.source, &driver.manifest)?;
                let authored = read_manifest(&manifest)?;
                let ports = if workspace::declared(&authored)
                    && authored["package"]["name"].as_str().is_some()
                {
                    let alias = dependencies.add(manifest)?;
                    let ports = format!("{alias}::Ports");
                    super::mapping::contracts(code, &ports, mappings);
                    Some(ports)
                } else {
                    None
                };
                entry.insert(ports)
            }
        };
        if let Some(ports) = ports {
            has_contracts = true;
            if let Some(declarations) = &mut inventory {
                declarations.push(inventory::Declaration {
                    owner,
                    rust_ports: ports.clone(),
                    rust_program: None,
                    mappings: Some(mappings),
                });
            }
        }
    }
    Ok(has_contracts)
}

type SystemConnection<'a> = (
    &'a crate::source::Connection,
    ResolvedPort<'a>,
    ResolvedPort<'a>,
);

fn system_connections<'a>(
    root: &'a ResolvedRoot,
    occurrence: &'a Occurrence,
    assembly: &'a crate::source::Assembly,
) -> Result<Vec<SystemConnection<'a>>, String> {
    assembly
        .integration
        .connections
        .iter()
        .map(|connection| {
            Ok((
                connection,
                endpoint(root, occurrence, &connection.from)?,
                endpoint(root, occurrence, &connection.to)?,
            ))
        })
        .collect()
}

fn system_link(
    (owner, document): (&Path, &crate::source::SourceDocument),
    connection: &crate::source::Connection,
    from: ResolvedPort<'_>,
    to: ResolvedPort<'_>,
    from_slot: usize,
    to_slot: usize,
) -> Link {
    let element = document.object_element(connection.id.as_str()).unwrap_or(0);
    let line = document.syntax().diagnostic(element, "").line;
    Link {
        from: from_slot,
        output: from.port,
        to: to_slot,
        input: to.port,
        location: format!(
            "{} to {} in {owner:?}:{line}",
            connection.from, connection.to
        ),
        confirmation: connection.confirmation,
        identity: connection_identity(document, connection),
    }
}

pub(super) fn physical_links(
    root: &ResolvedRoot,
    occurrence: &Occurrence,
    system: &crate::source::Assembly,
    slots: &BTreeMap<Scope, usize>,
) -> Result<Vec<Link>, String> {
    let document = &root.definitions[&occurrence.source].document;
    let connections = system_connections(root, occurrence, system)?;
    if connections.len() > 256 {
        return Err("The physical System exceeds 256 captured links".into());
    }
    let mut inputs = BTreeSet::new();
    connections
        .into_iter()
        .map(|(connection, from, to)| {
            if !inputs.insert((to.scope.clone(), to.port.clone())) {
                return Err(format!("{} has a second producer", connection.to));
            }
            let slot = |endpoint: &ResolvedPort<'_>, authored: &PortReference| {
                slots.get(&endpoint.scope).copied().ok_or_else(|| {
                    format!("{authored} needs a program on the selected physical Host")
                })
            };
            let from_slot = slot(&from, &connection.from)?;
            let to_slot = slot(&to, &connection.to)?;
            Ok(system_link(
                (&occurrence.source, document),
                connection,
                from,
                to,
                from_slot,
                to_slot,
            ))
        })
        .collect()
}

pub(super) fn physical_controller_exports(
    root: &ResolvedRoot,
    occurrence: &Occurrence,
    system: &crate::source::Assembly,
) -> Result<Vec<(PortPath, Scope, PortPath)>, String> {
    let Some(Controller::Exports(exports)) = &system.integration.controller else {
        return Ok(Vec::new());
    };
    exports
        .iter()
        .map(|export| {
            let target = public_port(root, occurrence, &export.port)?;
            Ok((export.port.clone(), target.scope, target.port))
        })
        .collect()
}

#[derive(Default)]
pub(super) struct SystemContract {
    pub(super) code: String,
    pub(super) packages: BTreeMap<PathBuf, (String, workspace::Package)>,
}

pub(super) fn system_contract(
    root: &ResolvedRoot,
    occurrence: &Occurrence,
    system: &crate::source::Assembly,
) -> Result<SystemContract, String> {
    let mut code = CONTRACTS.to_owned();
    let mut dependencies = Dependencies {
        packages: BTreeMap::new(),
    };
    check_system(
        root,
        occurrence,
        system,
        0,
        &mut dependencies,
        &mut code,
        None,
    )?;
    Ok(SystemContract {
        code,
        packages: dependencies.packages,
    })
}

pub(crate) fn check(
    root: &ResolvedRoot,
    cancel: &AtomicBool,
    progress: &dyn Fn(Option<crate::linux_setup::Stage>),
) -> Result<Option<CargoOutput>, String> {
    check_contracts(root, cancel, CheckMode::Contracts, Some(progress))
        .map(|checked| checked.map(|checked| checked.output))
}

pub(crate) fn check_with_inventory(
    root: &ResolvedRoot,
    cancel: &AtomicBool,
    progress: Option<&dyn Fn(Option<crate::linux_setup::Stage>)>,
) -> Result<Option<CheckedSoftware>, String> {
    check_contracts(
        root,
        cancel,
        CheckMode::Studio { inventory: true },
        progress,
    )
}

fn open_contract_builder(
    cancel: &AtomicBool,
    progress: Option<&dyn Fn(Option<crate::linux_setup::Stage>)>,
) -> Result<CheckEnvironment, String> {
    if let Some(progress) = progress {
        super::managed_check_readiness()?.prepare(cancel, |stage| progress(Some(stage)))?;
        progress(None);
    }
    CheckEnvironment::open(Profile::Virtual)
}

fn check_contracts(
    root: &ResolvedRoot,
    cancel: &AtomicBool,
    mode: CheckMode,
    progress: Option<&dyn Fn(Option<crate::linux_setup::Stage>)>,
) -> Result<Option<CheckedSoftware>, String> {
    let want_inventory = matches!(mode, CheckMode::Studio { inventory: true });
    root.require_valid()?;
    let systems = root
        .definitions
        .iter()
        .filter_map(
            |(source, definition)| match definition.document.definition() {
                Definition::Assembly(assembly)
                    if assembly.integration.programs().next().is_some()
                        || assembly.integration.controller.is_some()
                        || !assembly.integration.connections.is_empty() =>
                {
                    Some((source.as_path(), assembly.as_ref()))
                }
                _ => None,
            },
        )
        .collect::<Vec<_>>();
    let standalone = match root.root().definition() {
        Definition::Behavior { entry } => Some(entry.as_deref()),
        _ => None,
    };
    let has_system_contracts = !systems.is_empty();
    super::settings::check(root)?;
    let mut dependencies = Dependencies {
        packages: BTreeMap::new(),
    };
    let mut code = CONTRACTS.to_owned();
    let mut declarations = Vec::new();
    if let Some(entry) = standalone {
        let entry = entry.ok_or("The Behavior needs a public Rust entry.")?;
        let alias = dependencies.add(manifest_in(&root.entry, "Cargo.toml")?)?;
        let entry = format!("{alias}{}", rust_type_path(entry));
        writeln!(code, "const _: fn() = || require_behavior::<{entry}>();").unwrap();
        if want_inventory {
            declarations.push(inventory::Declaration {
                owner: RelativeOccurrencePath::parse("behavior").expect("valid standalone owner"),
                rust_ports: program_ports(&entry),
                rust_program: Some(entry),
                mappings: None,
            });
        }
    }
    for (index, (source, system)) in systems.into_iter().enumerate() {
        let occurrence = root
            .occurrences
            .iter()
            .find(|occurrence| occurrence.source == source)
            .ok_or_else(|| format!("{} has no resolved occurrence", source.display()))?;
        check_system(
            root,
            occurrence,
            system,
            index,
            &mut dependencies,
            &mut code,
            (want_inventory && source == root.entry).then_some(&mut declarations),
        )?;
    }
    let has_driver_contracts = matches!(mode, CheckMode::Studio { .. })
        && root.root().kind() == Kind::System
        && driver_inventory(
            root,
            &mut dependencies,
            &mut code,
            want_inventory.then_some(&mut declarations),
        )?;
    if !has_system_contracts && !has_driver_contracts && standalone.is_none() {
        return Ok(None);
    }
    let capture_inventory = !declarations.is_empty();
    if capture_inventory {
        inventory::append(&mut code, &declarations);
    }

    let environment = open_contract_builder(cancel, progress)?;
    let check_lease = lease(cancel)?;
    let mut manifest = linked_application_manifest(
        "system_ports",
        dependencies
            .packages
            .iter()
            .map(|(path, (alias, package))| (alias.as_str(), path.as_path(), Some(package))),
        &super::ProgramBindings::for_source(&root.entry),
    )?;
    manifest["dependencies"]["phoxal"]
        .as_table_like_mut()
        .unwrap()
        .remove("features");
    if capture_inventory {
        manifest["lib"]["crate-type"] = toml_edit::value(toml_edit::Array::from_iter(["rlib"]));
        manifest["profile"]["release"]["lto"] = toml_edit::value(false);
    }
    let (directory, library) = generated_package("system_ports", manifest, &code)?;
    let (output, _) = cargo_metadata_on(&directory, Some(environment.cargo_target()), cancel)?;
    if !output.success {
        return CheckedSoftware::completed(output, None, None);
    }
    if output.truncated {
        return Err(
            "Cargo metadata exceeded its output limit. Rust inputs could not be verified.".into(),
        );
    }
    let metadata = serde_json::from_slice(&output.stdout)
        .map_err(|error| format!("Could not read Cargo metadata for validation: {error}"))?;
    super::resolved_sdk(&metadata)?;
    let inputs = CheckedInputs::capture(&metadata)?;
    let cache = crate::bindings::artifact_directory()?.join("software-checks");
    let builder = environment.prepare(&metadata, &cache, cancel)?;
    if capture_inventory {
        match builder.object(&directory, &library, "", &inputs, &cache, cancel) {
            Ok(result) if result.output.success => {
                return CheckedSoftware::completed(
                    result.output,
                    Some(
                        read_section(&result.artifact, Section::Ports)
                            .and_then(|section| inventory::parse(&section, &declarations))
                            .map(|inventory| inventory.with_payload_manifests(&metadata)),
                    ),
                    Some(inputs),
                );
            }
            result => {
                let diagnostic = match result {
                    Ok(result) => result.output.diagnostics(),
                    Err(error) => error,
                };
                // Keep the original contract check authoritative when object generation fails.
                drop(check_lease);
                return check_contracts(root, cancel, CheckMode::Studio { inventory: false }, None)
                    .map(|fallback| {
                        fallback.map(|mut checked| {
                            checked.inventory = checked.output.success.then_some(Err(diagnostic));
                            checked
                        })
                    });
            }
        }
    }
    let output = builder.check(&directory, None, &inputs, &cache, cancel)?;
    CheckedSoftware::completed(output, None, Some(inputs))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    #[ignore = "requires the managed Linux builder"]
    fn validate_inventories_unconnected_shared_drivers_without_requiring_a_legacy_ports_type() {
        let directory = tempfile::tempdir().unwrap();
        let root_path = directory.path().join("system.xml");
        let arm = directory.path().join("arm");
        let panel = arm.join("panel");
        let driver = panel.join("driver");
        let old = directory.path().join("old");
        fs::create_dir_all(driver.join("src")).unwrap();
        fs::create_dir_all(old.join("driver/src")).unwrap();
        fs::write(
            &root_path,
            r#"<system schema="1" uid="uid://5xznrh2synb5jnc4vguhojdpha">
              <include id="left" ownership="owned" path="arm/component.xml"/>
              <include id="right" ownership="owned" path="arm/component.xml"/>
              <include id="old" ownership="owned" path="old/component.xml"/>
            </system>"#,
        )
        .unwrap();
        fs::write(
            arm.join("component.xml"),
            r#"<component schema="1" uid="uid://pu77rhstifbcjlqe34qmp6x7ki">
              <include id="panel" ownership="owned" path="panel/component.xml"/>
              <primary child="panel"/>
            </component>"#,
        )
        .unwrap();
        fs::write(
            panel.join("component.xml"),
            r#"<component schema="1" uid="uid://dsvbk5ihrbhklkbnzh6kwi6vbe">
              <solid id="body" geometry="box" size="0.1 0.1 0.1"/>
              <primary body="body"/>
              <light id="lamp" body="body" model="indicator" color="1 0 0" power_w="0.05"/>
              <driver manifest="driver/Cargo.toml" tick_ns="10000000" memory_bytes="65536" fuel_per_callback="100000"/>
              <simulation><map_light port="light.set" targets="lamp"/></simulation>
            </component>"#,
        ).unwrap();
        fs::write(
            old.join("component.xml"),
            r#"<component schema="1" uid="uid://dz36rb2klrbkvnhjssztsxxdpm">
              <driver manifest="driver/Cargo.toml" tick_ns="10000000" memory_bytes="65536" fuel_per_callback="100000"/>
            </component>"#,
        ).unwrap();
        fs::write(
            old.join("driver/Cargo.toml"),
            "[package]\nname = \"old-driver\"\nversion = \"0.1.0\"\n",
        )
        .unwrap();
        fs::write(old.join("driver/src/lib.rs"), "").unwrap();
        let sdk = crate::bindings::sdk_directory().unwrap();
        fs::write(
            driver.join("Cargo.toml"),
            format!(
                r#"[package]
name = "mapped-panel"
version = "0.1.0"
edition = "2024"
[dependencies]
phoxal = {{ path = {}, default-features = false }}
[workspace]
"#,
                toml_edit::value(sdk.to_str().unwrap())
            ),
        )
        .unwrap();
        let rust = driver.join("src/lib.rs");
        let source = r#"
#[phoxal::ports]
pub struct Ports {
    pub light: phoxal::capabilities::light::LightServer,
    pub unmapped: phoxal::port::StateOut<bool>,
}"#;
        fs::write(&rust, source).unwrap();

        let root = crate::resolution::resolve(&root_path).unwrap();
        let cancel = AtomicBool::new(false);
        let checked = check_with_inventory(&root, &cancel, None).unwrap().unwrap();
        assert!(checked.output.success, "{}", checked.output.diagnostics());
        let ports = checked.inventory.unwrap().unwrap().ports;
        assert_eq!(ports.len(), 4);
        for owner in ["left/panel", "right/panel"] {
            let mapped = ports
                .iter()
                .find(|port| port.reference.to_string() == format!("{owner}.light.set"))
                .unwrap();
            assert_eq!(mapped.direction, Direction::Input);
            assert_eq!(mapped.kind, "Command");
            assert!(mapped.simulation && mapped.public);
            let unmapped = ports
                .iter()
                .find(|port| port.reference.to_string() == format!("{owner}.unmapped"))
                .unwrap();
            assert!(unmapped.public && !unmapped.simulation);
        }

        fs::write(
            &rust,
            source.replace("phoxal::capabilities::light::LightServer", "WrongLight")
                + r#"
#[phoxal::ports]
pub struct WrongLight {
    pub set: phoxal::port::CommandIn<bool>,
}"#,
        )
        .unwrap();
        let invalid = check_with_inventory(&root, &cancel, None).unwrap().unwrap();
        assert!(
            !invalid.output.success,
            "wrong nominal mapping was accepted"
        );
        assert!(invalid.output.diagnostics().contains("SetLight"));
        assert!(invalid.inventory.is_none());
    }

    #[test]
    fn shared_composites_resolve_driver_ports_to_distinct_occurrences() {
        let directory = tempfile::tempdir().unwrap();
        let root_path = directory.path().join("system.xml");
        let arm = directory.path().join("arm");
        let motor = arm.join("motor");
        fs::create_dir_all(motor.join("driver")).unwrap();
        fs::write(
            &root_path,
            r#"<system schema="1" uid="uid://5xznrh2synb5jnc4vguhojdpha">
              <include id="left" ownership="owned" path="arm/component.xml"/>
              <include id="right" ownership="owned" path="arm/component.xml"/>
              <connection id="sync" from="left/motor.speed.state" to="right/motor.speed.set"/>
            </system>"#,
        )
        .unwrap();
        fs::write(
            arm.join("component.xml"),
            r#"<component schema="1" uid="uid://pu77rhstifbcjlqe34qmp6x7ki">
              <include id="motor" ownership="owned" path="motor/component.xml"/>
              <primary child="motor"/>
            </component>"#,
        )
        .unwrap();
        fs::write(
            motor.join("component.xml"),
            r#"<component schema="1" uid="uid://dsvbk5ihrbhklkbnzh6kwi6vbe">
              <solid id="body" geometry="box" size="0.1 0.1 0.1"/>
              <primary body="body"/>
              <driver manifest="driver/Cargo.toml" tick_ns="10000000" memory_bytes="65536" fuel_per_callback="100000"/>
            </component>"#,
        )
        .unwrap();
        fs::write(motor.join("driver/Cargo.toml"), b"").unwrap();

        let root = crate::resolution::resolve(&root_path).unwrap();
        root.require_valid().unwrap();
        let system = root
            .occurrences
            .iter()
            .find(|occurrence| occurrence.path.instances.is_empty())
            .unwrap();
        let link = &root.root().definition().integration().unwrap().connections[0];
        let from = endpoint(&root, system, &link.from).unwrap();
        let to = endpoint(&root, system, &link.to).unwrap();
        assert!(matches!(from.owner, Owner::Component(_)));
        assert!(matches!(to.owner, Owner::Component(_)));
        assert_eq!(from.source, to.source);
        assert_eq!(
            from.scope
                .iter()
                .map(InstanceId::as_str)
                .collect::<Vec<_>>(),
            ["left", "motor"]
        );
        assert_eq!(
            to.scope.iter().map(InstanceId::as_str).collect::<Vec<_>>(),
            ["right", "motor"]
        );
        let Definition::Assembly(assembly) = root.root().definition() else {
            panic!("expected the saved System");
        };
        let slots = BTreeMap::from([(from.scope, 3), (to.scope.clone(), 0)]);
        let routes = physical_links(&root, system, assembly, &slots).unwrap();
        assert_eq!(routes.len(), 1);
        assert_eq!((routes[0].from, routes[0].to), (3, 0));
        assert_eq!(routes[0].output.as_str(), "speed.state");
        assert_eq!(routes[0].input.as_str(), "speed.set");
        let mut incomplete = slots;
        incomplete.remove(&to.scope);
        assert!(
            physical_links(&root, system, assembly, &incomplete)
                .err()
                .unwrap()
                .contains("right/motor.speed.set")
        );
    }
}
