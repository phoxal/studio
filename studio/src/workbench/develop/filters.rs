//! Presentation filters for the graph. The Inspector and table continue to see the full System.
use super::*;
use std::collections::BTreeSet;

#[derive(Default, PartialEq)]
pub(super) struct Filters {
    query: String,
    category: Option<Category>,
    neighbors: Option<NodeKey>,
    connected_ports_only: bool,
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Category {
    Behavior,
    Driver,
    Controller,
}

impl Category {
    fn matches(self, key: &NodeKey) -> bool {
        matches!(
            (self, key),
            (Self::Behavior, NodeKey::Behavior(_))
                | (Self::Driver, NodeKey::Driver(_))
                | (Self::Controller, NodeKey::Controller)
        )
    }
}

impl Filters {
    pub(super) fn active(&self) -> bool {
        !self.query.trim().is_empty()
            || self.category.is_some()
            || self.neighbors.is_some()
            || self.connected_ports_only
    }

    pub(super) fn menu(
        &mut self,
        ui: &mut egui::Ui,
        selection: &Selection,
        composition: &Composition,
    ) {
        let menu = widgets::button::toolbar_icon(
            ui,
            Icon::View,
            "Graph filters",
            "Search nodes, isolate neighbors or filter visible ports.",
            Some(self.active()),
            true,
        );
        widgets::submenu::popup(&menu, |ui| {
            widgets::text_field::search(
                ui,
                &mut self.query,
                "Find nodes",
                "Search nodes and ports",
            );
            ui.add_space(theme::GAP);
            ui.horizontal_wrapped(|ui| {
                for (value, label) in [
                    (None, "All"),
                    (Some(Category::Behavior), "Behaviors"),
                    (Some(Category::Driver), "Drivers"),
                    (Some(Category::Controller), "Controller"),
                ] {
                    ui.selectable_value(&mut self.category, value, label);
                }
            });
            ui.checkbox(&mut self.connected_ports_only, "Connected ports only");
            if let Some(key) = &self.neighbors {
                let name = composition
                    .node(key)
                    .map_or("Unavailable node", Node::display_title);
                if ui.button(format!("Clear isolation · {name}")).clicked() {
                    self.neighbors = None;
                }
            } else if let Selection::Node(key) = selection
                && ui.button("Isolate node and neighbors").clicked()
            {
                self.neighbors = Some(key.clone());
            }
            ui.separator();
            if ui
                .add_enabled(self.active(), egui::Button::new("Reset graph filters"))
                .clicked()
            {
                *self = Self::default();
                ui.close();
            }
        });
    }

    pub(super) fn apply(&self, composition: &mut Composition) {
        let nearby = self.neighbors.as_ref().map(|key| {
            let mut visible = BTreeSet::from([key.clone()]);
            for edge in &composition.edges {
                if &edge.from.0 == key {
                    visible.insert(edge.to.0.clone());
                }
                if &edge.to.0 == key {
                    visible.insert(edge.from.0.clone());
                }
            }
            visible
        });
        let query = self.query.trim().to_lowercase();
        composition.nodes.retain(|node| {
            self.category
                .is_none_or(|category| category.matches(&node.key))
                && nearby
                    .as_ref()
                    .is_none_or(|nearby| nearby.contains(&node.key))
                && (query.is_empty()
                    || node.title.to_lowercase().contains(&query)
                    || node.display_title().to_lowercase().contains(&query)
                    || node.subtitle.to_lowercase().contains(&query)
                    || node
                        .ports
                        .iter()
                        .any(|port| port.path.to_lowercase().contains(&query)))
        });
        let visible: BTreeSet<_> = composition.nodes.iter().map(|node| &node.key).collect();
        composition
            .edges
            .retain(|edge| visible.contains(&edge.from.0) && visible.contains(&edge.to.0));
        if self.connected_ports_only {
            let ports: BTreeSet<_> = composition
                .edges
                .iter()
                .flat_map(|edge| [&edge.from, &edge.to])
                .map(|(key, path)| (key, path.as_str()))
                .collect();
            for node in &mut composition.nodes {
                node.ports
                    .retain(|port| ports.contains(&(&node.key, port.path.as_str())));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn isolating_and_filtering_graph_ports_leaves_the_full_system_intact() {
        let (_directory, mut editor) = super::super::qualification::fixture();
        let doc = editor.document().unwrap();
        let digest = doc.digest();
        let mut view = Composition::read(&mut editor, &doc);
        let node = NodeKey::Behavior(ObjectId::new("indicator").unwrap());
        let filter = Filters {
            neighbors: Some(node),
            connected_ports_only: true,
            ..Default::default()
        };
        filter.apply(&mut view);
        assert_eq!((view.nodes.len(), view.edges.len()), (2, 2));
        let only_drivers = Filters {
            category: Some(Category::Driver),
            connected_ports_only: true,
            ..Default::default()
        };
        only_drivers.apply(&mut view);
        assert_eq!(view.nodes.len(), 1);
        assert!(matches!(view.nodes[0].key, NodeKey::Driver(_)));
        assert!(view.nodes[0].ports.is_empty());
        assert!(view.edges.is_empty());
        let full = Composition::read(&mut editor, &doc);
        assert_eq!((full.nodes.len(), full.edges.len()), (2, 2));
        assert_eq!(doc.digest(), digest);
    }
}
