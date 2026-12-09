use super::file_actions::FileAction;
use super::search::actions::{REDO, SAVE, UNDO};
use super::*;
use std::path::Path;

const HEIGHT: f32 = 48.;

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

pub(super) fn document_tabs(root: &mut egui::Ui, editor: &mut Editor) {
    let labels = editor.document_tabs();
    egui::Panel::top("document-tabs")
        .exact_size(38.)
        .frame(
            widgets::surface::Surface::Chrome
                .frame()
                .inner_margin(egui::Margin::symmetric(10, 4))
                .stroke(egui::Stroke::new(1., theme::DIVIDER.color())),
        )
        .show(root, |ui| {
            ui.horizontal(|ui| {
                crate::ui::wordmark(ui);
                ui.add_space(theme::GAP * 2.);
                let navigation_block = editor.tab_navigation_allowed().err();
                let navigation_allowed = navigation_block.is_none();
                let home = ui.add_enabled(
                    navigation_allowed,
                    egui::Button::selectable(editor.session.is_none(), "Home")
                        .min_size(egui::vec2(60., 28.)),
                );
                let home =
                    home.on_disabled_hover_text(navigation_block.as_deref().unwrap_or_default());
                theme::focus(ui, &home);
                if home.clicked() {
                    editor.home_tab();
                }
                ui.separator();
                if labels.len() > 1 {
                    widgets::button::toolbar_menu(
                        ui,
                        Icon::List,
                        "Open documents",
                        "Find an open document.",
                        navigation_allowed,
                        |ui| {
                            egui::ScrollArea::vertical()
                                .max_height(340.)
                                .show(ui, |ui| {
                                    for tab in &labels {
                                        let status =
                                            tab.run_status.map_or_else(String::new, |value| {
                                                format!(" · {value}")
                                            });
                                        let title = format!(
                                            "{}{status}{}",
                                            tab.name,
                                            if tab.dirty { " · Unsaved" } else { "" }
                                        );
                                        ui.push_id(&tab.path, |ui| {
                                            if widgets::submenu::command(
                                                ui,
                                                Icon::definition(tab.kind),
                                                &title,
                                                "",
                                                true,
                                                &tab.path.display().to_string(),
                                            ) {
                                                editor.request(Intent::Open(tab.path.clone()));
                                                ui.close();
                                            }
                                        });
                                    }
                                });
                        },
                    );
                }
                let current = labels.iter().find(|tab| tab.active).map(|tab| &tab.path);
                let active_key = ui.id().with("visible-document-tab");
                let reveal_active = ui.data_mut(|data| {
                    let previous = data.get_temp::<std::path::PathBuf>(active_key);
                    if let Some(path) = current {
                        data.insert_temp(active_key, path.clone());
                    } else {
                        data.remove::<std::path::PathBuf>(active_key);
                    }
                    current != previous.as_ref()
                });
                egui::ScrollArea::horizontal()
                    .id_salt("open-documents")
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            for tab in labels {
                                ui.push_id(&tab.path, |ui| {
                                    let response = document_tab(ui, &tab, navigation_allowed);
                                    if response.clicked() {
                                        editor.request(Intent::Open(tab.path.clone()));
                                    }
                                    if !tab.active {
                                        response.context_menu(|ui| {
                                            if widgets::submenu::command(
                                                ui, Icon::Close, "Close document", "",
                                                navigation_allowed && !tab.dirty,
                                                if tab.dirty { "Open the document to review unsaved changes." } else { "Close this tab and keep the current document open." },
                                            ) {
                                                editor.close_clean_parked_tab(&tab.path);
                                                ui.close();
                                            }
                                        });
                                    }
                                    if tab.active && reveal_active {
                                        response.scroll_to_me(Some(egui::Align::Center));
                                    }
                                    if tab.active
                                        && widgets::button::toolbar_icon(
                                            ui,
                                            Icon::Close,
                                            "Close document",
                                            "Close the active document.",
                                            None,
                                            navigation_allowed,
                                        )
                                        .clicked()
                                    {
                                        editor.request(Intent::Close);
                                    }
                                });
                            }
                        });
                    });
            });
        });
}

fn document_tab(ui: &mut egui::Ui, tab: &crate::app::TabLabel, enabled: bool) -> egui::Response {
    let glyph = ui.id().with("document-icon");
    let dirty = ui.id().with("document-dirty");
    let font = ui::typography::semibold(13.);
    let status = ui.id().with("document-run-status");
    let text = egui::RichText::new(&tab.name).font(font.clone());
    let width = (ui
        .painter()
        .layout_no_wrap(tab.name.clone(), font, theme::TEXT.color())
        .size()
        .x
        + if tab.dirty { 61. } else { 50. }
        + if tab.run_status.is_some() { 19. } else { 0. })
    .clamp(82., 300.);
    let icon = egui::Atom::custom(glyph, egui::vec2(16., 16.));
    let dirty_marker = egui::Atom::custom(dirty, egui::vec2(7., 8.));
    let run_marker = egui::Atom::custom(status, egui::vec2(15., 15.));
    let atoms = match (tab.dirty, tab.run_status.is_some()) {
        (true, true) => egui::Atoms::new((icon, run_marker, text, dirty_marker)),
        (false, true) => egui::Atoms::new((icon, run_marker, text)),
        (true, false) => egui::Atoms::new((icon, text, dirty_marker)),
        (false, false) => egui::Atoms::new((icon, text)),
    };
    let button = egui::Button::new(atoms)
        .selected(tab.active)
        .min_size(egui::vec2(82., 28.))
        .wrap_mode(egui::TextWrapMode::Truncate);
    let output = ui
        .allocate_ui_with_layout(
            egui::vec2(width, 28.),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| ui.add_enabled_ui(enabled, |ui| button.atom_ui(ui)).inner,
        )
        .inner;
    let color = if tab.active {
        theme::ACCENT
    } else {
        theme::SECONDARY
    }
    .color();
    if let Some(rect) = output.rect(glyph) {
        let icon = match tab.kind {
            Kind::Scenario => Icon::Experiment,
            Kind::Component => Icon::Box,
            kind => Icon::definition(kind),
        };
        ui::icons::paint(ui.painter(), rect.center(), icon, color);
    }
    if let Some(rect) = output.rect(dirty) {
        ui.painter()
            .circle_filled(rect.center(), 2.5, theme::ACCENT.color());
    }
    if let Some(rect) = output.rect(status) {
        let (glyph, color) = match tab.run_status {
            Some("Paused") => (Icon::Pause, theme::WARNING),
            Some("Preparing") => (Icon::Settings, theme::SECONDARY),
            _ => (Icon::Play, theme::SUCCESS),
        };
        ui::icons::paint_sized(ui.painter(), rect.center(), glyph, color.color(), 13.);
    }
    let response = output.response;
    if tab.active {
        ui.painter().hline(
            response.rect.x_range().shrink(4.),
            response.rect.bottom() - 1.,
            egui::Stroke::new(2., theme::ACCENT.color()),
        );
    }
    let title = tab.run_status.map_or_else(
        || tab.name.clone(),
        |status| format!("{} · {status}", tab.name),
    );
    let name = if tab.dirty {
        format!("{title}, unsaved")
    } else {
        title.clone()
    };
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::SelectableLabel,
            enabled,
            tab.active,
            name.as_str(),
        )
    });
    theme::focus(ui, &response);
    response.on_hover_text(format!(
        "{} · {}\n{}",
        tab.kind.label(),
        title,
        tab.path.display()
    ))
}

pub(super) fn show(root: &mut egui::Ui, editor: &mut Editor) {
    if editor.project_presentation.is_none() {
        return;
    }
    egui::Panel::top("application-header")
        .exact_size(HEIGHT)
        .frame(
            widgets::surface::Surface::Chrome
                .frame()
                .inner_margin(egui::Margin::symmetric(10, 0)),
        )
        .show(root, |ui| {
            ui.spacing_mut().interact_size.y = theme::COMPACT_CONTROL_HEIGHT;
            ui.spacing_mut().item_spacing.x = 4.;
            let (rect, _) = ui.allocate_exact_size(
                egui::vec2(ui.available_width(), HEIGHT),
                egui::Sense::hover(),
            );
            let mut actions = ui.new_child(
                egui::UiBuilder::new()
                    .id_salt("application-actions")
                    .max_rect(rect)
                    .layout(egui::Layout::right_to_left(egui::Align::Center)),
            );
            application_actions(&mut actions, editor);

            let gap = 12.;
            let tabs_width = activity::activity_tabs_width(editor);
            let tabs_left = (rect.center().x - tabs_width / 2.)
                .min(actions.min_rect().left() - gap - tabs_width);
            let identity_rect = rect.with_max_x(tabs_left - gap);
            let mut identity_ui = ui.new_child(
                egui::UiBuilder::new()
                    .id_salt("definition-identity")
                    .max_rect(identity_rect)
                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
            );
            identity_ui.set_clip_rect(identity_rect.intersect(ui.clip_rect()));
            activity::explorer::toggle(&mut identity_ui, editor);
            activity::definition_identity(&mut identity_ui, editor);
            activity::activity_tabs(
                ui,
                editor,
                egui::Rect::from_min_size(
                    egui::pos2(tabs_left, rect.top()),
                    egui::vec2(tabs_width, rect.height()),
                ),
            );
            ui.painter().hline(
                rect.x_range(),
                rect.bottom() - 0.5,
                egui::Stroke::new(1., theme::DIVIDER.color()),
            );
        });
}

fn application_actions(ui: &mut egui::Ui, editor: &mut Editor) {
    #[cfg(not(target_os = "macos"))]
    widgets::button::toolbar_menu(
        ui,
        Icon::Folder,
        "File menu",
        "Open, save and manage Studio files.",
        true,
        |ui| super::file_actions::portable_menu(ui, editor),
    );
    if editor
        .document()
        .is_some_and(|document| document.kind() == Kind::Scene)
        && widgets::button::icon_action(
            ui,
            Icon::Experiment,
            "Use in new Scenario",
            widgets::Action::Ordinary,
            activity::navigation_blocker(editor).is_none(),
        )
        .on_hover_text("Open a Scenario with this Scene as its environment.")
        .clicked()
    {
        editor.new_scenario_from_active();
    }
    super::test_targets::local_scenarios(ui, editor);
    super::search::toolbar(ui, editor);
    if crate::construction::sketch::active(editor)
        || crate::construction::feature_task_active(editor)
        || crate::construction::import_active(editor)
    {
        ui.add_space(30.);
    } else {
        save(ui, editor);
    }
    ui.separator();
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
    super::structure::restore_control(ui, editor);
    if !has_model_viewport(editor) {
        work_area_control(ui, editor);
    }
}

fn save(ui: &mut egui::Ui, editor: &mut Editor) {
    let trying = crate::try_system::active(editor);
    let dirty = editor.source_dirty() && !trying;
    let help = format!(
        "{} ({})",
        if trying {
            "Save this preview as a reusable Scenario."
        } else {
            SAVE.detail
        },
        ui.ctx().format_shortcut(&SAVE.shortcut.unwrap()),
    );
    let scenario = editor
        .document()
        .is_some_and(|document| document.kind() == Kind::Scenario);
    let label = FileAction::Save.label(editor);
    let enabled = SAVE.available(editor);
    let response = if scenario {
        widgets::button::icon_action(ui, SAVE.icon, label, widgets::Action::Ordinary, enabled)
            .on_hover_text(&help)
    } else {
        widgets::button::toolbar_icon(ui, SAVE.icon, label, &help, None, enabled)
    };
    if dirty && !scenario {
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
