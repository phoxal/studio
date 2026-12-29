//! Persist the user's split tree. A detached or unavailable view temporarily
//! cedes its space to its sibling without losing its place or split ratio.
use super::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Serialize, Deserialize)]
pub(crate) enum Layout {
    View(String),
    Split {
        across: bool,
        fraction: f32,
        first: Box<Layout>,
        second: Box<Layout>,
    },
}

#[derive(Clone, Copy)]
pub(super) enum Drop {
    Swap,
    Edge { across: bool, before: bool },
}

impl Layout {
    pub fn split(across: bool, fraction: f32, a: Self, b: Self) -> Self {
        Self::Split {
            across,
            fraction,
            first: Box::new(a),
            second: Box::new(b),
        }
    }
    pub fn grid(ids: &[String], across: bool) -> Self {
        if ids.len() <= 1 {
            return Self::View(ids.first().cloned().unwrap_or_default());
        }
        let mid = ids.len().div_ceil(2);
        Self::split(
            across,
            0.5,
            Self::grid(&ids[..mid], !across),
            Self::grid(&ids[mid..], !across),
        )
    }
    pub fn ids(&self, ids: &mut Vec<String>) {
        match self {
            Self::View(id) => {
                if !id.is_empty() {
                    ids.push(id.clone())
                }
            }
            Self::Split { first, second, .. } => {
                first.ids(ids);
                second.ids(ids);
            }
        }
    }
    pub fn has(&self, id: &str) -> bool {
        match self {
            Self::View(key) => key == id,
            Self::Split { first, second, .. } => first.has(id) || second.has(id),
        }
    }
    pub fn add(&mut self, id: String) {
        if self.has(&id) {
            return;
        }
        let mut ids = Vec::new();
        self.ids(&mut ids);
        if ids.is_empty() {
            *self = Self::View(id);
            return;
        }
        // Split a shallow leaf to avoid an ever narrower stack of panels.
        let mut best = (usize::MAX, String::new());
        self.shallowest(0, &mut best);
        self.insert(&best.1, id, best.0.is_multiple_of(2), false);
    }
    fn shallowest(&self, depth: usize, best: &mut (usize, String)) {
        match self {
            Self::View(key) => {
                if depth <= best.0 {
                    *best = (depth, key.clone());
                }
            }
            Self::Split { first, second, .. } => {
                first.shallowest(depth + 1, best);
                second.shallowest(depth + 1, best);
            }
        }
    }
    fn insert(&mut self, target: &str, id: String, across: bool, before: bool) {
        match self {
            Self::View(key) if key == target => {
                let (mut a, mut b) = (self.clone(), Self::View(id));
                if before {
                    std::mem::swap(&mut a, &mut b);
                }
                *self = Self::split(across, 0.5, a, b);
            }
            Self::View(_) => (),
            Self::Split { first, second, .. } => {
                if first.has(target) {
                    first.insert(target, id, across, before)
                } else {
                    second.insert(target, id, across, before)
                }
            }
        }
    }
    pub fn remove(&mut self, id: &str) {
        match self {
            Self::View(key) => {
                if key == id {
                    key.clear();
                }
            }
            Self::Split { first, second, .. } => {
                first.remove(id);
                second.remove(id);
                if first.has("") {
                    *self = *second.clone();
                } else if second.has("") {
                    *self = *first.clone();
                }
            }
        }
    }
    pub(super) fn relocate(&mut self, source: &str, target: &str, drop: Drop) {
        if source == target || !self.has(source) || !self.has(target) {
            return;
        }
        match drop {
            Drop::Swap => self.swap(source, target),
            Drop::Edge { across, before } => {
                self.remove(source);
                self.insert(target, source.into(), across, before);
            }
        }
    }
    fn swap(&mut self, a: &str, b: &str) {
        match self {
            Self::View(key) => {
                if key == a {
                    *key = b.into();
                } else if key == b {
                    *key = a.into();
                }
            }
            Self::Split { first, second, .. } => {
                first.swap(a, b);
                second.swap(a, b);
            }
        }
    }

    fn visible(&self, show: &impl Fn(&str) -> bool) -> bool {
        match self {
            Self::View(key) => show(key),
            Self::Split { first, second, .. } => first.visible(show) || second.visible(show),
        }
    }

    fn first_id(&self) -> &str {
        match self {
            Self::View(id) => id,
            Self::Split { first, .. } => first.first_id(),
        }
    }
    fn last_id(&self) -> &str {
        match self {
            Self::View(id) => id,
            Self::Split { second, .. } => second.last_id(),
        }
    }
    pub fn arrange(
        &mut self,
        ui: &mut egui::Ui,
        rect: egui::Rect,
        show: &impl Fn(&str) -> bool,
        views: &mut Vec<(String, egui::Rect)>,
    ) {
        match self {
            Self::View(key) => {
                if show(key) {
                    views.push((key.clone(), rect))
                }
            }
            Self::Split {
                fraction,
                across,
                first,
                second,
            } => {
                if !first.visible(show) {
                    return second.arrange(ui, rect, show, views);
                }
                if !second.visible(show) {
                    return first.arrange(ui, rect, show, views);
                }
                let axis = usize::from(!*across);
                let length = rect.size()[axis];
                let min = if *across { 200. } else { 124. };
                let bound = (min / length).min(0.5);
                let boundary = rect.min[axis] + length * fraction.clamp(bound, 1. - bound);
                let mut grip = rect;
                grip.min[axis] = boundary - 3.;
                grip.max[axis] = boundary + 3.;
                let response = ui
                    .interact(
                        grip,
                        ui.make_persistent_id(("divider", first.first_id(), second.last_id())),
                        egui::Sense::click_and_drag(),
                    )
                    .on_hover_and_drag_cursor(if *across {
                        egui::CursorIcon::ResizeHorizontal
                    } else {
                        egui::CursorIcon::ResizeVertical
                    });
                if response.double_clicked() {
                    *fraction = 0.5;
                }
                if response.dragged()
                    && let Some(p) = response.interact_pointer_pos()
                {
                    *fraction = ((p[axis] - rect.min[axis]) / length).clamp(bound, 1. - bound);
                }
                let hot = response.hovered() || response.dragged();
                ui.painter().rect_filled(grip, 0, theme::CANVAS.color());
                let mut bar = grip;
                bar.min[1 - axis] = grip.center()[1 - axis] - 16.;
                bar.max[1 - axis] = grip.center()[1 - axis] + 16.;
                ui.painter().rect_filled(
                    bar.shrink(1.5),
                    2,
                    if hot {
                        theme::ACCENT.color()
                    } else {
                        theme::DIVIDER.color()
                    },
                );
                let (mut a, mut b) = (rect, rect);
                a.max[axis] = grip.min[axis];
                b.min[axis] = grip.max[axis];
                first.arrange(ui, a, show, views);
                second.arrange(ui, b, show, views);
            }
        }
    }
}

pub(super) fn destination(rect: egui::Rect, p: egui::Pos2) -> (Drop, egui::Rect) {
    let delta = (p - rect.center()) / rect.size();
    let across = delta.x.abs() > delta.y.abs();
    let axis = usize::from(!across);
    if delta[axis].abs() < 0.26 {
        return (Drop::Swap, rect);
    }
    let before = delta[axis] < 0.;
    let mut hint = rect;
    if before {
        hint.max[axis] = rect.center()[axis]
    } else {
        hint.min[axis] = rect.center()[axis]
    }
    (Drop::Edge { across, before }, hint)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn move_world_beside_three_plots_and_round_trip() {
        let mut tree = Layout::View("world".into());
        for id in ["a", "b", "c", "a"] {
            tree.add(id.into());
        }
        tree.relocate(
            "world",
            "a",
            Drop::Edge {
                across: false,
                before: false,
            },
        );
        tree.relocate("b", "c", Drop::Swap);
        let saved = serde_json::to_string(&tree).unwrap();
        let mut tree: Layout = serde_json::from_str(&saved).unwrap();
        let mut ids = vec![];
        tree.ids(&mut ids);
        assert!(ids.windows(2).any(|p| p == ["a", "world"]));
        ids.sort();
        assert_eq!(ids, ["a", "b", "c", "world"]);
        for id in ids {
            tree.remove(&id);
        }
        tree.add("b".into());
        assert!(matches!(tree,Layout::View(k) if k=="b"));
    }
}
