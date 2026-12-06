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
    let response = widgets::button::toolbar_icon(
        ui,
        SAVE.icon,
        FileAction::Save.label(editor),
        &help,
        None,
        SAVE.available(editor),
    );
    if dirty {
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
    let enabled = maximized || !editor.has_active_editor_draft();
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
