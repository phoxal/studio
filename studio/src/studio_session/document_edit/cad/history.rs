//! Revision-checked edits of existing Solid-local CAD features.

use crate::source::{CadFeatureLength, Edit};
use phoxal::model::identity::ObjectId;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(in crate::studio_session) struct Feature {
    /// Integrated Component's local CAD Solid ID.
    solid: String,
    /// An existing operation in the Solid's ordered feature list.
    feature: String,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(in crate::studio_session) struct Suppression {
    solid: String,
    feature: String,
    /// Use true to suspend the operation or false to restore it.
    suppressed: bool,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(in crate::studio_session) struct Lengths {
    solid: String,
    feature: String,
    /// Only fields listed in an operation's editable lengths may be set.
    #[schemars(length(min = 1, max = 2))]
    lengths: Vec<LengthEdit>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct LengthEdit {
    field: Field,
    /// A signed or positive length expression according to the selected field.
    expression: String,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(in crate::studio_session) enum Field {
    HoleDiameter,
    BlindHoleDepth,
    ChamferDistance,
    FilletRadius,
    ShellThickness,
    ExtrusionDepth,
    PatternSpacing,
    PatternSecondSpacing,
}

impl From<Field> for CadFeatureLength {
    fn from(field: Field) -> Self {
        match field {
            Field::HoleDiameter => Self::HoleDiameter,
            Field::BlindHoleDepth => Self::BlindHoleDepth,
            Field::ChamferDistance => Self::ChamferDistance,
            Field::FilletRadius => Self::FilletRadius,
            Field::ShellThickness => Self::ShellThickness,
            Field::ExtrusionDepth => Self::ExtrusionDepth,
            Field::PatternSpacing => Self::PatternSpacing,
            Field::PatternSecondSpacing => Self::PatternSecondSpacing,
        }
    }
}

impl From<CadFeatureLength> for Field {
    fn from(field: CadFeatureLength) -> Self {
        match field {
            CadFeatureLength::HoleDiameter => Self::HoleDiameter,
            CadFeatureLength::BlindHoleDepth => Self::BlindHoleDepth,
            CadFeatureLength::ChamferDistance => Self::ChamferDistance,
            CadFeatureLength::FilletRadius => Self::FilletRadius,
            CadFeatureLength::ShellThickness => Self::ShellThickness,
            CadFeatureLength::ExtrusionDepth => Self::ExtrusionDepth,
            CadFeatureLength::PatternSpacing => Self::PatternSpacing,
            CadFeatureLength::PatternSecondSpacing => Self::PatternSecondSpacing,
        }
    }
}

impl Feature {
    pub(in crate::studio_session) fn remove(self) -> Result<Edit, String> {
        let (solid, feature) = ids(self.solid, self.feature)?;
        Ok(Edit::RemoveCadFeature { solid, feature })
    }
}

impl Suppression {
    pub(in crate::studio_session) fn into_edit(self) -> Result<Edit, String> {
        let (solid, feature) = ids(self.solid, self.feature)?;
        Ok(Edit::SetCadFeatureSuppressed {
            solid,
            feature,
            suppressed: self.suppressed,
        })
    }
}

impl Lengths {
    pub(in crate::studio_session) fn into_edit(self) -> Result<Edit, String> {
        let (solid, feature) = ids(self.solid, self.feature)?;
        if !(1..=2).contains(&self.lengths.len()) {
            return Err("Supply one or two editable lengths.".into());
        }
        Ok(Edit::SetCadFeatureLengths {
            solid,
            feature,
            lengths: self
                .lengths
                .into_iter()
                .map(|length| (length.field.into(), length.expression))
                .collect(),
        })
    }
}

fn ids(solid: String, feature: String) -> Result<(ObjectId, ObjectId), String> {
    Ok((
        ObjectId::new(solid).map_err(|error| error.to_string())?,
        ObjectId::new(feature).map_err(|error| error.to_string())?,
    ))
}
