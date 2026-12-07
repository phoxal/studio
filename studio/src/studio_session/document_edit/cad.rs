//! Typed authoring requests for a local integrated Component's CAD Solid.

pub(super) mod extrusion;
pub(super) mod finishing;
pub(in crate::studio_session) mod history;
pub(super) mod paths;
pub(super) mod repetition;
pub(in crate::studio_session) mod sketch;
pub(super) mod sweep;

use crate::source::{
    Assembly, CadFeatureLength, CadGeometry, CadHoleCenter, CadHoleDepth, CadHolePoint, CadLength,
    CadParameter, CadPlane, Definition, Edit, Geometry, Kind, Solid, SourceDocument,
};
use phoxal::model::identity::ObjectId;
use phoxal_tooling::model::Axis;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Set an existing CAD length parameter at its authored scope, or create a new Solid parameter.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(in crate::studio_session) struct Parameter {
    /// The CAD Solid's local ID in the target integrated Component.
    pub solid: String,
    /// An existing Solid or Component CAD parameter name. An unknown name is created on the Solid.
    pub name: String,
    /// A length such as `12 mm` or a reference to another parameter in scope.
    /// A Component parameter may change multiple Solids.
    pub expression: String,
}

impl Parameter {
    pub(in crate::studio_session) fn into_edit(
        self,
        document: &SourceDocument,
    ) -> Result<Edit, String> {
        let solid = ObjectId::new(self.solid).map_err(|error| error.to_string())?;
        target(document, &solid)?;
        let shared = component_parameters(document)
            .iter()
            .any(|parameter| parameter.name == self.name);
        Ok(if shared {
            Edit::SetComponentCadParameter {
                name: self.name,
                expression: self.expression,
            }
        } else {
            Edit::SetCadParameter {
                solid,
                name: self.name,
                expression: self.expression,
            }
        })
    }
}

/// Create or change a Component CAD parameter before or after creating its Sketches.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(in crate::studio_session) struct ComponentParameter {
    name: String,
    /// A length expression over other Component parameters.
    expression: String,
}

impl ComponentParameter {
    pub(in crate::studio_session) fn into_edit(
        self,
        document: &SourceDocument,
    ) -> Result<Edit, String> {
        component(document)?;
        Ok(Edit::SetComponentCadParameter {
            name: self.name,
            expression: self.expression,
        })
    }
}

/// Append a hole to an existing CAD Solid's feature history.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(in crate::studio_session) struct Hole {
    /// The CAD Solid's local ID in the target integrated Component.
    pub solid: String,
    /// The new feature's unique Solid-local ID.
    pub feature: String,
    /// Signed Solid-local side from which the hole enters.
    pub side: SignedSide,
    /// Center in metres on the two remaining Solid-local axes in XYZ order.
    /// For example, a +Z hole takes X and Y. A +X hole takes Y and Z.
    pub center_m: Option<[f64; 2]>,
    /// Persistent reference to a point from a parallel Sketch in this Component.
    pub sketch_point: Option<HolePoint>,
    /// A positive length or a Solid/Component expression such as `bolt_diameter + 1 mm`.
    pub diameter: String,
    /// Through the full thickness or a blind depth into the body.
    pub depth: HoleDepth,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(in crate::studio_session) struct HolePoint {
    sketch: String,
    point: String,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, JsonSchema)]
pub(in crate::studio_session) enum SignedSide {
    #[serde(rename = "+X")]
    PositiveX,
    #[serde(rename = "-X")]
    NegativeX,
    #[serde(rename = "+Y")]
    PositiveY,
    #[serde(rename = "-Y")]
    NegativeY,
    #[serde(rename = "+Z")]
    PositiveZ,
    #[serde(rename = "-Z")]
    NegativeZ,
}

impl SignedSide {
    pub(super) fn axis(self) -> Axis {
        match self {
            Self::PositiveX => Axis::PositiveX,
            Self::NegativeX => Axis::NegativeX,
            Self::PositiveY => Axis::PositiveY,
            Self::NegativeY => Axis::NegativeY,
            Self::PositiveZ => Axis::PositiveZ,
            Self::NegativeZ => Axis::NegativeZ,
        }
    }
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(in crate::studio_session) enum HoleDepth {
    Through {},
    Blind {
        /// A positive length into the Solid from the entry side, such as `3 mm`.
        expression: String,
    },
}

impl Hole {
    pub(in crate::studio_session) fn into_edit(
        self,
        document: &SourceDocument,
    ) -> Result<Edit, String> {
        let solid = ObjectId::new(self.solid).map_err(|error| error.to_string())?;
        let feature = ObjectId::new(self.feature).map_err(|error| error.to_string())?;
        let (component, body, cad) = solid_target(document, &solid)?;
        let side = self.side.axis();
        let center = match (self.center_m, self.sketch_point) {
            (Some(center), None) if center.iter().all(|coordinate| coordinate.is_finite()) => {
                CadHoleCenter::Coordinates(center)
            }
            (None, Some(reference)) => {
                let sketch_id = ObjectId::new(reference.sketch).map_err(|error| error.to_string())?;
                let sketch = component.sketches.iter().find(|sketch| sketch.id == sketch_id)
                    .ok_or("Choose a Sketch from this Component")?;
                CadHolePoint {
                    sketch: sketch_id,
                    point: ObjectId::new(reference.point).map_err(|error| error.to_string())?,
                    solid_from_component: crate::mechanics::relative(body.pose, crate::source::Pose::default()),
                }.resolve(sketch, side)?
            }
            _ => return Err("Choose one Sketch point or enter two finite Solid-local center coordinates in metres.".into()),
        };
        let values = parameter_values(document, cad);
        let diameter = feature_length(&self.diameter, &values, CadFeatureLength::HoleDiameter)?;
        let depth = match &self.depth {
            HoleDepth::Through {} => CadHoleDepth::Through,
            HoleDepth::Blind { expression } => CadHoleDepth::Blind(feature_length(
                expression,
                &values,
                CadFeatureLength::BlindHoleDepth,
            )?),
        };
        Ok(Edit::AddCadHole {
            solid,
            feature,
            side,
            center,
            diameter,
            depth,
        })
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub(in crate::studio_session) enum Plane {
    Xy,
    Xz,
    Yz,
}

impl From<Plane> for CadPlane {
    fn from(plane: Plane) -> Self {
        match plane {
            Plane::Xy => Self::Xy,
            Plane::Xz => Self::Xz,
            Plane::Yz => Self::Yz,
        }
    }
}

pub(in crate::studio_session) fn target<'a>(
    document: &'a SourceDocument,
    id: &ObjectId,
) -> Result<(&'a Geometry, &'a CadGeometry), String> {
    let (_, solid, cad) = solid_target(document, id)?;
    Ok((&solid.geometry, cad))
}

fn component(document: &SourceDocument) -> Result<&Assembly, String> {
    match document.definition() {
        Definition::Assembly(component)
            if document.kind() == Kind::Component && !document.is_composite_component() =>
        {
            Ok(component)
        }
        _ => Err("Choose an integrated Component for this CAD edit.".into()),
    }
}

fn solid_target<'a>(
    document: &'a SourceDocument,
    id: &ObjectId,
) -> Result<(&'a Assembly, &'a Solid, &'a CadGeometry), String> {
    let component = component(document)?;
    let solid = component
        .solids
        .iter()
        .find(|solid| solid.id == *id)
        .ok_or_else(|| format!("This Component has no local Solid named {id}."))?;
    let Geometry::Cad(cad) = &solid.geometry else {
        return Err(format!("Solid {id} needs authored CAD geometry."));
    };
    Ok((component, solid, cad))
}

fn parameter_values(document: &SourceDocument, cad: &CadGeometry) -> BTreeMap<String, f64> {
    component_parameters(document)
        .iter()
        .chain(&cad.parameters)
        .map(|parameter| (parameter.name.clone(), parameter.value.metres()))
        .collect()
}

fn component_parameters(document: &SourceDocument) -> &[CadParameter] {
    match document.definition() {
        Definition::Assembly(component) => &component.cad_parameters,
        _ => &[],
    }
}

fn feature_length(
    expression: &str,
    parameters: &BTreeMap<String, f64>,
    field: CadFeatureLength,
) -> Result<CadLength, String> {
    let value = CadLength::parse_expression(expression, parameters)
        .map_err(|error| format!("{}. {error}", field.label()))?;
    if !field.valid_metres(value.metres()) {
        return Err(format!("{} must be from 1 µm to 1,000 m.", field.label()));
    }
    Ok(value)
}
