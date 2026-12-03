//! Round-trippable Solid appearance for CLI edits and inspection.

use crate::source::{Geometry, Solid, SolidAppearance};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(in crate::studio_session) enum Appearance {
    /// Color and opacity for a modeled primitive or authored CAD Solid.
    SurfaceColor {
        /// Red, green, blue and opacity. Each channel is between 0 and 1.
        rgba_srgb: [f64; 4],
    },
    /// Use the colors and opacity from a directly imported STEP or GLB file.
    ImportedColors,
    /// Replace the imported RGB color and keep the file's opacity.
    ImportedColorOverride {
        /// Red, green and blue. Each channel is between 0 and 1.
        rgb_srgb: [f64; 3],
    },
}

impl From<Appearance> for SolidAppearance {
    fn from(appearance: Appearance) -> Self {
        match appearance {
            Appearance::SurfaceColor { rgba_srgb } => Self::SurfaceColor(rgba_srgb),
            Appearance::ImportedColors => Self::ImportedColors,
            Appearance::ImportedColorOverride { rgb_srgb } => Self::ImportedColorOverride(rgb_srgb),
        }
    }
}

impl From<&Solid> for Appearance {
    fn from(solid: &Solid) -> Self {
        if matches!(solid.geometry, Geometry::Imported { .. }) {
            solid
                .visual
                .import_color
                .map_or(Self::ImportedColors, |rgb_srgb| {
                    Self::ImportedColorOverride { rgb_srgb }
                })
        } else {
            Self::SurfaceColor {
                rgba_srgb: solid.visual.color,
            }
        }
    }
}
