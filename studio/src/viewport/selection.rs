//! Highlights attached to the visible model surfaces in the engineering view.

use std::collections::{BTreeMap, BTreeSet};

use bevy::{
    color::{LinearRgba, Mix, Oklaba, color_difference::EuclideanDistance},
    prelude::*,
};
use bevy_egui::egui;
use phoxal::model::identity::ObjectId;

use super::{
    ProjectedBody, ProjectionCache, cad_edges, displayed_selection, palette, runtime, surface_among,
};
use crate::workbench::design_setting_geometry::{self, BodyRole};
use crate::{app::Editor, assembly::Address};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Style {
    #[default]
    Original,
    Hovered,
    Selected,
    Outlined,
    SettingFocus,
    SettingCandidate,
    SettingContext,
}

#[derive(Component)]
pub(crate) struct SurfaceMaterial {
    pub(super) original: Handle<StandardMaterial>,
    style: Style,
}

impl SurfaceMaterial {
    pub(super) fn new(original: Handle<StandardMaterial>) -> Self {
        Self {
            original,
            style: Style::Original,
        }
    }

    pub(super) fn outlined(&self) -> bool {
        self.style == Style::Outlined
    }
}

#[derive(PartialEq)]
struct HoverKey {
    revision: u64,
    origin: Vec3,
    direction: Vec3,
}

enum HoverTarget {
    Solid(Address),
    Owner(ObjectId),
}

#[derive(Default)]
pub(crate) struct Hover {
    key: Option<HoverKey>,
    target: Option<HoverTarget>,
}

impl Hover {
    fn update(&mut self, editor: &Editor, cache: &ProjectionCache) -> Option<&HoverTarget> {
        let Some(pointer) = editor
            .viewport_hover
            .filter(|at| editor.canvas.contains(*at))
        else {
            self.key = None;
            self.target = None;
            return None;
        };
        let (origin, direction) = editor.view.ray(editor.canvas, pointer);
        let key = HoverKey {
            revision: editor.revision,
            origin,
            direction,
        };
        if self.key.as_ref() != Some(&key) {
            self.key = Some(key);
            self.target = surface_among(editor, pointer, &cache.bodies).map(|hit| {
                if runtime(editor) {
                    HoverTarget::Solid(hit.body)
                } else {
                    HoverTarget::Owner(hit.id)
                }
            });
        }
        self.target.as_ref()
    }
}

/// Give hover to the ordinary canvas only after its controls have had a chance to own the input.
pub(crate) fn pointer(response: &egui::Response, input_allowed: bool) -> Option<egui::Pos2> {
    if input_allowed && !response.dragged() && !response.ctx.input(|input| input.pointer.any_down())
    {
        response.hover_pos()
    } else {
        None
    }
}

pub(crate) fn update(
    editor: Res<Editor>,
    cache: Res<ProjectionCache>,
    mut hover: Local<Hover>,
    outlines: Query<&ProjectedBody, With<cad_edges::Outline>>,
    mut surfaces: Query<(
        &ProjectedBody,
        &mut SurfaceMaterial,
        &mut MeshMaterial3d<StandardMaterial>,
    )>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    if cache.revision != Some(editor.revision) {
        return;
    }
    let hovered = hover.update(&editor, &cache);
    let appearance_target = crate::construction::appearance_target(&editor);
    let outlined: BTreeSet<_> = if cad_edges::enabled(&editor) {
        outlines.iter().map(|body| &body.0).collect()
    } else {
        BTreeSet::new()
    };
    let mut styles = BTreeMap::new();
    for body in &cache.bodies {
        if body.address.scope == editor.occurrence
            && appearance_target == Some(&body.address.object)
        {
            // The selected Solid's RGB preview should show its material without the selection fill.
            continue;
        }
        let selected = displayed_selection(&editor, body)
            || (!runtime(&editor)
                && crate::workbench::spatial::highlighted(&editor, &body.address));
        let style = if let Some(role) = design_setting_geometry::body_role(&editor, &body.address) {
            match role {
                BodyRole::Focused => Style::SettingFocus,
                BodyRole::Eligible => Style::SettingCandidate,
                BodyRole::Context => Style::SettingContext,
            }
        } else if selected {
            if outlined.contains(&body.address) {
                Style::Outlined
            } else {
                Style::Selected
            }
        } else if hovered.is_some_and(|target| match target {
            HoverTarget::Solid(address) => address == &body.address,
            HoverTarget::Owner(id) => id == &body.selection,
        }) {
            Style::Hovered
        } else {
            continue;
        };
        styles.insert(&body.address, style);
    }
    for (body, mut surface, mut material) in &mut surfaces {
        let style = styles.get(&body.0).copied().unwrap_or_default();
        if surface.style == style {
            continue;
        }
        if matches!(style, Style::Original | Style::Outlined) {
            material.0 = surface.original.clone();
        } else {
            let Some(original) = materials.get(&surface.original) else {
                continue;
            };
            let highlighted = tint(original, style);
            material.0 = materials.add(highlighted);
        }
        surface.style = style;
    }
}

fn tint(original: &StandardMaterial, style: Style) -> StandardMaterial {
    let (colour, weight) = match style {
        Style::Selected => (palette::SELECTION, 0.36),
        Style::Hovered => (palette::SELECTION, 0.13),
        Style::Original | Style::Outlined => (palette::SELECTION, 0.),
        Style::SettingFocus => (palette::SELECTION_ICE, 0.65),
        Style::SettingCandidate => (palette::SELECTION, 0.62),
        Style::SettingContext => ([0.10, 0.115, 0.14], 0.84),
    };
    let base = original.base_color.to_linear();
    let tone = |[red, green, blue]: [f32; 3]| LinearRgba::new(red, green, blue, base.alpha);
    let mut color = base.mix(&tone(colour), weight);
    if style == Style::Selected && base.blue > base.red + 0.04 && base.blue >= 0.8 * base.green {
        // Blue and cyan surfaces can already be close to the ordinary accent. Choose a
        // visibly lighter or darker blue for those selections without changing hover.
        const MIN_DISTANCE_SQUARED: f32 = 0.11 * 0.11;
        let base_lab = Oklaba::from(base);
        let distance = |color: LinearRgba| base_lab.distance_squared(&Oklaba::from(color));
        if distance(color) < MIN_DISTANCE_SQUARED {
            let light = tone(palette::SELECTION_ICE);
            let dark = tone(palette::SELECTION_DEEP);
            let contrasting = if distance(light) > distance(dark) {
                light
            } else {
                dark
            };
            color = base.mix(&contrasting, 0.58);
            if distance(color) < MIN_DISTANCE_SQUARED {
                color = contrasting;
            }
        }
    }
    color.alpha = base.alpha;
    StandardMaterial {
        base_color: color.into(),
        ..original.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn engineering_tint_preserves_original_color_alpha_and_emission() {
        let original = StandardMaterial {
            base_color: Color::srgba(0.4, 0.3, 0.2, 0.5),
            emissive: LinearRgba::new(0.04, 0.05, 0.06, 1.),
            alpha_mode: AlphaMode::Blend,
            ..Default::default()
        };
        let hovered = tint(&original, Style::Hovered);
        let selected = tint(&original, Style::Selected);
        assert_eq!(original.base_color, Color::srgba(0.4, 0.3, 0.2, 0.5));
        assert!(selected.base_color.to_linear().blue > hovered.base_color.to_linear().blue);
        for highlight in [hovered, selected] {
            assert_eq!(highlight.base_color.to_linear().alpha, 0.5);
            assert_eq!(highlight.alpha_mode, AlphaMode::Blend);
            assert_eq!(highlight.emissive, original.emissive);
        }
    }

    #[test]
    fn selected_blue_stays_distinct_from_its_authored_color_and_hover() {
        let [red, green, blue] = palette::SELECTION;
        for color in [
            Color::srgb(0.30, 0.53, 0.70),
            Color::linear_rgb(red, green, blue),
            Color::srgb(0.30, 0.68, 0.78),
        ] {
            let original = StandardMaterial {
                base_color: color,
                ..Default::default()
            };
            let base = Oklaba::from(color);
            let selected = Oklaba::from(tint(&original, Style::Selected).base_color);
            let hovered = Oklaba::from(tint(&original, Style::Hovered).base_color);
            assert!(base.distance_squared(&selected) >= 0.11 * 0.11, "{color:?}");
            assert!(base.distance_squared(&hovered) < 0.05 * 0.05, "{color:?}");
            assert!(
                hovered.distance_squared(&selected) >= 0.07 * 0.07,
                "{color:?}"
            );
            assert_eq!(original.base_color, color);
        }
    }
}
