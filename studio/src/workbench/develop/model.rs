//! View of one authored System and the public endpoints verified for its current revision.
use super::*;
use crate::{
    powered::build::composition::CheckedPayload,
    source::{Controller, Definition, PortPath, PortReference, RelativeOccurrencePath},
    workbench::system::connections::driver_occurrence_name,
};
use phoxal::port::{Direction, Kind as PortKind};
use std::{collections::BTreeMap, sync::Arc};

#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub(super) enum NodeKey {
    Driver(Vec<InstanceId>),
    Behavior(ObjectId),
    Controller,
}

impl NodeKey {
    pub(super) fn label(&self) -> &'static str {
        match self {
            Self::Driver(_) => "Driver",
            Self::Behavior(_) => "Behavior",
            Self::Controller => "Controller",
        }
    }

    pub(super) fn kind(&self) -> crate::source::Kind {
        use crate::source::Kind;
        match self {
            Self::Driver(_) => Kind::Component,
            Self::Behavior(_) => Kind::Behavior,
            Self::Controller => Kind::System,
        }
    }

    pub(super) fn icon(&self) -> Icon {
        Icon::definition(self.kind())
    }
}

#[derive(Clone)]
pub(super) struct Port {
    pub path: String,
    pub direction: Option<Direction>,
    pub kind: Option<PortKind>,
    pub payload: Option<Arc<CheckedPayload>>,
    pub connectable: bool,
}

impl Port {
    pub(super) fn contract_label(&self) -> &'static str {
        match (self.kind, self.direction) {
            (Some(PortKind::Command), Some(Direction::Input)) => "Command input",
            (Some(PortKind::Command), Some(Direction::Output)) => "Command output",
            (Some(PortKind::State), Some(Direction::Input)) => "State input",
            (Some(PortKind::State), Some(Direction::Output)) => "State output",
            (Some(PortKind::Event), Some(Direction::Input)) => "Event input",
            (Some(PortKind::Event), Some(Direction::Output)) => "Event output",
            (_, Some(Direction::Input)) => "Input",
            (_, Some(Direction::Output)) => "Output",
            (_, None) => "Direction unavailable",
        }
    }
}

#[derive(Clone)]
pub(super) struct Node {
    pub key: NodeKey,
    pub title: String,
    pub(super) occurrence_title: Option<String>,
    pub subtitle: String,
    pub ports: Vec<Port>,
    pub source: Option<std::path::PathBuf>,
    pub(super) owner: Option<RelativeOccurrencePath>,
}

impl Node {
    pub(super) fn display_title(&self) -> &str {
        self.occurrence_title.as_deref().unwrap_or(&self.title)
    }

    /// When a path disambiguates a reused Driver, show its source Component alongside it.
    pub(super) fn detail(&self) -> &str {
        match &self.key {
            NodeKey::Driver(_) if self.occurrence_title.is_some() => &self.title,
            NodeKey::Behavior(id)
                if self.occurrence_title.is_none() && id.as_str() != self.title =>
            {
                id.as_str()
            }
            _ => "",
        }
    }

    pub(super) fn inspection_help(&self) -> String {
        let mut help = format!("{}\n{}", self.display_title(), self.subtitle);
        if matches!(self.key, NodeKey::Driver(_))
            && let Some(owner) = &self.owner
        {
            let path = owner.to_string();
            if path != self.display_title() {
                help.push_str(&format!("\n{path}"));
            }
        }
        help
    }

    pub(super) fn exposes_public_mappings(&self) -> bool {
        self.key == NodeKey::Controller && self.owner.is_none()
    }

    pub(super) fn reference(&self, port: &Port) -> Option<PortReference> {
        port.connectable.then_some(())?;
        Some(PortReference {
            owner: self.owner.clone()?,
            port: PortPath::new(&port.path)?,
        })
    }

    fn port(&mut self, path: &str) -> &mut Port {
        if let Some(index) = self.ports.iter().position(|port| port.path == path) {
            return &mut self.ports[index];
        }
        self.ports.push(Port {
            path: path.into(),
            direction: None,
            kind: None,
            payload: None,
            connectable: false,
        });
        self.ports.last_mut().expect("inserted port")
    }
}

#[derive(Clone)]
pub(super) struct Edge {
    pub id: EdgeId,
    pub from: (NodeKey, String),
    pub to: (NodeKey, String),
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(super) enum EdgeId {
    Connection(ObjectId),
    PublicMapping(String),
}

#[derive(Clone, Default)]
pub(super) struct Composition {
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
}

impl Composition {
    pub(super) fn drivers<'a>(
        &'a self,
        component: Option<&'a InstanceId>,
    ) -> impl Iterator<Item = &'a Node> + Clone {
        self.nodes.iter().filter(move |node| matches!(&node.key, NodeKey::Driver(path) if component.is_none_or(|id| path.first() == Some(id))))
    }

    pub(super) fn node(&self, key: &NodeKey) -> Option<&Node> {
        self.nodes.iter().find(|node| &node.key == key)
    }

    pub(super) fn reference(
        &self,
        endpoint: &(NodeKey, String),
        direction: Direction,
    ) -> Option<PortReference> {
        let node = self.node(&endpoint.0)?;
        let port = node
            .ports
            .iter()
            .find(|port| port.path == endpoint.1 && port.direction == Some(direction))?;
        node.reference(port)
    }

    pub(super) fn read(editor: &mut Editor, doc: &SourceDocument) -> Self {
        let Some(integration) = doc.definition().integration() else {
            return Self::default();
        };
        let mut nodes = Vec::new();
        let mut owners = BTreeMap::new();
        if let Some(root) = &editor.resolved {
            for occurrence in &root.occurrences {
                let Some(path) = occurrence
                    .path
                    .instances
                    .strip_prefix(editor.occurrence.as_slice())
                    .and_then(RelativeOccurrencePath::from_instances)
                else {
                    continue;
                };
                let definition = &root.definitions[&occurrence.source].document;
                let Definition::Assembly(component) = definition.definition() else {
                    continue;
                };
                if component.integration.driver.is_none() {
                    continue;
                }
                let title = occurrence
                    .label
                    .as_ref()
                    .unwrap_or(&definition.header().name)
                    .clone();
                let context = editor
                    .graph
                    .as_ref()
                    .and_then(|graph| graph.named_scope(&occurrence.path.instances))
                    .filter(|name| *name != title)
                    .or_else(|| {
                        let name = definition.header().name.as_str();
                        (name != title).then_some(name)
                    });
                let mut node = Node {
                    key: NodeKey::Driver(path.instances().cloned().collect()),
                    title,
                    occurrence_title: None,
                    subtitle: context
                        .map_or_else(|| "Driver".into(), |name| format!("Driver · {name}")),
                    ports: Vec::new(),
                    source: Some(occurrence.source.clone()),
                    owner: Some(path.clone()),
                };
                for mapping in &component.simulation_mappings {
                    let port = node.port(mapping.port.as_str());
                    port.direction = mapping.provider.direction();
                    port.connectable = true;
                }
                owners.insert(path, nodes.len());
                nodes.push(node);
            }
        }

        for program in integration.programs() {
            let id =
                RelativeOccurrencePath::parse(program.id.as_str()).expect("program occurrence ID");
            let controller = program.kind == crate::source::ProgramKind::Controller;
            let source = if controller {
                editor.active.clone()
            } else {
                editor.active.as_ref().and_then(|owner| {
                    editor
                        .resolved
                        .as_ref()?
                        .behavior_sources
                        .get(&(owner.clone(), program.id.clone()))
                        .cloned()
                })
            };
            let title = if controller {
                "Controller".into()
            } else {
                source
                    .as_ref()
                    .and_then(|path| editor.resolved.as_ref()?.definitions.get(path))
                    .map_or_else(
                        || program.id.to_string(),
                        |source| source.document.header().name.clone(),
                    )
            };
            let key = if controller {
                NodeKey::Controller
            } else {
                NodeKey::Behavior(program.id.clone())
            };
            owners.insert(id.clone(), nodes.len());
            nodes.push(Node {
                subtitle: match &program.code {
                    crate::source::ProgramCode::Controller(entry) => entry.clone(),
                    _ => format!("{} · {}", key.label(), program.id),
                },
                key,
                title,
                occurrence_title: None,
                ports: Vec::new(),
                source,
                owner: Some(id),
            });
        }

        for checked in crate::software_check::displayed_ports(editor)
            .iter()
            .filter(|port| port.public)
        {
            if let Some(index) = owners.get(&checked.reference.owner) {
                let port = nodes[*index].port(checked.reference.port.as_str());
                port.direction = Some(checked.direction);
                port.connectable = checked.simulation;
                port.kind = match checked.kind {
                    "Command" => Some(PortKind::Command),
                    "State" => Some(PortKind::State),
                    "Event" => Some(PortKind::Event),
                    _ => None,
                };
                port.payload = Some(checked.payload.clone());
            }
        }

        let mut edges = Vec::new();
        for link in &integration.connections {
            let mut endpoint = |reference: &PortReference, direction: Direction| {
                let node = nodes.get_mut(*owners.get(&reference.owner)?)?;
                node.port(reference.port.as_str())
                    .direction
                    .get_or_insert(direction);
                Some((node.key.clone(), reference.port.to_string()))
            };
            let from = endpoint(&link.from, Direction::Output);
            let to = endpoint(&link.to, Direction::Input);
            if let (Some(from), Some(to)) = (from, to) {
                edges.push(Edge {
                    id: EdgeId::Connection(link.id.clone()),
                    from,
                    to,
                });
            }
        }

        if let Some(Controller::Exports(exports)) = &integration.controller {
            let ports = exports
                .iter()
                .map(|export| {
                    let target = owners.get(&export.target.owner).map(|&index| {
                        let node = &mut nodes[index];
                        edges.push(Edge {
                            id: EdgeId::PublicMapping(export.port.to_string()),
                            from: (NodeKey::Controller, export.port.to_string()),
                            to: (node.key.clone(), export.target.port.to_string()),
                        });
                        &*node.port(export.target.port.as_str())
                    });
                    Port {
                        path: export.port.to_string(),
                        direction: target.and_then(|p| p.direction),
                        kind: target.and_then(|p| p.kind),
                        payload: target.and_then(|p| p.payload.clone()),
                        connectable: false,
                    }
                })
                .collect();
            nodes.push(Node {
                key: NodeKey::Controller,
                title: "Controller".into(),
                occurrence_title: None,
                subtitle: "Public port mappings".into(),
                ports,
                source: editor.active.clone(),
                owner: None,
            });
        }
        let occurrence_titles = {
            let mut titles = BTreeMap::new();
            for node in &nodes {
                *titles
                    .entry((node.key.label(), node.title.as_str()))
                    .or_insert(0_usize) += 1;
            }
            let mut candidates = nodes
                .iter()
                .map(|node| {
                    let owner = node.owner.as_ref()?;
                    (titles[&(node.key.label(), node.title.as_str())] > 1).then(|| {
                        if matches!(node.key, NodeKey::Driver(_)) {
                            driver_occurrence_name(editor, owner)
                                .filter(|name| *name != node.title)
                                .map_or_else(|| owner.to_string(), str::to_owned)
                        } else {
                            format!("{owner} · {}", node.title)
                        }
                    })
                })
                .collect::<Vec<_>>();
            let mut qualified = BTreeMap::new();
            for (node, title) in nodes.iter().zip(&candidates) {
                *qualified
                    .entry((
                        node.key.label(),
                        title.as_deref().unwrap_or(&node.title).to_owned(),
                    ))
                    .or_insert(0_usize) += 1;
            }
            for (node, title) in nodes.iter().zip(&mut candidates) {
                if qualified[&(
                    node.key.label(),
                    title.as_deref().unwrap_or(&node.title).to_owned(),
                )] > 1
                    && let Some(owner) = &node.owner
                {
                    *title = Some(owner.to_string());
                }
            }
            candidates
        };
        for (node, occurrence_title) in nodes.iter_mut().zip(occurrence_titles) {
            node.occurrence_title = occurrence_title;
            if node.occurrence_title.is_some() && matches!(node.key, NodeKey::Driver(_)) {
                node.subtitle = format!("Driver · {}", node.title);
            }
            node.ports.sort_by(|a, b| a.path.cmp(&b.path));
        }
        Self { nodes, edges }
    }
}
