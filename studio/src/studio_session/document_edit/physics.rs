//! Authored Solid physics shared by grouped edits and inspection.

use phoxal::model::identity::ObjectId;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::source::{
    Definition, Edit, MassProperties, MaterialDefinition, MaterialRef, PhysicalMaterial, Solid,
    SourceDocument,
};

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Change {
    /// Create or update a material in the owning definition.
    SetPhysicalMaterial {
        id: String,
        name: String,
        density_kg_m3: f64,
        friction: f64,
        restitution: f64,
    },
    /// Update the authored mass or material of a local Solid in an integrated Component.
    SetSolidPhysics {
        id: String,
        mass: Option<Mass>,
        material: Option<Material>,
    },
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Mass {
    /// Derive mass and inertia from the shape and its assigned materials.
    Calculated,
    /// Set explicit mass properties in Solid-local coordinates.
    Manual {
        mass_kg: f64,
        center_m: [f64; 3],
        /// Symmetric inertia about the center of mass, in order xx, yy, zz, xy, xz, yz.
        inertia_kg_m2: [f64; 6],
    },
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Material {
    Default,
    Local { id: String },
}

#[derive(Debug, Serialize, Deserialize)]
pub(in crate::studio_session) struct Physics {
    mass: Mass,
    material: Material,
    manual_mass_review: bool,
}

impl From<&Solid> for Physics {
    fn from(solid: &Solid) -> Self {
        Self {
            mass: match solid.mass {
                MassProperties::Derived => Mass::Calculated,
                MassProperties::Manual {
                    mass,
                    center,
                    inertia,
                } => Mass::Manual {
                    mass_kg: mass,
                    center_m: center,
                    inertia_kg_m2: inertia,
                },
            },
            material: match &solid.physical {
                MaterialRef::Default => Material::Default,
                MaterialRef::Local(id) => Material::Local { id: id.to_string() },
            },
            manual_mass_review: solid.manual_mass_review,
        }
    }
}

impl Change {
    pub(super) fn into_edit(self, document: &SourceDocument) -> Result<Edit, String> {
        let id = |value: &str| ObjectId::new(value).map_err(|error| error.to_string());
        match self {
            Self::SetPhysicalMaterial {
                id: local,
                name,
                density_kg_m3,
                friction,
                restitution,
            } => {
                let properties = PhysicalMaterial {
                    density: density_kg_m3,
                    friction,
                    restitution,
                };
                if !properties.is_valid() {
                    return Err("Supply a positive density, friction from 0 to 4, and restitution from 0 to 1.".into());
                }
                let id = id(&local)?;
                let appearance_color = document
                    .materials()
                    .get(&id)
                    .and_then(|material| material.appearance_color);
                Ok(Edit::SetMaterial(MaterialDefinition {
                    id,
                    name: super::name_for_edit(name)?,
                    properties,
                    provenance: None,
                    preset: None,
                    appearance_color,
                }))
            }
            Self::SetSolidPhysics {
                id: local,
                mass,
                material,
            } => {
                if mass.is_none() && material.is_none() {
                    return Err("Set mass, material, or both.".into());
                }
                let solid_id = id(&local)?;
                let Definition::Assembly(component) = document.definition() else {
                    return Err("Choose the Component that owns the Solid.".into());
                };
                let mut solid = component
                    .solids
                    .iter()
                    .find(|solid| solid.id == solid_id)
                    .cloned()
                    .ok_or_else(|| format!("No local Solid named {solid_id}."))?;
                if let Some(mass) = mass {
                    solid.mass = match mass {
                        Mass::Calculated => MassProperties::Derived,
                        Mass::Manual {
                            mass_kg,
                            center_m,
                            inertia_kg_m2,
                        } => MassProperties::Manual {
                            mass: mass_kg,
                            center: center_m,
                            inertia: inertia_kg_m2,
                        },
                    };
                    if !solid.mass.is_valid() {
                        return Err(
                            "Enter a positive mass and a physically valid inertia tensor.".into(),
                        );
                    }
                    solid.manual_mass_review = false;
                }
                if let Some(material) = material {
                    solid.physical = match material {
                        Material::Default => MaterialRef::Default,
                        Material::Local { id: local } => {
                            let material = id(&local)?;
                            if !document.materials().contains_key(&material) {
                                return Err(format!(
                                    "No physical material named {material} in this definition."
                                ));
                            }
                            MaterialRef::Local(material)
                        }
                    };
                }
                Ok(Edit::ReplaceSolid(solid))
            }
        }
    }
}
