//! Current diagnostics projected from the owning source and geometry subsystems.
use super::reveal;
use crate::{
    app::Editor,
    ui::{icons::Icon, theme, widgets},
};
use bevy_egui::egui;
use std::collections::BTreeSet;
use tracing::Level;

#[derive(Default)]
pub(super) struct Current {
    rows: Vec<Problem>,
    logged: BTreeSet<(&'static str, String, String)>,
}

impl Current {
    pub(super) fn len(&self) -> usize {
        self.rows.len()
    }

    pub(super) fn replace(&mut self, mut rows: Vec<Problem>) {
        let mut current = BTreeSet::new();
        for problem in &rows {
            let key = (
                problem.source,
                problem.context.clone(),
                problem.log_message().to_owned(),
            );
            if !self.logged.contains(&key) && !current.contains(&key) {
                let message = problem.log_message();
                let source = problem.source;
                let location = &problem.context;
                if problem.severity == Level::ERROR {
                    tracing::error!(target:"phoxal_studio::workbench", source, %location, %message);
                } else {
                    tracing::warn!(target:"phoxal_studio::workbench", source, %location, %message);
                }
            }
            current.insert(key);
        }
        rows.sort_by_key(|problem| problem.severity != Level::ERROR);
        self.rows = rows;
        self.logged = current;
    }
}

pub(super) struct Problem {
    source: &'static str,
    severity: Level,
    message: String,
    context: String,
    detail: Option<String>,
    target: Option<reveal::Target>,
}

impl Problem {
    fn log_message(&self) -> &str {
        self.detail.as_deref().unwrap_or(&self.message)
    }

    fn plain(source: &'static str, severity: Level, message: &str, context: &str) -> Self {
        Self {
            source,
            severity,
            message: message.to_owned(),
            context: context.to_owned(),
            detail: None,
            target: None,
        }
    }
}

pub(super) fn capture(editor: &Editor) -> Vec<Problem> {
    let mut rows = Vec::new();
    let source = editor
        .active
        .as_ref()
        .map(|path| path.display().to_string())
        .unwrap_or_default();
    if let Some(root) = &editor.resolved {
        for diagnostic in &root.diagnostics {
            let format = &diagnostic.issue.diagnostic;
            let target = reveal::source(editor, diagnostic);
            let relative = diagnostic
                .path
                .strip_prefix(&root.package)
                .unwrap_or(&diagnostic.path);
            let position = format!("{}:{}:{}", relative.display(), format.line, format.column);
            let context = target.as_ref().map_or(position.clone(), |target| {
                format!("{} · {position}", target.context())
            });
            rows.push(Problem {
                source: "Source",
                severity: Level::WARN,
                message: format.message.clone(),
                context,
                detail: None,
                target,
            });
        }
    }
    if let Some(graph) = &editor.graph {
        rows.extend(
            graph
                .issues
                .iter()
                .map(|issue| Problem::plain("Mechanism", Level::WARN, issue, &source)),
        );
        for (address, message) in editor.assets.attachment_reviews(graph) {
            let target = reveal::attachment(editor, &address);
            let context = target
                .as_ref()
                .map_or_else(|| address.to_string(), |target| target.context().to_owned());
            rows.push(Problem {
                source: "Attachment",
                severity: Level::WARN,
                message: "Attachment geometry needs review".into(),
                context,
                detail: Some(message),
                target,
            });
        }
    }
    rows.extend(
        editor
            .assets
            .errors
            .iter()
            .map(|issue| Problem::plain("Asset", Level::ERROR, issue, &source)),
    );
    rows
}

pub(super) fn show(ui: &mut egui::Ui, editor: &mut Editor) {
    let rows = &editor.console_view.current.rows;
    if rows.is_empty() {
        ui.weak("No current source or model problems.");
        return;
    }

    let mut open = None;
    egui::ScrollArea::vertical()
        .id_salt("current-problems")
        .min_scrolled_height(0.)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.;
            for (index, problem) in rows.iter().enumerate() {
                if index != 0 {
                    ui.separator();
                }
                ui.push_id((index, problem.source, problem.context.as_str()), |ui| {
                    if row(ui, editor, problem) {
                        open = problem.target.clone();
                    }
                });
            }
        });
    if let Some(target) = open {
        if let Err(error) = target.reveal(editor, ui.ctx()) {
            editor.fail(error);
        }
        ui.ctx().request_repaint();
    }
}

fn row(ui: &mut egui::Ui, editor: &Editor, problem: &Problem) -> bool {
    let id = ui.make_persistent_id("problem-details");
    let mut expanded = ui.data(|data| data.get_temp::<bool>(id).unwrap_or(false));
    let height = (ui.text_style_height(&egui::TextStyle::Body)
        + ui.text_style_height(&egui::TextStyle::Small)
        + 2.)
        .max(theme::COMPACT_CONTROL_HEIGHT);
    let opened = ui
        .allocate_ui_with_layout(
            egui::vec2(ui.available_width(), height),
            egui::Layout::right_to_left(egui::Align::Center),
            |ui| {
                let mut opened = false;
                if let Some(target) = &problem.target {
                    let enabled = target.available(editor);
                    let label = target.action_label();
                    let response =
                        widgets::button::action(ui, label, widgets::Action::Ordinary, enabled)
                            .on_hover_text(target.context())
                            .on_disabled_hover_text(
                                "Finish the current task to open this problem.",
                            );
                    response.widget_info(|| {
                        egui::WidgetInfo::labeled(
                            egui::WidgetType::Button,
                            response.enabled(),
                            format!("{label} · {}", target.context()),
                        )
                    });
                    opened = response.clicked();
                }
                if problem.detail.is_some() {
                    let label = format!("Problem details · {}", problem.context);
                    if widgets::button::toolbar_icon(
                        ui,
                        Icon::Info,
                        &label,
                        "Show or hide the full diagnostic",
                        Some(expanded),
                        true,
                    )
                    .clicked()
                    {
                        expanded = !expanded;
                        ui.data_mut(|data| data.insert_temp(id, expanded));
                    }
                }
                let width = ui.available_width().max(0.);
                ui.allocate_ui_with_layout(
                    egui::vec2(width, height),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.spacing_mut().item_spacing.y = 2.;
                        ui.spacing_mut().interact_size.y = 0.;
                        ui.add(
                            egui::Label::new(egui::RichText::new(&problem.message).strong())
                                .wrap()
                                .selectable(true),
                        );
                        let (level, color) = if problem.severity == Level::ERROR {
                            ("Error", theme::ERROR.color())
                        } else {
                            ("Warning", theme::WARNING.color())
                        };
                        let font = egui::TextStyle::Small.resolve(ui.style());
                        let mut metadata = egui::text::LayoutJob::default();
                        metadata.append(
                            &format!("{level} · {}", problem.source),
                            0.,
                            egui::TextFormat::simple(font.clone(), color),
                        );
                        if !problem.context.is_empty() {
                            metadata.append(
                                &format!(" · {}", problem.context),
                                0.,
                                egui::TextFormat::simple(font, theme::SECONDARY.color()),
                            );
                        }
                        let response = ui.add(egui::Label::new(metadata).truncate());
                        if !problem.context.is_empty() {
                            response.on_hover_text(&problem.context);
                        }
                    },
                );
                opened
            },
        )
        .inner;
    if expanded && let Some(detail) = &problem.detail {
        ui.add(egui::Label::new(detail).wrap().selectable(true));
    }
    opened
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn problem_rows_use_content_height_inside_a_tall_drawer() {
        let (_root, editor) = Editor::testing_rover();
        let context = crate::ui_qualification::context();
        let mut height = 0.;
        let output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800., 450.),
                )),
                ..Default::default()
            },
            |ui| {
                let problem = Problem::plain(
                    "Source",
                    Level::WARN,
                    "Mount must name a local Solid",
                    "component.xml:4:34",
                );
                let top = ui.cursor().min.y;
                row(ui, &editor, &problem);
                height = ui.cursor().min.y - top;
            },
        );
        output.drop_without_applying_deltas();
        assert!((25. ..=48.).contains(&height), "row height is {height}");
    }
}
