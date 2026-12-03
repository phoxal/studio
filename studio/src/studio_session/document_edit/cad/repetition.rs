//! Append a native pattern or mirrored copy through an ordered Project edit.

use super::{Plane, parameter_values, target};
use crate::source::{
    CadAngle, CadAxis, CadLength, CadPatternDirection, CadRepetition, Edit, SourceDocument,
};
use phoxal::model::identity::ObjectId;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Copy an earlier hole or Boolean operation within an editable CAD Solid.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(in crate::studio_session) struct Repetition {
    /// The CAD Solid's local ID in the owning integrated Component.
    solid: String,
    /// The new Solid-local feature ID.
    feature: String,
    /// ID of an earlier active hole or Boolean Sketch operation in this Solid.
    source: String,
    placement: Placement,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Placement {
    Mirror {
        /// Solid-local plane to reflect across.
        plane: Plane,
        /// Signed length along the plane normal. Defaults to zero.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        offset: Option<String>,
    },
    LinearPattern {
        /// Solid-local axis. The sign of spacing determines direction.
        axis: PatternAxis,
        /// Total positions, including the original.
        #[schemars(range(min = CadRepetition::MIN_COUNT, max = CadRepetition::MAX_COUNT))]
        count: u64,
        /// Signed length or CAD expression between adjacent positions, such as `pitch` or `-20 mm`.
        spacing: String,
        /// Optional perpendicular direction. Both counts multiply to at most 64 total positions.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        second: Option<LinearDirection>,
    },
    CircularPattern {
        /// Solid-local axis for the rotation through the center.
        axis: PatternAxis,
        /// Total positions, including the original.
        #[schemars(range(min = CadRepetition::MIN_COUNT, max = CadRepetition::MAX_COUNT))]
        count: u64,
        /// Solid-local XYZ in metres. Defaults to the Solid origin.
        #[serde(default)]
        center_m: [f64; 3],
        /// Signed nonzero sweep in degrees, up to 360 in either direction.
        sweep_deg: f64,
    },
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct LinearDirection {
    axis: PatternAxis,
    /// Positions in this direction, including the first row.
    #[schemars(range(min = CadRepetition::MIN_COUNT, max = CadRepetition::MAX_COUNT))]
    count: u64,
    /// Signed length or CAD expression between adjacent rows.
    spacing: String,
}

impl LinearDirection {
    fn authored(self, values: &BTreeMap<String, f64>) -> Result<CadPatternDirection, String> {
        Ok(CadPatternDirection {
            axis: self.axis.into(),
            count: total_positions(self.count)?,
            spacing: CadLength::parse_expression(&self.spacing, values)
                .map_err(|error| format!("Second spacing: {error}"))?,
        })
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
enum PatternAxis {
    X,
    Y,
    Z,
}

impl From<PatternAxis> for CadAxis {
    fn from(axis: PatternAxis) -> Self {
        match axis {
            PatternAxis::X => Self::X,
            PatternAxis::Y => Self::Y,
            PatternAxis::Z => Self::Z,
        }
    }
}

impl Repetition {
    pub(in crate::studio_session) fn into_edit(
        self,
        document: &SourceDocument,
    ) -> Result<Edit, String> {
        let solid = ObjectId::new(self.solid).map_err(|error| error.to_string())?;
        let feature = ObjectId::new(self.feature).map_err(|error| error.to_string())?;
        let source = ObjectId::new(self.source).map_err(|error| error.to_string())?;
        let (_, cad) = target(document, &solid)?;
        let placement = self
            .placement
            .authored(&parameter_values(document, cad))
            .map_err(|error| format!("CAD feature '{feature}': {error}"))?;
        Ok(Edit::AddCadRepetition {
            solid,
            feature,
            source,
            placement,
        })
    }
}

impl Placement {
    fn authored(self, values: &BTreeMap<String, f64>) -> Result<CadRepetition, String> {
        Ok(match self {
            Self::Mirror { plane, offset } => CadRepetition::Mirror {
                plane: plane.into(),
                offset: CadLength::parse_expression(offset.as_deref().unwrap_or("0 mm"), values)
                    .map_err(|error| format!("Plane offset: {error}"))?,
            },
            Self::LinearPattern {
                axis,
                count,
                spacing,
                second,
            } => CadRepetition::Linear {
                axis: axis.into(),
                count: total_positions(count)?,
                spacing: CadLength::parse_expression(&spacing, values)
                    .map_err(|error| format!("Pattern spacing: {error}"))?,
                second: second
                    .map(|direction| direction.authored(values))
                    .transpose()?,
            },
            Self::CircularPattern {
                axis,
                count,
                center_m,
                sweep_deg,
            } => CadRepetition::Circular {
                axis: axis.into(),
                count: total_positions(count)?,
                center: center_m,
                angle: CadAngle::literal_signed_degrees(sweep_deg)
                    .ok_or("Use a nonzero sweep between -360 and 360 degrees.")?,
            },
        })
    }
}

fn total_positions(count: u64) -> Result<u8, String> {
    let minimum = CadRepetition::MIN_COUNT;
    let maximum = CadRepetition::MAX_COUNT;
    if !(u64::from(minimum)..=u64::from(maximum)).contains(&count) {
        return Err(format!(
            "Use {minimum} to {maximum} positions including the original."
        ));
    }
    Ok(count as u8)
}
