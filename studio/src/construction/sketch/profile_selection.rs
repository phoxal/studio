//! Pick the displayed region of an authored Sketch without editing its geometry.
use super::{linked, outline, paint_projected_outline, section, theme, viewport_plane};
use crate::{
    app::Editor,
    source::{ComponentSketch, Pose, SketchProfile, SourceDocument},
};
use bevy_egui::egui;
use phoxal::model::identity::InstanceId;
use phoxal_geometry::sketch::Boundary;
use std::sync::{Arc, Weak};

pub(crate) struct Selection {
    document: Weak<SourceDocument>,
    occurrence: Vec<InstanceId>,
    key: linked::ProfileKey,
}

pub(super) fn select(editor: &mut Editor, document: &Arc<SourceDocument>, key: linked::ProfileKey) {
    editor.construction.sketch_profile = Some(Selection {
        document: Arc::downgrade(document),
        occurrence: editor.occurrence.clone(),
        key,
    });
}

pub(super) fn current<'a>(
    editor: &'a Editor,
    document: &Arc<SourceDocument>,
) -> Option<&'a linked::ProfileKey> {
    let selection = editor.construction.sketch_profile.as_ref()?;
    (editor.selected() == Some(&selection.key.sketch)
        && selection.occurrence == editor.occurrence
        && selection
            .document
            .upgrade()
            .is_some_and(|source| Arc::ptr_eq(&source, document)))
    .then_some(&selection.key)
}

pub(super) enum Pick {
    None,
    Overlap,
    Profile(linked::ProfileKey),
}

pub(super) fn paint<'a>(
    editor: &Editor,
    response: &egui::Response,
    profiles: impl Iterator<Item = (&'a ComponentSketch, &'a SketchProfile, Pose)>,
    selected: Option<&linked::ProfileKey>,
    picking: bool,
    allow_shift: bool,
    painter: &egui::Painter,
) -> Pick {
    let pointer = response
        .hover_pos()
        .filter(|_| picking && !response.dragged());
    let mut hits = Vec::new();
    let mut highlighted = Vec::new();
    for (sketch, profile, frame) in profiles {
        let region = Region::from_profile(profile);
        let selected =
            selected.is_some_and(|key| key.sketch == sketch.id && key.profile == profile.id);
        let hovered = pointer
            .and_then(|pointer| viewport_plane::unproject(editor, frame, pointer))
            .is_some_and(|point| region.contains(point));
        if hovered {
            hits.push((sketch, profile));
        }
        if hovered || selected {
            highlighted.push((frame, region, selected, hovered.then(|| hits.len() - 1)));
        } else {
            region.paint(painter, editor, frame, false);
        }
    }

    let active_hit = match hits.as_slice() {
        [] => None,
        [_] => Some(0),
        [(first, _), rest @ ..] if rest.iter().all(|(sketch, _)| sketch.id == first.id) => {
            let boundaries = hits
                .iter()
                .map(|(_, profile)| Boundary::new(&profile.exterior))
                .collect::<Option<Vec<_>>>();
            boundaries.as_deref().and_then(innermost)
        }
        _ => None,
    };
    for (frame, region, selected, hit) in highlighted {
        let emphasis = selected || hit.is_some_and(|hit| Some(hit) == active_hit);
        region.paint(painter, editor, frame, emphasis);
    }

    let modifiers = crate::ui::click_modifiers(painter.ctx(), response);
    let clicked = response.clicked_by(egui::PointerButton::Primary)
        && (modifiers.is_none() || (allow_shift && modifiers == egui::Modifiers::SHIFT));
    match active_hit {
        Some(index) => {
            response
                .clone()
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            if clicked {
                let (sketch, profile) = hits[index];
                return Pick::Profile(linked::ProfileKey::new(sketch, profile));
            }
        }
        None if !hits.is_empty() => {
            response.clone().on_hover_text_at_pointer(
                "Profiles overlap here. Choose one from the operation's profile list.",
            );
            if clicked {
                return Pick::Overlap;
            }
        }
        None => {}
    }
    Pick::None
}

/// A strictly enclosed profile has priority over every enclosing hit. Crossing
/// or coincident profiles still require an explicit choice.
pub(super) fn innermost(boundaries: &[Boundary]) -> Option<usize> {
    boundaries.iter().enumerate().find_map(|(index, inner)| {
        boundaries
            .iter()
            .enumerate()
            .all(|(other, outer)| index == other || outer.contains(inner))
            .then_some(index)
    })
}

struct Region {
    link_color: Option<egui::Color32>,
    exterior: Vec<[f64; 2]>,
    cutouts: Vec<Vec<[f64; 2]>>,
}

impl Region {
    fn from_profile(profile: &SketchProfile) -> Self {
        Self {
            link_color: profile.section.as_ref().map(section::link_color),
            exterior: outline(&profile.exterior),
            cutouts: profile.cutouts.iter().map(outline).collect(),
        }
    }

    fn contains(&self, point: [f64; 2]) -> bool {
        inside_outline(&self.exterior, point)
            && !self
                .cutouts
                .iter()
                .any(|cutout| inside_outline(cutout, point))
    }

    fn paint(
        &self,
        painter: &egui::Painter,
        editor: &Editor,
        frame: crate::source::Pose,
        emphasized: bool,
    ) {
        let stroke = match (self.link_color, emphasized) {
            (Some(color), true) => egui::Stroke::new(2.8, color),
            (Some(color), false) => egui::Stroke::new(1.8, color),
            (None, true) => egui::Stroke::new(2.5, theme::ACCENT.color()),
            (None, false) => egui::Stroke::new(1.5, theme::SECONDARY.color()),
        };
        for points in std::iter::once(&self.exterior).chain(&self.cutouts) {
            paint_projected_outline(painter, editor, frame, points, stroke);
        }
    }
}

pub(in crate::construction) fn inside_outline(outline: &[[f64; 2]], [x, y]: [f64; 2]) -> bool {
    // Count crossings of the horizontal ray, including only one end of each edge.
    let mut inside = false;
    for edge in outline.windows(2) {
        let [[ax, ay], [bx, by]] = [edge[0], edge[1]];
        if (ay > y) != (by > y) && x < (bx - ax) * (y - ay) / (by - ay) + ax {
            inside = !inside;
        }
    }
    inside
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::{CadLength, CadProfile};

    fn circle(x: f64, diameter: f64) -> Boundary {
        Boundary::new(&CadProfile::Circle {
            center: [x, 0.].map(|value| CadLength::literal_metres(value).unwrap()),
            diameter: CadLength::literal_metres(diameter).unwrap(),
        })
        .unwrap()
    }

    #[test]
    fn selects_the_innermost_profile_but_leaves_crossing_regions_to_the_picker() {
        assert_eq!(
            innermost(&[circle(0., 0.1), circle(0.01, 0.02), circle(0., 0.06)]),
            Some(1)
        );
        assert_eq!(innermost(&[circle(0., 0.06), circle(0.02, 0.06)]), None);
        assert_eq!(innermost(&[circle(0., 0.06), circle(0., 0.06)]), None);
    }

    #[test]
    fn profile_selection_excludes_the_concave_notch_and_cutouts() {
        let region = Region {
            link_color: None,
            exterior: vec![
                [0., 0.],
                [0.08, 0.],
                [0.08, 0.02],
                [0.02, 0.02],
                [0.02, 0.08],
                [0., 0.08],
                [0., 0.],
            ],
            cutouts: vec![vec![
                [0.005, 0.035],
                [0.015, 0.035],
                [0.015, 0.045],
                [0.005, 0.045],
                [0.005, 0.035],
            ]],
        };
        assert!(region.contains([0.06, 0.01]));
        assert!(region.contains([0.01, 0.07]));
        assert!(!region.contains([0.04, 0.04]));
        assert!(!region.contains([0.01, 0.04]));
        assert!(!region.contains([-0.01, 0.01]));
    }
}
