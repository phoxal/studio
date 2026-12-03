use super::*;
use crate::workbench::system::connections::driver_occurrence_name;
use std::{borrow::Cow, collections::BTreeMap};

pub(super) fn show(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    composition: &Composition,
    state: &mut State,
    popup: bool,
) {
    ui.horizontal(|ui| {
        heading(ui, "Development");
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if widgets::button::toolbar_icon(
                ui,
                Icon::PanelLeft,
                "Hide Browser",
                "Hide the Development Browser.",
                None,
                true,
            )
            .clicked()
            {
                state.browser_collapsed = true;
                if popup {
                    ui.close();
                }
            }
        });
    });
    let before = state.selection.clone();
    ui.add_space(8.);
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
            if row(ui, Icon::System, "Controller", "", selected).clicked() {
                state.select(
                    editor,
                    ui.ctx(),
                    controller.map_or(Selection::Controller, |_| {
                        Selection::Node(NodeKey::Controller)
                    }),
                );
            }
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
                    let toggle = ui.add_enabled(
                        !nodes.is_empty(),
                        egui::Button::new("")
                            .min_size(egui::vec2(18., 28.))
                            .frame(false),
                    );
                    widgets::tree::paint_chevron(ui.painter(), toggle.rect.center(), !collapsed);
                    let label =
                        format!("{} {title}", if collapsed { "Expand" } else { "Collapse" });
                    toggle.widget_info(|| {
                        egui::WidgetInfo::labeled(
                            egui::WidgetType::CollapsingHeader,
                            toggle.enabled(),
                            &label,
                        )
                    });
                    ui.ctx()
                        .accesskit_node_builder(toggle.id, |node| node.set_expanded(!collapsed));
                    if toggle.on_hover_text(label).clicked() {
                        if drivers {
                            state.drivers_collapsed = !collapsed;
                        } else {
                            state.behaviors_collapsed = !collapsed;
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
                    let mut titles = BTreeMap::new();
                    for node in &nodes {
                        *titles.entry(node.title.as_str()).or_insert(0_usize) += 1;
                    }
                    ui.indent(("occurrences", title), |ui| {
                        for node in nodes {
                            ui.push_id(&node.key, |ui| {
                                let selected = Selection::Node(node.key.clone());
                                let repeated = titles[node.title.as_str()] > 1;
                                let label = occurrence_label(editor, node, repeated);
                                let entry = tree_row(icon, &label, state.selection == selected);
                                let response = if repeated && drivers {
                                    entry.show_wrapped(ui)
                                } else {
                                    entry.show(ui)
                                };
                                if response
                                    .on_hover_text(format!("{}\n{}", node.title, node.subtitle))
                                    .clicked()
                                {
                                    state.select(editor, ui.ctx(), selected);
                                }
                            });
                        }
                    });
                }
            }
        });
    if popup && state.selection != before {
        ui.close();
    }
}

pub(super) fn occurrence_label<'a>(
    editor: &'a Editor,
    node: &'a Node,
    repeated: bool,
) -> Cow<'a, str> {
    if repeated && let Some(occurrence) = &node.owner {
        if let Some(name) = driver_occurrence_name(editor, occurrence) {
            return Cow::Borrowed(name);
        }
        return Cow::Owned(format!("{occurrence} · {}", node.title));
    }
    Cow::Borrowed(&node.title)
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
