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
                    let home = widgets::button::toolbar_glyph(
                        ui,
                        "Home",
                        "Home",
                        Some(editor.session.is_none()),
                        enabled,
                        egui::vec2(126., TAB_HEIGHT),
                        |p, c, color| {
                            let rect = egui::Rect::from_center_size(
                                c - egui::vec2(14., 0.),
                                egui::vec2(88., 17.),
                            );
                            p.image(
                                logo.id(),
                                rect,
                                egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                                tint,
                            );
                            ui::icons::paint(p, c + egui::vec2(48., 0.), Icon::Home, color);
                        },
                    );
                    let home = home.on_disabled_hover_text(blocker.as_deref().unwrap_or_default());
                    theme::focus(ui, &home);
                    if home.clicked() {
                        editor.home_tab();
                        return;
                    }
                    if editor.session.is_some() {
                        activity::scoped_history(ui, editor);
                    }
                    let labels = editor.document_tabs();
                    ui.add_space(12.);
                    let mut area = ui.available_rect_before_wrap();
                    let activity = activity::Activity::current(editor);
                    if editor.session.is_some()
                        && (develop::active(editor, activity)
                            || source_editor::owns_workspace(editor, activity))
                    {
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
                                    let suffix = super::workspace::distinguishing_path(
                                        &tab.path,
                                        labels
                                            .iter()
                                            .filter(|other| {
                                                other.path != tab.path
                                                    && other.name == tab.name
                                                    && other.kind == tab.kind
                                            })
                                            .map(|other| other.path.as_path()),
                                    );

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

fn document_tab(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    tab: &crate::app::TabLabel,
    suffix: &str,
    blocker: Option<&str>,
    reveal_active: bool,
) {
    let icon = Icon::definition(tab.kind);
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
    let kind = ui.painter().layout_no_wrap(
        tab.kind.label().into(),
        egui::FontId::proportional(11.),
        accent,
    );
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
    let text_width = name_width + 8. + kind.size().x;
    let select_width = 36. + text_width + run_width + if tab.dirty { 11. } else { 0. };
    let chooser = tab.active && tab.simulation;
    let width = select_width + TAB_ACTION * if chooser { 2. } else { 1. } + 4.;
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
        tab.kind.label(),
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
    painter.galley(kind_origin, kind, accent);
    if let Some(status) = tab.run_status {
        let (glyph, color) = match status {
            "Paused" => (Icon::Pause, theme::WARNING),
            "Preparing" => (Icon::Settings, theme::SECONDARY),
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
            .unwrap_or_else(|| tab.kind.label().into())
    } else {
        tab.kind.label().into()
    };
    if response
        .on_hover_text(format!("{} · {subtitle}\n{}", tab.name, tab.path.display()))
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
    if chooser {
        let name = format!("Choose Scenario for {}", tab.name);
        let button = widgets::button::toolbar_glyph(
            ui,
            &name,
            &name,
            None,
            blocker.is_none(),
            egui::Vec2::splat(TAB_ACTION),
            |painter, center, color| {
                painter.line(
                    vec![
                        center + egui::vec2(-4., -2.),
                        center + egui::vec2(0., 2.),
                        center + egui::vec2(4., -2.),
                    ],
                    egui::Stroke::new(1.5, color),
                );
            },
        );
        super::test_targets::scenario_picker(&button, editor);
    }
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
    if !crate::construction::sketch::active(editor)
        && !crate::construction::feature_task_active(editor)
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
    let quick = editor.quick_simulation();
    let label = if quick {
        "Save"
    } else {
        FileAction::Save.label(editor)
    };
    let help = if quick {
        String::from("Use Save as Scenario to keep this setup.")
    } else {
        format!(
            "{} ({})",
            SAVE.detail,
            ui.ctx().format_shortcut(&SAVE.shortcut.unwrap()),
        )
    };
    let response =
        widgets::button::toolbar_icon(ui, SAVE.icon, label, &help, None, SAVE.available(editor));
    if editor.source_dirty() && !quick && !crate::try_system::active(editor) {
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

pub(super) fn simulation_context(root: &mut egui::Ui, editor: &mut Editor) {
    if editor.simulation_parent().is_none() {
        return;
    }
    egui::Panel::top("tab-simulation-context")
        .frame(
            widgets::surface::Surface::Chrome
                .frame()
                .inner_margin(egui::Margin::symmetric(10, 5)),
        )
        .show(root, |ui| {
            ui.horizontal(|ui| {
                let quick = editor.quick_simulation();
                ui.weak(if quick { "Preview" } else { "Scenario" });
                if let Some(session) = &editor.session {
                    let title = if quick {
                        "Quick simulation"
                    } else {
                        &session.root().header().name
                    };
                    let width = ui
                        .painter()
                        .layout_no_wrap(
                            title.to_owned(),
                            ui::typography::semibold(13.),
                            theme::TEXT.color(),
                        )
                        .size()
                        .x
                        .ceil()
                        .min(225.);
                    ui.add_sized(
                        [width + 4., 25.],
                        egui::Label::new(
                            egui::RichText::new(title).font(ui::typography::semibold(13.)),
                        )
                        .truncate()
                        .halign(egui::Align::Min),
                    )
                    .on_hover_text(title);
                }
                ui.separator();
                activity::simulation_phases(ui, editor);
                if editor.simulation_uses_saved_design() {
                    ui.colored_label(theme::WARNING.color(), "Using saved design")
                        .on_hover_text(
                            "Save the Component or System in Design to use its latest changes.",
                        );
                }
            });
        });
}

pub(super) fn workspace_actions(ui: &mut egui::Ui, editor: &mut Editor) {
    document_actions(ui, editor);
    context_actions(ui, editor);
    if editor.quick_simulation()
        && widgets::button::icon_action(
            ui,
            Icon::Experiment,
            "Save as Scenario…",
            widgets::Action::Ordinary,
            editor.editable()
                && !editor.has_unapplied_editor_draft()
                && !crate::scenario_ui::visual_active(editor),
        )
        .clicked()
    {
        editor.cancel_viewport_command();
        editor.begin_first_save(None);
    }
}

pub(super) fn viewport_left_actions(ui: &mut egui::Ui, editor: &mut Editor) {
    super::structure::restore_control(ui, editor);
}

pub(super) fn use_scene(ui: &mut egui::Ui, editor: &mut Editor) {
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
    if !super::activity::test_active(editor) {
        return None;
    }
    #[cfg(unix)]
    if super::activity::hardware_active(editor)
        && let Some(status) = super::test_hardware::header_status(&editor.activity.hardware)
    {
        return Some(status);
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
            return (!super::simulation_startup::free_play_visible(editor))
                .then(|| (progress, theme::ACCENT.color()));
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
