use super::file_actions::FileAction;
use super::search::actions::{REDO, SAVE, UNDO};
use super::*;
use std::path::Path;

const TAB_HEIGHT: f32 = 34.;
const TAB_ACTION: f32 = 24.;

pub(crate) fn work_name(editor: &Editor) -> Option<&str> {
    let session = editor.session.as_ref()?;
    let identity = editor.project_presentation.as_ref()?;
    Some(identity.project.as_ref().map_or_else(
        || session.root().header().name.as_str(),
        |project| project.name.as_str(),
    ))
}

pub(crate) fn work_name_matches(editor: &Editor, name: &str) -> bool {
    work_name(editor).is_some_and(|work| {
        work.chars()
            .flat_map(char::to_lowercase)
            .eq(name.chars().flat_map(char::to_lowercase))
    })
}

/// Reveal on navigation or layout changes, while allowing manual scrolling.
pub(super) fn reveal_tab(ui: &egui::Ui, current: Option<&Path>) -> bool {
    let key = ui.id().with("visible-tab");
    let width = ui.available_width();
    ui.data_mut(|data| {
        let previous = data.remove_temp::<(std::path::PathBuf, f32)>(key);
        if let Some(path) = current {
            data.insert_temp(key, (path.to_owned(), width));
        }
        current.map(|p| (p, width)) != previous.as_ref().map(|(p, w)| (p.as_path(), *w))
    })
}

pub(super) fn document_tabs(root: &mut egui::Ui, editor: &mut Editor) {
    egui::Panel::top("document-tabs")
        .show_separator_line(false)
        .exact_size(TAB_HEIGHT + 20.)
        .frame(
            widgets::surface::Surface::Chrome
                .frame()
                .inner_margin(egui::Margin::symmetric(12, 10)),
        )
        .show(root, |ui| {
            let size = egui::vec2(ui.available_width(), TAB_HEIGHT);
            ui.allocate_ui_with_layout(
                size,
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    let blocker = editor.tab_navigation_allowed().err();
                    let enabled = blocker.is_none();
                    let (logo, tint) = crate::ui::wordmark(ui.ctx());
                    ui.add(egui::Image::new((logo.id(), egui::vec2(88., 17.))).tint(tint));
                    ui.add_space(8.);
                    ui.add_enabled_ui(enabled, |ui| {
                        let open = widgets::button::chrome_menu(
                            ui,
                            Icon::Folder,
                            "Open",
                            "Open a file, recent work or a fresh starter room.",
                        );
                        widgets::submenu::popup(&open, |ui| open_menu(ui, editor));
                        if widgets::button::icon_action(
                            ui,
                            Icon::Plus,
                            "Start empty",
                            widgets::Action::Toolbar,
                            true,
                        )
                        .on_hover_text("Open an empty room. Your current work stays in this tab.")
                        .clicked()
                        {
                            FileAction::EmptyRoom.invoke(editor);
                        }
                    })
                    .response
                    .on_disabled_hover_text(blocker.as_deref().unwrap_or_default());
                    ui.separator();
                    if editor.session.is_some() {
                        activity::scoped_history(ui, editor);
                    }
                    let labels = editor.document_tabs();
                    ui.add_space(12.);
                    let mut area = ui.available_rect_before_wrap();
                    let activity = activity::Activity::current(editor);
                    if editor.session.is_some() && devices::active(editor, activity) {
                        let mut actions = ui.new_child(
                            egui::UiBuilder::new()
                                .id_salt("document-actions")
                                .max_rect(ui.available_rect_before_wrap())
                                .layout(egui::Layout::right_to_left(egui::Align::Center)),
                        );
                        actions.spacing_mut().item_spacing.x = 4.;
                        workspace_actions(&mut actions, editor);
                        source_conflict(&mut actions, editor);
                        area.max.x = actions.min_rect().left() - 8.;
                    }
                    let mut strip = ui.new_child(
                        egui::UiBuilder::new()
                            .id_salt("document-strip")
                            .max_rect(area),
                    );
                    let ui = &mut strip;
                    let current = labels
                        .iter()
                        .find(|tab| tab.active)
                        .map(|tab| tab.path.as_path());
                    let reveal_active = reveal_tab(ui, current);
                    egui::ScrollArea::horizontal()
                        .id_salt("open-documents")
                        .max_height(TAB_HEIGHT)
                        .min_scrolled_height(TAB_HEIGHT)
                        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                        .show(ui, |ui| {
                            ui.with_layout(egui::Layout::left_to_right(egui::Align::Min), |ui| {
                                ui.spacing_mut().item_spacing.x = 5.;
                                for tab in &labels {
                                    let suffix = tab_suffix(tab, &labels);
                                    ui.push_id(&tab.path, |ui| {
                                        document_tab(
                                            ui,
                                            editor,
                                            tab,
                                            &suffix,
                                            blocker.as_deref(),
                                            reveal_active,
                                        );
                                    });
                                }
                            });
                        });
                },
            );
        });
}

fn open_menu(ui: &mut egui::Ui, editor: &mut Editor) {
    use widgets::submenu::{command, section, separator};
    FileAction::Open.row(ui, editor);
    FileAction::Starter.row(ui, editor);
    if editor.session.is_some()
        && editor.preferences.show_recents
        && !editor.preferences.recents.is_empty()
    {
        separator(ui);
        section(ui, "Recent");
        super::file_actions::recent_menu(ui, editor, 5);
        if command(
            ui,
            Icon::Search,
            "All recent files…",
            "",
            true,
            "Search, tag and organize recent work.",
        ) {
            editor.browse_recents();
        }
    } else if editor.session.is_some()
        && command(
            ui,
            Icon::Search,
            "Find files…",
            "",
            true,
            "Find saved work in a folder.",
        )
    {
        editor.browse_recents();
    }
    separator(ui);
    FileAction::Library.row(ui, editor);
    if command(
        ui,
        Icon::Settings,
        "Settings…",
        "",
        true,
        "Adjust Studio preferences.",
    ) {
        editor.settings = true;
    }
}

fn tab_suffix(tab: &crate::app::TabLabel, labels: &[crate::app::TabLabel]) -> String {
    let peers = labels
        .iter()
        .filter(|other| other.name == tab.name && other.kind == tab.kind);
    if tab.draft {
        if peers.clone().count() == 1 {
            return String::new();
        }
        let number = peers
            .take_while(|other| other.path != tab.path)
            .filter(|other| other.draft)
            .count()
            + 1;
        return format!("Draft {number}");
    }
    super::workspace::distinguishing_path(
        &tab.path,
        peers
            .filter(|other| other.path != tab.path && !other.draft)
            .map(|other| other.path.as_path()),
    )
}

fn document_tab(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    tab: &crate::app::TabLabel,
    suffix: &str,
    blocker: Option<&str>,
    reveal_active: bool,
) {
    let kind_label = super::document_kind(tab.kind);
    let icon = super::document_icon(tab.kind);
    let accent = theme::document(tab.kind).color();
    let name = if suffix.is_empty() {
        tab.name.clone()
    } else {
        format!("{suffix} · {}", tab.name)
    };
    let title_font = ui::typography::semibold(13.);
    let title = ui
        .painter()
        .layout_no_wrap(name.clone(), title_font.clone(), theme::TEXT.color());
    let kind =
        ui.painter()
            .layout_no_wrap(kind_label.into(), egui::FontId::proportional(11.), accent);
    let name_width = title.size().x.min(205.).ceil();
    let title = if title.size().x > name_width {
        let mut layout = egui::text::LayoutJob::simple(
            name.clone(),
            title_font,
            theme::TEXT.color(),
            name_width,
        );
        layout.wrap.max_rows = 1;
        layout.wrap.break_anywhere = true;
        ui.painter().layout_job(layout)
    } else {
        title
    };
    let run_width = if tab.run_status.is_some() { 16. } else { 0. };
    let show_kind = tab.kind != Kind::Scenario || !tab.name.to_lowercase().ends_with("room");
    let text_width = name_width + if show_kind { 8. + kind.size().x } else { 0. };
    let select_width = 36. + text_width + run_width + if tab.dirty { 11. } else { 0. };
    let width = select_width + TAB_ACTION + 4.;
    let (rect, group) = ui.allocate_exact_size(egui::vec2(width, TAB_HEIGHT), egui::Sense::hover());
    if tab.active && reveal_active {
        group.scroll_to_me(Some(egui::Align::Center));
    }
    let rounding = egui::CornerRadius::same(5);
    if tab.active {
        ui.painter().rect_filled(
            rect,
            rounding,
            theme::RAISED.color().lerp_to_gamma(accent, 0.09),
        );
        let rule = rect
            .shrink2(egui::vec2(6., 0.))
            .with_min_y(rect.bottom() - 2.);
        ui.painter().rect_filled(rule, 1., accent);
    }
    let select_rect = rect.with_max_x(rect.left() + select_width);
    let label = format!(
        "{} · {}{}",
        kind_label,
        name,
        if tab.dirty { ", unsaved" } else { "" },
    );
    let response = ui
        .add_enabled_ui(blocker.is_none(), |ui| {
            ui.interact(select_rect, ui.id().with("select"), egui::Sense::click())
        })
        .inner;
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::SelectableLabel,
            blocker.is_none(),
            tab.active,
            label.as_str(),
        )
    });
    response.ctx.accesskit_node_builder(response.id, |node| {
        node.set_role(egui::accesskit::Role::Tab);
        if let Some(status) = tab.run_status {
            node.set_description(status);
        }
    });
    let painter = ui
        .painter()
        .with_clip_rect(select_rect.intersect(ui.clip_rect()));
    if response.hovered() && !tab.active {
        painter.rect_filled(select_rect.shrink(1.), rounding, theme::RAISED.color());
    }
    let origin = select_rect.left_center() + egui::vec2(29., -title.size().y / 2.);
    let kind_origin =
        select_rect.left_center() + egui::vec2(29. + name_width + 8., -kind.size().y / 2.);
    ui::icons::paint(
        &painter,
        select_rect.left_center() + egui::vec2(15., 0.),
        icon,
        accent,
    );
    painter.galley_with_override_text_color(
        origin,
        title,
        if tab.active {
            theme::TEXT.color()
        } else {
            theme::SECONDARY.color()
        },
    );
    if show_kind {
        painter.galley(kind_origin, kind, accent);
    }
    if let Some(status) = tab.run_status {
        let (glyph, color) = match status {
            "Paused" | "Test paused" => (Icon::Pause, theme::WARNING),
            "Preparing" | "Preparing test" | "Cancelling test" => {
                (Icon::Settings, theme::SECONDARY)
            }
            _ => (Icon::Play, theme::SUCCESS),
        };
        let x = origin.x + text_width + 9.;
        ui::icons::paint_sized(
            &painter,
            egui::pos2(x, rect.center().y),
            glyph,
            color.color(),
            12.,
        );
    }
    if tab.dirty {
        painter.circle_filled(
            egui::pos2(select_rect.right() - 9., select_rect.center().y),
            2.5,
            theme::WARNING.color(),
        );
    }
    theme::focus(ui, &response);
    let subtitle = if tab.active && !editor.occurrence.is_empty() {
        editor
            .document()
            .map(|document| super::design_context::breadcrumb(editor, &document.header().name))
            .unwrap_or_else(|| kind_label.into())
    } else {
        kind_label.into()
    };
    let subtitle = if let Some(status) = tab.run_status {
        format!("{subtitle} · {status}")
    } else {
        subtitle
    };
    if response
        .on_hover_text(if tab.draft {
            format!("{name} · {subtitle}\nLocal draft")
        } else {
            format!("{} · {subtitle}\n{}", tab.name, tab.path.display())
        })
        .on_disabled_hover_text(blocker.unwrap_or_default())
        .clicked()
        && !tab.active
    {
        editor.request(Intent::Open(tab.path.clone()));
    }

    let controls = rect.with_min_x(select_rect.right());
    let mut buttons = ui.new_child(
        egui::UiBuilder::new()
            .id_salt("tab-controls")
            .max_rect(controls)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    let ui = &mut buttons;
    ui.spacing_mut().item_spacing.x = 0.;
    let close = format!("Close {name}");
    if widgets::button::toolbar_glyph(
        ui,
        &close,
        &close,
        None,
        blocker.is_none(),
        egui::Vec2::splat(TAB_ACTION),
        |painter, center, color| ui::icons::paint_sized(painter, center, Icon::Close, color, 14.),
    )
    .on_disabled_hover_text(blocker.unwrap_or_default())
    .clicked()
    {
        editor.close_document_tab(&tab.path);
    }
}

pub(super) fn document_actions(ui: &mut egui::Ui, editor: &mut Editor) {
    // All callers use a right-to-left layout. Save sits beside the edit history.
    if !crate::construction::viewport_task_active(editor)
        && !crate::construction::import_active(editor)
    {
        save(ui, editor);
        let (divider, _) = ui.allocate_exact_size(egui::vec2(1., 20.), egui::Sense::hover());
        ui.painter().vline(
            divider.center().x,
            divider.y_range(),
            egui::Stroke::new(1., theme::DIVIDER.color()),
        );
    }
    for action in [REDO, UNDO] {
        let help = format!(
            "{} ({})",
            action.detail,
            ui.ctx().format_shortcut(&action.shortcut.unwrap()),
        );
        if widgets::button::toolbar_icon(
            ui,
            action.icon,
            action.label,
            &help,
            None,
            action.available(editor),
        )
        .clicked()
        {
            action.invoke(editor);
        }
    }
}

pub(super) fn context_actions(ui: &mut egui::Ui, editor: &mut Editor) {
    super::search::toolbar(ui, editor);
    activity::related_entities(ui, editor);

    activity::explorer::toggle(ui, editor);
    #[cfg(not(target_os = "macos"))]
    widgets::button::toolbar_menu(
        ui,
        Icon::Folder,
        "File menu",
        "Open, save and manage Studio files.",
        true,
        |ui| super::file_actions::portable_menu(ui, editor),
    );
    if !has_model_viewport(editor) {
        work_area_control(ui, editor);
    }
}

pub(super) fn save(ui: &mut egui::Ui, editor: &mut Editor) {
    let label = FileAction::Save.label(editor);
    let help = format!(
        "{} ({})",
        SAVE.detail,
        ui.ctx().format_shortcut(&SAVE.shortcut.unwrap())
    );
    let response =
        widgets::button::toolbar_icon(ui, SAVE.icon, label, &help, None, SAVE.available(editor));
    if editor.source_dirty() {
        let center = response.rect.right_top() + egui::vec2(-4., 5.);
        ui.painter()
            .circle_filled(center, 2.5, theme::WARNING.color());
        let dot = ui.interact(
            egui::Rect::from_center_size(center, egui::vec2(8., 8.)),
            response.id.with("unsaved"),
            egui::Sense::hover(),
        );
        dot.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Label, true, "Unsaved changes")
        });
        dot.on_hover_text("Unsaved changes");
    }
    if response.clicked() {
        SAVE.invoke(editor);
    }
}

pub(super) fn workspace_actions(ui: &mut egui::Ui, editor: &mut Editor) {
    document_actions(ui, editor);
    context_actions(ui, editor);
    if editor.editing_in_room()
        && matches!(
            activity::Activity::current(editor),
            activity::Activity::Wiring | activity::Activity::Hardware
        )
    {
        super::system::return_actions(ui, editor);
    }
}

pub(super) fn viewport_left_actions(ui: &mut egui::Ui, editor: &mut Editor) {
    super::structure::restore_control(ui, editor);
}

pub(super) fn use_scene(ui: &mut egui::Ui, editor: &mut Editor) {
    if !editor.occurrence.is_empty()
        && editor
            .session
            .as_ref()
            .is_some_and(|session| session.root().kind().is_world())
    {
        return;
    }
    if editor
        .document()
        .is_some_and(|doc| doc.kind().is_assembly())
    {
        let blocker = crate::setup::placement_blocker(editor);
        let place = widgets::button::icon_action(
            ui,
            Icon::Scene,
            "Place in a room",
            widgets::Action::Primary,
            blocker.is_none(),
        )
        .on_disabled_hover_text(blocker.unwrap_or_default())
        .on_hover_text(if editor.source_dirty() || editor.untitled() {
            "Create a setup with a copy of the current design, including applied edits."
        } else {
            "Create a setup linked to this saved design."
        });
        if let Some(reason) = blocker {
            ui.ctx()
                .accesskit_node_builder(place.id, |node| node.set_description(reason));
        }
        if place.clicked() {
            editor.new_scenario_from_active();
        }
        return;
    }
    if editor
        .document()
        .is_some_and(|doc| doc.kind() == Kind::Scene)
        && widgets::button::toolbar_icon(
            ui,
            Icon::Experiment,
            "Use in new Scenario",
            "Open a Scenario with this Scene as its environment.",
            None,
            activity::navigation_blocker(editor).is_none(),
        )
        .clicked()
    {
        editor.new_scenario_from_active();
    }
}

pub(super) fn work_area_control(ui: &mut egui::Ui, editor: &mut Editor) {
    let maximized = work_area_maximized(editor);
    let enabled = crate::workbench::can_toggle_work_area(editor);
    let (label, help) = if maximized {
        (
            "Restore Work Area",
            "Restore Work Area · Show the surrounding panels again.",
        )
    } else if !enabled {
        (
            "Maximize Work Area",
            "Apply or cancel the active draft before maximizing the work area.",
        )
    } else {
        (
            "Maximize Work Area",
            "Maximize Work Area · Temporarily hide the surrounding panels.",
        )
    };
    if widgets::button::toolbar_icon(ui, Icon::Maximize, label, help, Some(maximized), enabled)
        .clicked()
    {
        toggle_work_area(editor);
    }
}

pub(super) fn reveal(path: &Path) -> std::io::Result<()> {
    #[cfg(target_os = "macos")]
    let program = "/usr/bin/open";
    #[cfg(target_os = "windows")]
    let program = "explorer.exe";
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let program = "xdg-open";
    std::process::Command::new(program).arg(path).spawn()?;
    Ok(())
}

pub(super) fn execution_status(editor: &Editor) -> Option<(&'static str, egui::Color32)> {
    use crate::run::Mode;
    #[cfg(unix)]
    if super::activity::hardware_active(editor)
        && let Some(status) = super::test_hardware::header_status(&editor.activity.hardware)
    {
        return Some(status);
    }
    if !super::activity::setup_active(editor) {
        return None;
    }
    let mode = if crate::scenario_ui::visual_active(editor) {
        if !crate::scenario_ui::visual_executing(editor) {
            return None;
        }
        editor.displayed_run().mode
    } else {
        if !crate::run_ui::scene_visible(editor) {
            return None;
        }
        let progress = if editor.run.state.resetting {
            Some("Simulation · Resetting")
        } else if editor.run.preparing {
            Some("Simulation · Preparing")
        } else {
            None
        };
        if let Some(progress) = progress {
            return (!super::simulation_startup::simulation_visible(editor))
                .then(|| (progress, theme::ACCENT.color()));
        }
        // The playback strip already shows the manual clock and state.
        if editor.run.purpose == crate::run::Purpose::Manual
            && editor.run.state.mode != Mode::Faulted
        {
            return None;
        }
        editor.run.state.mode
    };
    match mode {
        Mode::Running => Some(("Simulation · Running", theme::ACCENT.color())),
        Mode::Paused => Some(("Simulation · Paused", theme::WARNING.color())),
        Mode::Faulted => Some(("Simulation · Faulted", theme::ERROR.color())),
        Mode::Stopped => None,
    }
}
