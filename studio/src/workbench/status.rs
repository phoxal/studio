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

                    let (length, _) = ui::quantity::preferred(ui.ctx(), "m", 1.);
                    let (angle, _) = ui::quantity::preferred(ui.ctx(), "rad", 1.);
                    let angle = ui::quantity::symbol(angle);
                    ui.label(egui::RichText::new(format!("{length} · {angle}")).small())
                        .on_hover_text("Display units for length and angle");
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

fn show_console_button(ui: &mut egui::Ui, editor: &mut Editor) {
    let log = &editor.console_view.log;
    let active = console_visible(editor);
    let test_logs = console_attached_in_test(editor);
    let label = if test_logs { "Logs" } else { "Console" };
    let errors = log.count(tracing::Level::ERROR);
    let warnings = log.count(tracing::Level::WARN);
    let help = format!(
        "Show or hide {label} · {errors} {}, {warnings} {}. Search and filter retained application diagnostics.",
        if errors == 1 { "error" } else { "errors" },
        if warnings == 1 { "warning" } else { "warnings" },
    );
    let response = ui
        .add(egui::Button::selectable(
            active,
            egui::RichText::new(label).small(),
        ))
        .on_hover_text(help);
    if test_logs {
        ui.ctx().accesskit_node_builder(response.id, |node| {
            node.set_label(if active {
                "Hide Test Logs"
            } else {
                "Show Test Logs"
            });
        });
    }
    theme::focus(ui, &response);
    if response.clicked() {
        toggle_console(editor);
    }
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
            Action::OpenProblems => open_problems(editor),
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
        } else if !editor.assets.errors.is_empty() {
            items.push(issue(
                editor.assets.errors.len(),
                "model import error",
                "model import errors",
            ));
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
