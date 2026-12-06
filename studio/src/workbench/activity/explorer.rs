//! Persistent navigation between Project definitions.
use super::{entities, navigation, *};
use std::path::{Path, PathBuf};

const ID: &str = "project-explorer";
const MIN_WIDTH: f32 = 188.;
const MAX_WIDTH: f32 = 360.;
const GROUPS: [(Kind, &str, Icon); 5] = [
    (Kind::System, "System", Icon::System),
    (Kind::Component, "Components", Icon::Solid),
    (Kind::Scene, "Scenes", Icon::Scene),
    (Kind::Scenario, "Scenarios", Icon::Experiment),
    (Kind::Behavior, "Behaviors", Icon::FileCode),
];

pub(in crate::workbench) fn reveal(editor: &mut Editor, kind: Kind) {
    if entities::can_browse(editor) {
        super::super::restore_work_area(editor);
        editor.preferences.project_explorer.collapsed = false;
        editor.activity.explorer_focus = Some(kind);
    }
}

pub(in crate::workbench) fn show(root: &mut egui::Ui, editor: &mut Editor) {
    use ui::panels::{ResizeEdge, dock_grip, dock_resize};

    let Some(manifest) = navigation::project_manifest(editor).map(Path::to_owned) else {
        return;
    };
    if work_area_maximized(editor) {
        return;
    }
    let collapsed = editor.preferences.project_explorer.collapsed;
    let width = if collapsed {
        40.
    } else {
        let maximum = (root.available_width() * 0.31).clamp(MIN_WIDTH, MAX_WIDTH);
        let width = editor
            .preferences
            .project_explorer
            .width
            .clamp(MIN_WIDTH, maximum);
        if let Some(resized) = dock_resize(root, ID, ResizeEdge::Right, width, MIN_WIDTH..=maximum)
        {
            editor.preferences.project_explorer.width = resized;
            resized
        } else {
            width
        }
    };
    let panel = egui::Panel::left(ID)
        .exact_size(width)
        .frame(
            widgets::surface::Surface::Structure
                .frame()
                .inner_margin(egui::Margin::symmetric(if collapsed { 4 } else { 10 }, 0)),
        )
        .show(root, |ui| {
            header(ui, editor, collapsed);
            ui.separator();
            if collapsed {
                None
            } else {
                contents(ui, editor, &manifest)
            }
        });
    if !collapsed {
        dock_grip(root, panel.response.rect, ResizeEdge::Right);
    }
    match panel.inner {
        Some(Choice::Open(path, kind)) => {
            if let Err(error) = navigation::open_entity(editor, &path, kind) {
                editor.fail(error);
            }
        }
        Some(Choice::Create(Kind::Scenario)) => editor.begin_project_scenario(&manifest),
        Some(Choice::Create(kind)) => {
            crate::project_settings::create_resource(editor, &manifest, kind)
        }
        None => {}
    }
}

enum Choice {
    Open(PathBuf, Kind),
    Create(Kind),
}

fn header(ui: &mut egui::Ui, editor: &mut Editor, collapsed: bool) {
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), 46.),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            if !collapsed {
                ui.label(
                    egui::RichText::new("Project Explorer").font(ui::typography::semibold(14.)),
                );
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let label = if collapsed {
                    "Show Project Explorer"
                } else {
                    "Hide Project Explorer"
                };
                if widgets::button::toolbar_icon(ui, Icon::PanelLeft, label, label, None, true)
                    .clicked()
                {
                    editor.preferences.project_explorer.collapsed = !collapsed;
                    ui.ctx().request_repaint();
                }
            });
        },
    );
}

fn contents(ui: &mut egui::Ui, editor: &mut Editor, manifest: &Path) -> Option<Choice> {
    ui.add_space(5.);
    let targets = match super::super::design_targets::poll(editor, manifest, ui.ctx()) {
        Some(Ok(targets)) => targets.clone(),
        Some(Err(error)) => {
            ui.colored_label(theme::ERROR.color(), error);
            return None;
        }
        None => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.weak("Loading definitions…");
            });
            return None;
        }
    };
    let blocked = entities::navigation_blocker(editor);
    let writable = editor.can_save_work();
    let session = editor.session.as_ref()?;
    let selected = &session.entry;
    let focus = editor.activity.explorer_focus.take();
    let preferences = &mut editor.preferences.project_explorer;
    let project_directory = manifest.parent().unwrap_or(manifest);
    let has_system = targets.iter().any(|target| target.kind == Kind::System);
    let mut action = None;
    egui::ScrollArea::vertical()
        .auto_shrink(false)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 3.;
            for (index, (kind, title, icon)) in GROUPS.into_iter().enumerate() {
                let entries: Vec<_> = targets
                    .iter()
                    .filter(|target| target.kind == kind)
                    .collect();
                // Behaviors are available in Projects that own them. New Behaviors are authored in Develop.
                if kind == Kind::Behavior && entries.is_empty() {
                    continue;
                }
                let can_add = match kind {
                    Kind::System => !has_system,
                    Kind::Behavior => false,
                    _ => true,
                };
                let add_label = format!("New {}…", kind.label());
                let mut add = false;
                let response = ui
                    .horizontal(|ui| {
                        let width = ui.available_width()
                            - if can_add {
                                30. + ui.spacing().item_spacing.x
                            } else {
                                0.
                            };
                        let response = group(ui, title, icon, width, preferences.expanded[index]);
                        if can_add {
                            add = widgets::button::toolbar_icon(
                                ui,
                                Icon::Plus,
                                &format!("Add {}", kind.label()),
                                &add_label,
                                None,
                                writable
                                    && blocked.is_none()
                                    && (kind != Kind::Scenario || has_system),
                            )
                            .on_disabled_hover_text(blocked.unwrap_or(
                                if kind == Kind::Scenario && !has_system {
                                    "Create a Project System before adding a Project Scenario."
                                } else {
                                    "This Project is read-only."
                                },
                            ))
                            .clicked();
                        }
                        response
                    })
                    .inner;
                if focus == Some(kind) {
                    preferences.expanded[index] = true;
                    response.request_focus();
                    response.scroll_to_me(Some(egui::Align::Center));
                } else if response.clicked() {
                    preferences.expanded[index] = !preferences.expanded[index];
                }
                if add {
                    preferences.expanded[index] = true;
                    action = Some(Choice::Create(kind));
                }
                if !preferences.expanded[index] {
                    continue;
                }
                ui.indent((ID, kind.label()), |ui| {
                    if entries.is_empty() {
                        if kind == Kind::Scenario && !has_system {
                            ui.weak("Add a System to create Scenarios.");
                        } else if writable && blocked.is_none() && can_add {
                            if (widgets::tree::TreeRow {
                                label: &add_label,
                                icon: Icon::Plus,
                                icon_color: theme::SECONDARY.color(),
                                selected: false,
                                muted: true,
                            })
                            .action(ui, "", false)
                            .clicked()
                            {
                                action = Some(Choice::Create(kind));
                            }
                        } else {
                            ui.weak("No definitions yet");
                        }
                        return;
                    }
                    let name = |target: &super::super::design_targets::Target| {
                        session.files().get(&target.path).map_or_else(
                            || target.name.clone(),
                            |state| state.document.header().name.clone(),
                        )
                    };
                    let mut entries: Vec<_> = entries
                        .into_iter()
                        .map(|target| (name(target), target))
                        .collect();
                    entries
                        .sort_by(|(left, a), (right, b)| left.cmp(right).then(a.path.cmp(&b.path)));
                    for (index, (name, target)) in entries.iter().enumerate() {
                        let relative = target
                            .path
                            .strip_prefix(project_directory)
                            .unwrap_or(&target.path);
                        let duplicate = index
                            .checked_sub(1)
                            .is_some_and(|previous| entries[previous].0 == *name)
                            || entries.get(index + 1).is_some_and(|(next, _)| next == name);
                        let title = if duplicate {
                            format!("{name} · {}", relative.display())
                        } else {
                            name.clone()
                        };
                        let selected = *selected == target.path;
                        let row = ui
                            .push_id(&target.path, |ui| {
                                ui.add_enabled_ui(blocked.is_none(), |ui| {
                                    widgets::tree::TreeRow {
                                        label: &title,
                                        icon,
                                        icon_color: theme::SECONDARY.color(),
                                        selected,
                                        muted: false,
                                    }
                                    .show_with_detail(
                                        ui,
                                        "",
                                        selected.then_some(Icon::Check),
                                    )
                                })
                                .inner
                            })
                            .inner;
                        ui.ctx().accesskit_node_builder(row.id, |node| {
                            node.set_label(format!("{title}, Project {} definition", kind.label()));
                        });
                        if row
                            .on_hover_ui(|ui| {
                                ui.label(name);
                                ui.weak(relative.display().to_string());
                            })
                            .on_disabled_hover_text(blocked.unwrap_or_default())
                            .clicked()
                        {
                            action = Some(Choice::Open(target.path.clone(), kind));
                        }
                    }
                });
            }
        });
    action
}

fn group(ui: &mut egui::Ui, title: &str, icon: Icon, width: f32, expanded: bool) -> egui::Response {
    let response = ui.add(
        egui::Button::new("")
            .frame(false)
            .min_size(egui::vec2(width, 30.)),
    );
    response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::CollapsingHeader,
            ui.is_enabled(),
            format!("{title} in Project Explorer"),
        )
    });
    ui.ctx()
        .accesskit_node_builder(response.id, |node| node.set_expanded(expanded));
    let rect = response.rect;
    let at = |offset| egui::pos2(rect.left() + offset, rect.center().y);
    if response.hovered() {
        ui.painter().rect_filled(rect, 5., theme::HOVER.color());
    }
    widgets::tree::paint_chevron(ui.painter(), at(10.), expanded);
    ui::icons::paint(ui.painter(), at(29.), icon, theme::SECONDARY.color());
    ui.painter().text(
        at(44.),
        egui::Align2::LEFT_CENTER,
        title,
        ui::typography::semibold(13.),
        theme::TEXT.color(),
    );
    if response.has_focus() {
        theme::focus_field(ui, rect, 5);
    }
    response
}
