use super::*;

const HEIGHT: f32 = 24.;

pub(super) fn show(root: &mut egui::Ui, editor: &mut Editor) {
    console::collect(editor);
    egui::Panel::bottom("workbench-status")
        .exact_size(HEIGHT)
        .frame(
            widgets::surface::Surface::Chrome
                .frame()
                .inner_margin(egui::Margin::symmetric(8, 0)),
        )
        .show(root, |ui| {
            ui.allocate_ui_with_layout(
                ui.available_size(),
                egui::Layout::right_to_left(egui::Align::Center),
                |ui| {
                    let spacing = ui.spacing_mut();
                    spacing.item_spacing = egui::vec2(8., 0.);
                    spacing.interact_size = egui::vec2(0., 20.);
                    spacing.button_padding = egui::vec2(5., 1.);

                    if super::source_editor::visible(editor, activity::Activity::current(editor)) {
                        if let Some((line, column)) = super::source_editor::cursor(editor) {
                            ui.small(format!("Ln {line}, Col {column}"));
                        }
                        ui.small("UTF-8");
                    } else {
                        show_preferences(ui, editor);
                    }
                    ui.separator();
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        show_console_button(ui, editor);
                        ui.separator();
                        show_items(ui, editor);
                    });
                },
            );
        });
}

fn show_preferences(ui: &mut egui::Ui, editor: &mut Editor) {
    use super::{file_actions::FileAction, search::actions::SETTINGS};

    let settings = SETTINGS.available(editor);
    if widgets::button::toolbar_glyph(
        ui,
        "Settings",
        "Open Studio Settings.",
        None,
        settings,
        egui::vec2(24., 20.),
        |painter, center, color| {
            ui::icons::paint_sized(painter, center, Icon::Settings, color, 14.)
        },
    )
    .clicked()
    {
        SETTINGS.invoke(editor);
    }
    ui.separator();
    let angle = ui::quantity::symbol(&editor.preferences.angle_unit);
    if unit_button(
        ui,
        angle,
        "Angle units",
        "Change angle units in Studio Settings.",
        settings,
    ) {
        crate::settings::open_measurements(editor);
    }
    ui.label(egui::RichText::new("·").small().weak());
    let project_unit = editor.project_length_display_unit().is_some();
    let help = if project_unit {
        "This Project sets the length unit. Open Project Settings to change it."
    } else {
        "Change length units in Studio Settings."
    };
    let enabled = if project_unit {
        FileAction::ProjectSettings.available(editor)
    } else {
        settings
    };
    if unit_button(ui, editor.length_unit(), "Length units", help, enabled) {
        if project_unit {
            FileAction::ProjectSettings.invoke(editor);
        } else {
            crate::settings::open_measurements(editor);
        }
    }
}

fn unit_button(ui: &mut egui::Ui, unit: &str, name: &str, help: &str, enabled: bool) -> bool {
    let response = ui.add_enabled(
        enabled,
        egui::Button::new(egui::RichText::new(unit).small()).frame_when_inactive(false),
    );
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, format!("{name}, {unit}"))
    });
    theme::focus(ui, &response);
    response
        .on_hover_text(help)
        .on_disabled_hover_text(help)
        .clicked()
}

fn show_console_button(ui: &mut egui::Ui, editor: &mut Editor) {
    let active = console_visible(editor);
    let response = ui
        .add(egui::Button::selectable(
            active,
            egui::RichText::new("Console").small(),
        ))
        .on_hover_text("Show or hide the Console");
    theme::focus(ui, &response);
    if response.clicked() {
        toggle_console(editor);
    }
    for severity in console::Severity::ALL {
        let count = editor.console_view.issue_count(severity);
        if count > 0 && severity_badge(ui, severity, count).clicked() {
            editor.console_view.show_current(Some(severity));
            open_console(editor);
        }
    }
}

fn severity_badge(ui: &mut egui::Ui, severity: console::Severity, count: usize) -> egui::Response {
    let (icon, color) = severity.appearance();
    let glyph = ui.next_auto_id().with("severity-glyph");
    let atoms = egui::Atoms::new((
        egui::Atom::custom(glyph, egui::vec2(13., 13.)),
        egui::RichText::new(count.to_string())
            .small()
            .strong()
            .color(color),
    ));
    let badge = ui
        .scope(|ui| {
            ui.spacing_mut().button_padding = egui::vec2(5., 1.);
            let visuals = &mut ui.style_mut().visuals.widgets;
            visuals.inactive.weak_bg_fill = color.gamma_multiply(0.18);
            visuals.hovered.weak_bg_fill = color.gamma_multiply(0.30);
            visuals.active.weak_bg_fill = color.gamma_multiply(0.36);
            visuals.inactive.bg_stroke = egui::Stroke::NONE;
            egui::Button::new(atoms)
                .corner_radius(5.)
                .gap(4.)
                .atom_ui(ui)
        })
        .inner;
    if let Some(rect) = badge.rect(glyph) {
        ui::icons::paint_sized(ui.painter(), rect.center(), icon, color, 12.);
    }
    let label = format!("Show {count} current {}", severity.name(count));
    badge.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, badge.enabled(), &label)
    });
    theme::focus(ui, &badge.response);
    badge.response.on_hover_text(label)
}

#[derive(Clone, Copy)]
enum Action {
    OpenProblems,
    OpenBuildOutput,
    OpenSimulationBuildOutput,
    #[cfg(target_os = "macos")]
    RevealScenario,
}

type Item = (egui::RichText, Option<Action>);

fn show_items(ui: &mut egui::Ui, editor: &mut Editor) {
    let items = items(ui.ctx(), editor);
    let font = egui::TextStyle::Small.resolve(ui.style());
    let width = |label: &str, button: bool| {
        let width = ui
            .painter()
            .layout_no_wrap(label.into(), font.clone(), theme::TEXT.color())
            .size()
            .x
            .ceil();
        width
            + if button {
                2. * (ui.spacing().button_padding.x + 1.)
            } else {
                0.
            }
    };
    let spacing = ui.spacing().item_spacing.x;
    let available = ui.available_width();
    let widths: Vec<_> = items
        .iter()
        .map(|(label, action)| width(label.text(), action.is_some()) + spacing)
        .collect();
    let more = "More…";
    let overflow_width = width(more, true);
    let mut visible = items.len();
    if widths.iter().sum::<f32>() - spacing > available {
        let mut used = overflow_width;
        for (index, width) in widths.iter().enumerate() {
            used += width;
            if used > available {
                visible = index;
                break;
            }
        }
    }
    for item in &items[..visible] {
        show_item(ui, editor, item, false);
    }
    if visible < items.len() && overflow_width <= ui.available_width() {
        ui.menu_button(egui::RichText::new(more).small(), |ui| {
            for item in &items[visible..] {
                show_item(ui, editor, item, true);
            }
        })
        .response
        .on_hover_text("More status information");
    }
}

fn show_item(ui: &mut egui::Ui, editor: &mut Editor, item: &Item, in_menu: bool) {
    let text = item.0.clone().small();
    let Some(action) = item.1 else {
        ui.label(text);
        return;
    };
    let response = ui.add(egui::Button::new(text).frame_when_inactive(false));
    theme::focus(ui, &response);
    if response.clicked() {
        match action {
            Action::OpenProblems => open_current_issues(editor),
            Action::OpenBuildOutput => crate::run_ui::open_build_output(editor),
            Action::OpenSimulationBuildOutput => crate::software_check::build::open_output(editor),
            #[cfg(target_os = "macos")]
            Action::RevealScenario => {
                if let Some(path) = editor.session.as_ref().map(|session| &session.entry)
                    && let Err(error) = std::process::Command::new("/usr/bin/open")
                        .arg("-R")
                        .arg(path)
                        .spawn()
                {
                    editor.fail(format!("Cannot reveal the saved Scenario: {error}"));
                }
            }
        }
        if in_menu {
            ui.close();
        }
    }
}

fn items(ctx: &egui::Context, editor: &mut Editor) -> Vec<Item> {
    let Some(root) = &editor.resolved else {
        return vec![(egui::RichText::new("Open a System or Scene").weak(), None)];
    };
    let count = root.diagnostics.len();
    let mut items = Vec::new();
    if count > 0 {
        items.push(issue(count, "source issue", "source issues"));
    } else if let Some(status) = crate::construction::draft_status(editor)
        .or_else(|| crate::mechanism_edit::draft_status(editor))
        .or_else(|| crate::assembly_ui::draft_status(editor))
        .or_else(|| crate::scene_ui::draft_status(editor))
    {
        items.push((egui::RichText::new("Authored source valid").weak(), None));
        items.push((
            egui::RichText::new(status).color(theme::WARNING.color()),
            None,
        ));
    } else {
        let saved_scenario = editor.reuse.saved_scenario && !editor.dirty();
        let text = if saved_scenario {
            "Scenario saved"
        } else if super::source_editor::visible(editor, activity::Activity::current(editor)) {
            "Definition valid"
        } else {
            "Source valid"
        };
        items.push((
            egui::RichText::new(text).color(theme::SUCCESS.color()),
            None,
        ));
        #[cfg(target_os = "macos")]
        if saved_scenario {
            items.push((
                egui::RichText::new("Reveal in Finder"),
                Some(Action::RevealScenario),
            ));
        }
    }
    if let Some((label, color)) = super::header::execution_status(editor) {
        items.push((egui::RichText::new(label).color(color), None));
    }
    if editor.has_unapplied_editor_draft() {
        items.push((egui::RichText::new("Draft edits").weak(), None));
    }
    if crate::try_system::active(editor) {
        items.push((
            egui::RichText::new("Simulation preview · changes affect this setup").weak(),
            None,
        ));
    } else if !editor.editable() && !crate::scenario_ui::visual_active(editor) {
        items.push((egui::RichText::new("Read-only definition").weak(), None));
    }
    if !editor.occurrence.is_empty()
        && let Some(document) = editor.document()
    {
        items.push((
            egui::RichText::new(format!(
                "{} · {}",
                document.kind().label(),
                document.header().name
            ))
            .weak(),
            None,
        ));
        if editor.editable() {
            items.push((
                egui::RichText::new("Definition · edits affect every reference").weak(),
                None,
            ));
        }
    }
    if let Some(graph) = &editor.graph {
        if system::parts_awaiting_connection(editor) {
            items.push((
                egui::RichText::new("Parts awaiting connection").weak(),
                None,
            ));
        } else if !graph.issues.is_empty()
            && (scene::active(editor) || graph.disconnected.is_empty())
        {
            items.push(issue(
                graph.issues.len(),
                "mechanical issue",
                "mechanical issues",
            ));
        }
        if editor.assets.is_loading() {
            items.push((egui::RichText::new("Loading models…").weak(), None));
        }
        let reviews = editor.assets.attachment_reviews(graph).len();
        if reviews > 0 {
            items.push(issue(
                reviews,
                "attachment review due",
                "attachment reviews due",
            ));
        }
    }
    if activity::Activity::current(editor) == activity::Activity::Test
        && crate::run_ui::build_output_available(editor)
    {
        items.push((
            egui::RichText::new("Build Output"),
            Some(Action::OpenBuildOutput),
        ));
    }
    let show_idle = develop::software_active(editor);
    if let Some(status) = crate::software_check::build::status(ctx, editor, show_idle) {
        items.push((
            egui::RichText::new(status),
            Some(Action::OpenSimulationBuildOutput),
        ));
    }
    items
}

fn issue(count: usize, singular: &str, plural: &str) -> Item {
    let noun = if count == 1 { singular } else { plural };
    (
        egui::RichText::new(format!("{count} {noun}")).color(theme::WARNING.color()),
        Some(Action::OpenProblems),
    )
}

#[cfg(test)]
mod tests {
    use crate::{
        app::Editor,
        documents::DocumentSession,
        ui_qualification::{click, context, frame},
    };

    #[test]
    fn status_units_open_the_settings_that_own_the_displayed_values() {
        let directory = crate::scenario::qualification::fixture();
        let manifest = directory.path().join("project.xml");
        let project = std::fs::read_to_string(&manifest).unwrap();
        let project = project.replacen("<project ", r#"<project length_unit="m" "#, 1);
        std::fs::write(&manifest, project).unwrap();
        let mut editor = Editor::testing(DocumentSession::open(&manifest).unwrap());
        editor.preferences.length_unit = "mm".into();
        editor.preferences.angle_unit = "deg".into();
        let ctx = context();

        click(&ctx, &mut editor, "Length units, m");
        assert!(editor.project_settings.is_some());
        assert!(!editor.settings);
        crate::project_settings::cancel(&mut editor);

        click(&ctx, &mut editor, "Angle units, °");
        assert!(editor.settings);
        let measurements = frame(&ctx, &mut editor, vec![]);
        assert!(measurements.contains_key("Angle units"));
        assert!(measurements.contains_key("Length units"));
        assert_eq!(editor.length_unit(), "m");
        crate::settings::cancel(&mut editor);

        click(&ctx, &mut editor, "Settings");
        assert!(editor.settings);
    }
}
