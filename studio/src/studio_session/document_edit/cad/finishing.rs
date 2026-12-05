//! Shell openings and edge treatments targeting a Solid's named CAD base.

use super::{SignedSide, feature_length, parameter_values, target};
use crate::source::{
    CadEdge, CadEdgeTreatment, CadFeatureLength, CadGeometry, Edit, SourceDocument,
};
use phoxal::model::identity::ObjectId;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Round or bevel surviving straight edges or circular rims of the CAD base.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(in crate::studio_session) struct EdgeTreatment {
    /// The CAD Solid's local ID in the owning integrated Component.
    solid: String,
    /// The new Solid-local feature ID.
    feature: String,
    /// ID of the current CAD base, such as the base returned by `cad inspect`.
    base: String,
    #[schemars(length(min = 1, max = CadEdge::MAX_SELECTION))]
    edges: Vec<Edge>,
    treatment: Treatment,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(untagged, deny_unknown_fields)]
enum Edge {
    Line {
        /// Two signed local planes on different axes, such as ["+X", "-Y"].
        planes: [SignedSide; 2],
        /// Interior position along the remaining local axis in metres. Required when the reference is split.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        at_m: Option<f64>,
    },
    Rim {
        /// The signed side containing one complete circular rim.
        rim: SignedSide,
    },
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Treatment {
    Fillet {
        /// A positive radius as a length or a CAD parameter expression.
        radius: String,
    },
    Chamfer {
        /// A positive bevel distance as a length or a CAD parameter expression.
        distance: String,
    },
}

impl EdgeTreatment {
    pub(in crate::studio_session) fn into_edit(
        self,
        document: &SourceDocument,
    ) -> Result<Edit, String> {
        let solid = ObjectId::new(self.solid).map_err(|error| error.to_string())?;
        let feature = ObjectId::new(self.feature).map_err(|error| error.to_string())?;
        let cad = expected_base(document, &solid, &self.base)?;
        let parameters = parameter_values(document, cad);
        let treatment = match self.treatment {
            Treatment::Fillet { radius } => {
                feature_length(&radius, &parameters, CadFeatureLength::FilletRadius)
                    .map(CadEdgeTreatment::Fillet)
            }
            Treatment::Chamfer { distance } => {
                feature_length(&distance, &parameters, CadFeatureLength::ChamferDistance)
                    .map(CadEdgeTreatment::Chamfer)
            }
        }
        .map_err(|error| format!("CAD feature '{feature}': {error}"))?;
        let edges = self
            .edges
            .into_iter()
            .map(|edge| match edge {
                Edge::Line { planes, at_m } => CadEdge::Planes {
                    planes: planes.map(SignedSide::axis),
                    at: at_m,
                },
                Edge::Rim { rim } => CadEdge::Rim(rim.axis()),
            })
            .collect();
        Ok(Edit::AddCadEdgeTreatment {
            solid,
            feature,
            edges,
            treatment,
        })
    }
}

/// Offset the Solid inward through one or more surviving planar base faces.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(in crate::studio_session) struct Shell {
    /// The CAD Solid's local ID in the owning integrated Component.
    solid: String,
    /// The new Solid-local feature ID.
    feature: String,
    /// ID of the current CAD base.
    base: String,
    /// Distinct signed local faces to remove, such as ["+Z"].
    #[schemars(length(min = 1, max = 6))]
    openings: Vec<SignedSide>,
    /// A positive wall thickness as a length or a CAD parameter expression.
    thickness: String,
}

impl Shell {
    pub(in crate::studio_session) fn into_edit(
        self,
        document: &SourceDocument,
    ) -> Result<Edit, String> {
        let solid = ObjectId::new(self.solid).map_err(|error| error.to_string())?;
        let feature = ObjectId::new(self.feature).map_err(|error| error.to_string())?;
        let cad = expected_base(document, &solid, &self.base)?;
        let thickness = feature_length(
            &self.thickness,
            &parameter_values(document, cad),
            CadFeatureLength::ShellThickness,
        )
        .map_err(|error| format!("CAD feature '{feature}': {error}"))?;
        let openings = self.openings.into_iter().map(SignedSide::axis).collect();
        Ok(Edit::AddCadShell {
            solid,
            feature,
            openings,
            thickness,
        })
    }
}

fn expected_base<'a>(
    document: &'a SourceDocument,
    solid: &ObjectId,
    base: &str,
) -> Result<&'a CadGeometry, String> {
    let (_, cad) = target(document, solid)?;
    if cad.base.id().as_str() != base {
        return Err(format!(
            "Solid '{solid}' has CAD base '{}'. Inspect the current base and pick its geometry again.",
            cad.base.id()
        ));
    }
    Ok(cad)
}
