//! Create an editable principal-plane extrusion in an integrated Component.

use super::{
    Plane, component,
    sketch::{Profile, positive_length},
};
use crate::source::{
    CadGeometry, CadLength, CadSketchBinding, CadSketchPlane, CadSweep, CadSweepOperation,
    ComponentSketch, Edit, Pose, SketchProfile, SourceDocument,
};
use phoxal::model::identity::ObjectId;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Add an exact CAD Solid with a named base sketch and editable length expressions.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(in crate::studio_session) struct Extrusion {
    /// The new local Solid ID in the target integrated Component.
    pub solid: String,
    /// Optional display label for the Solid.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// Principal plane through the Component origin.
    pub plane: Plane,
    /// Ordered Component CAD parameters. A value may reference an existing or earlier parameter.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(length(max = CadGeometry::MAX_PARAMETERS))]
    pub parameters: Vec<LengthParameter>,
    pub profile: Profile,
    /// Positive extrusion depth, for example `6 mm` or `thickness`.
    pub depth: String,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(in crate::studio_session) struct LengthParameter {
    pub name: String,
    /// A length such as `40 mm` or an expression using Component CAD parameters.
    pub expression: String,
}

impl Extrusion {
    pub(in crate::studio_session) fn into_edits(
        self,
        document: &SourceDocument,
    ) -> Result<Vec<Edit>, String> {
        let component = component(document)?;
        let id = ObjectId::new(self.solid).map_err(|error| error.to_string())?;
        if document.object_element(id.as_str()).is_some() {
            return Err(format!("The local object ID {id} is already in use."));
        }
        if self.parameters.len() > CadGeometry::MAX_PARAMETERS {
            return Err(format!(
                "Use at most {} CAD parameters.",
                CadGeometry::MAX_PARAMETERS
            ));
        }
        let mut values = component
            .cad_parameters
            .iter()
            .map(|parameter| (parameter.name.clone(), parameter.value.metres()))
            .collect::<BTreeMap<_, _>>();
        let mut edits = Vec::with_capacity(self.parameters.len() + 4);
        for LengthParameter { name, expression } in self.parameters {
            if values.contains_key(&name) {
                return Err(format!(
                    "CAD parameter {name} is already defined. Omit it to reuse the existing value."
                ));
            }
            let value = CadLength::parse_expression(&expression, &values)
                .map_err(|error| format!("CAD parameter {name}. {error}"))?;
            values.insert(name.clone(), value.metres());
            edits.push(Edit::SetComponentCadParameter { name, expression });
        }

        if component.sketches.len() >= ComponentSketch::MAX_PER_COMPONENT {
            return Err("This Component already has the maximum number of Sketches.".into());
        }
        let (sketch_id, label) = (1..)
            .map(|number| {
                let id = if number == 1 {
                    "outline".into()
                } else {
                    format!("outline-{number}")
                };
                (
                    ObjectId::new(id).expect("Valid sketch ID"),
                    format!("Sketch {number}"),
                )
            })
            .find(|(id, label)| {
                document.object_element(id.as_str()).is_none()
                    && !component
                        .sketches
                        .iter()
                        .any(|sketch| sketch.label.eq_ignore_ascii_case(label))
            })
            .expect("Available sketch ID");
        let profile = SketchProfile {
            id: ObjectId::new("profile_1").expect("Valid profile ID"),
            exterior: self.profile.authored(&values)?,
            cutouts: Vec::new(),
            section: None,
            source_paths: Vec::new(),
        };
        let depth = positive_length("Extrusion depth", &self.depth, &values)?;
        let binding = CadSketchBinding {
            sketch: sketch_id.clone(),
            profile: profile.id.clone(),
            solid_from_component: Pose::default(),
        };
        let sketch = ComponentSketch {
            id: sketch_id.clone(),
            label,
            plane: CadSketchPlane::Principal(self.plane.into()),
            face_reference: None,
            offset: CadLength::literal_metres(0.).expect("Zero is a valid sketch offset"),
            profiles: vec![profile],
            construction_lines: Vec::new(),
            open_paths: Vec::new(),
            points: Vec::new(),
            point_symmetries: Vec::new(),
            equal_diameters: Vec::new(),
            line_constraints: Vec::new(),
            offsets: Vec::new(),
            tangent_arcs: Vec::new(),
        };
        let sweep = CadSweep::linked(
            binding,
            std::slice::from_ref(&sketch),
            CadSweepOperation::Extrude {
                depth,
                symmetric: false,
            },
        )?;
        edits.push(Edit::UpsertSketch(sketch));
        edits.extend(crate::construction::new_cad_sweep_edits(
            component,
            id,
            self.label.map(super::super::name_for_edit).transpose()?,
            ObjectId::new("extrusion").expect("Valid base feature ID"),
            sweep,
        ));
        Ok(edits)
    }
}
