//! Bring exact Solid geometry into the current Sketch's coordinate frame.
use super::{
    cad_task,
    plane_picker::{face_label, geometry_label, project_outline_on},
    section::Preview,
    task_progress,
};
use crate::{
    app::Editor,
    assets::{
        PlanarFace,
        step::{SectionTarget, SketchSection},
    },
    preparation::Job,
    source::{Pose, SketchSectionLink, SolidSection, identify_projected_face},
    ui::theme,
    viewport::{self, PlanarTarget, modeling_context},
};
use bevy_egui::egui;
use phoxal::model::identity::{ObjectId, SourceDigest};

#[derive(Default)]
pub(super) struct Projection {
    tool: Tool,
    state: State,
    detached: bool,
    replacement: Option<ObjectId>,
}

#[derive(Clone, Copy, Default)]
enum Tool {
    #[default]
    Face,
    Intersect(SectionTarget),
}

enum Check {
    Face(Job<PlanarFace>),
    Intersect(SectionTarget, Job<SketchSection>),
}

#[derive(Default)]
enum State {
    #[default]
    Picking,
    Checking(Reference, Check),
    Selected(Reference, Preview),
}

struct Reference {
    revision: SourceDigest,
    target: PlanarTarget,
    label: String,
    link: Option<Result<LinkedPreview, &'static str>>,
}

struct LinkedPreview {
    source: SketchSectionLink,
    section: SolidSection,
}

impl Reference {
    fn current(&self, editor: &Editor) -> bool {
        let available = match &self.target {
            PlanarTarget::Solid(_) => true,
            PlanarTarget::Reference(target) => modeling_context::has_target(editor, target),
        };
        available
            && editor
                .authoring_digest()
                .is_ok_and(|digest| digest == self.revision)
    }
}

pub(super) enum Action {
    Wait,
    Reselect,
    ChangeTarget(SectionTarget),
    ChangeView,
    Add,
    Cancel,
}

impl Projection {
    pub(super) fn intersect() -> Self {
        Self {
            tool: Tool::Intersect(SectionTarget::Solid),
            ..Self::default()
        }
    }

    pub(super) fn replace(profile: ObjectId, face: bool) -> Self {
        Self {
            tool: if face {
                Tool::Face
            } else {
                Tool::Intersect(SectionTarget::Solid)
            },
            replacement: Some(profile),
            ..Self::default()
        }
    }

    pub(super) fn title(&self) -> &'static str {
        match (self.replacement.is_some(), self.tool) {
            (true, Tool::Face) => "Replace Projection Source",
            (true, Tool::Intersect(_)) => "Replace Intersection Source",
            (false, Tool::Face) => "Project Face",
            (false, Tool::Intersect(_)) => "Intersect",
        }
    }

    pub(super) fn replacing(&self) -> bool {
        self.replacement.is_some()
    }

    pub(super) fn replacement(&self) -> Option<(&ObjectId, &SketchSectionLink, &SolidSection)> {
        let State::Selected(reference, _) = &self.state else {
            return None;
        };
        let linked = reference.link.as_ref()?.as_ref().ok()?;
        Some((self.replacement.as_ref()?, &linked.source, &linked.section))
    }

    pub(super) fn reselect(&mut self) {
        self.state = State::Picking;
    }

    pub(super) fn set_target(&mut self, target: SectionTarget) {
        self.tool = Tool::Intersect(target);
        self.reselect();
    }

    pub(super) fn pending(&self) -> bool {
        matches!(self.state, State::Checking(..))
    }

    pub(super) fn preview(&self) -> Option<&Preview> {
        match &self.state {
            State::Selected(_, preview) => Some(preview),
            _ => None,
        }
    }

    pub(super) fn ready(&self, editor: &Editor) -> bool {
        matches!(&self.state, State::Selected(reference, _) if reference.current(editor))
    }

    pub(super) fn preview_color(&self) -> egui::Color32 {
        if !self.detached
            && matches!(&self.state, State::Selected(reference, _) if matches!(reference.link, Some(Ok(_))))
        {
            theme::SKETCH_LINK.color()
        } else {
            theme::ACCENT.color()
        }
    }

    pub(super) fn take_preview(self) -> Option<(Preview, Option<SketchSectionLink>)> {
        match self.state {
            State::Selected(reference, mut preview) => {
                let link = match (self.detached, reference.link) {
                    (false, Some(Ok(link))) => {
                        preview.profiles[0].exterior = link.section.exterior;
                        preview.profiles[0].cutouts = link.section.cutouts;
                        Some(link.source)
                    }
                    _ => None,
                };
                Some((preview, link))
            }
            _ => None,
        }
    }

    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        ready: bool,
        capacity: [usize; 3],
        angled_view: bool,
        error: Option<&str>,
    ) -> Action {
        let (field, select, clear, hint, progress, accept) = match self.tool {
            Tool::Face => (
                "Face",
                "Select planar face",
                "Clear selected face",
                "Pick a flat face parallel to this Sketch.",
                "Reading exact face outline…",
                "Add Projection",
            ),
            Tool::Intersect(SectionTarget::Solid) => (
                "Solid",
                "Select Solid",
                "Clear selected Solid",
                "Pick a Solid that crosses the Sketch plane.",
                "Computing the intersection…",
                "Add Intersection",
            ),
            Tool::Intersect(SectionTarget::Face) => (
                "Face",
                "Select face",
                "Clear selected face",
                "Pick the interior of a face.",
                "Intersecting the face…",
                "Add Intersection",
            ),
            Tool::Intersect(SectionTarget::Edge) => (
                "Edge",
                "Select edge",
                "Clear selected edge",
                "Pick an edge away from a corner.",
                "Intersecting the edge…",
                "Add Intersection",
            ),
        };
        let replacing = self.replacing();
        let fits = replacing || self.preview().is_none_or(|preview| preview.fits(capacity));
        let mut change_target = None;
        let mut change_view = false;
        let view_toggle = |ui: &mut egui::Ui| {
            ui.selectable_label(angled_view, "3D View")
                .on_hover_text("Switch between an angled view and looking at the Sketch plane.")
                .clicked()
        };
        let reselect = cad_task::body(ui, |ui| {
            if let Tool::Intersect(current) = self.tool
                && !replacing
            {
                ui.horizontal_wrapped(|ui| {
                    ui.label("Selection");
                    for target in [
                        SectionTarget::Solid,
                        SectionTarget::Face,
                        SectionTarget::Edge,
                    ] {
                        if ui
                            .selectable_label(current == target, target.label())
                            .clicked()
                            && target != current
                        {
                            change_target = Some(target);
                        }
                    }
                    ui.separator();
                    change_view = view_toggle(ui);
                });
            }
            let (value, picking) = match &self.state {
                State::Picking => (select, true),
                State::Checking(reference, _) => (reference.label.as_str(), false),
                State::Selected(reference, _) => (reference.label.as_str(), false),
            };
            let selection = cad_task::selection_with_clear(
                ui,
                field,
                value,
                true,
                picking,
                (!picking).then_some(clear),
            );
            match &self.state {
                State::Picking => {
                    if error.is_none() {
                        ui.weak(hint);
                    }
                }
                State::Checking(..) => task_progress(ui, progress),
                State::Selected(..) if !ready => {
                    ui.colored_label(
                        theme::WARNING.color(),
                        "The reference changed. Select it again.",
                    );
                }
                State::Selected(..) if !fits => {
                    ui.colored_label(
                        theme::WARNING.color(),
                        "This intersection exceeds the remaining Sketch geometry limit.",
                    );
                }
                State::Selected(..) => {}
            }
            if (matches!(self.state, State::Picking) || replacing)
                && let Some(error) = error
            {
                ui.colored_label(theme::ERROR.color(), error);
            }
            let link_option = match self.tool {
                Tool::Face => Some((
                    "Link to Face",
                    "Rebuild the outline when the source face or Sketch plane changes.",
                )),
                Tool::Intersect(SectionTarget::Solid) => Some((
                    "Link to Solid",
                    "Rebuild the intersection when the source Solid or Sketch plane changes.",
                )),
                _ => None,
            };
            if replacing {
                change_view = view_toggle(ui);
            } else if let Some((label, hint)) = link_option {
                let unavailable = match &self.state {
                    State::Selected(reference, _) => reference
                        .link
                        .as_ref()
                        .and_then(|result| result.as_ref().err())
                        .copied(),
                    _ => None,
                };
                let mut linked = unavailable.is_none() && !self.detached;
                ui.horizontal_wrapped(|ui| {
                    let response = ui
                        .add_enabled(
                            unavailable.is_none() && !self.pending(),
                            egui::Checkbox::new(&mut linked, label),
                        )
                        .on_hover_text(hint);
                    if response.changed() {
                        self.detached = !linked;
                    }
                    if matches!(self.tool, Tool::Face) {
                        change_view = view_toggle(ui);
                    }
                });
                if let Some(reason) = unavailable {
                    ui.weak(reason);
                }
            }
            !matches!(selection, cad_task::SelectionAction::Wait)
        });
        let accept = if replacing { "Replace Source" } else { accept };
        let actions = cad_task::actions(ui, accept, ready && fits);
        if actions.cancel {
            Action::Cancel
        } else if let Some(target) = change_target {
            Action::ChangeTarget(target)
        } else if change_view {
            Action::ChangeView
        } else if actions.accept {
            Action::Add
        } else if reselect {
            Action::Reselect
        } else {
            Action::Wait
        }
    }

    pub(super) fn canvas(
        &mut self,
        ui: &mut egui::Ui,
        editor: &Editor,
        response: &egui::Response,
        plane: Pose,
    ) -> Result<(), String> {
        let Some(cursor) = response
            .hover_pos()
            .filter(|_| ui.is_enabled() && matches!(self.state, State::Picking))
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
            let pick = viewport::planar_face_at(editor, cursor)?.ok_or(match self.tool {
                Tool::Face => "Choose the interior of a visible flat face.",
                Tool::Intersect(SectionTarget::Solid) => "Choose a visible Solid in the viewport.",
                Tool::Intersect(SectionTarget::Face) => "Choose a visible face in the viewport.",
                Tool::Intersect(SectionTarget::Edge) => "Choose a visible edge in the viewport.",
            })?;
            let reference = Reference {
                revision: pick.revision,
                label: match self.tool {
                    Tool::Face => face_label(editor, &pick.target),
                    Tool::Intersect(SectionTarget::Solid) => geometry_label(editor, &pick.target),
                    Tool::Intersect(target) => {
                        format!(
                            "{} · {}",
                            geometry_label(editor, &pick.target),
                            target.label()
                        )
                    }
                },
                target: pick.target.clone(),
                link: None,
            };
            let job = match self.tool {
                Tool::Face => Check::Face(pick.start()),
                Tool::Intersect(target) => {
                    Check::Intersect(target, pick.section(editor, cursor, plane, target)?)
                }
            };
            self.state = State::Checking(reference, job);
        }
        Ok(())
    }

    pub(super) fn advance(
        &mut self,
        editor: &Editor,
        target_plane: Pose,
        sketch: &ObjectId,
    ) -> Option<Result<(), String>> {
        let State::Checking(_, job) = &mut self.state else {
            return None;
        };
        let result = match job {
            Check::Face(job) => job.poll()?.and_then(|face| {
                project_outline_on(&face, target_plane)
                    .map(|profile| {
                        (
                            Preview {
                                profiles: vec![profile],
                                ..Preview::default()
                            },
                            Some(face.plane),
                        )
                    })
                    .map_err(str::to_owned)
            }),
            Check::Intersect(target, job) => job
                .poll()?
                .and_then(|section| Preview::from_section(section, *target, target_plane))
                .map(|preview| (preview, None)),
        };
        let State::Checking(mut reference, _) = std::mem::take(&mut self.state) else {
            unreachable!("the face just finished checking");
        };
        if !reference.current(editor) {
            return Some(Err("Reference geometry changed. Select it again.".into()));
        }
        Some(result.and_then(|(preview, picked_face)| {
            if picked_face.is_some() || matches!(self.tool, Tool::Intersect(SectionTarget::Solid)) {
                let link = link_preview(
                    editor,
                    &reference.target,
                    &preview,
                    target_plane,
                    sketch,
                    picked_face,
                );
                if self.replacing()
                    && let Err(reason) = link
                {
                    return Err(reason.into());
                }
                reference.link = Some(link);
            }
            self.state = State::Selected(reference, preview);
            Ok(())
        }))
    }
}

fn link_preview(
    editor: &Editor,
    target: &PlanarTarget,
    preview: &Preview,
    plane: Pose,
    sketch: &ObjectId,
    picked_face: Option<Pose>,
) -> Result<LinkedPreview, &'static str> {
    let PlanarTarget::Solid(address) = target else {
        return Err("Linking is available for Solids in this Component.");
    };
    if address.scope != editor.occurrence {
        return Err("Linking is available for Solids in this Component.");
    }
    let [profile] = preview.profiles.as_slice() else {
        return Err("Linking requires one closed region.");
    };
    if !preview.paths.is_empty() || !preview.points.is_empty() {
        return Err("Linking requires one closed region.");
    }
    let document = editor.document().ok_or("The Component is unavailable.")?;
    let component = super::sketch_owner(&document).ok_or("The Component is unavailable.")?;
    if component.solid_depends_on_sketch(&address.object, sketch) {
        return Err("This Solid already uses this Sketch. Choose another Solid to link.");
    }
    let solid = component
        .solids
        .iter()
        .find(|solid| solid.id == address.object)
        .ok_or("The source Solid is unavailable.")?;
    let face = picked_face
        .map(|picked| {
            identify_projected_face(&solid.geometry, solid.pose, picked)
                .ok_or("Linking requires a stock side or an extrusion end.")
        })
        .transpose()?;
    let source = SketchSectionLink {
        solid: address.object.clone(),
        face,
        problem: None,
    };
    let section = source.resolve(&solid.geometry, solid.pose, plane)?;
    if section.cutouts.len() != profile.cutouts.len() {
        return Err("This outline cannot be linked on the selected plane.");
    }
    Ok(LinkedPreview { source, section })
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
    use std::time::{Duration, Instant};

    fn pick(ctx: &egui::Context, editor: &mut Editor, point: egui::Pos2) {
        ui::frame(ctx, editor, vec![egui::Event::PointerMoved(point)]);
        for pressed in [true, false] {
            ui::frame(
                ctx,
                editor,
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
    }

    fn pick_section(ctx: &egui::Context, editor: &mut Editor, position: DVec3, expected: &str) {
        let point = crate::workbench::spatial::project(editor, position).unwrap();
        pick(ctx, editor, point);
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            super::super::advance(ctx, editor);
            let labels = ui::frame(ctx, editor, vec![]);
            let pending = editor
                .construction
                .sketch
                .as_ref()
                .and_then(|task| task.face_projection.as_ref())
                .is_some_and(Projection::pending);
            if !pending {
                assert!(labels.contains_key(expected), "{labels:?}");
                break;
            }
            assert!(Instant::now() < deadline, "{labels:?}");
            std::thread::sleep(Duration::from_millis(12));
        }
    }

    #[test]
    #[ignore = "requires PHOXAL_STEP_IMPORTER to name the native CAD worker"]
    fn replacing_a_lost_link_preserves_the_profile_and_undoes_in_one_step() {
        for face in [false, true] {
            let directory = tempfile::tempdir().unwrap();
            let source = directory.path().join("component.xml");
            let face_attribute = if face { " section_face=\"+Z\"" } else { "" };
            std::fs::write(&source, format!(r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae">
  <sketch id="layout" plane="xy"><profile id="profile_7" section_solid="retired"{face_attribute}><circle x="0 m" y="0 m" diameter="0.016 m"/></profile></sketch>
  <solid id="round" label="Replacement pin" geometry="cylinder" radius="0.01" length="0.02" position="0.024 0 0"/>
  <solid id="raised" label="Raised sphere" geometry="sphere" radius="0.005" position="-0.017 0 0.02"/>
  <solid id="derived" geometry="cad"><cad><extrude id="base" sketch="layout" profile="profile_7" depth="5 mm"/></cad></solid>
  <primary body="round"/>
</component>"#)).unwrap();
            let mut editor = Editor::testing(DocumentSession::open(source).unwrap());
            assert!(!editor.document().unwrap().is_valid());
            let before = editor.document().unwrap().digest();
            let sketch = ObjectId::new("layout").unwrap();
            let ctx = ui::context();
            crate::construction::open_sketch(&mut editor, &sketch);
            ui::click(&ctx, &mut editor, "Hide Component Browser");
            let frame = crate::workbench::design_overlay::sketch_frame_rect(&editor);
            viewport::fit_all_in(&mut editor, frame);
            ui::frame(&ctx, &mut editor, vec![]);
            let select_outline = |editor: &mut Editor, x| {
                let position =
                    crate::workbench::spatial::project(editor, DVec3::new(x, 0.002, 0.)).unwrap();
                pick(&ctx, editor, position);
            };
            let lost = if face {
                "Projection link to retired unavailable"
            } else {
                "Intersection link to retired unavailable"
            };
            let select = if face {
                "Select planar face"
            } else {
                "Select Solid"
            };
            let chosen = if face {
                "Replacement pin · planar face"
            } else {
                "Replacement pin"
            };
            let linked = if face {
                "Linked to Replacement pin · +Z"
            } else {
                "Linked to Replacement pin"
            };
            select_outline(&mut editor, 0.);
            assert!(ui::frame(&ctx, &mut editor, vec![]).contains_key(lost));
            ui::click(&ctx, &mut editor, "Replace Source…");
            pick_section(&ctx, &mut editor, DVec3::new(-0.017, 0., 0.025), select);
            pick_section(&ctx, &mut editor, DVec3::new(0.024, 0., 0.01), chosen);
            ui::click(&ctx, &mut editor, "Cancel");
            assert!(ui::frame(&ctx, &mut editor, vec![]).contains_key(lost));
            ui::click(&ctx, &mut editor, "Replace Source…");
            pick_section(&ctx, &mut editor, DVec3::new(0.024, 0., 0.01), chosen);
            ui::click(&ctx, &mut editor, "Replace Source");
            assert!(ui::frame(&ctx, &mut editor, vec![]).contains_key(linked));
            assert_eq!(editor.document().unwrap().digest(), before);

            super::super::history::step(&mut editor, false);
            select_outline(&mut editor, 0.);
            assert!(ui::frame(&ctx, &mut editor, vec![]).contains_key(lost));
            super::super::history::step(&mut editor, true);
            select_outline(&mut editor, 0.024);
            assert!(ui::frame(&ctx, &mut editor, vec![]).contains_key(linked));
            ui::click(&ctx, &mut editor, "Finish Sketch");
            let deadline = Instant::now() + Duration::from_secs(8);
            while editor.construction.sketch.is_some() {
                super::super::advance(&ctx, &mut editor);
                assert!(
                    Instant::now() < deadline,
                    "{:?}",
                    ui::frame(&ctx, &mut editor, vec![])
                );
                std::thread::sleep(Duration::from_millis(12));
            }
            let document = editor.document().unwrap();
            assert!(document.is_valid(), "{:?}", document.issues());
            let Definition::Assembly(component) = document.definition() else {
                panic!()
            };
            let [profile] = component.sketches[0].profiles.as_slice() else {
                panic!()
            };
            assert_eq!(profile.id.as_str(), "profile_7");
            let link = profile.section.as_ref().unwrap();
            assert_eq!(link.solid.as_str(), "round");
            assert_eq!(link.face.is_some(), face);
            assert!(link.problem.is_none());
            let derived = component
                .solids
                .iter()
                .find(|solid| solid.id.as_str() == "derived")
                .unwrap();
            let crate::source::Geometry::Cad(cad) = &derived.geometry else {
                panic!()
            };
            let sweep = cad.sweeps().next().unwrap();
            assert_eq!(sweep.binding.profile, profile.id);
            assert_eq!(sweep.evaluated_sketch().profile, profile.exterior);
        }
    }

    #[test]
    #[ignore = "requires PHOXAL_STEP_IMPORTER to name the native CAD worker"]
    fn intersect_faces_and_edges_select_exact_paths_and_points_at_the_sketch_plane() {
        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("component.xml");
        std::fs::write(
            &source,
            r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae" name="Section">
  <sketch id="layout" plane="xy"/>
  <solid id="box" label="Box stock" geometry="box" size="0.024 0.016 0.02"/>
  <primary body="box"/>
</component>"#,
        )
        .unwrap();
        let mut editor = Editor::testing(DocumentSession::open(source).unwrap());
        let ctx = ui::context();
        let before = editor.document().unwrap().digest();
        let sketch = ObjectId::new("layout").unwrap();
        crate::construction::open_sketch(&mut editor, &sketch);
        ui::click(&ctx, &mut editor, "Reference");
        ui::click(&ctx, &mut editor, "Intersect");
        ui::click(&ctx, &mut editor, "Face");
        pick_section(
            &ctx,
            &mut editor,
            DVec3::new(0., 0., 0.01),
            "This face does not intersect the Sketch plane.",
        );
        ui::click(&ctx, &mut editor, "3D View");
        assert!(!editor.view.orthographic);
        pick_section(
            &ctx,
            &mut editor,
            DVec3::new(0.012, 0., 0.005),
            "Box stock · Face",
        );
        ui::click(&ctx, &mut editor, "Clear selected face");
        assert!(ui::frame(&ctx, &mut editor, vec![]).contains_key("Select face"));
        assert!(!editor.view.orthographic);
        pick_section(
            &ctx,
            &mut editor,
            DVec3::new(0.012, 0., 0.005),
            "Box stock · Face",
        );
        ui::click(&ctx, &mut editor, "Edge");
        assert!(ui::frame(&ctx, &mut editor, vec![]).contains_key("Select edge"));
        pick_section(
            &ctx,
            &mut editor,
            DVec3::new(0.012, 0., 0.005),
            "Choose a visible edge away from a corner.",
        );
        pick_section(
            &ctx,
            &mut editor,
            DVec3::new(0.012, -0.0079, 0.002),
            "Box stock · Edge",
        );
        ui::click(&ctx, &mut editor, "Clear selected edge");
        assert!(ui::frame(&ctx, &mut editor, vec![]).contains_key("Select edge"));
        pick_section(
            &ctx,
            &mut editor,
            DVec3::new(0.012, -0.0079, 0.002),
            "Box stock · Edge",
        );
        ui::click(&ctx, &mut editor, "3D View");
        assert!(editor.view.orthographic);
        assert!(ui::frame(&ctx, &mut editor, vec![]).contains_key("Box stock · Edge"));
        ui::click(&ctx, &mut editor, "Add Intersection");
        assert_eq!(
            super::super::draft_counts(&editor, &sketch),
            Some([0, 0, 0, 1])
        );

        ui::click(&ctx, &mut editor, "Reference");
        ui::click(&ctx, &mut editor, "Intersect");
        ui::click(&ctx, &mut editor, "Face");
        ui::click(&ctx, &mut editor, "3D View");
        pick_section(
            &ctx,
            &mut editor,
            DVec3::new(0.012, 0., 0.005),
            "Box stock · Face",
        );
        ui::click(&ctx, &mut editor, "Add Intersection");
        assert!(editor.view.orthographic);
        assert_eq!(
            super::super::draft_counts(&editor, &sketch),
            Some([0, 1, 0, 1])
        );
        assert_eq!(editor.document().unwrap().digest(), before);
        ui::click(&ctx, &mut editor, "Finish Sketch");
        let document = editor.document().unwrap();
        let Definition::Assembly(component) = document.definition() else {
            panic!()
        };
        let sketch = &component.sketches[0];
        let [point] = sketch.points.as_slice() else {
            panic!()
        };
        let [path] = sketch.open_paths.as_slice() else {
            panic!()
        };
        let [line] = path.segments.as_slice() else {
            panic!()
        };
        assert!(line.through.is_none());
        let metres = |point: &[crate::source::CadLength; 2]| {
            point.each_ref().map(crate::source::CadLength::metres)
        };
        let [x, y] = metres(&point.position);
        assert!((x - 0.012).abs() < 1e-10 && (y + 0.008).abs() < 1e-10);
        let ([x1, y1], [x2, y2]) = (metres(&path.start), metres(&line.end));
        assert!((x1 - 0.012).abs() < 1e-10 && (x2 - 0.012).abs() < 1e-10);
        assert!(((y2 - y1).abs() - 0.016).abs() < 1e-10);
        assert!(editor.session.as_mut().unwrap().undo().unwrap());
        editor.refresh().unwrap();
        assert_eq!(editor.document().unwrap().digest(), before);
    }

    #[test]
    #[ignore = "requires PHOXAL_STEP_IMPORTER to name the native CAD worker"]
    fn intersect_solid_recovers_from_a_miss_and_replaces_the_preview_before_one_undo() {
        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("component.xml");
        std::fs::write(
            &source,
            r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae" name="Intersection">
  <sketch id="layout" plane="xy"/>
  <solid id="pin" label="Crossing pin" geometry="cylinder" radius="0.01" length="0.02"/>
  <solid id="box" label="Crossing box" geometry="box" size="0.024 0.016 0.02" position="0.026 0 0"/>
  <solid id="outside" label="Raised block" geometry="box" size="0.016 0.016 0.01" position="-0.024 0 0.02"/>
  <primary body="pin"/>
</component>"#,
        )
        .unwrap();
        let mut editor = Editor::testing(DocumentSession::open(source).unwrap());
        let ctx = ui::context();
        let before = editor.document().unwrap().digest();
        let sketch = ObjectId::new("layout").unwrap();
        crate::construction::open_sketch(&mut editor, &sketch);
        // The Browser shows the same Solid names as the active selection field.
        ui::click(&ctx, &mut editor, "Hide Component Browser");
        ui::click(&ctx, &mut editor, "Reference");
        ui::click(&ctx, &mut editor, "Intersect");
        assert!(ui::frame(&ctx, &mut editor, vec![]).contains_key("Select Solid"));
        pick_section(
            &ctx,
            &mut editor,
            DVec3::new(-0.024, 0., 0.025),
            "The plane does not cut a closed profile in this Solid.",
        );
        pick_section(
            &ctx,
            &mut editor,
            DVec3::new(0.026, 0., 0.01),
            "Crossing box",
        );
        ui::click(&ctx, &mut editor, "Crossing box");
        assert!(ui::frame(&ctx, &mut editor, vec![]).contains_key("Select Solid"));
        pick_section(&ctx, &mut editor, DVec3::new(0., 0., 0.01), "Crossing pin");
        ui::click(&ctx, &mut editor, "Cancel");
        assert_eq!(super::super::draft_counts(&editor, &sketch), Some([0; 4]));
        ui::click(&ctx, &mut editor, "Reference");
        ui::click(&ctx, &mut editor, "Intersect");
        pick_section(&ctx, &mut editor, DVec3::new(0., 0., 0.01), "Crossing pin");
        ui::click(&ctx, &mut editor, "Link to Solid");
        ui::click(&ctx, &mut editor, "Clear selected Solid");
        assert!(ui::frame(&ctx, &mut editor, vec![]).contains_key("Select Solid"));
        assert_eq!(super::super::draft_counts(&editor, &sketch), Some([0; 4]));
        pick_section(&ctx, &mut editor, DVec3::new(0., 0., 0.01), "Crossing pin");
        ui::click(&ctx, &mut editor, "Add Intersection");
        assert_eq!(
            super::super::draft_counts(&editor, &sketch),
            Some([1, 0, 0, 0])
        );
        assert_eq!(editor.document().unwrap().digest(), before);
        ui::click(&ctx, &mut editor, "Finish Sketch");
        let document = editor.document().unwrap();
        let Definition::Assembly(component) = document.definition() else {
            panic!()
        };
        let [profile] = component.sketches[0].profiles.as_slice() else {
            panic!()
        };
        assert!(profile.section.is_none());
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
    }

    #[test]
    #[ignore = "requires PHOXAL_STEP_IMPORTER to name the native CAD worker"]
    fn a_linked_intersection_rebuilds_and_can_be_detached_from_the_palette() {
        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("component.xml");
        std::fs::write(
            &source,
            r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae">
  <sketch id="layout" plane="xy"/>
  <solid id="pin" label="Crossing pin" geometry="cylinder" radius="0.01" length="0.02"/>
  <primary body="pin"/>
</component>"#,
        )
        .unwrap();
        let mut editor = Editor::testing(DocumentSession::open(source).unwrap());
        let ctx = ui::context();
        let sketch = ObjectId::new("layout").unwrap();
        let pin = ObjectId::new("pin").unwrap();
        crate::construction::open_sketch(&mut editor, &sketch);
        ui::click(&ctx, &mut editor, "Hide Component Browser");
        ui::click(&ctx, &mut editor, "Reference");
        ui::click(&ctx, &mut editor, "Intersect");
        pick_section(&ctx, &mut editor, DVec3::new(0., 0., 0.01), "Crossing pin");
        ui::click(&ctx, &mut editor, "Add Intersection");
        assert!(ui::frame(&ctx, &mut editor, vec![]).contains_key("Linked to Crossing pin"));
        ui::click(&ctx, &mut editor, "Finish Sketch");
        let read = |editor: &Editor| {
            let doc = editor.document().unwrap();
            let Definition::Assembly(component) = doc.definition() else {
                panic!("expected Component")
            };
            component.sketches[0].profiles[0].clone()
        };
        assert_eq!(read(&editor).section.unwrap().solid, pin);

        editor
            .apply(&[crate::source::Edit::SetPose {
                id: pin.clone(),
                pose: Pose {
                    position: [0.012, -0.003, 0.],
                    ..Pose::default()
                },
            }])
            .unwrap();
        let rebuilt = read(&editor);
        let CadProfile::Circle { center, .. } = &rebuilt.exterior else {
            panic!("expected circular section")
        };
        assert_eq!(
            center.each_ref().map(crate::source::CadLength::metres),
            [0.012, -0.003]
        );
        crate::construction::open_sketch(&mut editor, &sketch);
        ui::frame(&ctx, &mut editor, vec![]);
        let center =
            crate::workbench::spatial::project(&editor, DVec3::new(0.012, -0.003, 0.)).unwrap();
        pick(&ctx, &mut editor, center);
        ui::click(&ctx, &mut editor, "Detach Intersection");
        super::super::history::step(&mut editor, false);
        pick(&ctx, &mut editor, center);
        assert!(ui::frame(&ctx, &mut editor, vec![]).contains_key("Detach Intersection"));
        ui::click(&ctx, &mut editor, "Detach Intersection");
        ui::click(&ctx, &mut editor, "Finish Sketch");
        let detached = read(&editor);
        assert!(detached.section.is_none());
        assert_eq!(detached.exterior, rebuilt.exterior);
    }

    #[test]
    #[ignore = "requires PHOXAL_STEP_IMPORTER to name the native CAD worker"]
    fn existing_sketch_projects_a_parallel_face_with_exact_arcs_and_one_undo() {
        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("component.xml");
        std::fs::write(
            &source,
            r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae" name="Projection">
  <sketch id="layout" plane="xy" offset="20 mm"/>
  <solid id="pin" label="Fixture pin with a long descriptive label for selection" geometry="cylinder" radius="0.01" length="0.012"/>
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
        ui::click(&ctx, &mut editor, "Reference");
        ui::click(&ctx, &mut editor, "Project Face");
        let labels = ui::frame(&ctx, &mut editor, vec![]);
        assert!(labels.contains_key("Select planar face"));
        let blank = crate::workbench::design_overlay::sketch_frame_rect(&editor).left_top()
            + egui::vec2(24., 24.);
        assert!(viewport::planar_face_at(&editor, blank).is_ok_and(|face| face.is_none()));
        pick(&ctx, &mut editor, blank);
        let labels = ui::frame(&ctx, &mut editor, vec![]);
        assert!(labels.contains_key("Select planar face"));
        assert!(
            labels.contains_key("Choose the interior of a visible flat face."),
            "{labels:?}"
        );
        let select = |editor: &mut Editor| {
            let point =
                crate::workbench::spatial::project(editor, DVec3::new(0., 0., 0.006)).unwrap();
            pick(&ctx, editor, point);
            let deadline = Instant::now() + Duration::from_secs(8);
            loop {
                super::super::advance(&ctx, editor);
                let labels = ui::frame(&ctx, editor, vec![]);
                if editor
                    .construction
                    .sketch
                    .as_ref()
                    .and_then(|task| task.face_projection.as_ref())
                    .is_some_and(|projection| projection.ready(editor))
                {
                    let selected = labels
                        .keys()
                        .find(|label| label.ends_with("· planar face"))
                        .expect("ready Project Face shows the selected face");
                    assert!(selected.contains("pin"), "{selected}");
                    assert!(labels.contains_key("Add Projection"));
                    assert!(!labels.contains_key("Closed Profiles · 1"));
                    break selected.clone();
                }
                assert!(Instant::now() < deadline, "{labels:?}");
                std::thread::sleep(Duration::from_millis(12));
            }
        };
        let selected = select(&mut editor);
        let compact = egui::vec2(1280., 720.);
        ui::frame_size(&ctx, &mut editor, vec![], compact);
        let labels = ui::frame_size(&ctx, &mut editor, vec![], compact);
        let clear = labels["Clear selected face"];
        assert!((labels[&selected].y - clear.y).abs() <= 2.);
        assert!(clear.x > labels[&selected].x);
        assert!(
            clear.x + crate::ui::widgets::button::TOOLBAR_ICON_SIZE / 2. < editor.canvas.right()
        );
        ui::click(&ctx, &mut editor, &selected);
        assert!(ui::frame(&ctx, &mut editor, vec![]).contains_key("Select planar face"));
        select(&mut editor);
        ui::click(&ctx, &mut editor, "Link to Face");
        ui::click(&ctx, &mut editor, "Clear selected face");
        let labels = ui::frame(&ctx, &mut editor, vec![]);
        assert!(labels.contains_key("Select planar face"));
        assert!(!labels.contains_key("Clear selected face"));
        assert!(!labels.contains_key(&selected));
        assert!(
            editor
                .construction
                .sketch
                .as_ref()
                .and_then(|task| task.face_projection.as_ref())
                .is_some_and(|projection| projection.preview().is_none())
        );
        select(&mut editor);
        let projection = editor
            .construction
            .sketch
            .as_mut()
            .and_then(|task| task.face_projection.as_mut())
            .unwrap();
        let State::Selected(reference, _) = std::mem::take(&mut projection.state) else {
            panic!("expected the picked face");
        };
        let (finish, wait) = std::sync::mpsc::channel::<()>();
        let job = Job::spawn(move |_| {
            let _ = wait.recv();
            Err("Retired face check".into())
        });
        let cancelled = job.cancelled.clone();
        projection.state = State::Checking(reference, Check::Face(job));
        ui::click(&ctx, &mut editor, "Clear selected face");
        assert!(cancelled.load(std::sync::atomic::Ordering::Acquire));
        drop(finish);
        select(&mut editor);
        ui::click(&ctx, &mut editor, "Add Projection");
        let labels = ui::frame(&ctx, &mut editor, vec![]);
        assert!(labels.contains_key("Closed Profiles · 1"));
        assert_eq!(editor.document().unwrap().digest(), before);
        ui::click(&ctx, &mut editor, "Finish Sketch");
        let document = editor.document().unwrap();
        let Definition::Assembly(component) = document.definition() else {
            panic!()
        };
        let [profile] = component.sketches[0].profiles.as_slice() else {
            panic!()
        };
        assert!(profile.section.is_none());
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
