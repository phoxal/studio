//! Bind Sketch profiles to new Solids and ordered Boolean features.

use super::{component, feature_length, parameter_values, solid_target};
use crate::source::{
    Assembly, CadAngle, CadAxis, CadBooleanMode, CadFeatureLength, CadLength, CadSketchBinding,
    CadSweep, CadSweepOperation, ComponentSketch, Edit, Pose, SketchPath, SketchSegmentRef,
    SourceDocument,
};
use phoxal::model::identity::ObjectId;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Create a CAD Solid from an existing closed Sketch profile.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(in crate::studio_session) struct NewSolid {
    solid: String,
    label: Option<String>,
    /// Local ID for the new Solid's base feature.
    feature: String,
    sketch: String,
    profile: String,
    operation: Operation,
}

/// Append a Boolean sketch operation to an existing CAD Solid.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(in crate::studio_session) struct Boolean {
    solid: String,
    feature: String,
    sketch: String,
    profile: String,
    operation: Operation,
    mode: Mode,
}

/// Change the dimensions or revolution axis of an existing Sketch feature.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(in crate::studio_session) struct SetOperation {
    solid: String,
    feature: String,
    operation: Operation,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Operation {
    Extrude {
        /// Signed length expression. Negative depths extrude opposite the Sketch normal.
        depth: String,
        /// Extend equally on both sides of the Sketch plane. Depth is the total thickness.
        #[serde(default)]
        symmetric: bool,
    },
    Revolve {
        /// In-plane axis. Use x or y for custom planes.
        axis: Axis,
        /// Signed length expression perpendicular to the axis. Omit for zero.
        axis_offset: Option<String>,
        /// A positive angle no greater than 360 degrees.
        #[schemars(range(min = 0, max = 360))]
        angle_deg: f64,
    },
    RevolveAboutLine {
        /// A straight entity in the selected Sketch.
        line: String,
        /// Another Component Sketch that contains the axis line.
        axis_sketch: Option<String>,
        /// One-based segment index. Omit for a construction line or the first segment.
        edge: Option<usize>,
        /// Project the line onto the profile plane. Defaults to true.
        project_axis: Option<bool>,
        #[schemars(range(min = 0, max = 360))]
        angle_deg: f64,
    },
    RevolveAboutSolidGeometry {
        /// Solid from which the axis was captured.
        solid: String,
        /// Use edge for a straight edge or cylinder for a cylindrical face.
        geometry: String,
        point_m: [f64; 3],
        direction: [f64; 3],
        project_axis: Option<bool>,
        #[schemars(range(min = 0, max = 360))]
        angle_deg: f64,
    },
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
enum Axis {
    X,
    Y,
    Z,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
enum Mode {
    Add,
    Cut,
    Intersect,
}

impl NewSolid {
    pub(in crate::studio_session) fn into_edits(
        self,
        document: &SourceDocument,
    ) -> Result<Vec<Edit>, String> {
        let component = component(document)?;
        let solid = object_id(self.solid)?;
        if document.object_element(solid.as_str()).is_some() {
            return Err(format!("The local object ID {solid} is already in use."));
        }
        let feature = object_id(self.feature)?;
        let values = component
            .cad_parameters
            .iter()
            .map(|parameter| (parameter.name.clone(), parameter.value.metres()))
            .collect();
        let operation = self.operation.authored(&values)?;
        let (_, binding) = binding(component, self.sketch, self.profile, Pose::default())?;
        let sweep = CadSweep::linked(binding, &component.sketches, operation)?;
        Ok(crate::construction::new_cad_sweep_edits(
            component,
            solid,
            self.label.map(super::super::name_for_edit).transpose()?,
            feature,
            sweep,
        ))
    }
}

impl Boolean {
    pub(in crate::studio_session) fn into_edit(
        self,
        document: &SourceDocument,
    ) -> Result<Edit, String> {
        let solid_id = object_id(self.solid)?;
        let feature = object_id(self.feature)?;
        let (component, solid, cad) = solid_target(document, &solid_id)?;
        let values = parameter_values(document, cad);
        let operation = self.operation.authored(&values)?;
        let solid_from_component = crate::mechanics::relative(solid.pose, Pose::default());
        let (_, binding) = binding(component, self.sketch, self.profile, solid_from_component)?;
        Ok(Edit::AddCadBooleanSweep {
            solid: solid_id,
            feature,
            binding,
            operation,
            mode: match self.mode {
                Mode::Add => CadBooleanMode::Add,
                Mode::Cut => CadBooleanMode::Cut,
                Mode::Intersect => CadBooleanMode::Intersect,
            },
        })
    }
}

impl SetOperation {
    pub(in crate::studio_session) fn into_edit(
        self,
        document: &SourceDocument,
    ) -> Result<Edit, String> {
        let solid = object_id(self.solid)?;
        let feature = object_id(self.feature)?;
        let (_, _, cad) = solid_target(document, &solid)?;
        let operation = self.operation.authored(&parameter_values(document, cad))?;
        Ok(Edit::SetCadSweepOperation {
            solid,
            feature,
            operation,
        })
    }
}

impl Operation {
    fn authored(self, values: &BTreeMap<String, f64>) -> Result<CadSweepOperation, String> {
        Ok(match self {
            Self::Extrude { depth, symmetric } => CadSweepOperation::Extrude {
                symmetric,
                depth: feature_length(&depth, values, CadFeatureLength::ExtrusionDepth)?,
            },
            Self::Revolve {
                axis,
                axis_offset,
                angle_deg,
            } => CadSweepOperation::Revolve {
                axis: match axis {
                    Axis::X => CadAxis::X,
                    Axis::Y => CadAxis::Y,
                    Axis::Z => CadAxis::Z,
                },
                offset: CadLength::parse_expression(
                    axis_offset.as_deref().unwrap_or("0 m"),
                    values,
                )
                .map_err(|error| format!("Revolution axis offset. {error}"))?,
                angle: CadAngle::literal_degrees(angle_deg)
                    .ok_or("Use a revolution angle greater than 0 and at most 360 degrees.")?,
            },
            Self::RevolveAboutLine {
                line,
                axis_sketch,
                edge,
                project_axis,
                angle_deg,
            } => CadSweepOperation::RevolveAboutLine {
                line: crate::source::CadRevolutionReference::Sketch(
                    crate::source::CadRevolutionLine {
                        sketch: axis_sketch.map(object_id).transpose()?,
                        segment: SketchSegmentRef {
                            owner: object_id(line)?,
                            edge: edge
                                .unwrap_or(1)
                                .checked_sub(1)
                                .filter(|edge| *edge < SketchPath::MAX_SEGMENTS)
                                .ok_or("Choose a valid one-based Sketch segment.")?,
                        },
                    },
                ),
                project_axis: project_axis.unwrap_or(true),
                angle: CadAngle::literal_degrees(angle_deg)
                    .ok_or("Use a revolution angle greater than 0 and at most 360 degrees.")?,
            },
            Self::RevolveAboutSolidGeometry {
                solid,
                geometry,
                point_m,
                direction,
                project_axis,
                angle_deg,
            } => {
                let kind = crate::source::CadRevolutionSolidGeometry::parse(&geometry)
                    .ok_or("Use edge or cylinder for the axis geometry.")?;
                let axis = crate::source::CadRevolutionSolidAxis {
                    solid: object_id(solid)?,
                    kind,
                    point: point_m,
                    direction: crate::source::CadDirection::new(direction)
                        .ok_or("Use a nonzero axis direction.")?,
                };
                CadSweepOperation::RevolveAboutLine {
                    line: crate::source::CadRevolutionReference::Solid(Box::new(axis)),
                    project_axis: project_axis.unwrap_or(true),
                    angle: CadAngle::literal_degrees(angle_deg)
                        .ok_or("Use a revolution angle greater than 0 and at most 360 degrees.")?,
                }
            }
        })
    }
}

fn object_id(value: String) -> Result<ObjectId, String> {
    ObjectId::new(value).map_err(|error| error.to_string())
}

fn binding(
    component: &Assembly,
    sketch: String,
    profile: String,
    solid_from_component: Pose,
) -> Result<(&ComponentSketch, CadSketchBinding), String> {
    let sketch_id = object_id(sketch)?;
    let sketch = component
        .sketches
        .iter()
        .find(|sketch| sketch.id == sketch_id)
        .ok_or_else(|| format!("This Component has no Sketch named '{sketch_id}'."))?;
    Ok((
        sketch,
        CadSketchBinding {
            sketch: sketch_id,
            profile: object_id(profile)?,
            solid_from_component,
        },
    ))
}
