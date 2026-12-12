//! Browser and Inspector around a document-local viewport.
use super::*;
use std::path::{Path, PathBuf};
use widgets::surface::Surface;

#[derive(Default)]
pub(super) struct Panels {
    pub(super) destination: Option<PathBuf>,
    pub(super) preview: Option<Preview>,
}

type AddMenu = fn(&mut egui::Ui, &mut Editor);

#[derive(Clone)]
pub(super) enum Preview {
    Collection(String, Option<AddMenu>),
    Project(Kind, Option<(String, PathBuf)>),
}

pub(super) fn inspect(editor: &mut Editor, preview: Preview) {
    if editor.navigation_has_edit() {
        editor.fail("Apply or cancel the current edit before inspecting another item.".into());
        return;
    }
    if activity::Activity::current(editor) == activity::Activity::Design {
        object_editor::cancel_clean(editor);
        if let Some(session) = editor.session.as_mut() {
            session.selection = None;
        }
        editor.construction.clear_selection();
    }
    editor.preferences.inspector_hidden = false;
    editor.activity.panels.preview = Some(preview);
}

pub(super) fn identity(ui: &mut egui::Ui, name: &str, kind: Kind, owner: &str) {
    ui.label(egui::RichText::new(name).strong());
    ui.colored_label(
        theme::document(kind).color(),
        format!("{} · {owner}", kind.label()),
    );
    ui.add_space(theme::GAP);
}

fn preview_panel(ui: &mut egui::Ui, editor: &mut Editor, preview: Preview) {
    egui::ScrollArea::vertical()
        .id_salt("inspect-browser")
        .show(ui, |ui| match preview {
            Preview::Collection(title, add) => {
                structure::inspect_collection(ui, editor, &title, add)
            }
            Preview::Project(kind, target) => activity::explorer::inspect(ui, editor, kind, target),
        });
}

pub(super) fn browser(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    contents: impl FnOnce(&mut egui::Ui, &mut Editor, &str) -> usize,
) {
    if work_area_maximized(editor) || editor.preferences.structure_collapsed {
        return;
    }
    structure::panel(ui, editor, |ui, editor| {
        let query = structure::browser_header(ui, editor, |editor| {
            editor.preferences.structure_collapsed = true
        });
        widgets::tree::results(ui, &query, |ui| contents(ui, editor, &query));
    });
}

pub(super) fn inspector_id(editor: &Editor) -> egui::Id {
    egui::Id::new(("development-inspector", &editor.active))
}

pub(super) fn inspector(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    contents: impl FnOnce(&mut egui::Ui, &mut Editor),
) {
    use ui::panels::{ResizeEdge, dock_grip, dock_resize};
    if work_area_maximized(editor) || editor.preferences.inspector_hidden {
        return;
    }
    let id = inspector_id(editor);
    let edge = ResizeEdge::Left;
    let width = &mut editor.preferences.inspector_width;
    *width = width.clamp(240., 380.);
    if let Some(size) = dock_resize(ui, "development-inspector", edge, *width, 240.0..=380.0) {
        *width = size;
    }
    let panel = egui::Panel::right(id)
        .show_separator_line(false)
        .resizable(false)
        .exact_size(*width)
        .frame(
            Surface::Properties
                .frame()
                .inner_margin(egui::Margin::symmetric(12, 0)),
        )
        .show(ui, |ui| {
            widgets::panel_header::section(ui, "Inspector", |ui| {
                if editor.activity.panels.preview.is_some() {
                    if toggle(ui, Icon::Close, "Close inspection") {
                        editor.activity.panels.preview = None;
                    }
                } else if toggle(ui, Icon::PanelRight, "Hide Inspector") {
                    editor.preferences.inspector_hidden = true;
                }
            });
            if let Some(preview) = editor.activity.panels.preview.clone() {
                preview_panel(ui, editor, preview);
            } else {
                contents(ui, editor);
            }
        });
    dock_grip(ui, panel.response.rect, edge);
}

fn toggle(ui: &mut egui::Ui, icon: Icon, label: &str) -> bool {
    widgets::button::toolbar_icon(ui, icon, label, label, None, true).clicked()
}

pub(super) fn toolbar<R>(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    tools: impl FnOnce(&mut egui::Ui, &mut Editor) -> R,
) -> R {
    egui::Panel::top("development-toolbar")
        .resizable(false)
        .exact_size(48.)
        .show_separator_line(false)
        .frame(
            Surface::Canvas
                .frame()
                .inner_margin(egui::Margin::symmetric(8, 0)),
        )
        .show(ui, |ui| {
            ui.allocate_ui_with_layout(
                egui::vec2(ui.available_width(), 48.),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.spacing_mut().item_spacing.x = 4.;
                    if !work_area_maximized(editor)
                        && editor.preferences.structure_collapsed
                        && toggle(ui, Icon::PanelLeft, "Show Browser")
                    {
                        editor.preferences.structure_collapsed = false;
                    }
                    let mut area = ui.available_rect_before_wrap();
                    if !work_area_maximized(editor) && editor.preferences.inspector_hidden {
                        let mut right = ui.new_child(
                            egui::UiBuilder::new()
                                .max_rect(ui.available_rect_before_wrap())
                                .layout(egui::Layout::right_to_left(egui::Align::Center)),
                        );
                        if toggle(&mut right, Icon::PanelRight, "Show Inspector") {
                            editor.preferences.inspector_hidden = false;
                        }
                        area.max.x = right.min_rect().left() - 4.;
                    }
                    tools(
                        &mut ui.new_child(
                            egui::UiBuilder::new()
                                .id_salt("viewport-tools")
                                .max_rect(area),
                        ),
                        editor,
                    )
                },
            )
            .inner
        })
        .inner
}

pub(super) use widgets::tree::matches;

pub(super) fn open_source(editor: &mut Editor, owner: &Path) {
    let manifest = editor
        .resolved
        .as_ref()
        .and_then(|root| root.definitions.get(owner))
        .and_then(|document| phoxal_project::rust_manifest(owner, &document.document));
    let Some(manifest) = manifest else {
        editor.fail("Source is unavailable for this definition.".into());
        return;
    };
    if let Err(error) = crate::code_editor::open(editor, owner, &manifest) {
        editor.fail(error);
    }
}

/// A parked document keeps its current activity. Only a new tab needs
/// an initial source file. Defer navigation until panel state is restored.
pub(super) fn source_tab(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    path: &Path,
    name: &str,
    compact: Option<bool>,
) {
    let existing = editor.has_document_tab(path);
    if tab_button(ui, editor, existing, name, compact) {
        visit_source(editor, path);
    }
}

pub(super) fn visit_source(editor: &mut Editor, path: &Path) {
    if editor.has_document_tab(path) {
        editor.activity.panels.destination = Some(path.to_owned());
    } else {
        open_source(editor, path);
    }
}

/// Use only as much of the path as needed to distinguish namesakes.
pub(super) fn distinguishing_path<'a>(
    path: &Path,
    peers: impl Iterator<Item = &'a Path> + Clone,
) -> String {
    if peers.clone().next().is_none() {
        return String::new();
    }
    for parent in path.ancestors().skip(1) {
        if let Ok(suffix) = path.strip_prefix(parent)
            && !peers.clone().any(|other| other.ends_with(suffix))
        {
            return suffix.display().to_string();
        }
    }
    path.display().to_string()
}

/// Preserve room for the destination even when the name wraps.
pub(super) fn document_row(
    ui: &mut egui::Ui,
    editor: &Editor,
    entry: widgets::tree::TreeRow<'_>,
    path: &Path,
) -> (egui::Response, bool) {
    linked_row(ui, editor, path, entry.label, entry.selected, |ui| {
        entry.show_wrapped(ui)
    })
}

pub(super) fn linked_row(
    ui: &mut egui::Ui,
    editor: &Editor,
    path: &Path,
    name: &str,
    selected: bool,
    draw: impl FnOnce(&mut egui::Ui) -> egui::Response,
) -> (egui::Response, bool) {
    let existing = editor.has_document_tab(path);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.;
        let row = ui
            .allocate_ui_with_layout(
                egui::vec2((ui.available_width() - 48.).max(0.), 28.),
                egui::Layout::top_down(egui::Align::Min),
                draw,
            )
            .inner;
        let mut open = tab_button(ui, editor, existing, name, Some(selected));
        row.context_menu(|ui| {
            if tab_button(ui, editor, existing, name, None) {
                open = true;
                ui.close();
            }
        });
        (row, open)
    })
    .inner
}

pub(super) fn tab_button(
    ui: &mut egui::Ui,
    editor: &Editor,
    existing: bool,
    name: &str,
    compact: Option<bool>,
) -> bool {
    let (icon, label, help) = if existing {
        (Icon::Forward, "Go to tab", format!("Go to {name} tab"))
    } else {
        (
            Icon::Plus,
            "Open in new tab",
            format!("Open {name} in a new tab"),
        )
    };
    let blocker = editor.tab_navigation_allowed().err();
    let enabled = blocker.is_none() && (existing || !crate::code_editor::launching(editor));
    let response = if let Some(selected) = compact {
        let response = widgets::button::toolbar_glyph_button(
            ui,
            &help,
            None,
            enabled,
            egui::vec2(46., 28.),
            |_, _, _| {},
        );
        let color = if !enabled {
            theme::DISABLED
        } else if selected || response.hovered() {
            theme::ACCENT
        } else {
            theme::SECONDARY
        };
        let center = response.rect.center();
        ui::icons::paint_sized(
            ui.painter(),
            center - egui::vec2(13., 0.),
            icon,
            color.color(),
            14.,
        );
        ui.painter().text(
            center + egui::vec2(7., 0.),
            egui::Align2::CENTER_CENTER,
            "Tab",
            egui::FontId::proportional(12.),
            color.color(),
        );
        response
    } else {
        widgets::button::icon_action(ui, icon, label, widgets::Action::Ordinary, enabled)
    };
    response
        .on_hover_text(help)
        .on_disabled_hover_text(blocker.unwrap_or_default())
        .clicked()
}

/// Sibling views stay ahead of the commands and file tabs they control.
pub(super) fn views(ui: &mut egui::Ui, labels: &[&str], selected: usize) -> Option<usize> {
    let id = ui.make_persistent_id("workspace-views");
    widgets::tabs::row(
        ui,
        id,
        selected,
        &vec![ui.is_enabled(); labels.len()],
        |ui, i, active| {
            let label = labels[i];
            let color = if active {
                theme::ACCENT.color()
            } else {
                theme::SECONDARY.color()
            };
            let response = ui.add(
                egui::Button::new(
                    egui::RichText::new(label)
                        .font(ui::typography::semibold(13.))
                        .color(color),
                )
                .frame(false)
                .min_size(egui::vec2(76., 38.)),
            );
            if active {
                ui.painter().hline(
                    response.rect.x_range().shrink(6.),
                    response.rect.bottom(),
                    egui::Stroke::new(2., color),
                );
            }
            theme::focus(ui, &response);
            response
        },
    )
    .filter(|&i| i != selected)
}
