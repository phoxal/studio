//! Capture numeric alignment witnesses from the visible evaluated assembly.

use super::{
    Address, Editor, Graph, Pose, Stamp, SurfaceWitness, egui, part_label, selected, theme,
};
use crate::{assets::PlanarFace, camera::View, preparation::Job, ui::widgets, viewport};
use bevy::math::{DQuat, DVec3};
use phoxal::model::identity::ObjectId;
use std::{borrow::Cow, time::Duration};

struct Pending<T> {
    body: Address,
    id: ObjectId,
    query: Job<T>,
}

impl<T: Send + 'static> Pending<T> {
    fn poll(&mut self) -> Option<Result<SurfaceWitness<T>, String>> {
        self.query.poll().map(|result| {
            result.map(|value| SurfaceWitness {
                body: self.body.clone(),
                id: self.id.clone(),
                value,
            })
        })
    }
}

enum Pick {
    Face(Pending<PlanarFace>),
    Point(Pending<[f64; 3]>),
}

impl Pick {
    fn poll(&mut self) -> Option<Result<Witness, String>> {
        match self {
            Self::Face(pending) => pending.poll().map(|result| result.map(Witness::Fixed)),
            Self::Point(pending) => pending.poll().map(|result| result.map(Witness::Moving)),
        }
    }
}

enum Witness {
    Fixed(SurfaceWitness<PlanarFace>),
    Moving(SurfaceWitness<[f64; 3]>),
}

#[derive(PartialEq)]
struct Sample {
    pointer: egui::Pos2,
    canvas: egui::Rect,
    view: View,
}

impl Sample {
    fn new(editor: &Editor, pointer: egui::Pos2) -> Self {
        Self {
            pointer,
            canvas: editor.canvas,
            view: editor.view.clone(),
        }
    }
}

enum HoverCheck {
    Waiting(f64),
    Checking(Pick),
    Resolved(Result<Option<Witness>, String>),
}

#[derive(Default)]
pub(super) struct Selection {
    fixed: Option<SurfaceWitness<Pose>>,
    points: Vec<SurfaceWitness<[f64; 3]>>,
    pending: Option<Pick>,
    error: Option<String>,
    hover: Option<(Sample, HoverCheck)>,
}

impl Selection {
    pub(super) fn fixed(&self) -> &SurfaceWitness<Pose> {
        self.fixed
            .as_ref()
            .expect("a reviewed alignment has a fixed face")
    }

    pub(super) fn points(&self) -> &[SurfaceWitness<[f64; 3]>] {
        &self.points
    }

    fn movers<'a>(&self, stamp: &'a Stamp) -> impl Iterator<Item = &'a ObjectId> {
        let fixed = self.fixed.as_ref().map(|witness| &witness.id);
        selected(stamp).filter(move |id| Some(*id) != fixed)
    }

    pub(super) fn ready(&self, stamp: &Stamp) -> bool {
        self.fixed.is_some() && self.movers(stamp).count() == self.points.len()
    }

    pub(super) fn pick(&mut self, editor: &Editor, stamp: &Stamp, cursor: egui::Pos2) {
        if self.pending.is_some() {
            return;
        }
        self.error = None;
        if let Some((sample, check)) = self.hover.take()
            && sample == Sample::new(editor, cursor)
        {
            match check {
                HoverCheck::Checking(query) => {
                    self.pending = Some(query);
                    return;
                }
                HoverCheck::Resolved(Ok(Some(witness))) => {
                    self.accept(witness);
                    return;
                }
                HoverCheck::Resolved(Err(error)) => {
                    self.error = Some(error);
                    return;
                }
                HoverCheck::Waiting(_) | HoverCheck::Resolved(Ok(None)) => {}
            }
        }
        match self.prepare(editor, stamp, cursor) {
            Ok(Some(pending)) => self.pending = Some(pending),
            Ok(None) => self.error = Some("Choose a visible Solid in the active assembly.".into()),
            Err(error) => self.error = Some(error),
        }
    }

    fn prepare(
        &self,
        editor: &Editor,
        stamp: &Stamp,
        cursor: egui::Pos2,
    ) -> Result<Option<Pick>, String> {
        let Some(surface) = viewport::alignment_surface(editor, cursor)? else {
            return Ok(None);
        };
        let body = surface.body.clone();
        let id = surface.selection.clone();
        if self.fixed.is_none() {
            if stamp.additional.is_empty() && id == stamp.selection {
                return Err("Pick a fixed face on a different part.".into());
            }
            return Ok(Some(Pick::Face(Pending {
                body,
                id,
                query: surface.plane(),
            })));
        }
        if !self.movers(stamp).any(|mover| mover == &id) {
            return Err("Pick a surface point on a selected moving part.".into());
        }
        if self.points.iter().any(|point| point.id == id) {
            return Err(format!(
                "Already picked a point on {}.",
                part_label(editor, &id)
            ));
        }
        Ok(Some(Pick::Point(Pending {
            body,
            id,
            query: surface.point(),
        })))
    }

    pub(super) fn poll(&mut self) {
        if let Some(result) = self.pending.as_mut().and_then(Pick::poll) {
            self.pending = None;
            match result {
                Ok(witness) => self.accept(witness),
                Err(error) => self.error = Some(error),
            }
        }
    }

    fn accept(&mut self, witness: Witness) {
        match witness {
            Witness::Fixed(face) => {
                self.fixed = Some(SurfaceWitness {
                    body: face.body,
                    id: face.id,
                    value: face.value.plane,
                })
            }
            Witness::Moving(point) => self.points.push(point),
        }
    }

    fn hover_result(&self) -> Option<&Result<Option<Witness>, String>> {
        match &self.hover {
            Some((_, HoverCheck::Resolved(result))) => Some(result),
            _ => None,
        }
    }

    pub(super) fn hovered_boundary(&self) -> &[Vec<[f64; 3]>] {
        match self.hover_result() {
            Some(Ok(Some(Witness::Fixed(face)))) => &face.value.boundary,
            _ => &[],
        }
    }

    pub(super) fn hover(
        &mut self,
        ui: &mut egui::Ui,
        editor: &Editor,
        stamp: &Stamp,
        pointer: Option<egui::Pos2>,
    ) {
        let ctx = ui.ctx();
        let Some(pointer) = pointer.filter(|_| self.pending.is_none()) else {
            if self.hover.take().is_some() {
                ctx.request_repaint();
            }
            return;
        };
        let sample = Sample::new(editor, pointer);
        let now = ctx.input(|input| input.time);
        if self
            .hover
            .as_ref()
            .is_none_or(|(before, _)| before != &sample)
        {
            self.hover = Some((sample, HoverCheck::Waiting(now + 0.12)));
        }
        let (_, check) = self.hover.as_mut().expect("current Alignment sample");
        match check {
            HoverCheck::Waiting(deadline) if now >= *deadline => {
                let next = match self.prepare(editor, stamp, pointer) {
                    Ok(Some(query)) => HoverCheck::Checking(query),
                    result => HoverCheck::Resolved(result.map(|_| None)),
                };
                self.hover.as_mut().unwrap().1 = next;
                ctx.request_repaint();
            }
            HoverCheck::Waiting(deadline) => {
                ctx.request_repaint_after(Duration::from_secs_f64(*deadline - now));
            }
            HoverCheck::Checking(query) => {
                if let Some(result) = query.poll() {
                    *check = HoverCheck::Resolved(result.map(Some));
                    ctx.request_repaint();
                }
            }
            HoverCheck::Resolved(_) => {}
        }
        let (point, color, cursor) = match self.hover_result() {
            Some(Ok(Some(witness))) => {
                let point = match witness {
                    Witness::Fixed(_) => pointer,
                    Witness::Moving(point) => {
                        crate::workbench::spatial::project(editor, DVec3::from_array(point.value))
                            .unwrap_or(pointer)
                    }
                };
                (point, theme::ACCENT.color(), egui::CursorIcon::Crosshair)
            }
            Some(Err(_)) => (
                pointer,
                theme::WARNING.color(),
                egui::CursorIcon::NotAllowed,
            ),
            _ => return,
        };
        ctx.set_cursor_icon(cursor);
        let painter = ui.painter_at(editor.canvas);
        painter.circle_stroke(point, 7., egui::Stroke::new(4., theme::CHROME.color()));
        painter.circle_stroke(point, 7., egui::Stroke::new(1.5, color));
    }

    pub(super) fn show_picker(&mut self, ui: &mut egui::Ui, editor: &mut Editor, stamp: &Stamp) {
        use crate::construction::cad_task::selection;

        let value = self.fixed.as_ref().map_or_else(
            || "Select a planar face".into(),
            |face| part_label(editor, &face.id),
        );
        if selection(
            ui,
            "Fixed face",
            &value,
            self.pending.is_none(),
            self.fixed.is_none(),
        ) {
            *self = Self::default();
        }
        if self.fixed.is_some() {
            if selection(
                ui,
                "Moving points",
                "Select a surface point",
                self.pending.is_none(),
                true,
            ) {
                self.error = None;
            }
            self.show_moving_points(ui, editor);
        }
        let instruction = if self.fixed.is_none() {
            "Pick the fixed planar face".into()
        } else {
            let total = self.movers(stamp).count();
            if total == 1 {
                let id = self.movers(stamp).next().expect("one moving part");
                format!("Pick a surface point on {}", part_label(editor, id))
            } else {
                format!("Pick moving points · {} of {total}", self.points.len())
            }
        };
        let (guidance, color) = if self.pending.is_some() {
            ui.ctx().request_repaint_after(Duration::from_millis(50));
            (Cow::Borrowed("Reading exact geometry…"), theme::SECONDARY)
        } else {
            match self.hover_result() {
                Some(Ok(Some(Witness::Fixed(face)))) => (
                    Cow::Owned(format!(
                        "Fixed face available on {}",
                        part_label(editor, &face.id)
                    )),
                    theme::ACCENT,
                ),
                Some(Ok(Some(Witness::Moving(point)))) => (
                    Cow::Owned(format!(
                        "Moving point available on {}",
                        part_label(editor, &point.id)
                    )),
                    theme::ACCENT,
                ),
                Some(Err(reason)) => (Cow::Borrowed(reason.as_str()), theme::WARNING),
                _ => match self.error.as_deref() {
                    Some(error) => (Cow::Borrowed(error), theme::ERROR),
                    None => (Cow::Borrowed(instruction.as_str()), theme::TEXT),
                },
            }
        };
        ui.colored_label(color.color(), guidance.as_ref());
        if widgets::button::icon_action(
            ui,
            crate::ui::icons::Icon::Focus,
            "Frame all parts",
            widgets::Action::Ordinary,
            true,
        )
        .on_hover_text("Fit the assembly in view without clearing the alignment references.")
        .clicked()
        {
            crate::viewport::fit_all(editor);
        }
    }

    pub(super) fn show_moving_points(&self, ui: &mut egui::Ui, editor: &Editor) {
        for point in &self.points {
            ui.horizontal_wrapped(|ui| {
                ui.weak("Moving point");
                ui.label(part_label(editor, &point.id));
            });
        }
    }

    pub(super) fn indicators(&self, ui: &egui::Ui, editor: &Editor, preview: Option<&Graph>) {
        let painter = ui.painter().with_clip_rect(editor.canvas);
        let project = |point| crate::workbench::spatial::project(editor, point);
        let stroke = egui::Stroke::new(1.8, theme::ACCENT.color());
        let moving = self
            .points
            .iter()
            .filter_map(|witness| {
                project(
                    DVec3::from_array(witness.value)
                        + preview_translation(editor, preview, &witness.body),
                )
            })
            .collect::<Vec<_>>();
        if let Some(fixed) = &self.fixed
            && let Some(point) = project(DVec3::from_array(fixed.value.position))
        {
            let anchor = DVec3::from_array(fixed.value.position);
            let normal = DQuat::from_array(fixed.value.rotation) * DVec3::Z;
            if let Some(tip) = project(anchor + normal * f64::from(editor.view.distance) * 0.1)
                && tip.distance(point) > 2.
            {
                painter.arrow(point, (tip - point).normalized() * 26., stroke);
            }
            painter.circle(point, 6., theme::SURFACE.color(), stroke);
            let caption = painter.layout_no_wrap(
                "Fixed plane".into(),
                egui::FontId::proportional(11.),
                theme::TEXT.color(),
            );
            let size = caption.size();
            let candidates = [
                egui::vec2(12., 6.),
                egui::vec2(12., -size.y - 6.),
                egui::vec2(-size.x - 12., 6.),
                egui::vec2(-size.x - 12., -size.y - 6.),
            ];
            for offset in candidates {
                let label = point + offset;
                let badge = egui::Rect::from_min_size(label, size).expand(3.);
                if painter.clip_rect().contains_rect(badge)
                    && moving
                        .iter()
                        .all(|position| !badge.expand(6.).contains(*position))
                {
                    painter.rect_filled(badge, 4., theme::SURFACE.color());
                    painter.galley(label, caption, theme::TEXT.color());
                    break;
                }
            }
        }
        for position in moving {
            painter.circle(
                position,
                4.,
                theme::ACCENT.color(),
                egui::Stroke::new(1., theme::SURFACE.color()),
            );
        }
    }
}

fn preview_translation(editor: &Editor, preview: Option<&Graph>, body: &Address) -> DVec3 {
    let Some((before, after)) = editor.graph.as_ref().zip(preview) else {
        return DVec3::ZERO;
    };
    let Some((before_pose, after_pose)) = before.bodies.get(body).zip(after.bodies.get(body))
    else {
        return DVec3::ZERO;
    };
    let base = before
        .placements
        .get(&editor.occurrence)
        .copied()
        .unwrap_or_default();
    let delta =
        DVec3::from_array(after_pose.pose.position) - DVec3::from_array(before_pose.pose.position);
    DQuat::from_array(base.rotation).inverse() * delta
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires PHOXAL_STEP_IMPORTER to name the native CAD worker"]
    fn alignment_preselection_checks_exact_faces_and_moving_points_before_admission() {
        use crate::{assets, ui_qualification as ui};
        use std::{sync::atomic::AtomicBool, time::Instant};

        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("component.xml");
        std::fs::write(
            &path,
            r#"<component schema="1" uid="uid://mmjljon26etxb7l5y4yhc2n7um">
  <solid id="fixture" label="Fixture plate" geometry="cad"><cad><box id="stock" size="0.09 0.08 0.04"/></cad></solid>
  <solid id="bracket" label="Moving bracket" geometry="box" size="0.02 0.05 0.05" position="0.055 0.12 0"/>
  <solid id="stop" label="Round stop" geometry="cylinder" radius="0.032" length="0.076" position="0.022 -0.11 0"/>
  <primary body="fixture"/>
</component>"#,
        )
        .unwrap();
        let mut editor = Editor::testing(crate::documents::DocumentSession::open(path).unwrap());
        let requests = assets::requests(editor.resolved.as_ref().unwrap());
        let (ready, errors) = assets::prepare(requests, &AtomicBool::new(false)).unwrap();
        assert!(errors.is_empty(), "{errors:?}");
        editor.assets.ready = ready;
        editor.select(ObjectId::new("bracket").unwrap());
        editor.view.axis(0, 1.);
        editor.view.distance = 1.;
        super::super::begin(&mut editor, true);
        let original = editor.document().unwrap().digest();
        let ctx = ui::context();
        for _ in 0..4 {
            let labels = ui::frame(&ctx, &mut editor, vec![]);
            assert!(!labels.contains_key("Save") && !labels.contains_key("Open Simulation"));
        }
        let project = |position| crate::workbench::spatial::project(&editor, position).unwrap();
        let fixed = project(DVec3::new(0.045, 0., 0.));
        let moving = project(DVec3::new(0.065, 0.12, 0.));
        let curved = project(DVec3::new(0.054, -0.11, 0.));
        let boundary = super::super::hovered_boundary;
        let hover = |editor: &mut Editor, point, expected| {
            ui::frame(&ctx, editor, vec![egui::Event::PointerMoved(point)]);
            assert!(boundary(editor).is_empty());
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                let labels = ui::frame(&ctx, editor, vec![]);
                if labels.contains_key(expected) {
                    break;
                }
                assert!(Instant::now() < deadline, "{expected}: {labels:?}");
                std::thread::sleep(Duration::from_millis(15));
            }
        };
        let click = |editor: &mut Editor, pos| {
            for pressed in [true, false] {
                ui::frame(
                    &ctx,
                    editor,
                    vec![egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    }],
                );
            }
        };
        hover(
            &mut editor,
            curved,
            "Choose the interior of a visible flat face.",
        );
        hover(
            &mut editor,
            moving,
            "Pick a fixed face on a different part.",
        );
        hover(&mut editor, fixed, "Fixed face available on Fixture plate");
        assert_eq!(boundary(&editor).len(), 4);
        assert!(super::super::picking(&editor));
        assert_eq!(editor.document().unwrap().digest(), original);

        click(&mut editor, fixed);
        let labels = ui::frame(&ctx, &mut editor, vec![]);
        assert!(labels.contains_key("Pick a surface point on Moving bracket"));
        assert!(boundary(&editor).is_empty());
        hover(
            &mut editor,
            curved,
            "Pick a surface point on a selected moving part.",
        );
        hover(
            &mut editor,
            moving,
            "Moving point available on Moving bracket",
        );
        assert!(super::super::picking(&editor));
        click(&mut editor, moving);
        let labels = ui::frame(&ctx, &mut editor, vec![]);
        assert!(labels.contains_key("Apply Alignment"));
        assert!(!super::super::picking(&editor));
        assert!(editor.spatial.alignment.as_ref().unwrap().graph().is_some());
        assert_eq!(editor.document().unwrap().digest(), original);
        ui::click(&ctx, &mut editor, "Apply Alignment");
        assert_ne!(editor.document().unwrap().digest(), original);
        assert!(editor.session.as_mut().unwrap().undo().unwrap());
        assert_eq!(editor.document().unwrap().digest(), original);
    }

    #[test]
    fn plane_alignment_accepts_one_or_more_movers_and_reviews_them_in_any_order() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("component.xml");
        std::fs::write(
            &path,
            r#"<component schema="1" uid="uid://mmjljon26etxb7l5y4yhc2n7um">
  <solid id="fixture" geometry="box" size="0.08 0.08 0.04"/>
  <solid id="left" geometry="box" size="0.06 0.06 0.02" position="-0.15 0 0.07"/>
  <solid id="right" geometry="box" size="0.06 0.06 0.02" position="0.15 0 0.12"/>
</component>"#,
        )
        .unwrap();
        let mut editor = Editor::testing(crate::documents::DocumentSession::open(path).unwrap());
        let id = |id| ObjectId::new(id).unwrap();
        let address = |name| Address {
            scope: vec![],
            object: id(name),
        };
        let fixture = address("fixture");
        editor.select(id("left"));
        editor.canvas = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000., 800.));
        editor.view.orthographic = true;
        editor.view.pitch = std::f32::consts::FRAC_PI_2;
        editor.view.distance = 1.;
        let cursor = |editor: &Editor, position| {
            crate::workbench::spatial::project(editor, position).unwrap()
        };

        assert!(!super::super::available(&editor, false));
        super::super::begin(&mut editor, true);
        assert!(super::super::picking(&editor));
        assert!(!editor.has_unapplied_editor_draft());
        let single = editor.spatial.alignment.take().unwrap();
        let starting = Selection::default();
        let wrong_face = cursor(&editor, DVec3::new(-0.15, 0., 0.08));
        assert_eq!(
            starting
                .prepare(&editor, &single.stamp, wrong_face)
                .err()
                .as_deref(),
            Some("Pick a fixed face on a different part.")
        );

        editor.construction.additional.insert(id("right"));
        let stamp = super::super::stamp(&editor).unwrap();
        let mut selection = Selection {
            fixed: Some(SurfaceWitness {
                id: fixture.object.clone(),
                body: fixture.clone(),
                value: Pose {
                    position: [0., 0., 0.02],
                    ..Pose::default()
                },
            }),
            ..Default::default()
        };
        for (name, x, z) in [("right", 0.15, 0.13), ("left", -0.15, 0.08)] {
            let point = cursor(&editor, DVec3::new(x, 0., z));
            selection.pending = selection.prepare(&editor, &stamp, point).unwrap();
            assert!(selection.pending.is_some());
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            while selection.pending.is_some() {
                selection.poll();
                assert!(std::time::Instant::now() < deadline);
                std::thread::yield_now();
            }
            assert!(selection.error.is_none());
            assert_eq!(selection.points.last().unwrap().id, id(name));
        }
        assert!(selection.ready(&stamp));

        let source = editor.document().unwrap().digest();
        let picked = super::super::Mode::Plane(Box::new(selection));
        let movement = super::super::plan(&editor, &stamp, &picked, 0.008).unwrap();
        let review = super::super::super::preview(&editor, &movement.edits).unwrap();
        for (id, z) in [("left", 0.07), ("right", 0.12)] {
            let body = address(id);
            assert!((review.bodies[&body].pose.position[2] - 0.018).abs() < 1e-8);
            assert!(
                (preview_translation(&editor, Some(&review), &body).z - (0.018 - z)).abs() < 1e-8
            );
        }
        assert_eq!(
            review.bodies[&fixture].pose,
            editor.graph.as_ref().unwrap().bodies[&fixture].pose
        );
        assert_eq!(editor.document().unwrap().digest(), source);
        editor.spatial.alignment = Some(super::super::Task {
            stamp,
            mode: picked,
            offset: 0.008,
            fields: Default::default(),
            review: None,
            notice: None,
        });
        let ctx = crate::ui_qualification::context();
        let size = egui::vec2(1024., 640.);
        crate::ui_qualification::frame_size(&ctx, &mut editor, vec![], size);
        let labels = crate::ui_qualification::frame_size(&ctx, &mut editor, vec![], size);
        assert!(
            editor.canvas.width() + crate::ui_qualification::structure_rect(&ctx).width() > 900.
        );
        let panel = ctx
            .data(|data| {
                data.get_temp::<egui::Rect>(egui::Id::new(
                    crate::construction::cad_task::PANEL_RECT,
                ))
            })
            .unwrap();
        assert!(editor.canvas.contains_rect(panel));
        assert!(editor.spatial.alignment.as_ref().unwrap().graph().is_some());
        assert_eq!(editor.document().unwrap().digest(), source);
        for label in [
            "Offset",
            "Movement along the face normal",
            "Apply Alignment",
        ] {
            let point = labels[label];
            assert!(panel.contains(point), "{label} {point:?} outside {panel:?}");
        }
        crate::ui_qualification::click(&ctx, &mut editor, "Apply Alignment");
        assert!(editor.session.as_mut().unwrap().undo().unwrap());
        assert_eq!(editor.document().unwrap().digest(), source);
    }
}
