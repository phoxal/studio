//! Show exact base geometry beneath the pointer before a CAD task accepts a reference.

use super::{Editor, egui, mechanics, theme, widgets};
use crate::{
    assembly::Address,
    assets::{
        StockEdgeHit,
        step::{StockFaceMiss, StockFaceReport},
    },
    camera::View,
    preparation::Job,
    source::Pose,
    viewport,
};
use phoxal::model::identity::SourceDigest;
use std::time::Duration;

type Segment = [[f64; 3]; 2];

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Tool {
    Edge,
    Hole,
    Shell,
}

impl Tool {
    pub(super) fn reference_hint(self) -> &'static str {
        match self {
            Self::Edge => "Select a straight base edge on the selected Solid.",
            Self::Hole => "Select a planar entry face on the selected Solid.",
            Self::Shell => "Select a planar opening face on the selected Solid.",
        }
    }
}

#[derive(PartialEq, Eq)]
pub(super) struct Target {
    pub(super) body: Address,
    pub(super) tool: Tool,
}

#[derive(Default)]
pub(super) struct Hover {
    target: Option<Target>,
    sample: Option<(Sample, Check)>,
}

#[derive(PartialEq)]
struct Sample {
    revision: SourceDigest,
    viewport: egui::Rect,
    view: View,
    pointer: egui::Pos2,
}

enum Check {
    Waiting(f64),
    Edge(Job<Option<StockEdgeHit>>, Pose),
    Face(Job<StockFaceReport>, Pose),
    Resolved(Feedback),
}

enum Feedback {
    Available(Vec<Segment>),
    Unavailable(String),
    WrongSolid,
    Empty,
}

impl Hover {
    pub(super) fn segments(&self) -> &[Segment] {
        match &self.sample {
            Some((_, Check::Resolved(Feedback::Available(segments)))) => segments,
            _ => &[],
        }
    }

    fn update(&mut self, editor: &Editor, pointer: Option<egui::Pos2>, ctx: &egui::Context) {
        let Some((target, pointer)) = self.target.as_ref().zip(pointer) else {
            if self.sample.take().is_some() {
                ctx.request_repaint();
            }
            return;
        };
        let Ok(revision) = editor.authoring_digest() else {
            self.sample = None;
            return;
        };
        let sample = Sample {
            revision,
            viewport: editor.canvas,
            view: editor.view.clone(),
            pointer,
        };
        let now = ctx.input(|input| input.time);
        if self
            .sample
            .as_ref()
            .is_none_or(|(before, _)| before != &sample)
        {
            self.sample = Some((sample, Check::Waiting(now + 0.12)));
            ctx.request_repaint();
        }
        let (_, check) = self.sample.as_mut().expect("current hover sample");
        match check {
            Check::Waiting(deadline) if now >= *deadline => {
                *check = start(editor, target, pointer);
            }
            Check::Waiting(deadline) => {
                ctx.request_repaint_after(Duration::from_secs_f64(*deadline - now))
            }
            Check::Edge(job, pose) => {
                if let Some(result) = job.poll() {
                    *check = Check::Resolved(match result {
                        Ok(Some(hit)) => {
                            Feedback::Available(hit.shape.world_segments(*pose).collect())
                        }
                        Ok(None) => Feedback::Unavailable(
                            "Move to a visible base edge or circular rim.".into(),
                        ),
                        Err(error) => Feedback::Unavailable(error),
                    });
                    ctx.request_repaint();
                }
            }
            Check::Face(job, pose) => {
                if let Some(result) = job.poll() {
                    *check = Check::Resolved(match result {
                        Ok(report) => face_feedback(report, *pose),
                        Err(error) => Feedback::Unavailable(error),
                    });
                    ctx.request_repaint();
                }
            }
            Check::Resolved(_) => {}
        }
    }

    fn paint(&self, ui: &mut egui::Ui, canvas: egui::Rect) {
        let Some((target, (sample, Check::Resolved(feedback)))) =
            self.target.as_ref().zip(self.sample.as_ref())
        else {
            return;
        };
        let (text, color, cursor) = match feedback {
            Feedback::Available(_) => (
                match target.tool {
                    Tool::Edge => "Base edge available",
                    Tool::Hole => "Hole entry face available",
                    Tool::Shell => "Shell opening face available",
                },
                theme::ACCENT.color(),
                egui::CursorIcon::Crosshair,
            ),
            Feedback::Unavailable(reason) => (
                reason.as_str(),
                theme::WARNING.color(),
                egui::CursorIcon::NotAllowed,
            ),
            Feedback::WrongSolid => {
                ui.ctx().set_cursor_icon(egui::CursorIcon::NotAllowed);
                return;
            }
            Feedback::Empty => return,
        };
        ui.ctx().set_cursor_icon(cursor);
        let painter = ui.painter_at(canvas);
        painter.circle_stroke(
            sample.pointer,
            6.,
            egui::Stroke::new(4., theme::CHROME.color()),
        );
        painter.circle_stroke(sample.pointer, 6., egui::Stroke::new(1.5, color));

        let width = (canvas.width() - 115.).clamp(0., 310.);
        if width < 100. {
            return;
        }
        let bounds = egui::Rect::from_min_size(
            canvas.left_top() + egui::vec2(12., 12.),
            egui::vec2(width, 32.),
        );
        let mut cue = ui.new_child(egui::UiBuilder::new().max_rect(bounds));
        widgets::surface::Surface::Floating
            .frame()
            .inner_margin(6.)
            .show(&mut cue, |ui| {
                ui.add(egui::Label::new(egui::RichText::new(text).color(color)).truncate())
                    .on_hover_text(text);
            });
    }
}

pub(super) fn show(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    active: Option<(Target, bool)>,
    pointer: Option<egui::Pos2>,
) {
    let mut hover = std::mem::take(&mut editor.construction.stock_hover);
    let (target, enabled) = match active {
        Some((target, enabled)) => (Some(target), enabled),
        None => (None, false),
    };
    let task_changed = hover.target != target;
    if task_changed {
        hover.target = target;
        hover.sample = None;
    }
    hover.update(editor, pointer.filter(|_| enabled), ui.ctx());
    if enabled {
        hover.paint(ui, editor.canvas);
    }
    editor.construction.stock_hover = hover;
}

fn start(editor: &Editor, target: &Target, pointer: egui::Pos2) -> Check {
    let Some(hit) = viewport::surface(editor, pointer) else {
        return Check::Resolved(Feedback::Empty);
    };
    if hit.body != target.body {
        return Check::Resolved(Feedback::WrongSolid);
    }
    let check = match target.tool {
        Tool::Edge => viewport::prepare_stock_edge(editor, &target.body, pointer)
            .map(|(pick, pose)| Check::Edge(pick.job, pose)),
        Tool::Hole | Tool::Shell => viewport::prepare_stock_face(editor, &target.body, pointer)
            .map(|(pick, pose)| Check::Face(pick.job, pose)),
    };
    check.unwrap_or_else(|error| Check::Resolved(Feedback::Unavailable(error)))
}

fn face_feedback(report: StockFaceReport, pose: Pose) -> Feedback {
    let Some(hit) = report.hit else {
        let reason = match report.reason {
            Some(StockFaceMiss::AmbiguousStockFace) => {
                "This base face is split. Choose another face."
            }
            Some(StockFaceMiss::UntrackedFace) => {
                "Choose an exterior planar face from the CAD base."
            }
            _ => "Move inside a visible flat base face.",
        };
        return Feedback::Unavailable(reason.into());
    };
    Feedback::Available(
        hit.boundary_m
            .iter()
            .flat_map(|edge| edge.windows(2))
            .map(|pair| [pair[0], pair[1]].map(|point| mechanics::point(pose, point)))
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{assets, construction, documents::DocumentSession, ui_qualification as ui};
    use bevy::math::DVec3;
    use phoxal::model::identity::ObjectId;
    use std::{sync::atomic::AtomicBool, time::Instant};

    fn stock_editor() -> (tempfile::TempDir, Editor) {
        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("component.xml");
        std::fs::write(
            &source,
            r#"<component schema="1" uid="uid://mmjljon26etxb7l5y4yhc2n7um" name="Stock hover">
  <solid id="blank" geometry="cad"><cad><box id="stock" size="0.08 0.06 0.04"/></cad></solid>
  <primary body="blank"/>
</component>"#,
        )
        .unwrap();
        let mut editor = Editor::testing(DocumentSession::open(source).unwrap());
        let root = editor.resolved.as_ref().unwrap();
        let (ready, errors) =
            assets::prepare(assets::requests(root), &AtomicBool::new(false)).unwrap();
        assert!(errors.is_empty(), "{errors:?}");
        editor.assets.ready = ready;
        editor.view.axis(2, 1.);
        (directory, editor)
    }

    #[test]
    #[ignore = "requires PHOXAL_STEP_IMPORTER to name the native CAD worker"]
    fn cad_reference_hover_outlines_eligible_edges_and_faces_without_selecting() {
        let (_directory, mut editor) = stock_editor();
        editor.select(ObjectId::new("blank").unwrap());
        let ctx = ui::context();
        ui::frame(&ctx, &mut editor, Vec::new());
        let digest = editor.document().unwrap().digest();
        let project = |editor: &Editor, point| {
            crate::workbench::spatial::project(editor, DVec3::from_array(point)).unwrap()
        };
        let hover = |editor: &mut Editor, point, expected| {
            ui::frame(&ctx, editor, vec![egui::Event::PointerMoved(point)]);
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                let labels = ui::frame(&ctx, editor, Vec::new());
                if labels.contains_key(expected) {
                    break;
                }
                assert!(Instant::now() < deadline, "{expected}: {labels:?}");
                std::thread::sleep(Duration::from_millis(15));
            }
        };
        for action in ["Fillet", "Chamfer", "Shell", "Hole"] {
            editor.view.distance = 0.18;
            editor.view.pivot = [0., 0.5, 0.];
            let body = viewport::bodies(&editor).pop().unwrap();
            assert!(
                viewport::projected_bounds(&editor, &body)
                    .is_none_or(|bounds| !editor.canvas.contains_rect(bounds))
            );
            let camera = editor.view.clone();
            let frame_request = editor.frame_request;
            if matches!(action, "Chamfer" | "Shell") {
                ui::click(&ctx, &mut editor, "Modify");
            }
            ui::click(&ctx, &mut editor, action);
            for _ in 0..4 {
                ui::frame(&ctx, &mut editor, Vec::new());
            }
            assert!(editor.view == camera, "{action} moved the camera");
            assert_eq!(editor.frame_request, frame_request);
            ui::click(&ctx, &mut editor, "Frame selection");
            let bounds = viewport::projected_bounds(&editor, &body).unwrap();
            assert!(
                editor.canvas.contains_rect(bounds),
                "{action}: {bounds:?} in {:?}",
                editor.canvas
            );
            let center = project(&editor, [0., 0., 0.02]);
            let edge = project(&editor, [0., -0.0299, 0.02]);
            let hit = viewport::surface(&editor, center).unwrap();
            assert!(
                hit.position[0].abs() < 1e-5 && hit.position[1].abs() < 1e-5,
                "{action}: {:?}",
                hit.position
            );
            if matches!(action, "Fillet" | "Chamfer") {
                assert!(
                    ui::frame(&ctx, &mut editor, Vec::new())
                        .contains_key("Hover over an edge or rim. Click when it highlights.")
                );
                hover(
                    &mut editor,
                    center,
                    "Move to a visible base edge or circular rim.",
                );
                assert!(construction::hovered_cad_segments(&editor).is_empty());
                hover(&mut editor, edge, "Base edge available");
                assert_eq!(construction::hovered_cad_segments(&editor).len(), 1);
            } else {
                hover(
                    &mut editor,
                    center,
                    if action == "Shell" {
                        "Shell opening face available"
                    } else {
                        "Hole entry face available"
                    },
                );
                assert_eq!(construction::hovered_cad_segments(&editor).len(), 4);
            }
            assert_eq!(construction::selected_cad_segments(&editor).count(), 0);
            ui::frame(&ctx, &mut editor, vec![egui::Event::PointerGone]);
            assert!(construction::hovered_cad_segments(&editor).is_empty());
            ui::click(&ctx, &mut editor, "Cancel");
            assert_eq!(editor.document().unwrap().digest(), digest);
        }
    }

    #[test]
    #[ignore = "requires PHOXAL_STEP_IMPORTER to name the native CAD worker"]
    fn typed_right_panel_keeps_incompatible_picks_out_and_accepts_both_selection_orders() {
        let (_directory, mut editor) = stock_editor();
        let ctx = ui::context();
        let digest = editor.document().unwrap().digest();
        let id = ObjectId::new("blank").unwrap();
        let frame = |editor: &mut Editor| ui::frame(&ctx, editor, Vec::new());
        let click_canvas = |editor: &mut Editor, point: [f64; 3]| {
            let pos = crate::workbench::spatial::project(editor, DVec3::from_array(point)).unwrap();
            for pressed in [true, false] {
                ui::frame(
                    &ctx,
                    editor,
                    vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                );
            }
        };
        let wait = |editor: &mut Editor, ready: &dyn Fn(&Editor) -> bool| {
            let deadline = Instant::now() + Duration::from_secs(5);
            while !ready(editor) {
                let labels = frame(editor);
                assert!(Instant::now() < deadline, "{labels:?}");
                std::thread::sleep(Duration::from_millis(15));
            }
        };
        for (command, point) in [
            (construction::CadCommand::Fillet, [0., -0.0299, 0.02]),
            (construction::CadCommand::Chamfer, [0., -0.0299, 0.02]),
            (construction::CadCommand::Hole, [0., 0., 0.02]),
            (construction::CadCommand::Shell, [0., 0., 0.02]),
        ] {
            for selection_first in [false, true] {
                if let Some(session) = &mut editor.session {
                    session.selection = None;
                }
                editor.view.axis(2, 1.);
                editor.view.pivot = [0.; 3];
                editor.view.distance = 0.19;
                frame(&mut editor);
                frame(&mut editor);
                if selection_first {
                    click_canvas(&mut editor, point);
                    assert_eq!(editor.selected(), Some(&id));
                    editor.view.yaw += 0.15;
                }
                if matches!(
                    command,
                    construction::CadCommand::Chamfer | construction::CadCommand::Shell
                ) {
                    ui::click(&ctx, &mut editor, "Modify");
                }
                ui::click(&ctx, &mut editor, command.label());
                if !selection_first {
                    let labels = frame(&mut editor);
                    let (_, action) = command.selection_label();
                    assert!(labels[action].x > editor.canvas.center().x);
                    assert!(editor.selected().is_none());
                    if matches!(
                        command,
                        construction::CadCommand::Fillet | construction::CadCommand::Chamfer
                    ) {
                        click_canvas(&mut editor, [0., 0., 0.02]);
                        wait(&mut editor, &|editor| {
                            editor
                                .construction
                                .cad_target
                                .as_ref()
                                .is_some_and(|target| target.feedback.is_some())
                        });
                        assert!(editor.selected().is_none());
                    }
                    click_canvas(&mut editor, point);
                }
                wait(&mut editor, &|editor| {
                    !construction::picking_cad_target(editor)
                        && (construction::selected_cad_segments(editor).next().is_some()
                            || construction::cad_hole_outline(editor).is_some())
                });
                assert_eq!(editor.selected(), Some(&id));
                let selected_segments = construction::selected_cad_segments(&editor).count();
                let hole_outline = construction::cad_hole_outline(&editor);
                click_canvas(&mut editor, [0., 0.042, 0.02]);
                let labels = frame(&mut editor);
                let hint = command.stock_tool().unwrap().reference_hint();
                assert!(labels.contains_key(hint), "{}: {labels:?}", command.label());
                assert_eq!(
                    construction::selected_cad_segments(&editor).count(),
                    selected_segments
                );
                assert_eq!(construction::cad_hole_outline(&editor), hole_outline);
                assert_eq!(editor.document().unwrap().digest(), digest);
                ui::click(&ctx, &mut editor, "Cancel");
            }
        }
    }
}
