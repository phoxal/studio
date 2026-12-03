//! Deterministic node placement, routing, and geometry hit tests.

use super::{Composition, EdgeId, HEADER, MARKER, NODE_WIDTH, Node, NodeKey, Port, ROW, Selection};
use bevy_egui::egui::{Pos2, Rect, pos2, vec2};
use phoxal::port::Direction;
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet},
    hash::{DefaultHasher, Hash, Hasher},
};

const COLUMN: f32 = NODE_WIDTH + 100.;
const NODE_GAP: f32 = 32.;

pub(super) struct PlacedNode {
    pub(super) rect: Rect,
    pub(super) ports: Vec<Pos2>,
    pub(super) paired: bool,
}

pub(super) struct Wire {
    pub(super) index: usize,
    pub(super) id: EdgeId,
    pub(super) points: Vec<Pos2>,
    pub(super) bounds: Rect,
    focus_bounds: Rect,
}

pub(super) struct Layout {
    pub(super) nodes: BTreeMap<NodeKey, PlacedNode>,
    pub(super) wires: Vec<Wire>,
    pub(super) bounds: Rect,
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            nodes: BTreeMap::new(),
            wires: Vec::new(),
            bounds: Rect::NOTHING,
        }
    }
}

impl Layout {
    pub(super) fn new(composition: &Composition, previous: Option<&Self>) -> Self {
        let mut layout = Self::default();
        let mut heights = BTreeMap::<usize, f32>::new();
        let columns = columns(composition);
        let placements = composition.nodes.iter().zip(columns);
        let public = placements
            .clone()
            .filter(|(node, _)| node.exposes_public_mappings());
        let internal = placements.filter(|(node, _)| !node.exposes_public_mappings());
        for (node, column) in public.chain(internal) {
            let column = if node.exposes_public_mappings() {
                0
            } else {
                column
            };
            let [inputs, outputs, unknown] = counts(node);
            let rows = inputs.max(outputs);
            let size = vec2(NODE_WIDTH, HEADER + ROW * (rows + unknown) as f32 + 8.);
            let next_y = heights.entry(column).or_default();
            let wanted = previous
                .and_then(|old| old.nodes.get(&node.key))
                .map_or(pos2(column as f32 * COLUMN, *next_y), |old| old.rect.min);
            let mut rect = Rect::from_min_size(wanted, size);
            while let Some(bottom) = layout
                .nodes
                .values()
                .filter(|other| other.rect.expand(8.).intersects(rect))
                .map(|other| other.rect.bottom())
                .max_by(f32::total_cmp)
            {
                rect = Rect::from_min_size(pos2(rect.left(), bottom + NODE_GAP), size);
            }
            *next_y = next_y.max(rect.bottom() + NODE_GAP);
            let mut row_index = [0, 0, rows];
            let ports = node
                .ports
                .iter()
                .map(|port| {
                    let side = side(node, port);
                    let y = rect.top() + HEADER + ROW * (row_index[side] as f32 + 0.5);
                    row_index[side] += 1;
                    let x = if side == 1 { rect.right() } else { rect.left() };
                    pos2(x, y)
                })
                .collect();
            layout.bounds = layout.bounds.union(rect.expand(MARKER));
            layout.nodes.insert(
                node.key.clone(),
                PlacedNode {
                    rect,
                    ports,
                    paired: inputs > 0 && outputs > 0,
                },
            );
        }

        let endpoints = composition
            .nodes
            .iter()
            .flat_map(|node| {
                node.ports
                    .iter()
                    .zip(&layout.nodes[&node.key].ports)
                    .map(|(port, point)| ((&node.key, port.path.as_str()), *point))
            })
            .collect::<BTreeMap<_, _>>();
        let mut feedback = 0;
        let mut mappings = 0;
        let bottom = layout.bounds.bottom();
        let top = layout.bounds.top();
        for (index, edge) in composition.edges.iter().enumerate() {
            let Some((&start, &end)) = endpoints
                .get(&(&edge.from.0, edge.from.1.as_str()))
                .zip(endpoints.get(&(&edge.to.0, edge.to.1.as_str())))
            else {
                continue;
            };
            let mapping = matches!(edge.id, EdgeId::PublicMapping(_));
            let end_side = if mapping && end.x == layout.nodes[&edge.to.0].rect.right() {
                1.
            } else {
                -1.
            };
            let start = start + vec2(MARKER * 0.5, 0.);
            let end = end + vec2(MARKER * 0.5 * end_side, 0.);
            let forward = (end_side < 0. && end.x > start.x + 24.)
                .then(|| curved_wire(start, end))
                .filter(|points| {
                    !layout.nodes.iter().any(|(key, node)| {
                        *key != edge.from.0
                            && *key != edge.to.0
                            && crosses_node(points, node.rect.expand(MARKER))
                    })
                });
            let points = if let Some(points) = forward {
                points
            } else if mapping {
                let track = top - 24. - mappings as f32 * 14.;
                let departure = 20. + (mappings % 6) as f32 * 11.;
                mappings += 1;
                feedback_wire(start, end, track, departure, end_side)
            } else {
                let track = bottom + 30. + feedback as f32 * 14.;
                feedback += 1;
                feedback_wire(start, end, track, 28., -1.)
            };
            let mut bounds = Rect::NOTHING;
            for point in &points {
                bounds.extend_with(*point);
            }
            layout.bounds = layout.bounds.union(bounds);
            layout.wires.push(Wire {
                index,
                id: edge.id.clone(),
                points,
                bounds,
                focus_bounds: bounds
                    .union(layout.nodes[&edge.from.0].rect.expand(MARKER))
                    .union(layout.nodes[&edge.to.0].rect.expand(MARKER)),
            });
        }
        layout
    }

    pub(super) fn selected(&self, selection: Option<&Selection>) -> Option<Rect> {
        match selection? {
            Selection::Node(key) => self.nodes.get(key).map(|node| node.rect.expand(MARKER)),
            Selection::Connection(id) => self
                .wires
                .iter()
                .find(|wire| matches!(&wire.id, EdgeId::Connection(connection) if connection == id))
                .map(|wire| wire.focus_bounds),
            Selection::PublicMapping(port) => self
                .wires
                .iter()
                .find(|wire| matches!(&wire.id, EdgeId::PublicMapping(name) if name == port))
                .map(|wire| wire.focus_bounds),
            _ => None,
        }
    }
}

fn crosses_node(path: &[Pos2], rect: Rect) -> bool {
    path.windows(2)
        .any(|segment| rect.intersects(Rect::from_two_pos(segment[0], segment[1])))
}

fn side(node: &Node, port: &Port) -> usize {
    if node.exposes_public_mappings() {
        return 1;
    }
    match port.direction {
        Some(Direction::Input) => 0,
        Some(Direction::Output) => 1,
        None => 2,
    }
}

fn counts(node: &Node) -> [usize; 3] {
    let mut counts = [0; 3];
    for port in &node.ports {
        counts[side(node, port)] += 1;
    }
    counts
}

pub(super) fn signature(composition: &Composition) -> u64 {
    let mut hash = DefaultHasher::new();
    for node in &composition.nodes {
        node.key.hash(&mut hash);
        for port in &node.ports {
            port.path.hash(&mut hash);
            side(node, port).hash(&mut hash);
            port.connectable.hash(&mut hash);
        }
    }
    for edge in &composition.edges {
        edge.id.hash(&mut hash);
        edge.from.hash(&mut hash);
        edge.to.hash(&mut hash);
    }
    hash.finish()
}

/// Layer forward flow. In a cycle, keep the strongest fan-out forward where possible.
fn columns(composition: &Composition) -> Vec<usize> {
    let nodes = &composition.nodes;
    let index = nodes
        .iter()
        .enumerate()
        .map(|(i, n)| (&n.key, i))
        .collect::<BTreeMap<_, _>>();
    let mut outgoing = vec![BTreeSet::new(); nodes.len()];
    let mut incoming = vec![0; nodes.len()];
    for edge in &composition.edges {
        if matches!(edge.id, EdgeId::PublicMapping(_)) {
            continue;
        }
        if let Some((&from, &to)) = index.get(&edge.from.0).zip(index.get(&edge.to.0))
            && from != to
            && outgoing[from].insert(to)
        {
            incoming[to] += 1;
        }
    }
    let unconnected = (0..nodes.len())
        .filter(|&i| incoming[i] == 0 && outgoing[i].is_empty())
        .collect::<Vec<_>>();
    let mut remaining = (0..nodes.len()).collect::<BTreeSet<_>>();
    let mut ready = remaining
        .iter()
        .filter(|&&i| incoming[i] == 0)
        .copied()
        .collect::<BTreeSet<_>>();
    let mut rank = vec![0; nodes.len()];
    while !remaining.is_empty() {
        let next = ready.pop_first().unwrap_or_else(|| {
            remaining
                .iter()
                .copied()
                .max_by_key(|&node| {
                    let successors = outgoing[node]
                        .iter()
                        .filter(|target| remaining.contains(target))
                        .count();
                    (
                        successors,
                        Reverse(incoming[node]),
                        !matches!(nodes[node].key, NodeKey::Driver(_)),
                        Reverse(node),
                    )
                })
                .expect("nodes remain")
        });
        remaining.remove(&next);
        for &target in &outgoing[next] {
            if remaining.contains(&target) {
                rank[target] = rank[target].max(rank[next] + 1);
                incoming[target] -= 1;
                if incoming[target] == 0 {
                    ready.insert(target);
                }
            }
        }
    }
    for (i, node) in unconnected.into_iter().enumerate() {
        rank[node] = i / 4;
    }
    rank
}

pub(super) fn curved_wire(start: Pos2, end: Pos2) -> Vec<Pos2> {
    let distance = (end.x - start.x).abs().max(32.) * 0.46;
    let control = [
        start,
        start + vec2(distance, 0.),
        end - vec2(distance, 0.),
        end,
    ];
    (0..=18)
        .map(|step| {
            let t = step as f32 / 18.;
            let u = 1. - t;
            (control[0].to_vec2() * u.powi(3)
                + control[1].to_vec2() * (3. * u * u * t)
                + control[2].to_vec2() * (3. * u * t * t)
                + control[3].to_vec2() * t.powi(3))
            .to_pos2()
        })
        .collect()
}

fn feedback_wire(start: Pos2, end: Pos2, track: f32, departure: f32, end_side: f32) -> Vec<Pos2> {
    let points = [
        start,
        start + vec2(departure, 0.),
        pos2(start.x + departure, track),
        pos2(end.x + 28. * end_side, track),
        end + vec2(28. * end_side, 0.),
        end,
    ];
    let mut rounded = vec![start];
    for points in points.windows(3) {
        let [a, corner, b] = [points[0], points[1], points[2]];
        let radius = 10_f32
            .min(a.distance(corner) / 2.)
            .min(b.distance(corner) / 2.);
        let before = corner + (a - corner).normalized() * radius;
        let after = corner + (b - corner).normalized() * radius;
        rounded.push(before);
        for step in 1..=4 {
            let t = step as f32 / 4.;
            rounded.push(before.lerp(corner, t).lerp(corner.lerp(after, t), t));
        }
    }
    rounded.push(end);
    rounded
}

pub(super) fn node_at<'a>(
    composition: &'a Composition,
    layout: &Layout,
    point: Pos2,
) -> Option<&'a Node> {
    composition.nodes.iter().rev().find(|node| {
        layout.nodes[&node.key]
            .rect
            .expand(MARKER * 0.5)
            .contains(point)
    })
}

pub(super) fn wire_at(layout: &Layout, point: Pos2, radius: f32) -> Option<&Wire> {
    layout
        .wires
        .iter()
        .filter(|wire| wire.bounds.expand(radius).contains(point))
        .filter_map(|wire| {
            let distance = wire
                .points
                .windows(2)
                .map(|points| {
                    let direction = points[1] - points[0];
                    let projection = (point - points[0]).dot(direction)
                        / direction.length_sq().max(f32::EPSILON);
                    point.distance_sq(points[0] + direction * projection.clamp(0., 1.))
                })
                .min_by(f32::total_cmp)?;
            (distance <= radius * radius).then_some((wire, distance))
        })
        .min_by(|(_, first), (_, second)| first.total_cmp(second))
        .map(|(wire, _)| wire)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{app::Editor, documents::DocumentSession};

    #[test]
    fn collector_fans_out_from_collection_before_routing_its_feedback() {
        let source = crate::test_data::path("library/systems/robots/mobile-collector/system.xml");
        let mut editor = Editor::testing(DocumentSession::open(source).unwrap());
        let document = editor.document().unwrap();
        let composition = Composition::read(&mut editor, &document);
        let layout = Layout::new(&composition, None);
        let column = |id| {
            let node = NodeKey::Behavior(phoxal::model::identity::ObjectId::new(id).unwrap());
            layout.nodes[&node].rect.left()
        };
        assert!(column("depth_obstacle") < column("collection"));
        assert!(column("collection") < column("mission"));
        assert!(column("mission") < column("motion"));
        assert!(column("motion") < column("odometry"));

        let wire = |id| {
            layout
                .wires
                .iter()
                .find(|wire| matches!(&wire.id, EdgeId::Connection(key) if key.as_str() == id))
                .unwrap()
        };
        let command = wire("collection_drive");
        assert!(command.points.windows(2).all(|p| p[0].x <= p[1].x));
        let feedback = wire("collection_odometry");
        assert!(feedback.points.first().unwrap().x > feedback.points.last().unwrap().x);
        let selection = Selection::Connection(
            phoxal::model::identity::ObjectId::new("collection_odometry").unwrap(),
        );
        let bounds = layout.selected(Some(&selection)).unwrap();
        let edge = &composition.edges[feedback.index];
        assert!(bounds.contains_rect(layout.nodes[&edge.from.0].rect));
        assert!(bounds.contains_rect(layout.nodes[&edge.to.0].rect));
        assert_eq!(layout.wires.len(), composition.edges.len());
    }

    #[test]
    fn forward_curve_checks_the_path_through_intermediate_columns() {
        let path = curved_wire(pos2(0., 0.), pos2(600., 120.));
        let obstacle = Rect::from_min_size(pos2(240., 45.), vec2(130., 24.));
        let clear = obstacle.translate(vec2(0., 160.));
        assert!(crosses_node(&path, obstacle));
        assert!(!crosses_node(&path, clear));
    }
}
