use super::{Editor, Pose, egui, profile_fields::fits, theme, viewport_plane};
use crate::{
    source::SketchConstructionLine,
    viewport::measurement::{Pending, Witness, capture_reference},
};
use bevy::math::{DQuat, DVec3};

#[derive(Default)]
pub(super) struct Capture {
    first: Option<Witness>,
    pending: Option<Pending>,
    error: Option<String>,
}

impl Capture {
    pub(super) fn pick(&mut self, editor: &Editor, pointer: egui::Pos2) {
        if self.pending.is_some() {
            return;
        }
        self.error = None;
        match capture_reference(editor, pointer) {
            Ok(pending) => self.pending = Some(pending),
            Err(error) => self.error = Some(error),
        }
    }

    pub(super) fn advance(&mut self, editor: &Editor, frame: Pose) -> Option<[[f64; 2]; 2]> {
        let result = self.pending.as_mut()?.poll(editor)?;
        self.pending = None;
        if self
            .first
            .as_ref()
            .is_some_and(|point| !point.is_current(editor))
        {
            self.first = None;
            self.error = Some("The reference changed. Choose both points again.".into());
            return None;
        }
        let point = match result {
            Ok(point) => point,
            Err(error) => {
                self.error = Some(error);
                return None;
            }
        };
        let end = on_plane(frame, point.position);
        if !fits(end) {
            self.error = Some("Choose a point within ±1,000 m of the Sketch origin.".into());
            return None;
        }
        let Some(first) = &self.first else {
            self.first = Some(point);
            return None;
        };
        let start = on_plane(frame, first.position);
        if !fits(start) {
            self.first = None;
            self.error = Some(
                "The first point is outside the Sketch range. Choose both points again.".into(),
            );
            return None;
        }
        if !SketchConstructionLine::has_valid_length(start, end) {
            self.error =
                Some("Choose a second point that projects at least 1 µm from the first.".into());
            return None;
        }
        Some([start, end])
    }

    pub(super) fn pending(&self) -> bool {
        self.pending.is_some()
    }

    pub(super) fn started(&self) -> bool {
        self.first.is_some() || self.pending()
    }

    pub(super) fn show(&self, ui: &mut egui::Ui) {
        if self.pending() {
            super::task_progress(ui, "Finding the exact point…");
        } else {
            ui.label(if self.first.is_some() {
                "Pick the second point on a reference."
            } else {
                "Pick the first point on a reference."
            });
        }
        if let Some(error) = &self.error {
            ui.colored_label(theme::ERROR.color(), error);
        }
    }

    pub(super) fn paint(&self, ui: &egui::Ui, editor: &Editor, frame: Pose) {
        if let Some(first) = &self.first
            && let Some(point) =
                viewport_plane::project(editor, frame, on_plane(frame, first.position))
        {
            let painter = ui.painter_at(editor.canvas);
            let accent = theme::ACCENT.color();
            painter.circle_filled(point, 3.5, accent);
            painter.circle_stroke(point, 7., egui::Stroke::new(1.5, accent));
        }
    }
}

fn on_plane(frame: Pose, position: [f64; 3]) -> [f64; 2] {
    let delta = DVec3::from_array(position) - DVec3::from_array(frame.position);
    let local = DQuat::from_array(frame.rotation).conjugate() * delta;
    [local.x, local.y]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn projects_reference_points_into_the_rotated_sketch_frame() {
        let frame = Pose {
            position: [0.2, 0.1, 0.3],
            rotation: DQuat::from_rotation_y(std::f64::consts::FRAC_PI_2).to_array(),
        };
        let [x, y] = on_plane(frame, [0.25, 0.09, 0.26]);
        assert!((x - 0.04).abs() < 1e-12);
        assert!((y + 0.01).abs() < 1e-12);
    }
}
