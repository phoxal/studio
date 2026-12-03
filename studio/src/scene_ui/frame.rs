//! Scene-owned coordinates used by Scenario resource fields.
use bevy::math::{DQuat, EulerRot};
use bevy_egui::egui;
use phoxal::{
    model::identity::{ObjectId, SourceDigest},
    scenario::RuntimePose,
};
use std::path::PathBuf;

use crate::{
    app::Editor,
    construction::{Fields, clear_fields, length_display},
    source::{Edit, Pose, SceneFrame},
    ui::{icons::Icon, widgets},
};

pub(super) struct Form {
    source: PathBuf,
    revision: SourceDigest,
    original: Option<SceneFrame>,
    id: String,
    label: String,
    pose: Pose,
    fields: Fields,
    error: Option<String>,
}

impl Form {
    pub(super) fn changed(&self) -> bool {
        self.original.as_ref().is_none_or(|original| {
            original.label.as_deref().unwrap_or_default() != self.label
                || self.fields.has_changes()
                || !self.fields.all_valid()
        })
    }
}

pub(crate) fn selected_pose(editor: &Editor) -> Option<Pose> {
    let selected = editor.selected()?;
    let document = editor.document()?;
    document
        .definition()
        .world()?
        .frames
        .iter()
        .find(|frame| &frame.id == selected)
        .map(|frame| frame.pose)
}

pub(crate) fn open(editor: &mut Editor, selected: Option<&ObjectId>) {
    if !super::can_edit_placement(editor) || super::has_draft(editor) {
        return;
    }
    let Some(document) = editor.document() else {
        return;
    };
    let Some(scene) = document.definition().world() else {
        return;
    };
    let original = selected
        .and_then(|id| scene.frames.iter().find(|frame| &frame.id == id))
        .cloned();
    if selected.is_some() && original.is_none() {
        return;
    }
    let id = if let Some(frame) = &original {
        frame.id.to_string()
    } else {
        (1..)
            .map(|number| {
                if number == 1 {
                    "frame".into()
                } else {
                    format!("frame_{number}")
                }
            })
            .find(|id| document.object_element(id).is_none())
            .expect("finite Scene source")
    };
    editor.scene.frame = Some(Form {
        source: editor.active.clone().expect("active document has a path"),
        revision: document.digest(),
        label: original.as_ref().map_or_else(
            || "Frame".into(),
            |frame| frame.label.clone().unwrap_or_default(),
        ),
        pose: original
            .as_ref()
            .map_or_else(Pose::default, |frame| frame.pose),
        fields: selected.map_or_else(Fields::default, |id| Fields::load(editor, id)),
        original,
        id,
        error: None,
    });
}

pub(super) fn show(ctx: &egui::Context, editor: &mut Editor) {
    let Some(mut form) = editor.scene.frame.take() else {
        return;
    };
    let mut open = true;
    let mut actions = (false, false);
    let mut id = None;
    let title = if form.original.is_some() {
        "Edit Frame"
    } else {
        "Add Frame"
    };
    let editable = super::can_edit_placement(editor);
    widgets::dialog::task_window(ctx, title)
        .route("scene-frame-editor")
        .open(&mut open)
        .show(ctx, |ui| {
            widgets::dialog::header(ui, Icon::Transform, title, "World position and orientation");
            widgets::dialog::body(ui, "scene-frame-fields", |ui| {
                ui.add_enabled_ui(editable, |ui| {
                    if form.original.is_none() {
                        widgets::text_field::inline(ui, "Frame ID", &mut form.id);
                    } else {
                        widgets::inspector::readout(ui, "Frame ID", &form.id, "");
                    }
                    id = ObjectId::new(form.id.trim()).ok().filter(|id| {
                        form.original.is_some()
                            || editor
                                .document()
                                .is_some_and(|doc| doc.object_element(id.as_str()).is_none())
                    });
                    if id.is_none() {
                        ui.colored_label(
                            crate::ui::theme::WARNING.color(),
                            "Enter a unique Frame ID.",
                        );
                    }
                    widgets::text_field::inline(ui, "Name", &mut form.label);
                    form.fields.valid = true;
                    form.pose.position = form.fields.vector(
                        ui,
                        "scene-frame.position",
                        "Position",
                        form.pose.position,
                        length_display(editor),
                        false,
                    );
                    let (x, y, z) = DQuat::from_array(form.pose.rotation).to_euler(EulerRot::XYZ);
                    let angles = form.fields.vector(
                        ui,
                        "scene-frame.rotation",
                        "Rotation XYZ",
                        [x, y, z],
                        ("deg", core::f64::consts::PI / 180.),
                        false,
                    );
                    if angles != [x, y, z] {
                        form.pose.rotation =
                            DQuat::from_euler(EulerRot::XYZ, angles[0], angles[1], angles[2])
                                .to_array();
                    }
                    if form
                        .pose
                        .position
                        .iter()
                        .any(|value| value.abs() > RuntimePose::MAX_POSITION_M)
                    {
                        ui.colored_label(
                            crate::ui::theme::WARNING.color(),
                            "Position must stay within ±10,000 m per axis.",
                        );
                        form.fields.valid = false;
                    }
                    if let Some(error) = &form.error {
                        widgets::dialog::notice(
                            ui,
                            widgets::dialog::Tone::Error,
                            "Frame could not be applied",
                            error,
                        );
                    }
                });
            });
            actions = super::form_footer(
                ui,
                form.changed(),
                editable
                    && id.is_some()
                    && form.fields.valid
                    && form.fields.all_valid()
                    && widgets::numeric::form_valid(ctx),
            );
        });
    if actions.0
        && let Some(id) = id
    {
        let result = if editor.active.as_ref() == Some(&form.source)
            && editor
                .document()
                .is_some_and(|document| document.digest() == form.revision)
        {
            editor.apply(&[Edit::SetFrame(SceneFrame {
                id: id.clone(),
                label: (!form.label.trim().is_empty()).then(|| form.label.trim().to_owned()),
                pose: form.pose,
            })])
        } else {
            Err("The Scene changed. Reopen this Frame to review the latest source.".into())
        };
        match result {
            Ok(()) => {
                editor.select(id);
                open = false;
            }
            Err(error) => form.error = Some(error),
        }
    }
    if open && !actions.1 {
        if let Some(frame) = &form.original {
            form.fields.persist(editor, &form.source, &frame.id);
        }
        editor.scene.frame = Some(form);
    } else if let Some(frame) = &form.original {
        clear_fields(editor, &form.source, &frame.id);
    }
}

pub(super) fn cancel(editor: &mut Editor) -> bool {
    let Some(form) = editor.scene.frame.take() else {
        return false;
    };
    if let Some(frame) = &form.original {
        clear_fields(editor, &form.source, &frame.id);
    }
    true
}

#[cfg(test)]
mod qualification {
    use super::*;
    use crate::{
        documents::DocumentSession,
        source::Kind,
        ui_qualification::{click, context},
    };
    use phoxal::model::identity::DefinitionUid;

    #[test]
    fn frame_dialog_applies_one_undoable_edit_without_moving_the_camera() {
        let dir = tempfile::tempdir().unwrap();
        let mut session = DocumentSession::create(
            dir.path(),
            Kind::Scene,
            DefinitionUid::from_bytes([48; 16]).unwrap(),
            "Frame authoring",
        )
        .unwrap();
        session.save().unwrap();
        let mut editor = Editor::testing(session);
        let original = editor.document().unwrap().digest();
        let pivot = editor.view.pivot;
        let ctx = context();

        open(&mut editor, None);
        click(&ctx, &mut editor, "Cancel");
        assert!(editor.scene.frame.is_none());
        assert_eq!(editor.document().unwrap().digest(), original);

        open(&mut editor, None);
        let draft = editor.scene.frame.as_mut().unwrap();
        draft.id = "loading_dock".into();
        draft.label = "Loading dock".into();
        draft.pose.position = [3.0, 0.0, 0.5];
        click(&ctx, &mut editor, "Apply");
        assert!(editor.scene.frame.is_none());
        let id = editor.selected().unwrap().clone();
        assert_eq!(id.as_str(), "loading_dock");
        assert_eq!(selected_pose(&editor).unwrap().position, [3.0, 0.0, 0.5]);
        assert_eq!(editor.view.pivot, pivot);

        click(&ctx, &mut editor, "Edit Frame…");
        editor.scene.frame.as_mut().unwrap().label = "Unloading dock".into();
        click(&ctx, &mut editor, "Apply");
        assert_eq!(
            editor.document().unwrap().object_name(&id),
            "Unloading dock"
        );
        editor.save().unwrap();

        let path = dir.path().join("scene.xml").canonicalize().unwrap();
        let session = editor.session.as_mut().unwrap();
        assert!(session.undo().unwrap());
        assert_eq!(
            session.files()[&path].document.object_name(&id),
            "Loading dock"
        );
        assert!(session.undo().unwrap());
        assert_eq!(session.files()[&path].document.digest(), original);
    }
}
