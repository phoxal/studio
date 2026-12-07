//! Select the initial Sketch plane before entering the drawing tools.

use super::{Task, viewport_plane};
use crate::{
    app::Editor,
    assets::{PlanarCurve, PlanarFace},
    camera,
    preparation::Job,
    source::{
        CadContour, CadContourSegment, CadLength, CadPlane, CadProfile, CadSketchPlane, Definition,
        Pose, SketchFaceReference, SketchProfile, SourceDocument,
    },
    ui::{theme, widgets},
    viewport::{self, PlanarFacePick, PlanarTarget, modeling_context},
};
use bevy::math::{DQuat, DVec3};
use bevy_egui::egui;
use phoxal::model::identity::SourceDigest;
use std::time::Duration;

pub(super) enum State {
    Ready,
    Picking(FaceHover),
    Checking(FaceCapture),
}

impl State {
    pub(super) fn ready(&self) -> bool {
        matches!(self, Self::Ready)
    }

    pub(super) fn checking(&self) -> bool {
        matches!(self, Self::Checking(_))
    }

    pub(super) fn capture(pick: PlanarFacePick) -> Self {
        Self::Checking(FaceCapture {
            revision: pick.revision,
            target: pick.target.clone(),
            job: pick.start(),
        })
    }

    pub(super) fn picking() -> Self {
        Self::Picking(FaceHover::default())
    }
}

pub(super) struct FaceCapture {
    revision: SourceDigest,
    target: PlanarTarget,
    job: Job<PlanarFace>,
}

#[derive(Default)]
pub(super) enum FaceHover {
    #[default]
    Empty,
    Unavailable(String),
    Candidate(Box<FaceSample>),
}

pub(super) struct FaceSample {
    pick: PlanarFacePick,
    check: FaceCheck,
}

enum FaceCheck {
    Waiting(f64),
    Checking(Job<PlanarFace>),
    Resolved(Result<PlanarFace, String>),
}

impl FaceHover {
    fn update(
        &mut self,
        next: Result<Option<PlanarFacePick>, String>,
        ctx: &egui::Context,
    ) -> bool {
        let now = ctx.input(|input| input.time);
        let changed = match (&*self, next) {
            (Self::Empty, Ok(None)) => false,
            (Self::Unavailable(before), Err(reason)) if *before == reason => false,
            (Self::Candidate(sample), Ok(Some(pick))) if sample.pick.same_sample(&pick) => false,
            (_, next) => {
                *self = match next {
                    Ok(None) => Self::Empty,
                    Err(reason) => Self::Unavailable(reason),
                    Ok(Some(pick)) => Self::Candidate(Box::new(FaceSample {
                        pick,
                        check: FaceCheck::Waiting(now + 0.12),
                    })),
                };
                ctx.request_repaint();
                true
            }
        };
        if let Self::Candidate(sample) = self
            && let FaceCheck::Waiting(deadline) = sample.check
        {
            if now >= deadline {
                sample.check = FaceCheck::Checking(sample.pick.clone().start());
            } else {
                ctx.request_repaint_after(Duration::from_secs_f64(deadline - now));
            }
        }
        changed
    }

    fn poll(&mut self, ctx: &egui::Context) {
        if let Self::Candidate(sample) = self
            && let FaceCheck::Checking(job) = &mut sample.check
            && let Some(result) = job.poll()
        {
            sample.check = FaceCheck::Resolved(result);
            ctx.request_repaint();
        }
    }

    fn result(&self) -> Option<&Result<PlanarFace, String>> {
        let Self::Candidate(sample) = self else {
            return None;
        };
        match &sample.check {
            FaceCheck::Resolved(result) => Some(result),
            _ => None,
        }
    }

    fn message(&self) -> (&str, egui::Color32) {
        match (self, self.result()) {
            (Self::Unavailable(reason), _) | (_, Some(Err(reason))) => {
                (reason, theme::WARNING.color())
            }
            (_, Some(Ok(_))) => (
                "Flat face available. Click to place the Sketch.",
                theme::ACCENT.color(),
            ),
            (Self::Candidate(sample), _) if matches!(sample.check, FaceCheck::Checking(_)) => {
                ("Checking the face…", theme::SECONDARY.color())
            }
            _ => (
                "Select an origin plane or a planar face.",
                theme::SECONDARY.color(),
            ),
        }
    }
}

pub(super) fn hovered_face_segments(task: &Task) -> impl Iterator<Item = [[f64; 3]; 2]> + '_ {
    let face = match &task.plane_choice {
        State::Picking(hover) => hover.result().and_then(|result| result.as_ref().ok()),
        _ => None,
    };
    face.into_iter()
        .flat_map(|face| &face.boundary)
        .flat_map(|edge| edge.windows(2))
        .map(|pair| [pair[0], pair[1]])
}

#[derive(Clone, PartialEq)]
pub(super) struct FaceProfile {
    pub(super) exterior: CadProfile,
    pub(super) cutouts: Vec<CadProfile>,
}

fn project_outline(face: &PlanarFace) -> Result<FaceProfile, &'static str> {
    project_outline_on(face, face.plane)
}

pub(super) fn project_outline_on(
    face: &PlanarFace,
    plane: Pose,
) -> Result<FaceProfile, &'static str> {
    let rotation = DQuat::from_array(plane.rotation);
    let source_normal = DQuat::from_array(face.plane.rotation) * DVec3::Z;
    if source_normal.dot(rotation * DVec3::Z).abs() < 1. - 1e-10 {
        return Err("Choose a face parallel to this Sketch.");
    }
    let origin = DVec3::from_array(plane.position);
    let separation = (rotation.conjugate() * (DVec3::from_array(face.plane.position) - origin)).z;
    outline_profile(&face.outline, plane, separation)
}

pub(super) fn outline_profile(
    outline: &[Vec<PlanarCurve>],
    plane: Pose,
    separation: f64,
) -> Result<FaceProfile, &'static str> {
    let Some((exterior, holes)) = outline.split_first() else {
        return Err("Sketch profiles support closed outlines of lines and circular arcs.");
    };
    if holes.len() > SketchProfile::MAX_CUTOUTS {
        return Err("This outline has too many openings for one Sketch profile.");
    }
    let origin = DVec3::from_array(plane.position);
    let inverse = DQuat::from_array(plane.rotation).conjugate();
    let local = |point| {
        let point = inverse * (DVec3::from_array(point) - origin);
        if (point.z - separation).abs() > 1e-8 || !super::profile_fields::fits([point.x, point.y]) {
            return Err("The outline falls outside the Sketch plane or range.");
        }
        let length = |value| CadLength::literal_metres(value).ok_or("Invalid outline coordinate.");
        Ok([length(point.x)?, length(point.y)?])
    };
    let project = |curves: &[PlanarCurve]| {
        let points = |curve: &PlanarCurve| match *curve {
            PlanarCurve::Line([start, end]) => (start, end, None),
            PlanarCurve::Arc([start, through, end]) => (start, end, Some(through)),
        };
        let mut segments = Vec::with_capacity(curves.len());
        let next = curves.iter().cycle().skip(1);
        for (curve, following) in curves.iter().zip(next) {
            let (start, end, through) = points(curve);
            let (following_start, _, _) = points(following);
            if DVec3::from_array(end).distance(DVec3::from_array(following_start)) > 1e-8 {
                return Err("The outline has a gap.");
            }
            segments.push(CadContourSegment::unconstrained(
                local(start)?,
                through.map(local).transpose()?,
            ));
        }
        let contour = CadContour::new(segments).map_err(|_| "The outline is unsupported.")?;
        let profile = CadProfile::Contour(contour);
        phoxal_geometry::sketch::Boundary::new(&profile)
            .map(|_| profile)
            .ok_or("The outline does not enclose a valid profile.")
    };
    Ok(FaceProfile {
        exterior: project(exterior)?,
        cutouts: holes
            .iter()
            .map(|wire| project(wire))
            .collect::<Result<_, _>>()?,
    })
}

const ORIGIN_PLANES: [(CadPlane, &str, [f64; 2]); 3] = [
    (CadPlane::Xy, "XY", [1., -1.]),
    (CadPlane::Xz, "XZ", [1., 1.]),
    (CadPlane::Yz, "YZ", [-1., 1.]),
];

pub(super) fn frame_origin(editor: &mut Editor) {
    viewport_plane::orient_preview(&mut editor.view, Pose::default());
    editor.view.pivot = [0.; 3];
}

pub(super) fn panel(root: &mut egui::Ui, editor: &mut Editor) {
    let Some(mut task) = editor.construction.sketch.take() else {
        return;
    };
    let checking = task.plane_choice.checking();
    let cancel = super::cad_task::panel(
        root,
        "Choose Sketch Plane",
        super::cad_task::Context::Label("Sketch"),
        "Sketch",
        |ui| {
            super::cad_task::body(ui, |ui| {
                if super::cad_task::selection(
                    ui,
                    "Plane",
                    "Select plane or face",
                    !checking,
                    !checking,
                ) {
                    task.error = None;
                }
                let (message, color) = if let Some(error) = task.error.as_deref() {
                    (error, theme::ERROR.color())
                } else if checking {
                    ("Checking planar face…", theme::SECONDARY.color())
                } else if let State::Picking(hover) = &task.plane_choice {
                    hover.message()
                } else {
                    (
                        "Select an origin plane or a planar face.",
                        theme::SECONDARY.color(),
                    )
                };
                ui.colored_label(color, message);
                ui.horizontal_wrapped(|ui| {
                    ui.label("Origin");
                    for (plane, label, _) in ORIGIN_PLANES {
                        if widgets::button::action(ui, label, widgets::Action::Ordinary, !checking)
                            .on_hover_text(format!("Sketch on the Component’s {label} plane"))
                            .clicked()
                        {
                            choose(&mut task, CadSketchPlane::Principal(plane));
                        }
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    if widgets::button::icon_action(
                        ui,
                        crate::ui::icons::Icon::Focus,
                        "Frame origin",
                        widgets::Action::Ordinary,
                        !checking,
                    )
                    .clicked()
                    {
                        frame_origin(editor);
                    }
                    if widgets::button::icon_action(
                        ui,
                        crate::ui::icons::Icon::Solid,
                        "Frame geometry",
                        widgets::Action::Ordinary,
                        !checking && has_faces(editor),
                    )
                    .clicked()
                    {
                        frame_face_candidates(editor);
                    }
                });
            });
            super::cad_task::actions(ui, "", false).cancel
        },
    );
    if cancel {
        task.restore_view(editor);
        root.ctx().request_repaint();
        return;
    }
    editor.construction.sketch = Some(task);
}

pub(super) fn has_faces(editor: &Editor) -> bool {
    !viewport::bodies(editor).is_empty()
        || modeling_context::visible(editor)
        || modeling_context::temporary_info(editor).next().is_some()
}

fn frame_face_candidates(editor: &mut Editor) {
    if !viewport::bodies(editor).is_empty() {
        viewport::fit(editor);
    } else {
        viewport::fit_assembly_reference(editor);
        viewport::fit_temporary_references(editor);
    }
}

pub(super) fn canvas(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    response: &egui::Response,
    input_allowed: bool,
    task: &mut Task,
) {
    let panel = crate::workbench::design_overlay::task_rect(editor);
    let orientation =
        widgets::orientation::show_avoiding(ui, &mut editor.view, editor.canvas, panel);
    let allowed = input_allowed && !orientation.blocks_pointer && !task.plane_choice.checking();
    crate::workbench::navigate_preview(ui, editor, response, allowed);
    let pointer = (allowed && !response.dragged())
        .then(|| response.hover_pos().or(response.interact_pointer_pos()))
        .flatten()
        .filter(|&point| editor.canvas.contains(point));
    let painter = ui.painter_at(editor.canvas);
    match &mut task.plane_choice {
        State::Picking(hover) => {
            let face_pick = pointer
                .map(|point| viewport::planar_face_at(editor, point))
                .transpose()
                .map(Option::flatten);
            let patches = origin_patches(editor);
            let mut hits = patches.iter().filter(|patch| {
                matches!(face_pick, Ok(None)) && pointer.is_some_and(|point| patch.contains(point))
            });
            let hovered = hits.next().filter(|_| hits.next().is_none());
            for patch in &patches {
                patch.paint(
                    &painter,
                    hovered.is_some_and(|other| other.plane == patch.plane),
                );
            }
            if let Some(patch) = hovered {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                if response.clicked() {
                    choose(task, CadSketchPlane::Principal(patch.plane));
                    ui.ctx().request_repaint();
                } else {
                    hover.update(Ok(None), ui.ctx());
                }
                return;
            }
            if let (Some(Ok(face)), FaceHover::Candidate(sample)) = (hover.result(), &*hover) {
                let origin = bevy::math::DVec3::from_array(face.plane.position);
                let normal =
                    bevy::math::DQuat::from_array(face.plane.rotation) * bevy::math::DVec3::Z;
                let tip = origin + normal * f64::from(editor.view.distance) * 0.10;
                let project = |point| crate::workbench::spatial::project(editor, point);
                if let Some((origin, tip)) = project(origin).zip(project(tip)) {
                    let stroke = egui::Stroke::new(1.7, theme::ACCENT.color());
                    painter.circle_filled(origin, 3.5, stroke.color);
                    painter.arrow(origin, tip - origin, stroke);
                    let label = face_label(editor, &sample.pick.target);
                    let font = egui::FontId::proportional(12.);
                    let text = painter.layout_no_wrap(label, font, theme::TEXT.color());
                    let margin = editor.canvas.shrink(8.);
                    let at = (origin + egui::vec2(12., 10.))
                        .clamp(margin.min, (margin.max - text.size()).max(margin.min));
                    let bounds = egui::Rect::from_min_size(at, text.size()).expand(4.);
                    crate::ui::annotations::paint(&painter, bounds, || {
                        painter.rect_filled(bounds, 4., theme::SURFACE.color());
                        painter.galley(at, text, theme::TEXT.color());
                    });
                }
            }
            let next = face_pick;
            if pointer.is_some() && response.clicked() {
                match next {
                    Ok(Some(pick)) => {
                        let settled = match &*hover {
                            FaceHover::Candidate(sample) if sample.pick.same_sample(&pick) => hover
                                .result()
                                .map(|result| result.as_ref().cloned().map_err(Clone::clone)),
                            _ => None,
                        };
                        match settled {
                            Some(Ok(face)) => choose_face(task, editor, &pick.target, face),
                            Some(Err(error)) => task.error = Some(error),
                            None => {
                                task.error = None;
                                task.plane_choice = State::capture(pick);
                            }
                        }
                    }
                    Ok(None) => {
                        task.error = Some("Choose a visible flat face or an origin plane.".into())
                    }
                    Err(error) => task.error = Some(error),
                }
                ui.ctx().request_repaint();
            } else {
                if hover.update(next, ui.ctx()) {
                    task.error = None;
                }
                if let Some(point) = pointer
                    && !matches!(hover, FaceHover::Empty)
                {
                    let (_, color) = hover.message();
                    let icon = if matches!(hover, FaceHover::Unavailable(_))
                        || matches!(hover.result(), Some(Err(_)))
                    {
                        egui::CursorIcon::NotAllowed
                    } else {
                        egui::CursorIcon::Crosshair
                    };
                    ui.ctx().set_cursor_icon(icon);
                    painter.circle_stroke(point, 8., egui::Stroke::new(4., theme::CHROME.color()));
                    painter.circle_stroke(point, 8., egui::Stroke::new(1.5, color));
                }
            }
        }
        State::Checking(_) | State::Ready => {}
    }
}

pub(super) fn poll(task: &mut Task, editor: &Editor, ctx: &egui::Context) {
    if let State::Picking(hover) = &mut task.plane_choice {
        hover.poll(ctx);
        return;
    }
    let State::Checking(capture) = &mut task.plane_choice else {
        return;
    };
    let Some(result) = capture.job.poll() else {
        return;
    };
    let target_current = match &capture.target {
        PlanarTarget::Solid(_) => true,
        PlanarTarget::Reference(target) => modeling_context::has_target(editor, target),
    };
    let current = target_current
        && editor
            .authoring_digest()
            .is_ok_and(|digest| digest == capture.revision);
    if current {
        match result {
            Ok(face) => {
                let target = capture.target.clone();
                choose_face(task, editor, &target, face);
            }
            Err(error) => {
                task.plane_choice = State::picking();
                task.error = Some(error);
            }
        }
    } else {
        task.plane_choice = State::picking();
        task.error = Some("Reference geometry changed. Choose the face again.".into());
    }
    ctx.request_repaint();
}

fn choose_face(task: &mut Task, editor: &Editor, target: &PlanarTarget, face: PlanarFace) {
    choose(task, CadSketchPlane::Custom(face.plane));
    if let super::Mode::Sketch(draft) = &mut task.mode
        && let PlanarTarget::Solid(address) = target
        && address.scope == editor.occurrence
        && let Some(body) = viewport::bodies(editor)
            .into_iter()
            .find(|body| &body.address == address)
    {
        let frame = crate::mechanics::relative(body.pose, face.plane);
        let normal = DQuat::from_array(frame.rotation) * DVec3::Z;
        draft.face_reference = Some(SketchFaceReference {
            solid: address.object.clone(),
            point: frame.position,
            normal: normal.to_array(),
        });
    }
    task.face_label = Some(face_label(editor, target));
    let origin = DVec3::from_array(face.plane.position);
    let inverse = DQuat::from_array(face.plane.rotation).conjugate();
    task.face_boundary = face
        .boundary
        .iter()
        .map(|wire| {
            wire.iter()
                .map(|&point| (inverse * (DVec3::from_array(point) - origin)).truncate())
                .filter(|point| point.is_finite())
                .map(|point| point.to_array())
                .collect::<Vec<_>>()
        })
        .filter(|wire| wire.len() > 1)
        .collect();
    task.face_outline = Some(project_outline(&face));
}

pub(super) fn face_reference_info(
    ui: &mut egui::Ui,
    reference: &SketchFaceReference,
    document: &SourceDocument,
    plane: CadSketchPlane,
) {
    let solid = match document.definition() {
        Definition::Assembly(component) => component
            .solids
            .iter()
            .find(|solid| solid.id == reference.solid),
        _ => None,
    };
    let name = document.object_name(&reference.solid);
    let origin = reference
        .point
        .map(|value| crate::ui::quantity::display_length(ui.ctx(), value))
        .join(", ");
    let [x, y, z] = reference.normal;
    let details =
        format!("Solid-local origin ({origin})\nSolid-local normal ({x:.4}, {y:.4}, {z:.4})");
    ui.weak(format!("{name} · planar face"))
        .on_hover_text(details);
    if let Some(solid) = solid {
        let frame = plane.frame();
        let origin = crate::mechanics::point(solid.pose, reference.point);
        let normal = DQuat::from_array(solid.pose.rotation) * DVec3::from_array(reference.normal);
        let current = DQuat::from_array(frame.rotation) * DVec3::Z;
        if DVec3::from_array(origin).distance(DVec3::from_array(frame.position)) > 1e-8
            || normal.dot(current) < 1. - 1e-8
        {
            ui.colored_label(
                theme::WARNING.color(),
                "The reference Solid moved after this plane was picked.",
            );
        }
    } else {
        ui.colored_label(
            theme::WARNING.color(),
            "The reference Solid is unavailable.",
        );
    }
}

pub(super) fn face_label(editor: &Editor, target: &PlanarTarget) -> String {
    format!("{} · planar face", geometry_label(editor, target))
}

pub(super) fn geometry_label(editor: &Editor, target: &PlanarTarget) -> String {
    match target {
        PlanarTarget::Solid(address) => editor
            .graph
            .as_ref()
            .and_then(|graph| graph.names.get(address))
            .cloned()
            .unwrap_or_else(|| address.object.to_string()),
        PlanarTarget::Reference(_) => "Modeling reference".into(),
    }
}

fn choose(task: &mut Task, plane: CadSketchPlane) {
    task.face_label = None;
    task.face_boundary.clear();
    task.face_outline = None;
    if let super::Mode::Sketch(draft) = &mut task.mode {
        draft.face_reference = None;
    }
    task.plane = plane;
    task.plane_choice = State::Ready;
    task.error = None;
}

struct Patch {
    plane: CadPlane,
    label: &'static str,
    corners: [egui::Pos2; 4],
    anchor: egui::Pos2,
}

fn origin_patches(editor: &Editor) -> Vec<Patch> {
    let span = f64::from(
        editor.view.distance
            * camera::VERTICAL_FACTOR
            * 0.43
            * (editor.canvas.width() / editor.canvas.height()).min(1.),
    );
    ORIGIN_PLANES
        .into_iter()
        .filter_map(|(plane, label, [x, y])| {
            let frame = CadSketchPlane::Principal(plane).frame();
            let project = |x_offset, y_offset| {
                viewport_plane::project(editor, frame, [x * span * x_offset, y * span * y_offset])
            };
            let corners = [
                project(0.20, 0.20)?,
                project(0.82, 0.20)?,
                project(0.82, 0.82)?,
                project(0.20, 0.82)?,
            ];
            let anchor = project(0.51, 0.51)?;
            let area = (corners[1] - corners[0])
                .rot90()
                .dot(corners[3] - corners[0])
                .abs();
            (editor.canvas.contains(anchor) && area >= 500.).then_some(Patch {
                plane,
                label,
                corners,
                anchor,
            })
        })
        .collect()
}

impl Patch {
    fn contains(&self, point: egui::Pos2) -> bool {
        let [a, b, c, d] = self.corners;
        let winding = (b - a).rot90().dot(c - a).signum();
        [(a, b), (b, c), (c, d), (d, a)]
            .into_iter()
            .all(|(start, end)| winding * (end - start).rot90().dot(point - start) >= 0.)
    }

    fn paint(&self, painter: &egui::Painter, hovered: bool) {
        let accent = theme::ACCENT.color();
        painter.add(egui::Shape::convex_polygon(
            self.corners.to_vec(),
            accent.gamma_multiply(if hovered { 0.28 } else { 0.12 }),
            egui::Stroke::new(if hovered { 2. } else { 1. }, accent),
        ));
        let label = egui::Rect::from_center_size(self.anchor, egui::vec2(34., 23.));
        painter.rect(
            label,
            4.,
            theme::CHROME.color(),
            egui::Stroke::new(1., accent),
            egui::StrokeKind::Inside,
        );
        painter.text(
            self.anchor,
            egui::Align2::CENTER_CENTER,
            self.label,
            crate::ui::typography::semibold(13.),
            theme::TEXT.color(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{construction::sketch, documents::DocumentSession, ui_qualification};

    #[test]
    fn projects_an_exact_planar_outline_and_circular_opening() {
        let plane = Pose {
            position: [1., 2., 3.],
            rotation: DQuat::from_rotation_x(std::f64::consts::FRAC_PI_2).to_array(),
        };
        let point = |x, y| {
            (DVec3::from_array(plane.position)
                + DQuat::from_array(plane.rotation) * DVec3::new(x, y, 0.))
            .to_array()
        };
        let corners = [
            point(-0.02, -0.02),
            point(0.02, -0.02),
            point(0.02, 0.02),
            point(-0.02, 0.02),
        ];
        let exterior = corners
            .into_iter()
            .zip(corners.into_iter().cycle().skip(1))
            .map(|(start, end)| PlanarCurve::Line([start, end]))
            .collect();
        let right = point(0.005, 0.);
        let left = point(-0.005, 0.);
        let mut face = PlanarFace {
            plane,
            boundary: Vec::new(),
            outline: vec![
                exterior,
                vec![
                    PlanarCurve::Arc([right, point(0., 0.005), left]),
                    PlanarCurve::Arc([left, point(0., -0.005), right]),
                ],
            ],
        };
        let profile = project_outline(&face).unwrap();
        let [CadProfile::Contour(hole)] = profile.cutouts.as_slice() else {
            panic!("expected one exact circular cutout");
        };
        assert_eq!(hole.segments().len(), 2);
        for (index, segment) in hole.segments().iter().enumerate() {
            let through = segment.through.as_ref().unwrap();
            assert!(through[0].metres().abs() < 1e-12);
            let expected = if index == 0 { 0.005 } else { -0.005 };
            assert!((through[1].metres() - expected).abs() < 1e-12);
        }
        let tilted = Pose {
            rotation: DQuat::from_rotation_x(0.5).to_array(),
            ..face.plane
        };
        assert!(project_outline_on(&face, tilted).is_err());
        face.outline[0].pop();
        assert!(project_outline(&face).is_err());
    }

    #[test]
    #[ignore = "requires PHOXAL_STEP_IMPORTER to name the native CAD worker"]
    fn planar_hover_distinguishes_curved_walls_and_reuses_the_visible_face_on_click() {
        use bevy::math::DVec3;

        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("component.xml");
        std::fs::write(
            &source,
            r#"<component schema="1" uid="uid://mmjljon26etxb7l5y4yhc2n7um" name="Face hover">
  <solid id="plate" geometry="box" size="0.08 0.06 0.06" position="0 -0.07 0"/>
  <solid id="roller" geometry="cylinder" radius="0.034" length="0.06" position="0 0.07 0"/>
  <primary body="plate"/>
</component>"#,
        )
        .unwrap();
        let mut editor = Editor::testing(DocumentSession::open(&source).unwrap());
        let context = ui_qualification::context();
        let revision = editor.document().unwrap().digest();
        ui_qualification::click(&context, &mut editor, "Sketch");
        editor.view.axis(0, 1.);
        editor.view.distance = 0.55;
        editor.view.pivot = [0.; 3];
        ui_qualification::frame(&context, &mut editor, Vec::new());
        let project = |editor: &Editor, point| {
            crate::workbench::spatial::project(editor, DVec3::from_array(point)).unwrap()
        };
        let wall = project(&editor, [0.034, 0.07, 0.]);
        let plate = project(&editor, [0.04, -0.07, 0.]);
        let hover = |editor: &mut Editor, point, expected| {
            ui_qualification::frame(&context, editor, vec![egui::Event::PointerMoved(point)]);
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            loop {
                sketch::advance(&context, editor);
                let labels = ui_qualification::frame(&context, editor, Vec::new());
                if labels.contains_key(expected) {
                    break;
                }
                assert!(
                    std::time::Instant::now() < deadline,
                    "{expected}: {labels:?}"
                );
                std::thread::sleep(Duration::from_millis(15));
            }
        };
        hover(
            &mut editor,
            plate,
            "Flat face available. Click to place the Sketch.",
        );
        assert_eq!(sketch::hovered_face_segments(&editor).count(), 4);
        ui_qualification::frame(&context, &mut editor, vec![egui::Event::PointerMoved(wall)]);
        assert_eq!(sketch::hovered_face_segments(&editor).count(), 0);
        hover(
            &mut editor,
            wall,
            "Choose the interior of a visible flat face.",
        );
        assert_eq!(sketch::hovered_face_segments(&editor).count(), 0);
        hover(
            &mut editor,
            plate,
            "Flat face available. Click to place the Sketch.",
        );
        for pressed in [true, false] {
            ui_qualification::frame(
                &context,
                &mut editor,
                vec![egui::Event::PointerButton {
                    pos: plate,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
        }
        assert!(
            editor
                .construction
                .sketch
                .as_ref()
                .unwrap()
                .plane_choice
                .ready()
        );
        assert!(matches!(
            editor.construction.sketch.as_ref().unwrap().plane,
            CadSketchPlane::Custom(_)
        ));
        ui_qualification::click(&context, &mut editor, "Look At");
        let framed = editor.view.clone();
        ui_qualification::click(&context, &mut editor, "Look At");
        assert!(
            editor.view == framed,
            "Look At moved an already framed face"
        );
        let clear = crate::workbench::design_overlay::sketch_frame_rect(&editor);
        for y in [-0.1, -0.04] {
            for z in [-0.03, 0.03] {
                assert!(clear.contains(project(&editor, [0.04, y, z])));
            }
        }
        assert_eq!(editor.document().unwrap().digest(), revision);
        ui_qualification::click(&context, &mut editor, "Cancel Sketch");

        editor.view.axis(0, 1.);
        editor.view.distance = 0.55;
        editor.view.pivot = [0.; 3];
        let size = egui::vec2(1800., 1072.);
        ui_qualification::frame_size(&context, &mut editor, vec![], size);
        let point = project(&editor, [0.04, -0.07, 0.]);
        let pick = viewport::planar_face_at(&editor, point).unwrap().unwrap();
        sketch::begin_on_face(&mut editor, Ok(pick));
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            let labels = ui_qualification::frame_size(&context, &mut editor, vec![], size);
            if labels.contains_key("Look At") {
                break;
            }
            assert!(std::time::Instant::now() < deadline, "{labels:?}");
            std::thread::sleep(Duration::from_millis(15));
        }
        let clear = crate::workbench::design_overlay::sketch_frame_rect(&editor);
        let center = project(&editor, [0.04, -0.07, 0.]);
        assert!(
            center.distance(clear.center()) < 1.,
            "{center:?}, {clear:?}"
        );
        ui_qualification::click(&context, &mut editor, "Finish Sketch");
        let document = editor.document().unwrap();
        let Definition::Assembly(component) = document.definition() else {
            panic!()
        };
        let sketch = &component.sketches[0];
        let reference = sketch.face_reference.clone().unwrap();
        assert_eq!(reference.solid.as_str(), "plate");
        assert!((reference.point[0] - 0.04).abs() < 1e-8);
        assert!((reference.normal[0] - 1.).abs() < 1e-8);
        let sketch_id = sketch.id.clone();
        let mut stock = component
            .solids
            .iter()
            .find(|solid| solid.id == reference.solid)
            .unwrap()
            .clone();
        stock.geometry = crate::source::Geometry::Box([0.08, 0.065, 0.06]);
        editor
            .apply(&[crate::source::Edit::ReplaceSolid(stock)])
            .unwrap();
        editor.session.as_mut().unwrap().save().unwrap();
        drop(editor);
        let mut reopened = Editor::testing(DocumentSession::open(&source).unwrap());
        crate::construction::open_sketch(&mut reopened, &sketch_id);
        let reopened_context = ui_qualification::context();
        let labels = ui_qualification::frame(&reopened_context, &mut reopened, vec![]);
        assert!(labels.contains_key("plate · planar face"), "{labels:?}");
        let before = reopened.document().unwrap();
        let Definition::Assembly(component) = before.definition() else {
            panic!()
        };
        assert_eq!(
            component.sketches[0].face_reference.as_ref(),
            Some(&reference)
        );
        assert!(!reopened.source_dirty());
    }

    #[test]
    fn viewport_plane_can_be_picked_and_cancellation_restores_the_model_view() {
        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("component.xml");
        std::fs::write(
            &source,
            r#"<component schema="1" uid="uid://mmjljon26etxb7l5y4yhc2n7um" name="Plane picker"/>"#,
        )
        .unwrap();
        let mut editor = Editor::testing(DocumentSession::open(source).unwrap());
        let context = ui_qualification::context();
        ui_qualification::frame(&context, &mut editor, Vec::new());
        let view = editor.view.clone();
        let revision = editor.document().unwrap().digest();

        ui_qualification::click(&context, &mut editor, "Sketch");
        let labels = ui_qualification::frame(&context, &mut editor, Vec::new());
        assert!(labels.contains_key("Choose Sketch Plane"));
        assert!(!labels.contains_key("Finish Sketch"));
        assert!(!editor.has_unapplied_editor_draft());
        let patches = origin_patches(&editor);
        assert_eq!(patches.len(), 3);
        let picked = patches
            .iter()
            .find(|patch| patch.plane == CadPlane::Yz)
            .unwrap();
        let point = picked.anchor;
        assert_eq!(
            patches.iter().filter(|patch| patch.contains(point)).count(),
            1
        );
        for pressed in [true, false] {
            ui_qualification::frame(
                &context,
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
        let labels = ui_qualification::frame(&context, &mut editor, Vec::new());
        assert!(labels.contains_key("Finish Sketch"));
        assert_eq!(
            editor.construction.sketch.as_ref().unwrap().plane,
            CadSketchPlane::Principal(CadPlane::Yz)
        );
        ui_qualification::click(&context, &mut editor, "Cancel Sketch");
        assert!(!sketch::active(&editor));
        assert_eq!(editor.document().unwrap().digest(), revision);
        assert!(
            editor.view == view,
            "Cancel should restore the starting view"
        );
    }
}
