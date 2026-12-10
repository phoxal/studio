//! Prepare an imported Solid for placement without writing to the destination.
use super::{Editor, Geometry, ImportedFile, Job, imported_solid_label, stage_import};
use crate::{
    assets::{self, StepImport, StepImportStage},
    model::GeometryFormat,
    ui::widgets,
};
use bevy_egui::egui;
use phoxal::model::identity::{InstanceId, SourceDigest};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, atomic::AtomicBool},
};

struct Destination {
    owner: PathBuf,
    scope: Vec<InstanceId>,
    revision: SourceDigest,
}

impl Destination {
    fn current(editor: &Editor) -> Option<Self> {
        Some(Self {
            owner: editor.active.clone()?,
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
            "The import destination changed. Choose the file again in the intended Component."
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
    format: GeometryFormat,
    stage: Arc<Mutex<Option<StepImportStage>>>,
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

pub(super) fn begin(editor: &mut Editor) {
    if editor.edit_in_progress() || !editor.editable() {
        return;
    }
    if let Some(destination) = Destination::current(editor) {
        editor.construction.import.0 = Task::Picking(Picker {
            destination,
            job: crate::dialogs::pick_file(
                "Import Solid geometry",
                "GLB or STEP geometry",
                &["glb", "step", "stp"],
            ),
        });
    }
}

pub(super) fn progress(ui: &egui::Ui, editor: &mut Editor, bounds: egui::Rect) -> bool {
    let Task::Preparing(import) = &editor.construction.import.0 else {
        return false;
    };
    let stage = *import
        .stage
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let (heading, detail) = match import.format {
        GeometryFormat::Glb => ("Importing GLB geometry", "Reading and checking the mesh…"),
        GeometryFormat::Step => (
            "Importing STEP geometry",
            match stage {
                None => "Reading the STEP file…",
                Some(StepImportStage::Inspect) => "Checking the solid topology…",
                Some(StepImportStage::Evaluate) => "Building the editable CAD solid…",
                Some(StepImportStage::Preview) => "Preparing geometry for placement…",
            },
        ),
    };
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
                let prepared = result
                    .map_err(|error| format!("Could not import {}. {error}", import.file_name))?;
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
    let format = GeometryFormat::from_path(&path).ok_or("Choose a GLB or STEP geometry file")?;
    let file_name = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let stage = Arc::new(Mutex::new(None));
    let worker_stage = Arc::clone(&stage);
    let job = Job::spawn(move |cancel| {
        load(&path, format, &cancel, |status| {
            *worker_stage
                .lock()
                .unwrap_or_else(|error| error.into_inner()) = Some(status);
            crate::preparation::wake();
        })
    });
    editor.construction.import.0 = Task::Preparing(Import {
        destination,
        file_name,
        format,
        stage,
        job,
    });
    Ok(())
}

pub(super) fn load(
    path: &Path,
    format: GeometryFormat,
    cancel: &AtomicBool,
    progress: impl Fn(StepImportStage),
) -> Result<ImportedFile, String> {
    let label = imported_solid_label(path);
    Ok(match format {
        GeometryFormat::Glb => ImportedFile::mesh(
            label,
            Arc::new(assets::decode_file(
                path,
                format,
                format.settings(),
                cancel,
            )?),
        ),
        GeometryFormat::Step => match assets::import_step_geometry(path, cancel, progress)? {
            StepImport::Cad(cad, input, asset) => ImportedFile {
                label,
                geometry: Geometry::Cad(cad),
                input,
                asset,
            },
            StepImport::Assembly(asset) => ImportedFile::mesh(label, asset),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui_qualification::{click, context, frame};
    use std::sync::{atomic::Ordering, mpsc};

    fn component() -> (tempfile::TempDir, Editor) {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("component.xml");
        std::fs::write(&path, r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae" name="Import destination"/>"#).unwrap();
        let editor = Editor::testing(crate::documents::DocumentSession::open(path).unwrap());
        (directory, editor)
    }

    #[test]
    fn progress_replaces_the_empty_intro_and_cancel_discards_worker_output() {
        for (format, file, heading, detail) in [
            (
                GeometryFormat::Step,
                "Supplier plate.step",
                "Importing STEP geometry",
                "Checking the solid topology…",
            ),
            (
                GeometryFormat::Glb,
                "Supplier enclosure.glb",
                "Importing GLB geometry",
                "Reading and checking the mesh…",
            ),
        ] {
            let (directory, mut editor) = component();
            let digest = editor.document().unwrap().digest();
            let destination = Destination::current(&editor).unwrap();
            let (release, wait) = mpsc::channel();
            let job = Job::spawn(move |_| {
                let _ = wait.recv();
                Err("A detached worker must not surface a failure".into())
            });
            let cancelled = job.cancelled.clone();
            let stage = Arc::new(Mutex::new(Some(StepImportStage::Inspect)));
            editor.construction.import.0 = Task::Preparing(Import {
                destination,
                file_name: file.into(),
                format,
                stage: stage.clone(),
                job,
            });
            let ctx = context();
            frame(&ctx, &mut editor, Vec::new());
            let labels = frame(&ctx, &mut editor, Vec::new());
            assert!(labels.contains_key(heading));
            assert!(labels.contains_key(file));
            assert!(labels.contains_key(detail));
            assert!(!labels.contains_key("Create your first Sketch"));
            assert!(!labels.contains_key("Save"));
            assert!(editor.edit_in_progress());
            if matches!(format, GeometryFormat::Step) {
                *stage.lock().unwrap() = Some(StepImportStage::Evaluate);
                assert!(
                    frame(&ctx, &mut editor, Vec::new())
                        .contains_key("Building the editable CAD solid…")
                );
            }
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
    }

    #[test]
    fn import_destination_rejects_a_new_revision_before_preparation() {
        let (_directory, mut editor) = component();
        let destination = Destination::current(&editor).unwrap();
        editor
            .apply(&[crate::source::Edit::RenameRoot("Later edit".into())])
            .unwrap();
        let error = start(&mut editor, destination, PathBuf::from("Supplied.step")).unwrap_err();
        assert!(error.contains("destination changed"));
        assert!(!editor.construction.import.active());
    }
}
