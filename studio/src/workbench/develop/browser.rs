use super::*;

pub(super) fn show(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    composition: &Composition,
    state: &mut State,
    query: &str,
    files: impl FnOnce(&mut egui::Ui, &mut Editor, &str) -> usize,
) -> usize {
    egui::ScrollArea::vertical()
        .id_salt("development-objects")
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.;
            let mut count = [
                "Software Composition",
                "Software Controller",
                "Hardware Host",
                "Hardware Wiring",
            ]
            .into_iter()
            .filter(|label| workspace::matches(query, label))
            .count();
            if query.is_empty() {
                widgets::inspector::caption(ui, "SOFTWARE");
            }
            if workspace::matches(query, "Software Composition")
                && row(
                    ui,
                    Icon::Connect,
                    "Composition",
                    matches!(
                        state.selection,
                        Selection::Composition
                            | Selection::Connection(_)
                            | Selection::NewConnection
                    ),
                )
                .clicked()
            {
                state.select(editor, ui.ctx(), Selection::Composition);
            }
            if workspace::matches(query, "Software Controller") {
                let controller = composition.node(&NodeKey::Controller);
                let selected = matches!(
                    state.selection,
                    Selection::Controller
                        | Selection::Node(NodeKey::Controller)
                        | Selection::PublicMapping(_)
                );
                let can_add = controller.is_none() && editor.editable() && query.is_empty();
                let entry = ui
                    .horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 2.;
                        ui.add_space(20.);
                        let entry = widgets::tree::branch(
                            ui,
                            NodeKey::Controller.icon(),
                            "Controller",
                            "",
                            selected,
                            can_add,
                        );
                        if can_add {
                            super::add_controller_action(ui, editor, state, true);
                        }
                        entry
                    })
                    .inner;
                if entry.clicked() {
                    state.select(
                        editor,
                        ui.ctx(),
                        controller.map_or(Selection::Controller, |_| {
                            Selection::Node(NodeKey::Controller)
                        }),
                    );
                }
                if entry.double_clicked()
                    && let Some(node) = controller
                {
                    open_source(editor, node);
                }
            }
            count += files(ui, editor, query);
            ui.add_space(theme::GAP);
            for drivers in [false, true] {
                let (title, icon, group, collapsed) = if drivers {
                    (
                        "Drivers",
                        Icon::definition(Kind::Component),
                        Selection::Drivers,
                        state.drivers_collapsed,
                    )
                } else {
                    (
                        "Behaviors",
                        Icon::definition(Kind::Behavior),
                        Selection::Behaviors,
                        state.behaviors_collapsed,
                    )
                };
                let nodes: Vec<_> = composition
                    .nodes
                    .iter()
                    .filter(|node| {
                        if drivers {
                            matches!(node.key, NodeKey::Driver(_))
                        } else {
                            matches!(node.key, NodeKey::Behavior(_))
                        }
                    })
                    .filter(|node| {
                        query.is_empty()
                            || workspace::matches(
                                query,
                                &format!(
                                    "{title} {} {} {}",
                                    node.display_title(),
                                    node.title,
                                    node.subtitle
                                ),
                            )
                    })
                    .collect();
                if !query.is_empty() && nodes.is_empty() && !workspace::matches(query, title) {
                    continue;
                }
                count += nodes.len().max(1);
                let collapsed = collapsed && query.is_empty();
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.;
                    if widgets::tree::disclosure(
                        ui,
                        title,
                        (!nodes.is_empty() && query.is_empty()).then_some(!collapsed),
                    ) {
                        if drivers {
                            state.drivers_collapsed = !collapsed;
                        } else {
                            state.behaviors_collapsed = !collapsed;
                        }
                    }
                    let can_add = !drivers && editor.editable() && query.is_empty();
                    let selected = state.selection == group
                        || drivers && matches!(state.selection, Selection::Component(_));
                    let response = widgets::tree::branch(
                        ui,
                        icon,
                        title,
                        &nodes.len().to_string(),
                        selected,
                        can_add,
                    );
                    if response.clicked() {
                        state.select(editor, ui.ctx(), group);
                    }
                    if can_add {
                        super::behavior_menu(ui, editor, state, true);
                    }
                });
                if !collapsed {
                    widgets::tree::children(ui, title, |ui| {
                        for node in nodes {
                            ui.push_id(&node.key, |ui| {
                                let selected = Selection::Node(node.key.clone());
                                let entry = tree_row(
                                    node.key.icon(),
                                    node.display_title(),
                                    state.selection == selected,
                                );
                                let response = if let Some(source) = &node.source {
                                    let (row, open) =
                                        workspace::document_row(ui, editor, entry, source);
                                    if open {
                                        workspace::visit_source(editor, source);
                                    }
                                    row
                                } else {
                                    entry.show_wrapped(ui)
                                };
                                let mut help = node.inspection_help();
                                if node.source.is_some() {
                                    help.push_str("\nDouble-click to open source");
                                }
                                if response.double_clicked()
                                    && let Some(source) = &node.source
                                {
                                    workspace::visit_source(editor, source);
                                }
                                if response.on_hover_text(help).clicked() {
                                    state.select(editor, ui.ctx(), selected);
                                }
                            });
                        }
                    });
                }
            }
            ui.add_space(theme::SECTION_GAP);
            if ["Hardware Host", "Hardware Wiring"]
                .iter()
                .any(|label| workspace::matches(query, label))
            {
                widgets::inspector::caption(ui, "HARDWARE");
            }
            for (icon, label, selection) in [
                (Icon::Host, "Host", Selection::Host),
                (Icon::Connect, "Wiring", Selection::Wiring),
            ] {
                if workspace::matches(query, &format!("Hardware {label}"))
                    && row(ui, icon, label, state.selection == selection).clicked()
                {
                    state.select(editor, ui.ctx(), selection);
                }
            }
            count
        })
        .inner
}

fn row(ui: &mut egui::Ui, icon: Icon, title: &str, selected: bool) -> egui::Response {
    ui.horizontal(|ui| {
        ui.add_space(20.);
        tree_row(icon, title, selected).show(ui)
    })
    .inner
}

fn tree_row(icon: Icon, title: &str, selected: bool) -> widgets::tree::TreeRow<'_> {
    widgets::tree::TreeRow {
        label: title,
        icon,
        icon_color: theme::SECONDARY.color(),
        selected,
        muted: false,
    }
}
