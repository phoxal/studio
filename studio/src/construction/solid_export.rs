//! Read-only export of one applied Solid from its local geometry.
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use bevy_egui::egui;
use phoxal::model::identity::ObjectId;

use crate::{
    app::Editor,
    assets::SolidExport,
    preparation::Job,
    ui::{icons::Icon, widgets},
};

pub(crate) const ROUTE: &str = "export-solid";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Format {
    Step,
    Stl,
    ThreeMf,
}

impl Format {
    const ALL: [Self; 3] = [Self::Step, Self::Stl, Self::ThreeMf];

    fn label(self) -> &'static str {
        match self {
            Self::Step => "STEP",
            Self::Stl => "STL",
            Self::ThreeMf => "3MF",
        }
    }

    fn extensions(self) -> &'static [&'static str] {
        match self {
            Self::Step => &["step", "stp"],
            Self::Stl => &["stl"],
            Self::ThreeMf => &["3mf"],
        }
    }

    fn explanation(self) -> &'static str {
        match self {
            Self::Step => "Exact CAD geometry in the Solid’s local coordinates.",
            Self::Stl | Self::ThreeMf => {
                "Closed mesh in millimetres, with the lower bounds at the print origin."
            }
        }
    }

    fn output(self, mut path: PathBuf) -> Result<PathBuf, String> {
        if let Some(extension) = path.extension() {
            if !extension.to_str().is_some_and(|extension| {
                self.extensions()
                    .iter()
                    .any(|allowed| extension.eq_ignore_ascii_case(allowed))
            }) {
                return Err(format!(
                    "Use a .{} filename for {} export.",
                    self.extensions()[0],
                    self.label()
                ));
            }
        } else {
            path.set_extension(self.extensions()[0]);
        }
        Ok(path)
    }
}

enum Phase {
    Choose,
    Choosing(Job<Option<PathBuf>>),
    Writing(Job<PathBuf>),
    Saved(PathBuf),
}

pub(super) struct Task {
    solid: Arc<SolidExport>,
    owner: PathBuf,
    id: ObjectId,
    format: Format,
    phase: Phase,
    error: Option<String>,
    parent: Option<&'static str>,
}

pub(super) fn begin(
    ctx: &egui::Context,
    editor: &mut Editor,
    owner: &Path,
    id: &ObjectId,
) -> Result<(), String> {
    editor.require_no_design_draft()?;
    let root = editor
        .resolved
        .as_ref()
        .ok_or("Resolve the Solid before exporting it.")?;
    let task = Task {
        solid: Arc::new(SolidExport::capture(root, owner, id)?),
        owner: owner.to_owned(),
        id: id.clone(),
        format: Format::Step,
        phase: Phase::Choose,
        error: None,
        parent: crate::ui::panels::native(ctx, "solid-editor").then_some("solid-editor"),
    };
    if !task.current(editor) {
        return Err("The Solid changed. Reopen its Geometry to export it.".into());
    }
    editor.construction.export = Some(task);
    Ok(())
}

impl Task {
    fn current(&self, editor: &Editor) -> bool {
        editor.active.as_deref() == Some(self.owner.as_path())
            && editor
                .document()
                .is_some_and(|document| self.solid.matches(&document, &self.id))
    }

    fn choose_destination(&mut self) {
        let base = crate::app::folder_name(&self.solid.name);
        let base = if base.is_empty() { "solid" } else { &base };
        let extensions = self.format.extensions();
        let filename = format!("{base}.{}", extensions[0]);
        self.error = None;
        self.phase = Phase::Choosing(crate::dialogs::save_file(
            "Export Solid",
            self.format.label(),
            extensions,
            &filename,
        ));
    }

    fn poll(&mut self, current: bool) {
        match &mut self.phase {
            Phase::Choosing(job) => {
                let Some(result) = job.poll() else {
                    return;
                };
                self.phase = Phase::Choose;
                if !current {
                    return;
                }
                match result.and_then(|path| path.map(|path| self.format.output(path)).transpose())
                {
                    Ok(Some(path)) => {
                        let solid = self.solid.clone();
                        self.phase = Phase::Writing(Job::spawn(move |cancel| {
                            solid.write(&path, &cancel)?;
                            Ok(path)
                        }));
                    }
                    Ok(None) => {}
                    Err(error) => self.error = Some(error),
                }
            }
            Phase::Writing(job) => {
                let Some(result) = job.poll() else {
                    return;
                };
                match result {
                    Ok(path) => self.phase = Phase::Saved(path),
                    Err(error) => {
                        self.phase = Phase::Choose;
                        self.error = Some(error);
                    }
                }
            }
            Phase::Choose | Phase::Saved(_) => {}
        }
    }
}

pub(super) fn show(ctx: &egui::Context, editor: &mut Editor) {
    let current = editor
        .construction
        .export
        .as_ref()
        .is_some_and(|task| task.current(editor));
    let Some(task) = &mut editor.construction.export else {
        return;
    };
    task.poll(current);
    let mut close = false;
    let mut choose = false;
    let dialog = widgets::dialog::with_parent(ctx, ROUTE, "Export Solid", task.parent, |ui| {
        widgets::dialog::header(ui, Icon::Solid, &task.solid.name, "Source Solid");
        widgets::dialog::body(ui, "solid-export-fields", |ui| match &task.phase {
            Phase::Saved(path) => {
                let filename = path
                    .file_name()
                    .unwrap_or(path.as_os_str())
                    .to_string_lossy();
                widgets::dialog::notice(
                    ui,
                    widgets::dialog::Tone::Success,
                    &filename,
                    &format!("{} exported", task.format.label()),
                );
                widgets::dialog::disclosure(
                    ui,
                    "Full path",
                    egui::Id::new("solid-export-result-path"),
                    false,
                    |ui| {
                        ui.add(
                            egui::Label::new(path.display().to_string())
                                .selectable(true)
                                .wrap(),
                        );
                    },
                );
            }
            Phase::Choosing(_) | Phase::Writing(_) => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(if matches!(task.phase, Phase::Choosing(_)) {
                        "Choose a destination."
                    } else {
                        "Preparing geometry and writing the file…"
                    });
                });
            }
            Phase::Choose if !current => {
                widgets::dialog::notice(
                    ui,
                    widgets::dialog::Tone::Warning,
                    "Solid changed",
                    "Close this export and reopen it from the Solid’s Geometry tab.",
                );
            }
            Phase::Choose => {
                widgets::form::stacked_choice(
                    ui,
                    "export-format",
                    "Format",
                    task.format.label(),
                    |ui| {
                        for format in Format::ALL {
                            widgets::form::menu_choice(
                                ui,
                                &mut task.format,
                                format,
                                format.label(),
                            );
                        }
                    },
                );
                ui.label(task.format.explanation());
                if let Some(error) = &task.error {
                    widgets::dialog::notice(
                        ui,
                        widgets::dialog::Tone::Error,
                        "Export failed",
                        error,
                    );
                }
            }
        });
        let ready = matches!(task.phase, Phase::Choose);
        let saved = matches!(task.phase, Phase::Saved(_));
        let actions = widgets::dialog::Footer {
            accept: if ready { "Choose destination…" } else { "" },
            enabled: ready && current,
            dismiss: if saved { "Done" } else { "Cancel" },
            remove: None,
        }
        .show(ui);
        close = actions.dismiss;
        choose = actions.accept;
    });
    if close || dialog.should_close() {
        editor.construction.export = None;
    } else if choose {
        task.choose_destination();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn destination_extension_agrees_with_the_selected_export_format() {
        assert_eq!(
            Format::Step.output("bracket".into()).unwrap(),
            Path::new("bracket.step")
        );
        assert_eq!(
            Format::Step.output("bracket.STP".into()).unwrap(),
            Path::new("bracket.STP")
        );
        assert_eq!(
            Format::ThreeMf.output("bracket".into()).unwrap(),
            Path::new("bracket.3mf")
        );
        assert!(
            Format::Stl
                .output("bracket.step".into())
                .unwrap_err()
                .contains(".stl")
        );
    }

    #[test]
    fn the_export_task_retains_the_detached_solid_window_as_parent() {
        let (_directory, mut editor, housing, _) = super::super::qualification::fixture(0.4);
        let owner = editor.active.clone().unwrap();
        let ctx = crate::ui_qualification::context();
        begin(&ctx, &mut editor, &owner, &housing.id).unwrap();
        assert_eq!(editor.construction.export.take().unwrap().parent, None);

        ctx.data_mut(|data| {
            data.insert_temp(
                egui::Id::new("native-utility-route"),
                "solid-editor".to_string(),
            );
        });
        begin(&ctx, &mut editor, &owner, &housing.id).unwrap();
        assert_eq!(
            editor.construction.export.take().unwrap().parent,
            Some("solid-editor")
        );
    }

    #[test]
    fn saved_export_shows_actual_output_name_format_and_revealable_path() {
        use crate::ui_qualification::{context, frame};

        let (directory, mut editor, housing, _) = super::super::qualification::fixture(0.4);
        editor
            .apply(&[crate::source::Edit::Rename {
                id: housing.id.clone(),
                label: "Bored plate".into(),
            }])
            .unwrap();
        let owner = editor.active.clone().unwrap();
        let ctx = context();
        begin(&ctx, &mut editor, &owner, &housing.id).unwrap();
        let task = editor.construction.export.as_mut().unwrap();
        let filename = "raven-bracket-rev-2.3mf";
        let output = directory.path().join("manufacturing-output").join(filename);
        let full_path = output.display().to_string();
        task.format = Format::ThreeMf;
        task.phase = Phase::Saved(output);

        let labels = frame(&ctx, &mut editor, vec![]);
        for label in [
            "Bored plate",
            "Source Solid",
            filename,
            "3MF exported",
            "Full path",
            "Done",
        ] {
            assert!(
                labels.contains_key(label),
                "Missing {label:?} in export result"
            );
        }
        assert!(!labels.contains_key(&full_path));
        let disclosure = ctx.data(|data| {
            data.get_temp::<std::collections::BTreeMap<String, u64>>(egui::Id::new(
                "control-test-widget-ids",
            ))
            .unwrap()["Full path"]
        });
        frame(
            &ctx,
            &mut editor,
            vec![egui::Event::AccessKitActionRequest(
                egui::accesskit::ActionRequest {
                    action: egui::accesskit::Action::Click,
                    target_tree: egui::accesskit::TreeId::ROOT,
                    target_node: egui::accesskit::NodeId(disclosure),
                    data: None,
                },
            )],
        );
        let expanded = frame(&ctx, &mut editor, vec![]);
        assert!(
            expanded.contains_key(&full_path),
            "Expanded labels: {expanded:?}"
        );
    }
}
