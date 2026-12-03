use super::search::actions::{LIBRARY, NEW_PROJECT, OPEN_PROJECT, REDO, SAVE, SETTINGS, UNDO};
use super::*;
use std::path::Path;

const HEIGHT: f32 = 44.;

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
    let Some((name, identity)) = work_name(editor)
        .map(str::to_owned)
        .zip(editor.project_presentation.as_ref())
    else {
        return;
    };
    let location = identity.project.as_ref().map_or_else(
        || identity.entry.clone(),
        |project| project.manifest.clone(),
    );
    let project = identity.project.is_some();
    let dirty = editor.design_draft.as_ref().map_or_else(
        || editor.source_dirty() && !crate::try_system::active(editor),
        |draft| crate::state::source_dirty(&draft.parent),
    );

    egui::Panel::top("application-header")
        .frame(
            widgets::surface::Surface::Chrome
                .frame()
                .inner_margin(egui::Margin::symmetric(12, 0)),
        )
        .show(root, |ui| {
            let response = ui
                .allocate_ui_with_layout(
                    egui::vec2(ui.available_width(), HEIGHT),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.spacing_mut().interact_size.y = theme::COMPACT_CONTROL_HEIGHT;
                        ui::identity(ui, 84., false);
                        ui.separator();
                        ui.scope_builder(
                            egui::UiBuilder::new()
                                .layout(egui::Layout::left_to_right(egui::Align::Center)),
                            |ui| {
                                ui.set_max_width(260.);
                                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
                                let menu = widgets::button::dropdown_action(
                                    ui,
                                    Icon::Folder,
                                    &name,
                                    widgets::Action::Toolbar,
                                    true,
                                )
                                .on_hover_ui(|ui| {
                                    ui.label(location.display().to_string());
                                    if let Some(source) = editor.active.as_deref()
                                        && source != location
                                    {
                                        ui.weak("Open source");
                                        ui.label(source.display().to_string());
                                    }
                                });
                                widgets::submenu::popup(&menu, |ui| {
                                    commands(ui, editor, project, &location);
                                });
                            },
                        );
                        if dirty {
                            ui.colored_label(theme::WARNING.color(), "Unsaved changes");
                        }
                        ui.separator();
                        for action in [UNDO, REDO] {
                            if widgets::button::toolbar_icon(
                                ui,
                                action.icon,
                                action.label,
                                action.detail,
                                None,
                                action.available(editor),
                            )
                            .clicked()
                            {
                                action.invoke(editor);
                            }
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if widgets::button::toolbar_icon(
                                ui,
                                SETTINGS.icon,
                                SETTINGS.label,
                                SETTINGS.detail,
                                None,
                                SETTINGS.available(editor),
                            )
                            .clicked()
                            {
                                SETTINGS.invoke(editor);
                            }
                            if widgets::button::icon_action(
                                ui,
                                LIBRARY.icon,
                                LIBRARY.label,
                                widgets::Action::Toolbar,
                                LIBRARY.available(editor),
                            )
                            .on_disabled_hover_text(crate::app::DESIGN_DRAFT_FINISH)
                            .clicked()
                            {
                                LIBRARY.invoke(editor);
                            }
                            super::search::toolbar(ui, editor);
                            work_area_control(ui, editor);
                            super::structure::restore_control(ui, editor);
                            if let Some((status, color)) = execution_status(editor) {
                                ui.separator();
                                ui.label(egui::RichText::new(status).color(color));
                            }
                        });
                    },
                )
                .response;
            ui.painter().hline(
                response.rect.x_range(),
                response.rect.bottom() - 0.5,
                egui::Stroke::new(1., theme::DIVIDER.color()),
            );
        });
}

fn work_area_control(ui: &mut egui::Ui, editor: &mut Editor) {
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
        editor.activity.maximized = !maximized;
    }
}

fn commands(ui: &mut egui::Ui, editor: &mut Editor, project: bool, location: &Path) {
    use widgets::submenu::{branch, command};

    let editing_component = editor.design_draft.is_some();
    let authoring = !editing_component && !crate::scenario_ui::visual_active(editor);
    ui.add_enabled_ui(authoring, |ui| {
        for action in [NEW_PROJECT, OPEN_PROJECT] {
            if command(
                ui,
                action.icon,
                action.label,
                "",
                action.available(editor),
                action.detail,
            ) {
                action.invoke(editor);
            }
        }
        branch(
            ui,
            Icon::Plus,
            "New Definition",
            "",
            "Create an authored definition.",
            |ui| {
                for kind in [Kind::Component, Kind::Scene, Kind::Scenario] {
                    if command(ui, Icon::definition(kind), kind.label(), "", true, "") {
                        editor.new_document(kind);
                    }
                }
            },
        );
        if !editor.preferences.recents.is_empty() {
            branch(
                ui,
                Icon::Folder,
                "Open Recent",
                "",
                "Open a recently used definition.",
                |ui| {
                    let recents = editor
                        .preferences
                        .recents
                        .iter()
                        .take(20)
                        .cloned()
                        .collect::<Vec<_>>();
                    for path in recents {
                        let file = path
                            .file_name()
                            .unwrap_or(path.as_os_str())
                            .to_string_lossy();
                        let label = path.parent().and_then(Path::file_name).map_or_else(
                            || file.to_string(),
                            |folder| format!("{} / {file}", folder.to_string_lossy()),
                        );
                        if command(
                            ui,
                            Icon::FileCode,
                            &label,
                            "",
                            true,
                            &path.display().to_string(),
                        ) {
                            editor.request(Intent::Open(path));
                        }
                    }
                },
            );
        }
    })
    .response
    .on_disabled_hover_text(if editing_component {
        crate::app::DESIGN_DRAFT_FINISH
    } else {
        "Return to the Scenario setup to open or create source."
    });

    ui.separator();
    let save = if crate::try_system::active(editor) {
        "Save as Scenario…"
    } else if editor.untitled() {
        "Save…"
    } else if project {
        "Save Project"
    } else {
        "Save Definition"
    };
    if command(ui, SAVE.icon, save, "", SAVE.available(editor), SAVE.detail) {
        SAVE.invoke(editor);
    }

    if command(
        ui,
        Icon::Settings,
        "Project Settings",
        "",
        project && !editing_component,
        if editing_component {
            crate::app::DESIGN_DRAFT_FINISH
        } else {
            "Edit Project preferences and review saved resources and dependencies."
        },
    ) {
        crate::project_settings::open(editor, location);
    }
    if command(
        ui,
        Icon::Save,
        "Create Release…",
        "",
        project && !editing_component,
        if editing_component {
            crate::app::DESIGN_DRAFT_FINISH
        } else {
            "Freeze the saved Project and its selected existing builds into a ZIP."
        },
    ) {
        crate::release::ui::open(editor, location);
    }
    if let Some(directory) = location.parent().filter(|path| path.is_dir())
        && command(
            ui,
            Icon::Folder,
            "Reveal Folder",
            "",
            true,
            "Show the containing folder in the file manager.",
        )
        && let Err(error) = reveal(directory)
    {
        editor.fail(format!("Cannot reveal {}: {error}", directory.display()));
    }
    if command(
        ui,
        Icon::Close,
        if project {
            "Close Project"
        } else {
            "Close Definition"
        },
        "",
        true,
        "Close the open work and return to the welcome screen.",
    ) {
        editor.request(Intent::Close);
    }
    #[cfg(not(target_os = "macos"))]
    if command(ui, Icon::Close, "Quit", "", true, "Close Studio.") {
        editor.request(Intent::Quit);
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

fn execution_status(editor: &Editor) -> Option<(&'static str, egui::Color32)> {
    use crate::run::Mode;
    #[cfg(unix)]
    if super::activity::hardware_active(editor)
        && let Some(status) = super::test_hardware::header_status(&editor.activity.hardware)
    {
        return Some(status);
    }
    let mode = if crate::scenario_ui::visual_active(editor)
        && crate::scenario_ui::visual_executing(editor)
    {
        editor.displayed_run().mode
    } else {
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
