//! Read-only selection and presentation for minimum clearance in the Design viewport.

use super::{Editor, egui, quantity, theme, widgets};
use crate::{
    assembly::Body,
    assets::{
        self,
        clearance::{self, Outcome},
    },
    preparation::Job,
    ui::icons::Icon,
    viewport,
};
use bevy::math::DVec3;
use phoxal::model::identity::SourceDigest;
use std::time::Duration;

#[derive(Default)]
pub(super) struct State {
    picks: Vec<viewport::SurfaceHit>,
    digest: Option<SourceDigest>,
    checked_revision: u64,
    job: Option<Job<Outcome>>,
    result: Option<Outcome>,
    error: Option<String>,
}

pub(super) fn available(editor: &Editor) -> bool {
    super::available(editor)
        && editor.graph.as_ref().is_some_and(|graph| {
            graph
                .bodies
                .keys()
                .filter(|address| address.scope.starts_with(&editor.occurrence))
                .nth(1)
                .is_some()
        })
}

impl State {
    pub(super) fn has_pair(&self) -> bool {
        self.picks.len() == 2
    }

    pub(super) fn poll(&mut self, editor: &Editor) {
        let changed = self.checked_revision != editor.revision;
        self.checked_revision = editor.revision;
        if changed
            && self
                .digest
                .is_some_and(|digest| editor.authoring_digest().ok() != Some(digest))
        {
            *self = Self {
                error: Some("Geometry changed. Pick two Solids again.".into()),
                ..Self::default()
            };
        } else if let Some(result) = self.job.as_mut().and_then(Job::poll) {
            self.job = None;
            match result {
                Ok(result) => self.result = Some(result),
                Err(error) => self.error = Some(error),
            }
        }
    }

    pub(super) fn pick(&mut self, editor: &Editor, pointer: egui::Pos2) {
        if self.has_pair() {
            return;
        }
        self.error = self.capture(editor, pointer).err();
    }

    fn capture(&mut self, editor: &Editor, pointer: egui::Pos2) -> Result<(), String> {
        if editor.assets.is_loading() {
            return Err("Preparing geometry. Try the pick again when it is ready.".into());
        }
        let hit = viewport::surface(editor, pointer).ok_or("Click a visible Solid.")?;
        if self
            .picks
            .first()
            .is_some_and(|first| first.body == hit.body)
        {
            return Err("Pick a different Solid for the second reference.".into());
        }
        let graph = editor.graph.as_ref().ok_or("The assembly is unresolved.")?;
        let body = graph
            .bodies
            .get(&hit.body)
            .ok_or("The Solid is unavailable.")?;
        assets::measurement::asset_key(body)?;
        let digest = editor.authoring_digest()?;
        if let Some(first) = self.picks.first() {
            let first = graph
                .bodies
                .get(&first.body)
                .ok_or("The first Solid is unavailable.")?;
            let bodies = [first.clone(), body.clone()];
            let prepared = |body: &Body| {
                assets::key(&body.source, &body.solid.geometry)
                    .and_then(|key| editor.assets.ready.get(&key))
                    .cloned()
            };
            let prepared = [prepared(first), prepared(body)];
            let frame = *graph
                .placements
                .get(&editor.occurrence)
                .ok_or("The Design frame is unresolved.")?;
            self.job = Some(Job::spawn(move |cancel| {
                clearance::measure(
                    [&bodies[0], &bodies[1]],
                    prepared.each_ref().map(Option::as_deref),
                    frame,
                    &cancel,
                )
            }));
        }
        self.digest = Some(digest);
        self.checked_revision = editor.revision;
        self.picks.push(hit);
        Ok(())
    }

    pub(super) fn toolbar(
        &mut self,
        ui: &mut egui::Ui,
        editor: &mut Editor,
        stack_references: bool,
    ) -> bool {
        let result = self.result.as_ref().map(|value| label(ui.ctx(), value));
        let names = self
            .picks
            .iter()
            .map(|hit| {
                editor
                    .graph
                    .as_ref()
                    .and_then(|graph| graph.names.get(&hit.body))
                    .cloned()
                    .unwrap_or_else(|| hit.body.to_string())
            })
            .collect::<Vec<_>>()
            .join("  ↔  ");
        let (guidance, color) = if let Some(error) = &self.error {
            (error.clone(), theme::WARNING.color())
        } else if let Some((result, color)) = &result {
            (result.clone(), *color)
        } else if self.job.is_some() {
            ui.ctx().request_repaint_after(Duration::from_millis(50));
            (
                "Checking collision shapes…".into(),
                theme::SECONDARY.color(),
            )
        } else {
            let instruction = if self.picks.is_empty() {
                "Pick the first Solid"
            } else {
                "Pick the second Solid"
            };
            (instruction.into(), theme::TEXT.color())
        };
        let (_, (reset, done)) = egui::containers::Sides::new()
            .height(32.)
            .spacing(10.)
            .shrink_left()
            .truncate()
            .show(
                ui,
                |ui| {
                    ui.strong("Clearance");
                    ui.separator();
                    ui.add(
                        egui::Label::new(egui::RichText::new(&guidance).color(color)).truncate(),
                    )
                    .on_hover_text(&guidance);
                    if !stack_references && !names.is_empty() {
                        ui.separator();
                        reference_label(ui, &names);
                    }
                },
                |ui| {
                    let done =
                        widgets::action(ui, "Done", widgets::Action::Ordinary, true).clicked();
                    let reset = !self.picks.is_empty()
                        && widgets::action(ui, "Reset", widgets::Action::Ordinary, true).clicked();
                    if let Some((result, _)) = &result
                        && widgets::button::toolbar_icon(
                            ui,
                            Icon::Duplicate,
                            "Copy measurement",
                            "Copy the displayed measurement.",
                            None,
                            true,
                        )
                        .clicked()
                    {
                        ui.ctx().copy_text(result.clone());
                    }
                    if widgets::button::toolbar_icon(
                        ui,
                        Icon::Focus,
                        "Frame all parts",
                        "Fit the assembly while keeping the selected Solids.",
                        None,
                        true,
                    )
                    .clicked()
                    {
                        viewport::fit_all(editor);
                    }
                    (reset, done)
                },
            );
        if stack_references && !done {
            reference_label(ui, &names);
        }
        if reset {
            *self = Self::default();
        }
        done
    }

    pub(super) fn indicators(&self, ui: &egui::Ui, editor: &Editor) {
        let project = |point| crate::workbench::spatial::project(editor, DVec3::from_array(point));
        let painter = ui.painter().with_clip_rect(editor.canvas);
        if let Some(result) = &self.result {
            let (_, color) = label(ui.ctx(), result);
            let stroke = egui::Stroke::new(2., color);
            match result {
                Outcome::Separated { witnesses_m, .. } => {
                    if let [Some(a), Some(b)] = witnesses_m.map(project) {
                        painter.line_segment([a, b], stroke);
                        painter.circle(a, 4., theme::SURFACE.color(), stroke);
                        painter.circle(b, 4., theme::SURFACE.color(), stroke);
                    }
                }
                Outcome::Contact { witnesses_m } => {
                    if let Some(point) = project(witnesses_m[0]) {
                        painter.circle(point, 6., theme::SURFACE.color(), stroke);
                    }
                }
                Outcome::Interference { centre_m, .. } => {
                    if let Some(point) = project(*centre_m) {
                        painter.circle_filled(point, 8., theme::SURFACE.color());
                        painter.line_segment(
                            [point - egui::vec2(4., 4.), point + egui::vec2(4., 4.)],
                            stroke,
                        );
                        painter.line_segment(
                            [point - egui::vec2(4., -4.), point + egui::vec2(4., -4.)],
                            stroke,
                        );
                    }
                }
            }
        } else {
            for (index, hit) in self.picks.iter().enumerate() {
                if let Some(point) = project(hit.position) {
                    painter.circle_filled(point, 9., theme::SURFACE.color());
                    painter.circle_stroke(point, 9., egui::Stroke::new(1.5, theme::ACCENT.color()));
                    painter.text(
                        point,
                        egui::Align2::CENTER_CENTER,
                        index + 1,
                        egui::FontId::proportional(11.),
                        theme::ACCENT.color(),
                    );
                }
            }
        }
    }
}

fn reference_label(ui: &mut egui::Ui, names: &str) {
    ui.add(egui::Label::new(egui::RichText::new(names).weak()).truncate())
        .on_hover_text(names);
}

fn label(ctx: &egui::Context, result: &Outcome) -> (String, egui::Color32) {
    match result {
        Outcome::Separated { minimum_m, .. } => (
            format!("Minimum {}", quantity::display_length(ctx, *minimum_m)),
            theme::ACCENT.color(),
        ),
        Outcome::Contact { .. } => ("In contact".into(), theme::SUCCESS.color()),
        Outcome::Interference { depth_m, .. } => (
            format!(
                "Penetration · {} mm",
                quantity::compact(*depth_m * 1000., 3)
            ),
            theme::ERROR.color(),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use phoxal::model::identity::ObjectId;

    #[test]
    fn duplicate_picks_keep_the_first_solid_and_a_source_edit_clears_the_pair() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("component.xml");
        std::fs::write(
            &path,
            r#"<component schema="1" uid="uid://mmjljon26etxb7l5y4yhc2n7um">
  <solid id="left" geometry="box" size="0.04 0.04 0.04" position="-0.08 0 0"/>
  <solid id="right" geometry="box" size="0.04 0.04 0.04" position="0.08 0 0"/>
  <primary body="left"/>
</component>"#,
        )
        .unwrap();
        let mut editor = Editor::testing(crate::documents::DocumentSession::open(path).unwrap());
        editor.canvas = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(920., 640.));
        editor.view.orthographic = true;
        editor.view.pitch = std::f32::consts::FRAC_PI_2;
        editor.view.distance = 1.;
        let cursor = crate::workbench::spatial::project(&editor, DVec3::new(-0.08, 0., 0.02))
            .expect("project the center of the first Solid");
        let original = editor.document().unwrap().digest();
        let mut clearance = State::default();
        clearance.pick(&editor, cursor);
        assert_eq!(clearance.picks[0].body.to_string(), "left");
        clearance.pick(&editor, cursor);
        assert_eq!(clearance.picks.len(), 1);
        assert_eq!(
            clearance.error.as_deref(),
            Some("Pick a different Solid for the second reference.")
        );
        assert_eq!(editor.document().unwrap().digest(), original);

        editor
            .apply(&[crate::source::Edit::SetPose {
                id: ObjectId::new("right").unwrap(),
                pose: crate::source::Pose {
                    position: [0.09, 0., 0.],
                    ..Default::default()
                },
            }])
            .unwrap();
        clearance.poll(&editor);
        assert!(clearance.picks.is_empty());
        assert!(clearance.result.is_none());
        assert_eq!(
            clearance.error.as_deref(),
            Some("Geometry changed. Pick two Solids again.")
        );
    }
}
