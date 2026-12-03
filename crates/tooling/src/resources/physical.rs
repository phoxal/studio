//! Inert physical connectivity and Driver placement from a resolved occurrence tree.
mod wiring;
use wiring::Connector;
pub use wiring::{CablePort, Wiring};

use super::{Origin, Scope};
use crate::{
    model::identity::{InstanceId, ObjectId},
    resolution::{Diagnostic, Occurrence, ResolvedRoot},
    source::{
        Assembly, Definition, HardwareRequirement, HostTarget, InterfaceKind, InterfaceRef, Kind,
        SourceDocument,
    },
};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::Arc,
};

const MAX_TOPOLOGY_ITEMS: usize = 65_536;

#[derive(Debug)]
pub struct DriverHost {
    pub host: Origin,
    pub target: HostTarget,
    pub manifest: PathBuf,
    pub bindings: Vec<DriverBinding>,
}

/// An authored Driver requirement and the candidate endpoints on its selected Host.
#[derive(Debug, PartialEq, Eq)]
pub struct DriverBinding {
    pub requirement: ObjectId,
    pub kind: InterfaceKind,
    pub local_interface: Origin,
    pub candidates: Arc<[HostInterface]>,
}

/// An authored Host endpoint. Internal Component routes can change the kind seen at the Host.
#[derive(Debug, PartialEq, Eq)]
pub struct HostInterface {
    pub origin: Origin,
    pub kind: InterfaceKind,
}

#[derive(Default)]
struct Analysis {
    driver_hosts: BTreeMap<Scope, DriverHost>,
    issues: Vec<Diagnostic>,
}

struct Site<'a> {
    occurrence: &'a Occurrence,
    document: &'a SourceDocument,
    assembly: &'a Assembly,
}

impl Site<'_> {
    fn local(&self, capability: &ObjectId) -> Origin {
        Origin {
            scope: self.occurrence.path.instances.clone(),
            capability: capability.clone(),
        }
    }

    fn issue(&self, id: Option<&ObjectId>, message: &str) -> Diagnostic {
        let scope = &self.occurrence.path.instances;
        let message = if scope.is_empty() {
            message.to_owned()
        } else {
            let scope = scope
                .iter()
                .map(|id| id.as_str())
                .collect::<Vec<_>>()
                .join("/");
            format!("{scope}: {message}")
        };
        let element = id
            .and_then(|id| self.document.object_element(id.as_str()))
            .unwrap_or(0);
        Diagnostic {
            path: self.occurrence.source.clone(),
            issue: self.document.issue(element, None, &message),
        }
    }
}

struct Interface {
    origin: Origin,
    connector: Connector,
    host: Option<Origin>,
    neighbors: Vec<usize>,
    wired: bool,
}

type HostInterfaces<'a> = BTreeMap<&'a Origin, Arc<[HostInterface]>>;

struct RequirementRoute<'a> {
    requirement: &'a HardwareRequirement,
    local_interface: &'a Origin,
    host_interfaces: &'a HostInterfaces<'a>,
}

#[derive(Default)]
struct Topology {
    interfaces: Vec<Interface>,
    public: BTreeMap<Origin, usize>,
    hosts: BTreeMap<Origin, HostTarget>,
    wires: BTreeSet<(usize, usize)>,
}

impl Topology {
    fn add_component(&mut self, site: &Site<'_>, issues: &mut Vec<Diagnostic>) {
        self.hosts.extend(
            site.assembly
                .computing
                .iter()
                .filter_map(|host| Some((site.local(&host.id), host.target.as_ref()?.clone()))),
        );
        for interface in &site.assembly.connectivity.interfaces {
            let origin = site.local(&interface.id);
            let host = interface.host.as_ref().map(|host| site.local(host));
            if let Some(host) = &host
                && !self.hosts.contains_key(host)
            {
                issues.push(site.issue(
                    Some(&interface.id),
                    &format!(
                        "Interface {} must reference a local Host with os, arch, environment and rust_target",
                        interface.id
                    ),
                ));
                continue;
            }
            self.public.insert(origin.clone(), self.interfaces.len());
            self.interfaces.push(Interface {
                origin,
                connector: Connector {
                    kind: interface.kind,
                    usb_role: interface.usb_role,
                },
                host,
                neighbors: Vec::new(),
                wired: false,
            });
        }
    }

    fn wire_endpoint(
        &self,
        site: &Site<'_>,
        endpoint: &InterfaceRef,
        components: &BTreeSet<&[InstanceId]>,
    ) -> Option<usize> {
        let mut origin = site.local(&endpoint.interface);
        for segment in endpoint.occurrence.instances() {
            origin.scope.push(segment.clone());
            if !components.contains(origin.scope.as_slice()) {
                return None;
            }
        }
        self.public.get(&origin).copied()
    }

    fn connect(
        &mut self,
        site: &Site<'_>,
        components: &BTreeSet<&[InstanceId]>,
        issues: &mut Vec<Diagnostic>,
    ) {
        let mut routes = BTreeSet::new();
        for route in &site.assembly.connectivity.routes {
            let (from, to) = (&route.from, &route.to);
            let endpoints = (
                self.public.get(&site.local(from)),
                self.public.get(&site.local(to)),
            );
            let (Some(&a), Some(&b)) = endpoints else {
                issues.push(site.issue(
                    Some(&route.id),
                    &format!("Internal route {from} to {to} requires two local interfaces"),
                ));
                continue;
            };
            if a == b || !routes.insert((a.min(b), a.max(b))) {
                issues.push(site.issue(
                    Some(&route.id),
                    &format!(
                        "Internal route {from} to {to} repeats an interface or an existing route"
                    ),
                ));
                continue;
            }
            self.link(a, b);
        }

        for wire in &site.assembly.connectivity.wires {
            let (from, to) = (&wire.from, &wire.to);
            let endpoints = (
                self.wire_endpoint(site, from, components),
                self.wire_endpoint(site, to, components),
            );
            let (Some(a), Some(b)) = endpoints else {
                issues.push(site.issue(
                    Some(&wire.id),
                    &format!("Wire {from} to {to} requires two public Component interfaces"),
                ));
                continue;
            };
            let first = &self.interfaces[a];
            let second = &self.interfaces[b];
            let edge = (a.min(b), a.max(b));
            let Some(message) = first.connector.cable_error(
                second.connector,
                a == b,
                self.wires.contains(&edge),
                first.wired || second.wired,
            ) else {
                self.wires.insert(edge);
                self.interfaces[a].wired = true;
                self.interfaces[b].wired = true;
                self.link(a, b);
                continue;
            };
            issues.push(site.issue(Some(&wire.id), &format!("Wire {from} to {to}: {message}")));
        }
    }

    fn link(&mut self, a: usize, b: usize) {
        self.interfaces[a].neighbors.push(b);
        self.interfaces[b].neighbors.push(a);
    }

    fn components(&self) -> (Vec<usize>, Vec<HostInterfaces<'_>>) {
        let mut membership = vec![usize::MAX; self.interfaces.len()];
        let mut hosts = Vec::new();
        let mut pending = Vec::new();
        for start in 0..self.interfaces.len() {
            if membership[start] != usize::MAX {
                continue;
            }
            let component = hosts.len();
            let mut reachable = BTreeMap::<_, Vec<HostInterface>>::new();
            membership[start] = component;
            pending.push(start);
            while let Some(index) = pending.pop() {
                let interface = &self.interfaces[index];
                if let Some(host) = &interface.host {
                    reachable.entry(host).or_default().push(HostInterface {
                        origin: interface.origin.clone(),
                        kind: interface.connector.kind,
                    });
                }
                for &neighbor in &interface.neighbors {
                    if membership[neighbor] == usize::MAX {
                        membership[neighbor] = component;
                        pending.push(neighbor);
                    }
                }
            }
            // Requirements on the same bus share the exact endpoint set.
            hosts.push(
                reachable
                    .into_iter()
                    .map(|(host, mut interfaces)| {
                        interfaces
                            .sort_unstable_by(|first, second| first.origin.cmp(&second.origin));
                        (host, Arc::from(interfaces))
                    })
                    .collect(),
            );
        }
        (membership, hosts)
    }

    fn check_drivers(
        &self,
        root: &ResolvedRoot,
        sites: &[Site<'_>],
        plan: &mut Analysis,
        place: bool,
    ) {
        let components = place.then(|| self.components());
        for site in sites {
            let Some(driver) = &site.assembly.integration.driver else {
                continue;
            };
            let selected =
                if place && let Some(owner) = root.system_owner(&site.occurrence.path.instances) {
                    let Some(host) = root
                        .system_host(&owner.path.instances)
                        .filter(|host| self.hosts.contains_key(*host))
                    else {
                        continue;
                    };
                    Some(host)
                } else {
                    None
                };
            let mut required = BTreeSet::new();
            let mut routes = Vec::new();
            let mut invalid = false;
            for requirement in &driver.hardware_requirements {
                let interface = self
                    .public
                    .get(&site.local(&requirement.interface))
                    .copied();
                let message = match interface {
                    None => format!(
                        "{} requires missing local interface {}",
                        requirement.id, requirement.interface
                    ),
                    Some(index) if self.interfaces[index].connector.kind != requirement.kind => {
                        format!(
                            "{} requires {}, and interface {} is {}",
                            requirement.id,
                            requirement.kind.label(),
                            requirement.interface,
                            self.interfaces[index].connector.kind.label()
                        )
                    }
                    Some(index) => {
                        let Some((membership, hosts)) = &components else {
                            continue;
                        };
                        let component = membership[index];
                        let host_interfaces = &hosts[component];
                        if let Some(host) = selected {
                            if !host_interfaces.contains_key(host) {
                                plan.issues.push(site.issue(
                                    Some(&requirement.id),
                                    &format!("Selected physical Host {host} does not reach {} interface {}", requirement.kind.label(), self.interfaces[index].origin),
                                ));
                                invalid = true;
                            }
                        } else if host_interfaces.is_empty() {
                            plan.issues.push(site.issue(
                                Some(&requirement.id),
                                &format!(
                                    "No physical Host reaches {} interface {}",
                                    requirement.kind.label(),
                                    self.interfaces[index].origin
                                ),
                            ));
                            invalid = true;
                        } else {
                            required.insert(component);
                        }
                        routes.push(RequirementRoute {
                            requirement,
                            local_interface: &self.interfaces[index].origin,
                            host_interfaces,
                        });
                        continue;
                    }
                };
                plan.issues
                    .push(site.issue(Some(&requirement.id), &message));
                invalid = true;
            }
            if invalid {
                continue;
            }
            if let Some(host) = selected {
                self.assign_driver(site, driver, host, routes, plan);
                continue;
            }
            if required.is_empty() {
                continue;
            }
            let Some((_, hosts)) = &components else {
                continue;
            };
            let mut sets = required
                .into_iter()
                .map(|index| &hosts[index])
                .collect::<Vec<_>>();
            sets.sort_by_key(|set| set.len());
            let mut candidates = sets[0]
                .keys()
                .copied()
                .filter(|origin| sets[1..].iter().all(|set| set.contains_key(origin)));
            match (candidates.next(), candidates.next()) {
                (Some(host), None) => self.assign_driver(site, driver, host, routes, plan),
                (Some(first), Some(second)) => {
                    let message = format!(
                        "More than one physical Host reaches every Driver requirement, including {first} and {second}"
                    );
                    plan.issues.push(site.issue(None, &message));
                }
                (None, _) => plan.issues.push(site.issue(
                    None,
                    "No single physical Host reaches all Driver requirements",
                )),
            }
        }
    }

    fn assign_driver(
        &self,
        site: &Site<'_>,
        driver: &crate::source::Driver,
        host: &Origin,
        routes: Vec<RequirementRoute<'_>>,
        plan: &mut Analysis,
    ) {
        plan.driver_hosts.insert(
            site.occurrence.path.instances.clone(),
            DriverHost {
                host: host.clone(),
                target: self.hosts[host].clone(),
                manifest: site.occurrence.source.with_file_name(&driver.manifest),
                bindings: routes
                    .into_iter()
                    .map(|route| DriverBinding {
                        requirement: route.requirement.id.clone(),
                        kind: route.requirement.kind,
                        local_interface: route.local_interface.clone(),
                        candidates: Arc::clone(&route.host_interfaces[host]),
                    })
                    .collect(),
            },
        );
    }
}

/// Derives all physical Driver placements without opening peripherals or building programs.
/// Returns source diagnostics for invalid topology or inconsistent System Host allocation.
pub fn resolve(root: &ResolvedRoot) -> Result<BTreeMap<Scope, DriverHost>, String> {
    root.require_valid()?;
    let analysis = analyze(root, true);
    if analysis.issues.is_empty() {
        Ok(analysis.driver_hosts)
    } else {
        Err(analysis
            .issues
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("\n"))
    }
}

pub(crate) fn topology_issues(root: &ResolvedRoot) -> Vec<Diagnostic> {
    analyze(root, false).issues
}

fn analyze(root: &ResolvedRoot, place: bool) -> Analysis {
    let mut plan = Analysis::default();
    let sites = root
        .occurrences
        .iter()
        .filter_map(|occurrence| {
            let document = root.definitions[&occurrence.source].document.as_ref();
            let Definition::Assembly(assembly) = document.definition() else {
                return None;
            };
            Some(Site {
                occurrence,
                document,
                assembly,
            })
        })
        .collect::<Vec<_>>();
    let count = sites
        .iter()
        .map(|site| {
            let connectivity = &site.assembly.connectivity;
            site.assembly
                .computing
                .iter()
                .filter(|host| host.target.is_some())
                .count()
                + connectivity.interfaces.len()
                + connectivity.routes.len()
                + connectivity.wires.len()
                + site
                    .assembly
                    .integration
                    .driver
                    .as_ref()
                    .map_or(0, |driver| driver.hardware_requirements.len())
        })
        .sum::<usize>();
    let executable_systems = if place {
        sites
            .iter()
            .filter(|site| {
                let integration = &site.assembly.integration;
                integration.driver.is_some() || integration.programs().next().is_some()
            })
            .filter_map(|site| root.system_owner(&site.occurrence.path.instances))
            .map(|owner| owner.path.instances.as_slice())
            .collect::<BTreeSet<_>>()
    } else {
        BTreeSet::new()
    };
    if count == 0 && executable_systems.is_empty() {
        return plan;
    }
    if count > MAX_TOPOLOGY_ITEMS {
        plan.issues.push(Diagnostic {
            path: root.entry.clone(),
            issue: root.root().issue(0, None, &format!(
                "Physical connectivity exceeds {MAX_TOPOLOGY_ITEMS} Host, interface, wire, route and requirement occurrences"
            )),
        });
        return plan;
    }

    let mut topology = Topology::default();
    let mut sites = sites;
    sites.sort_by_key(|site| &site.occurrence.path.instances);
    let components = sites
        .iter()
        .filter(|site| site.document.kind() == Kind::Component)
        .map(|site| site.occurrence.path.instances.as_slice())
        .collect::<BTreeSet<_>>();
    for site in &sites {
        topology.add_component(site, &mut plan.issues);
    }
    for site in &sites {
        let scope = site.occurrence.path.instances.as_slice();
        if executable_systems.contains(scope)
            && !root
                .system_host(scope)
                .is_some_and(|host| topology.hosts.contains_key(host))
        {
            plan.issues.push(site.issue(
                None,
                "Choose a Computing Host with a physical target for this executable System.",
            ));
        }
    }
    for site in &sites {
        topology.connect(site, &components, &mut plan.issues);
    }
    topology.check_drivers(root, &sites, &mut plan, place);
    plan
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{model::identity::DefinitionUid, resolution};
    use std::{fs, time::SystemTime};

    #[test]
    fn requirements_retain_all_typed_candidates_on_the_exact_host() {
        struct Scratch(PathBuf);
        impl Drop for Scratch {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let scratch = Scratch(std::env::temp_dir().join(format!(
            "phoxal-physical-bindings-{}-{}",
            std::process::id(),
            SystemTime::UNIX_EPOCH.elapsed().unwrap().as_nanos(),
        )));
        fs::create_dir(&scratch.0).unwrap();
        let write = |path: &str, tag: &str, key, body: &str| {
            let path = scratch.0.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            let uid = DefinitionUid::from_bytes([key; 16]).unwrap();
            fs::write(
                path,
                format!("<{tag} schema=\"1\" uid=\"{uid}\">{body}</{tag}>\n"),
            )
            .unwrap();
        };
        write(
            "board/component.xml",
            "component",
            21,
            r#"
            <computing id="target" profile="phoxal.virtual.v1" os="linux" arch="aarch64" environment="jetson-linux" rust_target="aarch64-unknown-linux-gnu"/>
            <computing id="alternate" profile="phoxal.virtual.v1" os="linux" arch="aarch64" environment="jetson-linux" rust_target="aarch64-unknown-linux-gnu"/>
            <interface id="usb" kind="usb" role="host" host="target"/>
            <interface id="serial_b" kind="rs485" host="target"/>
            <interface id="serial_a" kind="rs485" host="target"/>
            <interface id="unused" kind="rs485" host="target"/>
            <interface id="alternate_serial" kind="rs485" host="alternate"/>"#,
        );
        write(
            "converter/component.xml",
            "component",
            22,
            r#"
            <interface id="usb" kind="usb" role="device"/>
            <interface id="bus" kind="rs485"/>
            <interface_route id="convert" from="usb" to="bus"/>"#,
        );
        write(
            "axle/drive/component.xml",
            "component",
            23,
            r#"
            <interface id="bus" kind="rs485"/>
            <driver manifest="driver/Cargo.toml" tick_ns="10000000" memory_bytes="65536" fuel_per_callback="1000000">
              <hardware_requirement id="drive" interface="bus" kind="rs485"/>
            </driver>"#,
        );
        let manifest = scratch.0.join("axle/drive/driver/Cargo.toml");
        fs::create_dir_all(manifest.parent().unwrap()).unwrap();
        fs::write(manifest, "[workspace]\n").unwrap();
        write(
            "axle/component.xml",
            "component",
            24,
            r#"
            <include id="left" path="drive/component.xml" ownership="owned"/>
            <include id="right" path="drive/component.xml" ownership="owned"/>"#,
        );
        write(
            "system.xml",
            "system",
            25,
            r#"
            <include id="computer" path="board/component.xml" ownership="owned"/>
            <include id="spare" path="board/component.xml" ownership="owned"/>
            <include id="converter" path="converter/component.xml" ownership="owned"/>
            <include id="axle" path="axle/component.xml" ownership="owned"/>
            <host component="computer" computing="target"/>
            <wire id="usb" from="computer.usb" to="converter.usb"/>
            <wire id="left_drive" from="converter.bus" to="axle/left.bus"/>
            <wire id="right_drive" from="converter.bus" to="axle/right.bus"/>
            <wire id="direct_a" from="computer.serial_a" to="converter.bus"/>
            <wire id="direct_b" from="computer.serial_b" to="converter.bus"/>
            <wire id="alternate" from="computer.alternate_serial" to="converter.bus"/>
            <wire id="spare_bus" from="spare.serial_a" to="converter.bus"/>"#,
        );

        let resolved = resolution::resolve(scratch.0.join("system.xml")).unwrap();
        let Definition::Assembly(system) = resolved.root().definition() else {
            panic!("expected System")
        };
        let editing = ObjectId::new("usb").unwrap();
        let ports = Wiring::for_system(&resolved, &[], system.physical_wires(), Some(&editing));
        let endpoint = |path| InterfaceRef::parse(path).unwrap();
        assert!(
            ports
                .check_pair(&endpoint("computer.usb"), &endpoint("converter.usb"))
                .is_ok()
        );
        assert!(
            ports
                .check_pair(&endpoint("computer.usb"), &endpoint("spare.usb"))
                .unwrap_err()
                .contains("one host port")
        );
        assert!(
            ports
                .check_pair(&endpoint("converter.bus"), &endpoint("computer.unused"))
                .is_ok()
        );
        assert!(
            ports
                .check_pair(&endpoint("axle/left.bus"), &endpoint("converter.bus"))
                .unwrap_err()
                .contains("already wired")
        );
        let occupied = Wiring::for_system(&resolved, &[], system.physical_wires(), None);
        assert!(!occupied.ports[&endpoint("converter.usb")].available());
        assert!(
            occupied
                .check_pair(&endpoint("spare.usb"), &endpoint("converter.usb"))
                .unwrap_err()
                .contains("one cable")
        );
        let placements = resolve(&resolved).unwrap();
        assert_eq!(placements.len(), 2);
        let mut bindings = placements.values().map(|placement| {
            assert_eq!(placement.host.to_string(), "computer/target");
            let [binding] = placement.bindings.as_slice() else {
                panic!("Expected one binding per Driver occurrence")
            };
            assert_eq!(binding.requirement.as_str(), "drive");
            assert_eq!(binding.kind, InterfaceKind::Rs485);
            binding
        });
        let left = bindings.next().unwrap();
        let right = bindings.next().unwrap();
        assert_eq!(left.local_interface.to_string(), "axle/left/bus");
        assert_eq!(right.local_interface.to_string(), "axle/right/bus");
        assert_eq!(
            left.candidates
                .iter()
                .map(|endpoint| (endpoint.origin.to_string(), endpoint.kind))
                .collect::<Vec<_>>(),
            [
                ("computer/serial_a".into(), InterfaceKind::Rs485),
                ("computer/serial_b".into(), InterfaceKind::Rs485),
                ("computer/usb".into(), InterfaceKind::Usb),
            ]
        );
        assert!(Arc::ptr_eq(&left.candidates, &right.candidates));
    }
}
