//! Transient geometry measurements in the active Design frame.

mod clearance;

use bevy::math::DVec3;
use bevy_egui::egui;
use phoxal::model::identity::{InstanceId, SourceDigest};
use std::{path::PathBuf, sync::Arc, time::Duration};

use super::{Editor, Geometry, Pose, modeling_context};
use crate::{
    assets,
    imported::Asset,
    preparation::Job,
    ui::{quantity, theme, widgets},
};

pub(crate) struct State {
    root: PathBuf,
    owner: PathBuf,
    occurrence: Vec<InstanceId>,
    picks: Picks,
}

enum Picks {
    Distance(Distance),
    Clearance(clearance::State),
}

#[derive(Default)]
struct Distance {
    points: Vec<Witness>,
    pending: Option<Pending>,
    error: Option<String>,
    checked_revision: u64,
}

pub(crate) struct Witness {
    pub(crate) position: [f64; 3],
    revision: SourceDigest,
    reference: Option<modeling_context::Target>,
}

pub(crate) struct Pending {
    revision: SourceDigest,
    reference: Option<modeling_context::Target>,
    point: Job<[f64; 3]>,
}

impl Witness {
    pub(crate) fn is_current(&self, editor: &Editor) -> bool {
        current(editor, self.revision, self.reference.as_ref())
    }
}

impl Pending {
    pub(crate) fn poll(&mut self, editor: &Editor) -> Option<Result<Witness, String>> {
        self.point.poll().map(|result| {
            let position = result?;
            if !current(editor, self.revision, self.reference.as_ref()) {
                return Err("Geometry changed during the pick. Choose this point again.".into());
            }
            Ok(Witness {
                position,
                revision: self.revision,
                reference: self.reference.clone(),
            })
        })
    }
}

fn current(
    editor: &Editor,
    revision: SourceDigest,
    target: Option<&modeling_context::Target>,
) -> bool {
    editor
        .authoring_digest()
        .is_ok_and(|value| value == revision)
        && target.is_none_or(|target| modeling_context::has_target(editor, target))
}

struct Candidate {
    geometry: Geometry,
    pose: Pose,
    prepared: Option<Arc<Asset>>,
    reference: Option<modeling_context::Target>,
}

pub(crate) fn available(editor: &Editor) -> bool {
    !super::runtime(editor)
        && crate::workbench::activity::design_active(editor)
        && editor.has_current_occurrence()
        && editor.document().is_some_and(|doc| {
            doc.kind().is_assembly()
                || (doc.kind().is_world() && crate::workbench::scene_authoring_setup(editor))
        })
}

pub(crate) fn active(editor: &Editor) -> bool {
    editor.measurement.as_ref().is_some_and(|state| {
        editor
            .resolved
            .as_ref()
            .is_some_and(|root| root.entry == state.root)
            && editor.active.as_ref() == Some(&state.owner)
            && editor.occurrence == state.occurrence
            && available(editor)
            && !editor.edit_in_progress()
    })
}

pub(crate) fn begin(editor: &mut Editor) {
    begin_with(editor, Picks::Distance(Distance::default()));
}

pub(crate) fn clearance_available(editor: &Editor) -> bool {
    clearance::available(editor)
}

pub(crate) fn begin_clearance(editor: &mut Editor) {
    if clearance_available(editor) {
        begin_with(editor, Picks::Clearance(clearance::State::default()));
    }
}

fn begin_with(editor: &mut Editor, picks: Picks) {
    if available(editor)
        && !editor.edit_in_progress()
        && let Some(owner) = editor.active.clone()
        && let Some(root) = editor.resolved.as_ref()
    {
        editor.measurement = Some(State {
            root: root.entry.clone(),
            owner,
            occurrence: editor.occurrence.clone(),
            picks,
        });
    }
}

pub(crate) fn cancel(editor: &mut Editor) -> bool {
    editor.measurement.take().is_some()
}

pub(crate) fn poll(editor: &mut Editor) {
    if !active(editor) {
        cancel(editor);
        return;
    }
    let Some(mut state) = editor.measurement.take() else {
        return;
    };
    match &mut state.picks {
        Picks::Distance(distance) => distance.poll(editor),
        Picks::Clearance(clearance) => clearance.poll(editor),
    }
    editor.measurement = Some(state);
}

impl Distance {
    fn poll(&mut self, editor: &Editor) {
        let state = self;
        if state.checked_revision != editor.revision && !state.points.is_empty() {
            state.checked_revision = editor.revision;
            if state.points.iter().any(|point| !point.is_current(editor)) {
                state.points.clear();
                state.pending = None;
                state.error = Some("Geometry changed. Choose two new points.".into());
            }
        }
        if let Some(pending) = &mut state.pending
            && let Some(result) = pending.poll(editor)
        {
            match result {
                Ok(point) => {
                    state.checked_revision = editor.revision;
                    state.points.push(point);
                }
                Err(error) => state.error = Some(error),
            }
            state.pending = None;
        }
    }
}

pub(crate) fn pick(editor: &mut Editor, response: &egui::Response, ctx: &egui::Context) {
    if !response.clicked() || crate::ui::click_modifiers(ctx, response).alt {
        return;
    }
    let Some(pointer) = response
        .interact_pointer_pos()
        .filter(|pointer| editor.canvas.contains(*pointer))
    else {
        return;
    };
    let Some(mut state) = editor.measurement.take() else {
        return;
    };
    match &mut state.picks {
        Picks::Distance(distance) if distance.pending.is_none() && distance.points.len() < 2 => {
            distance.error = None;
            match prepare(editor, pointer, false) {
                Ok(pending) => distance.pending = Some(pending),
                Err(error) => distance.error = Some(error),
            }
        }
        Picks::Clearance(clearance) => clearance.pick(editor, pointer),
        Picks::Distance(_) => {}
    }
    editor.measurement = Some(state);
}

pub(crate) fn capture_reference(editor: &Editor, cursor: egui::Pos2) -> Result<Pending, String> {
    prepare(editor, cursor, true)
}

fn prepare(editor: &Editor, cursor: egui::Pos2, reference_only: bool) -> Result<Pending, String> {
    let revision = editor.authoring_digest()?;
    let (ray, range) =
        super::surface_ray(editor, cursor).ok_or("The viewport ray is unavailable.")?;
    let bodies = super::bodies(editor);
    let local = bodies.into_iter().filter_map(|body| {
        let prepared = body
            .asset
            .as_ref()
            .and_then(|key| super::asset(editor, key));
        let hit = super::cast_surface(
            &body.geometry,
            prepared.map(AsRef::as_ref),
            body.pose,
            &ray,
            range,
        )?;
        Some((
            hit.time_of_impact,
            Candidate {
                geometry: body.geometry,
                pose: body.pose,
                prepared: prepared.cloned(),
                reference: None,
            },
        ))
    });
    let reference = super::reference_hit(editor, &ray, range).map(|(distance, reference)| {
        (
            distance,
            Candidate {
                geometry: reference.geometry.clone(),
                pose: reference.pose,
                prepared: reference.asset.cloned(),
                reference: Some(reference.target),
            },
        )
    });
    let (_, candidate) = local
        .chain(reference)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .ok_or(if reference_only {
            "Choose a visible assembly or temporary reference."
        } else {
            "Choose a visible surface to measure."
        })?;
    let Candidate {
        geometry,
        pose,
        prepared,
        reference,
    } = candidate;
    if reference_only && reference.is_none() {
        return Err("Choose an assembly or temporary reference outside the editable Solid.".into());
    }
    if reference_only && geometry.requires_preparation() && prepared.is_none() {
        return Err("Wait for the selected reference’s exact geometry to be available.".into());
    }
    let origin = ray.origin.to_array();
    let direction = ray.dir.to_array();
    let point = Job::spawn(move |cancel| {
        assets::pick_surface_point(
            &geometry,
            prepared.as_deref(),
            pose,
            origin,
            direction,
            range,
            &cancel,
        )
    });
    Ok(Pending {
        revision,
        reference,
        point,
    })
}

pub(crate) fn stack_clearance_references(editor: &Editor, width: f32) -> bool {
    width < 750.
        && active(editor)
        && matches!(
            editor.measurement.as_ref().map(|state| &state.picks),
            Some(Picks::Clearance(clearance)) if clearance.has_pair()
        )
}

pub(crate) fn toolbar(ui: &mut egui::Ui, editor: &mut Editor, stack_references: bool) -> bool {
    if !active(editor) {
        return false;
    }
    let Some(mut state) = editor.measurement.take() else {
        return false;
    };
    let done = match &mut state.picks {
        Picks::Distance(distance) => distance.toolbar(ui),
        Picks::Clearance(clearance) => clearance.toolbar(ui, editor, stack_references),
    };
    if !done {
        editor.measurement = Some(state);
    }
    true
}

impl Distance {
    fn toolbar(&mut self, ui: &mut egui::Ui) -> bool {
        let state = self;
        let distance = match state.points.as_slice() {
            [start, end] => {
                let metres =
                    DVec3::from_array(start.position).distance(DVec3::from_array(end.position));
                let (unit, factor) = quantity::preferred(ui.ctx(), "m", 1.);
                Some(format!(
                    "{} {}",
                    quantity::compact(metres / factor, 8),
                    quantity::symbol(unit)
                ))
            }
            _ => None,
        };
        let guidance = match (
            &state.error,
            &distance,
            state.pending.is_some(),
            state.points.len(),
        ) {
            (Some(error), _, _, _) => error,
            (_, Some(distance), _, _) => distance,
            (_, _, true, _) => "Measuring surface…",
            (_, _, _, 0) => "Pick the first surface point",
            _ => "Pick the second surface point",
        };
        if state.pending.is_some() {
            ui.ctx().request_repaint_after(Duration::from_millis(50));
        }
        let (_, (clear, done)) = egui::containers::Sides::new()
            .height(32.)
            .spacing(10.)
            .shrink_left()
            .truncate()
            .show(
                ui,
                |ui| {
                    let color = if state.error.is_some() {
                        theme::ERROR.color()
                    } else {
                        theme::TEXT.color()
                    };
                    ui.add(egui::Label::new(egui::RichText::new(guidance).color(color)).truncate())
                        .on_hover_text(guidance);
                },
                |ui| {
                    if let Some(distance) = &distance
                        && widgets::action(ui, "Copy", widgets::Action::Ordinary, true).clicked()
                    {
                        ui.ctx().copy_text(distance.clone());
                    }
                    let clear = !state.points.is_empty()
                        && state.pending.is_none()
                        && widgets::action(ui, "Reset", widgets::Action::Ordinary, true).clicked();
                    let done =
                        widgets::action(ui, "Done", widgets::Action::Ordinary, true).clicked();
                    (clear, done)
                },
            );
        if clear {
            state.points.clear();
            state.error = None;
        }
        done
    }
}

pub(crate) fn indicators(ui: &egui::Ui, editor: &Editor) {
    let Some(state) = &editor.measurement else {
        return;
    };
    match &state.picks {
        Picks::Distance(distance) => distance.indicators(ui, editor),
        Picks::Clearance(clearance) => clearance.indicators(ui, editor),
    }
}

impl Distance {
    fn indicators(&self, ui: &egui::Ui, editor: &Editor) {
        let state = self;
        let points = state
            .points
            .iter()
            .map(|point| {
                crate::workbench::spatial::project(editor, DVec3::from_array(point.position))
            })
            .collect::<Vec<_>>();
        let painter = ui.painter().with_clip_rect(editor.canvas);
        let color = theme::ACCENT.color();
        if let [Some(start), Some(end)] = points.as_slice() {
            painter.line_segment([*start, *end], egui::Stroke::new(2., color));
        }
        for point in points.into_iter().flatten() {
            painter.circle_filled(point, 4., color);
        }
    }
}
