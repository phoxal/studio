use super::*;

pub(super) fn show(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    composition: &Composition,
    state: &mut State,
) {
    widgets::panel_header::section(ui, "Development Browser", |ui| {
        if widgets::button::toolbar_icon(
            ui,
            Icon::PanelLeft,
            "Hide Development Browser",
            "Collapse the browser.",
            None,
            true,
        )
        .clicked()
        {
            state.browser_collapsed = true;
            ui.ctx().request_repaint();
        }
    });
    egui::ScrollArea::vertical()
        .id_salt("development-objects")
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.;
            if row(
                ui,
                Icon::Connect,
                "Composition",
                "",
                matches!(
                    state.selection,
                    Selection::Composition | Selection::Connection(_) | Selection::NewConnection
                ),
            )
            .clicked()
            {
                state.select(editor, ui.ctx(), Selection::Composition);
            }
            let controller = composition.node(&NodeKey::Controller);
            let selected = matches!(
                state.selection,
                Selection::Controller
                    | Selection::Node(NodeKey::Controller)
                    | Selection::PublicMapping(_)
            );
            if controller.is_none() && editor.editable() {
                super::add_controller_action(ui, editor, state);
            } else {
                let entry = row(ui, Icon::System, "Controller", "", selected);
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
                    && let Some(manifest) = editor
                        .active
                        .as_ref()
                        .zip(editor.document())
                        .and_then(|(owner, doc)| phoxal_project::rust_manifest(owner, &doc))
                    && let Some(owner) = editor.active.clone()
                    && let Err(error) = super::super::source_editor::open(editor, &owner, &manifest)
                {
                    editor.fail(error);
                }
            }
            ui.add_space(theme::GAP);
            ui.separator();
            ui.add_space(2.);
            for drivers in [false, true] {
                let (title, icon, group, collapsed) = if drivers {
                    (
                        "Drivers",
                        Icon::Driver,
                        Selection::Drivers,
                        state.drivers_collapsed,
                    )
                } else {
                    (
                        "Behaviors",
                        Icon::FileCode,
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
                    .collect();
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.;
                    if nodes.is_empty() {
                        ui.add_space(18.);
                    } else {
                        let toggle = ui.add(
                            egui::Button::new("")
                                .min_size(egui::vec2(18., 28.))
                                .frame(false),
                        );
                        widgets::tree::paint_chevron(
                            ui.painter(),
                            toggle.rect.center(),
                            !collapsed,
                        );
                        let label =
                            format!("{} {title}", if collapsed { "Expand" } else { "Collapse" });
                        toggle.widget_info(|| {
                            egui::WidgetInfo::labeled(
                                egui::WidgetType::CollapsingHeader,
                                toggle.enabled(),
                                &label,
                            )
                        });
                        ui.ctx().accesskit_node_builder(toggle.id, |node| {
                            node.set_expanded(!collapsed)
                        });
                        if toggle.on_hover_text(label).clicked() {
                            if drivers {
                                state.drivers_collapsed = !collapsed;
                            } else {
                                state.behaviors_collapsed = !collapsed;
                            }
                        }
                    }
                    if row(
                        ui,
                        icon,
                        title,
                        &nodes.len().to_string(),
                        state.selection == group
                            || drivers && matches!(state.selection, Selection::Component(_)),
                    )
                    .clicked()
                    {
                        state.select(editor, ui.ctx(), group);
                    }
                });
                if !collapsed {
                    ui.indent(("occurrences", title), |ui| {
                        for node in nodes {
                            ui.push_id(&node.key, |ui| {
                                let selected = Selection::Node(node.key.clone());
                                let entry = tree_row(
                                    icon,
                                    node.display_title(),
                                    state.selection == selected,
                                );
                                let response = if node.occurrence_title.is_some() && drivers {
                                    entry.show_wrapped(ui)
                                } else {
                                    entry.show(ui)
                                };
                                let mut help = format!("{}\n{}", node.title, node.subtitle);
                                if let Some(owner) = &node.owner {
                                    help.push_str(&format!("\n{owner}"));
                                }
                                if response.on_hover_text(help).clicked() {
                                    state.select(editor, ui.ctx(), selected);
                                }
                            });
                        }
                    });
                }
            }
        });
}

fn row(ui: &mut egui::Ui, icon: Icon, title: &str, detail: &str, selected: bool) -> egui::Response {
    tree_row(icon, title, selected).show_with_detail(ui, detail, None)
}

fn tree_row(icon: Icon, title: &str, selected: bool) -> widgets::tree::TreeRow<'_> {
    widgets::tree::TreeRow {
        label: title,
        icon,
        icon_color: if selected {
            theme::ACCENT.color()
        } else {
            theme::SECONDARY.color()
        },
        selected,
        muted: false,
    }
}
