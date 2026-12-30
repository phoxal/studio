//! Prepare an imported Solid for placement without writing to the destination.
pub(crate) mod mass;
use super::{Editor, ImportedFile, imported_solid_label, stage_import};
use crate::{assets, preparation::Job, ui::widgets};
use bevy_egui::egui;
use phoxal::model::identity::{InstanceId, SourceDigest};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, atomic::AtomicBool},
};

struct Destination {
    owner: PathBuf,
    scope: Vec<InstanceId>,
    anchor: Option<[f64; 2]>,
    revision: SourceDigest,
}

impl Destination {
    fn current(editor: &Editor) -> Option<Self> {
        Some(Self {
            owner: editor.active.clone()?,
            anchor: None,
            scope: editor.occurrence.clone(),
            revision: editor.document()?.digest(),
        })
    }

    fn check(&self, editor: &Editor) -> Result<(), String> {
        (editor.editable()
            && editor.active.as_ref() == Some(&self.owner)
            && editor.occurrence == self.scope
            && editor
                .document()
                .is_some_and(|doc| doc.digest() == self.revision))
        .then_some(())
        .ok_or_else(|| {
            "The import destination changed. Choose the file again in the intended room or component."
                .into()
        })
    }
}

struct Picker {
    destination: Destination,
    job: Job<Option<PathBuf>>,
}

struct Import {
    destination: Destination,
    file_name: String,
    job: Job<ImportedFile>,
}

#[derive(Default)]
pub(super) struct State(Task);

#[derive(Default)]
enum Task {
    #[default]
    Idle,
    Picking(Picker),
    Preparing(Import),
}

impl State {
    pub(super) fn active(&self) -> bool {
        !matches!(self.0, Task::Idle)
    }

    pub(super) fn cancel(&mut self) -> bool {
        let active = self.active();
        self.0 = Task::Idle;
        active
    }
}

fn target(editor: &Editor) -> Result<Destination, String> {
    if !editor.editable() || !crate::workbench::activity::authoring_active(editor) {
        return Err(
            "Open an editable room or component. During playback, choose Edit start first.".into(),
        );
    }
    if editor.edit_in_progress_except_occurrence_inspection()
        || editor.viewport_command_active()
        || crate::viewport::measurement::active(editor)
    {
        return Err("Finish or cancel the current edit before importing a mesh.".into());
    }
    if !crate::scene_ui::can_add_part(editor)
        && !editor.document().is_some_and(|doc| {
            doc.kind() == crate::source::Kind::Component && !doc.is_composite_component()
        })
    {
        return Err(
            "Drop the GLB in a room to start a robot, or open a part to add a solid.".into(),
        );
    }
    Destination::current(editor).ok_or_else(|| "Open a room or component first.".into())
}

pub(super) fn begin(editor: &mut Editor, anchor: Option<[f64; 2]>) {
    match target(editor) {
        Ok(mut destination) => {
            destination.anchor = anchor;
            editor.construction.import.0 = Task::Picking(Picker {
                destination,
                job: crate::dialogs::pick_file("Import geometry", "GLB mesh", &["glb"]),
            })
        }
        Err(error) => editor.fail(error),
    }
}

/// A drop, like the file picker, only prepares a local preview. The operating
/// system may deliver a drop without an intermediate pointer-move event.
pub(crate) fn file_drop(ctx: &egui::Context, editor: &mut Editor) {
    let files = ctx.input_mut(|input| std::mem::take(&mut input.raw.dropped_files));
    if files.is_empty()
        || crate::ui::modal::blocks_owner(editor)
        || egui::Popup::is_any_open(ctx)
        || editor.native_utility_focus.is_some()
    {
        return;
    }
    let result = match &files[..] {
        [file] => target(editor).and_then(|dest| start(editor, dest, file.path().to_path_buf())),
        _ => Err("Drop one GLB mesh at a time.".into()),
    };
    if let Err(error) = result {
        editor.fail(error);
    }
}

pub(super) fn progress(ui: &egui::Ui, editor: &mut Editor, bounds: egui::Rect) -> bool {
    let Task::Preparing(import) = &editor.construction.import.0 else {
        if ui.input(|i| !i.raw.hovered_files.is_empty()) && !crate::ui::modal::blocks_owner(editor)
        {
            let one=ui.input(|i| matches!(&i.raw.hovered_files[..],[file] if file.path.as_deref().is_some_and(crate::model::is_glb)));
            let message = match target(editor) {
                Err(error) => error,
                Ok(_) if !one => "Drop one GLB mesh at a time.".to_string(),
                Ok(_) if crate::scene_ui::can_add_part(editor) => {
                    "Drop to preview a chassis or room object".to_string()
                }
                Ok(_) => "Drop to preview a solid".to_string(),
            };
            let rect = bounds.shrink(8.);
            let painter = ui.painter().with_clip_rect(bounds);
            painter.rect_stroke(
                rect,
                10,
                (2., crate::ui::theme::ACCENT.color()),
                egui::StrokeKind::Inside,
            );
            crate::ui::annotations::feedback(
                ui,
                bounds,
                bounds.center(),
                &message,
                "The original file stays in place.",
            );
            return true;
        }
        return false;
    };
    let (heading, detail) = ("Importing GLB geometry", "Reading and checking the mesh…");
    if widgets::progress::viewport(
        ui,
        (bounds, egui::Align2::CENTER_CENTER),
        "geometry-import",
        heading,
        Some(&import.file_name),
        detail,
        Some("Cancel import"),
    ) {
        editor.construction.import.cancel();
    }
    true
}

pub(super) fn poll(editor: &mut Editor) {
    let state = std::mem::take(&mut editor.construction.import.0);
    let result = match state {
        Task::Idle => return,
        Task::Picking(mut picker) => match picker.job.poll() {
            None => {
                editor.construction.import.0 = Task::Picking(picker);
                return;
            }
            Some(Ok(None)) => return,
            Some(Ok(Some(path))) => start(editor, picker.destination, path),
            Some(Err(error)) => Err(error),
        },
        Task::Preparing(mut import) => match import.job.poll() {
            None => {
                editor.construction.import.0 = Task::Preparing(import);
                return;
            }
            Some(result) => import.destination.check(editor).and_then(|()| {
                let mut prepared = result
                    .map_err(|error| format!("Could not import {}. {error}", import.file_name))?;
                prepared.anchor = import.destination.anchor;
                stage_import(editor, import.destination.owner, prepared)
            }),
        },
    };
    if let Err(error) = result {
        editor.fail(error);
    }
}

fn start(editor: &mut Editor, destination: Destination, path: PathBuf) -> Result<(), String> {
    destination.check(editor)?;
    if !crate::model::is_glb(&path) {
        return Err("Choose a GLB mesh.".into());
    }
    let file_name = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let job = Job::spawn(move |cancel| load(&path, &cancel));
    editor.construction.import.0 = Task::Preparing(Import {
        destination,
        file_name,
        job,
    });
    Ok(())
}

pub(super) fn load(path: &Path, cancel: &AtomicBool) -> Result<ImportedFile, String> {
    let label = imported_solid_label(path);
    Ok(ImportedFile::mesh(
        label,
        Arc::new(assets::decode_file(path, Default::default(), cancel)?),
    ))
}

#[cfg(test)]
mod drops;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui_qualification::{click, context, frame};
    use std::sync::{atomic::Ordering, mpsc};

    pub(super) fn component() -> (tempfile::TempDir, Editor) {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("component.xml");
        std::fs::write(&path, r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae" name="Import destination"/>"#).unwrap();
        let editor = Editor::testing(crate::documents::DocumentSession::open(path).unwrap());
        (directory, editor)
    }

    #[test]
    fn progress_replaces_the_empty_intro_and_cancel_discards_worker_output() {
        let file = "Supplier enclosure.glb";
        let heading = "Importing GLB geometry";
        let detail = "Reading and checking the mesh…";
        let (directory, mut editor) = component();
        let digest = editor.document().unwrap().digest();
        let destination = Destination::current(&editor).unwrap();
        let (release, wait) = mpsc::channel();
        let job = Job::spawn(move |_| {
            let _ = wait.recv();
            Err("A detached worker must not surface a failure".into())
        });
        let cancelled = job.cancelled.clone();
        editor.construction.import.0 = Task::Preparing(Import {
            destination,
            file_name: file.into(),
            job,
        });
        let ctx = context();
        frame(&ctx, &mut editor, Vec::new());
        let labels = frame(&ctx, &mut editor, Vec::new());
        assert!(labels.contains_key(heading));
        assert!(labels.contains_key(file));
        assert!(labels.contains_key(detail));
        assert!(!labels.contains_key("Save"));
        assert!(editor.edit_in_progress());
        click(&ctx, &mut editor, "Cancel import");
        release.send(()).unwrap();
        poll(&mut editor);
        assert!(cancelled.load(Ordering::Acquire));
        assert!(!editor.construction.import.active());
        assert!(editor.construction.placing.is_none());
        assert!(editor.error.is_none());
        assert_eq!(editor.document().unwrap().digest(), digest);
        assert!(!directory.path().join("assets").exists());
    }

    #[test]
    fn import_destination_rejects_a_new_revision_before_preparation() {
        let (_directory, mut editor) = component();
        let destination = Destination::current(&editor).unwrap();
        editor
            .apply(&[crate::source::Edit::RenameRoot("Later edit".into())])
            .unwrap();
        let error = start(&mut editor, destination, PathBuf::from("Supplied.glb")).unwrap_err();
        assert!(error.contains("destination changed"));
        assert!(!editor.construction.import.active());
    }
}
