//! Project an exact planar outline into the current Sketch's coordinate frame.
use super::plane_picker::{FaceProfile, project_outline_on};
use crate::{
    app::Editor,
    assets::PlanarFace,
    preparation::Job,
    source::Pose,
    ui::theme,
    viewport::{self, PlanarTarget, modeling_context},
};
use bevy_egui::egui;
use phoxal::model::identity::SourceDigest;

#[derive(Default)]
pub(super) struct Projection {
    capture: Option<Capture>,
}

struct Capture {
    revision: SourceDigest,
    target: PlanarTarget,
    job: Job<PlanarFace>,
}

impl Projection {
    pub(super) fn pending(&self) -> bool {
        self.capture.is_some()
    }

    pub(super) fn canvas(
        &mut self,
        ui: &mut egui::Ui,
        editor: &Editor,
        response: &egui::Response,
    ) -> Result<(), String> {
        let Some(cursor) = response
            .hover_pos()
            .filter(|_| ui.is_enabled() && !self.pending())
        else {
            return Ok(());
        };
        ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
        ui.painter_at(editor.canvas).circle_stroke(
            cursor,
            6.,
            egui::Stroke::new(1.7, theme::ACCENT.color()),
        );
        if response.clicked_by(egui::PointerButton::Primary)
            && !crate::ui::click_modifiers(ui.ctx(), response).alt
        {
            let pick = viewport::planar_face_at(editor, cursor)?
                .ok_or("Choose the interior of a visible flat face.")?;
            self.capture = Some(Capture {
                revision: pick.revision,
                target: pick.target.clone(),
                job: pick.start(),
            });
        }
        Ok(())
    }

    pub(super) fn advance(
        &mut self,
        editor: &Editor,
        target_plane: Pose,
    ) -> Option<Result<FaceProfile, String>> {
        let result = self.capture.as_mut()?.job.poll()?;
        let capture = self.capture.take().unwrap();
        let available = match capture.target {
            PlanarTarget::Solid(_) => true,
            PlanarTarget::Reference(target) => modeling_context::has_target(editor, &target),
        };
        if !available
            || !editor
                .authoring_digest()
                .is_ok_and(|digest| digest == capture.revision)
        {
            return Some(Err(
                "Reference geometry changed. Choose the face again.".into()
            ));
        }
        Some(result.and_then(|face| project_outline_on(&face, target_plane).map_err(str::to_owned)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        documents::DocumentSession,
        source::{CadProfile, Definition},
        ui_qualification as ui,
    };
    use bevy::math::DVec3;
    use phoxal::model::identity::ObjectId;
    use std::time::{Duration, Instant};

    #[test]
    #[ignore = "requires PHOXAL_STEP_IMPORTER to name the native CAD worker"]
    fn existing_sketch_projects_a_parallel_face_with_exact_arcs_and_one_undo() {
        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("component.xml");
        std::fs::write(
            &source,
            r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae" name="Projection">
  <sketch id="layout" plane="xy" offset="20 mm"/>
  <solid id="pin" geometry="cylinder" radius="0.01" length="0.012"/>
  <primary body="pin"/>
</component>"#,
        )
        .unwrap();
        let mut editor = Editor::testing(DocumentSession::open(source).unwrap());
        let ctx = ui::context();
        assert!(editor.document().unwrap().is_valid());
        let before = editor.document().unwrap().digest();
        let sketch = ObjectId::new("layout").unwrap();
        crate::construction::open_sketch(&mut editor, &sketch);
        ui::click(&ctx, &mut editor, "Pick Face to Project…");
        let point = crate::workbench::spatial::project(&editor, DVec3::new(0., 0., 0.006)).unwrap();
        for pressed in [true, false] {
            ui::frame(
                &ctx,
                &mut editor,
                vec![
                    egui::Event::PointerMoved(point),
                    egui::Event::PointerButton {
                        pos: point,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            super::super::advance(&ctx, &mut editor);
            let labels = ui::frame(&ctx, &mut editor, vec![]);
            if labels.contains_key("Closed Profiles · 1") {
                break;
            }
            assert!(Instant::now() < deadline, "{labels:?}");
            std::thread::sleep(Duration::from_millis(12));
        }
        assert_eq!(editor.document().unwrap().digest(), before);
        ui::click(&ctx, &mut editor, "Finish Sketch");
        let document = editor.document().unwrap();
        let Definition::Assembly(component) = document.definition() else {
            panic!()
        };
        let [profile] = component.sketches[0].profiles.as_slice() else {
            panic!()
        };
        let CadProfile::Contour(contour) = &profile.exterior else {
            panic!()
        };
        assert!(contour.segments().iter().all(|edge| edge.through.is_some()));
        for point in contour
            .segments()
            .iter()
            .flat_map(|edge| edge.through.iter())
        {
            let [x, y] = point.each_ref().map(crate::source::CadLength::metres);
            assert!((x.hypot(y) - 0.01).abs() < 1e-10);
        }
        assert!(editor.session.as_mut().unwrap().undo().unwrap());
        editor.refresh().unwrap();
        assert_eq!(editor.document().unwrap().digest(), before);
        assert!(!editor.session.as_mut().unwrap().undo().unwrap());
    }
}
