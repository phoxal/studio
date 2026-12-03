//! Selection and feedback for Studio's Create Profile from Paths action.
use super::{egui, theme};
use crate::source::{CadContour, SketchPath};
use phoxal_geometry::sketch::{OutlineError, join_paths};
use std::collections::BTreeSet;

#[derive(Default)]
pub(super) struct Session {
    selected: BTreeSet<usize>,
    candidate: Option<Result<CadContour, OutlineError>>,
}

impl Session {
    pub(super) fn ready(&self) -> bool {
        self.candidate.as_ref().is_some_and(Result::is_ok)
    }

    pub(super) fn contains(&self, index: usize) -> bool {
        self.selected.contains(&index)
    }

    pub(super) fn toggle(
        &mut self,
        index: usize,
        authored: impl Fn(usize) -> Result<SketchPath, String>,
    ) {
        if !self.selected.remove(&index) {
            self.selected.insert(index);
        }
        self.candidate = (!self.selected.is_empty()).then(|| {
            let paths = self
                .selected
                .iter()
                .map(|&index| authored(index))
                .collect::<Result<Vec<_>, _>>()
                .map_err(|_| OutlineError::InvalidSegment)?;
            join_paths(&paths)
        });
    }

    pub(super) fn take(self) -> Option<(CadContour, BTreeSet<usize>)> {
        Some((self.candidate?.ok()?, self.selected))
    }

    pub(super) fn show_status(&self, ui: &mut egui::Ui) {
        match &self.candidate {
            Some(Ok(_)) => {
                ui.colored_label(theme::ACCENT.color(), "Closed profile ready");
            }
            Some(Err(OutlineError::Open)) => {
                ui.weak("Select paths that close the outline. Cancel to draw a missing path.");
            }
            Some(Err(error)) => {
                ui.colored_label(theme::WARNING.color(), error.message());
            }
            None => {
                ui.label("Select paths that meet at their ends.");
            }
        }
    }
}
