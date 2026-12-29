//! Select and replace assembly contact surfaces while the last alignment remains visible.
use super::{
    attachment_endpoint_name, attachment_pair, attachment_review_details, connection, endpoint,
    preview_pose, replace_alignment,
};
use crate::{
    app::Editor,
    assembly::Address,
    construction::{self, ConnectReference, tool_panel},
    mechanics,
    source::Pose,
    ui::{theme, widgets},
    viewport::SurfaceHit,
    workbench::spatial,
};
use bevy::math::{DQuat, DVec3};
use bevy_egui::egui;
use phoxal::model::identity::{ObjectId, SourceDigest};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Reference {
    Fixed,
    Moving,
}

const REFERENCES: [Reference; 2] = [Reference::Fixed, Reference::Moving];

pub(super) struct Task {
    source: SourceDigest,
    references: [Option<SurfaceHit>; 2],
    picking: Option<Reference>,
    feedback: Option<String>,
    overlap_details_open: bool,
}

impl Task {
    fn new(source: SourceDigest) -> Self {
        Self {
            source,
            references: [None, None],
            picking: Some(Reference::Fixed),
            feedback: None,
            overlap_details_open: false,
        }
    }

    fn choose(
        &mut self,
        editor: &mut Editor,
        reference: Reference,
        hit: SurfaceHit,
    ) -> Result<bool, String> {
        if editor.authoring_digest()? != self.source {
            return Err(
                "The assembly changed. Reopen Connect surfaces to use its current geometry.".into(),
            );
        }
        let graph = editor.graph.as_ref().ok_or("The assembly is unresolved.")?;
        endpoint(graph, &editor.occurrence, &hit)?;
        let pair = match reference {
            Reference::Fixed => {
                Some(&hit).zip(self.references[Reference::Moving as usize].as_ref())
            }
            Reference::Moving => self.references[Reference::Fixed as usize]
                .as_ref()
                .zip(Some(&hit)),
        };
        if let Some((fixed, moving)) = pair {
            if let Some((fixed_solid, moving_solid)) = construction::local_joint_pair(
                editor,
                &ConnectReference::Surface(fixed.clone()),
                moving,
            ) {
                editor.assembly.attach = None;
                construction::start_joint(
                    editor,
                    fixed_solid,
                    moving_solid,
                    [Some(fixed.clone()), Some(moving.clone())],
                );
                return Ok(true);
            }
            let attach = connection(editor, fixed, moving)?;
            replace_alignment(editor, attach)?;
        }
        self.references[reference as usize] = Some(hit);
        self.picking = REFERENCES
            .into_iter()
            .find(|reference| self.references[*reference as usize].is_none());
        self.feedback = None;
        Ok(false)
    }
}

pub(crate) fn begin(editor: &mut Editor) {
    match editor.authoring_digest() {
        Ok(source) => {
            let mut task = Task::new(source);
            let preselected = construction::preselected_attachment_surfaces(editor)
                .map(|surface| surface.cloned());
            for (reference, hit) in REFERENCES.into_iter().zip(preselected) {
                if let Some(hit) = hit {
                    match task.choose(editor, reference, hit) {
                        Ok(true) => return,
                        Ok(false) => (),
                        Err(error) => task.feedback = Some(error),
                    }
                }
            }
            editor.assembly.surface_attachment = Some(task);
            editor.revision = editor.revision.wrapping_add(1);
        }
        Err(error) => editor.fail(error),
    }
}

pub(crate) fn active(editor: &Editor) -> bool {
    editor.assembly.surface_attachment.is_some()
}

pub(super) fn highlight(editor: &Editor, body: &Address) -> Option<bool> {
    let task = editor.assembly.surface_attachment.as_ref()?;
    Some(
        task.references
            .iter()
            .flatten()
            .any(|reference| &reference.body == body),
    )
}

pub(crate) fn occurrence_selected(editor: &Editor, id: &ObjectId) -> Option<bool> {
    let task = editor.assembly.surface_attachment.as_ref()?;
    Some(
        task.references
            .iter()
            .flatten()
            .any(|reference| &reference.id == id),
    )
}

fn reference_poses(editor: &Editor, body: &Address) -> Option<(Pose, Pose)> {
    let graph = editor.graph.as_ref()?;
    let base = graph
        .placements
        .get(&editor.occurrence)
        .copied()
        .unwrap_or_default();
    let authored = mechanics::relative(base, graph.bodies.get(body)?.pose);
    Some((authored, preview_pose(editor, body, authored)))
}

fn rebase(hit: &SurfaceHit, from: Pose, to: Pose) -> ([f64; 3], [f64; 3]) {
    let transform = mechanics::compose(to, mechanics::source(mechanics::rigid(from).inverse()));
    (
        mechanics::point(transform, hit.position),
        (DQuat::from_array(transform.rotation) * DVec3::from_array(hit.normal)).to_array(),
    )
}

pub(crate) fn viewport_input(editor: &mut Editor, response: &egui::Response, allowed: bool) {
    let Some(reference) = editor
        .assembly
        .surface_attachment
        .as_ref()
        .and_then(|task| task.picking)
    else {
        return;
    };
    if !allowed || !response.clicked() || crate::ui::click_modifiers(&response.ctx, response).alt {
        return;
    }
    let mut task = editor
        .assembly
        .surface_attachment
        .take()
        .expect("active surface attachment");
    let Some(mut hit) = response
        .interact_pointer_pos()
        .and_then(|point| crate::viewport::surface(editor, point))
    else {
        task.feedback = Some("Choose a visible surface.".into());
        editor.assembly.surface_attachment = Some(task);
        return;
    };
    if let Some((authored, displayed)) = reference_poses(editor, &hit.body)
        && authored != displayed
    {
        (hit.position, hit.normal) = rebase(&hit, displayed, authored);
    }
    match task.choose(editor, reference, hit) {
        Ok(true) => return,
        Ok(false) => (),
        Err(error) => task.feedback = Some(error),
    }
    editor.assembly.surface_attachment = Some(task);
    editor.revision = editor.revision.wrapping_add(1);
}

pub(crate) fn viewport_indicators(ui: &egui::Ui, editor: &Editor) {
    let Some(task) = &editor.assembly.surface_attachment else {
        return;
    };
    let painter = ui.painter().with_clip_rect(editor.canvas);
    for hit in task.references.iter().flatten() {
        let Some((authored, displayed)) = reference_poses(editor, &hit.body) else {
            continue;
        };
        let (point, normal) = rebase(hit, authored, displayed);
        let point = DVec3::from_array(point);
        let length =
            f64::from(editor.view.distance) * f64::from(crate::camera::VERTICAL_FACTOR) * 26.
                / f64::from(editor.canvas.height().max(1.));
        if let Some(center) = spatial::project(editor, point) {
            painter.circle_filled(center, 4., theme::ACCENT.color());
            painter.circle_stroke(center, 4., egui::Stroke::new(1.25, theme::CANVAS.color()));
            if let Some(tip) = spatial::project(editor, point + DVec3::from_array(normal) * length)
            {
                painter.arrow(
                    center,
                    tip - center,
                    egui::Stroke::new(1.5, theme::ACCENT.color()),
                );
            }
        }
    }
}

pub(crate) fn task(root: &mut egui::Ui, editor: &mut Editor) {
    let mut task = editor
        .assembly
        .surface_attachment
        .take()
        .expect("active surface attachment");
    let mut attach = editor.assembly.attach.take();
    if let Some(attach) = &mut attach {
        attach.poll_review(editor);
    }
    let mut pick = None;
    let mut alignment = None;
    let mut in_place = false;
    let mut actions = tool_panel::panel(
        root,
        "Connect surfaces",
        tool_panel::Context::None,
        "Attach",
        |ui| {
            tool_panel::body(ui, |ui| {
                for (reference, label, empty) in [
                    (Reference::Fixed, "Fixed surface", "Select fixed surface"),
                    (Reference::Moving, "Moving surface", "Select moving surface"),
                ] {
                    let name = task.references[reference as usize]
                        .as_ref()
                        .and_then(|hit| super::body_endpoint(&editor.occurrence, &hit.body))
                        .map(|body| attachment_endpoint_name(editor, &body));
                    ui.label(label);
                    if ui
                        .push_id(label, |ui| {
                            tool_panel::selection_button(
                                ui,
                                name.as_deref().unwrap_or(empty),
                                true,
                                task.picking == Some(reference),
                            )
                        })
                        .inner
                    {
                        pick = Some(reference);
                    }
                }
                if let Some(error) = &task.feedback {
                    ui.colored_label(theme::WARNING.color(), error);
                }
                if let Some(attach) = &mut attach {
                    alignment = Some(attach.alignment_fields(ui));
                    attachment_review_details(
                        ui,
                        attach.review.as_ref(),
                        Some(&mut task.overlap_details_open),
                    );
                    if let Some(error) = &attach.error {
                        ui.colored_label(theme::ERROR.color(), error);
                    }
                } else if super::can_attach_at_current_positions(editor) {
                    in_place = widgets::button::action(
                        ui,
                        "Attach in place…",
                        widgets::Action::Ordinary,
                        true,
                    )
                    .on_hover_text("Choose bodies while keeping their current positions.")
                    .clicked();
                }
            });
            tool_panel::actions(
                ui,
                "Apply attachment",
                editor.editable()
                    && task.picking.is_none()
                    && attach.as_ref().is_some_and(super::Attach::ready_to_apply),
            )
        },
    );
    if let Some((adjustment, _)) = alignment
        && let Some(attach) = &mut attach
        && attach.update_alignment(editor, adjustment)
    {
        actions.accept = false;
    }
    let escape = !egui::Popup::is_any_open(root.ctx())
        && root.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
    if actions.cancel || (escape && (attach.is_none() || task.picking.is_none())) {
        editor.revision = editor.revision.wrapping_add(1);
        return;
    }
    if escape {
        task.picking = None;
        task.feedback = None;
    } else if let Some(reference) = pick {
        task.picking = Some(reference);
        task.feedback = None;
    } else if in_place {
        super::named_connection(editor);
        return;
    } else if actions.accept
        && let Some(attach) = &mut attach
    {
        match attach.commit(editor) {
            Ok(()) => return,
            Err(error) => attach.error = Some(error),
        }
    }
    let parts = alignment
        .filter(|(_, frame)| *frame)
        .and_then(|_| attachment_pair(editor, attach.as_ref()?));
    editor.assembly.attach = attach;
    editor.assembly.surface_attachment = Some(task);
    if let Some(parts) = parts {
        crate::viewport::fit_pair(editor, parts);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pick_on_the_rotated_preview_keeps_the_same_body_local_point_and_normal() {
        let authored = Pose {
            position: [0.2, 0.3, 0.4],
            ..Default::default()
        };
        let displayed = Pose {
            position: [-0.4, 0.7, 0.1],
            rotation: DQuat::from_rotation_z(std::f64::consts::FRAC_PI_2).to_array(),
        };
        let object = ObjectId::new("body").unwrap();
        let pick = SurfaceHit {
            body: Address {
                scope: Vec::new(),
                object: object.clone(),
            },
            id: object,
            position: [-0.4, 0.8, 0.15],
            normal: [0., 1., 0.],
        };
        let (point, normal) = rebase(&pick, displayed, authored);
        assert!(DVec3::from_array(point).abs_diff_eq(DVec3::new(0.3, 0.3, 0.45), 1e-12));
        assert!(DVec3::from_array(normal).abs_diff_eq(DVec3::X, 1e-12));
    }
}
