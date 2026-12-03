//! Typed operations on operating settings of a System's Behavior occurrence.
pub(super) mod reuse;

use crate::{
    assembly::Graph,
    resolution::ResolvedRoot,
    source::{DesignSetting, Edit, Endpoint, Kind, Program, ProgramSetting, SourceDocument},
};
use phoxal::model::identity::{MAX_INSTANCE_DEPTH, ObjectId};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{collections::BTreeMap, path::PathBuf, sync::atomic::AtomicBool};

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(in crate::studio_session) enum Binding {
    CadParameter {
        solid: String,
        parameter: String,
    },
    CylinderRadius {
        solid: String,
        /// Exact collision cylinder name from cad inspect. Omit for a primitive cylinder.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        region: Option<String>,
    },
    OriginDistance {
        a: String,
        b: String,
    },
    /// Distance between two named collision cylinders at their initial placements.
    CylinderCenterDistance {
        a: String,
        a_region: String,
        b: String,
        b_region: String,
    },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "value",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub(in crate::studio_session) enum SettingValue {
    Literal(Value),
    Design(Binding),
}

impl Binding {
    fn into_design(self) -> Result<DesignSetting, String> {
        let descendant = |field: &str, value: &str| {
            Endpoint::parse(value)
                .filter(|endpoint| {
                    matches!(endpoint, Endpoint::Body { path, .. }
                        if (1..=MAX_INSTANCE_DEPTH).contains(&path.len()))
                })
                .ok_or_else(|| {
                    format!(
                        "Choose a descendant Component Solid for {field}, such as left.solid:wheel"
                    )
                })
        };
        Ok(match self {
            Self::CadParameter { solid, parameter } => DesignSetting::CadParameter {
                solid: descendant("solid", &solid)?,
                name: parameter,
            },
            Self::CylinderRadius { solid, region } => DesignSetting::CylinderRadius {
                solid: descendant("solid", &solid)?,
                region,
            },
            Self::OriginDistance { a, b } => DesignSetting::OriginDistance {
                a: descendant("a", &a)?,
                b: descendant("b", &b)?,
            },
            Self::CylinderCenterDistance {
                a,
                a_region,
                b,
                b_region,
            } => DesignSetting::CylinderCenterDistance {
                a: descendant("a", &a)?,
                a_region,
                b: descendant("b", &b)?,
                b_region,
            },
        })
    }

    fn from_design(setting: &DesignSetting) -> Self {
        match setting {
            DesignSetting::CadParameter { solid, name } => Self::CadParameter {
                solid: solid.to_string(),
                parameter: name.clone(),
            },
            DesignSetting::CylinderRadius { solid, region } => Self::CylinderRadius {
                solid: solid.to_string(),
                region: region.clone(),
            },
            DesignSetting::OriginDistance { a, b } => Self::OriginDistance {
                a: a.to_string(),
                b: b.to_string(),
            },
            DesignSetting::CylinderCenterDistance {
                a,
                a_region,
                b,
                b_region,
            } => Self::CylinderCenterDistance {
                a: a.to_string(),
                a_region: a_region.clone(),
                b: b.to_string(),
                b_region: b_region.clone(),
            },
        }
    }
}

fn behavior<'a>(document: &'a SourceDocument, occurrence: &str) -> Result<&'a Program, String> {
    if document.kind() != Kind::System {
        return Err("Choose the System that owns this Behavior occurrence.".into());
    }
    let id = ObjectId::new(occurrence).map_err(|error| error.to_string())?;
    let mut candidates = document
        .definition()
        .integration()
        .into_iter()
        .flat_map(|integration| &integration.behaviors)
        .filter(|program| program.id == id);
    let program = candidates
        .next()
        .ok_or_else(|| format!("The System has no Behavior occurrence named {id}."))?;
    if candidates.next().is_some() {
        return Err(format!("The Behavior occurrence ID {id} is ambiguous."));
    }
    Ok(program)
}

pub(in crate::studio_session) fn setting_edit(
    document: &SourceDocument,
    occurrence: &str,
    name: String,
    value: SettingValue,
) -> Result<Edit, String> {
    let program = behavior(document, occurrence)?;
    let value = match value {
        SettingValue::Literal(value) => ProgramSetting::Literal(value.to_string()),
        SettingValue::Design(binding) => ProgramSetting::Design(binding.into_design()?),
    };
    Ok(Edit::SetProgramSetting {
        program: program.id.clone(),
        name,
        value: Some(value),
    })
}

/// Saved or live authored settings for one occurrence, including derived design values.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::studio_session) struct Inventory {
    system: PathBuf,
    occurrence: String,
    definition: Option<PathBuf>,
    document_revision: String,
    // Authored overrides only. Rust defaults and required fields are checked by Cargo.
    settings: BTreeMap<String, AuthoredSetting>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum AuthoredSetting {
    Literal {
        value: Value,
    },
    Design {
        binding: Binding,
        measurement: Measurement,
    },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
enum Measurement {
    Resolved { metres: f64 },
    Unavailable { message: String },
}

pub(in crate::studio_session) fn inspect(
    root: &ResolvedRoot,
    occurrence: &str,
    cached: Option<&Graph>,
) -> Result<Inventory, String> {
    let document = root.root();
    let program = behavior(document, occurrence)?;
    let mut graph = None;
    let mut settings = BTreeMap::new();
    for (name, setting) in &program.settings {
        let setting = match setting {
            ProgramSetting::Literal(value) => AuthoredSetting::Literal {
                value: serde_json::from_str(value)
                    .map_err(|error| format!("Behavior {occurrence} setting {name}: {error}"))?,
            },
            ProgramSetting::Design(design) => {
                let graph = match cached {
                    Some(graph) => Ok(graph),
                    None => graph
                        .get_or_insert_with(|| {
                            crate::assets::mount_frames::exchange_graph(
                                root,
                                &AtomicBool::new(false),
                            )
                        })
                        .as_ref()
                        .map_err(Clone::clone),
                };
                let measurement = match graph.and_then(|graph| {
                    graph.require_valid()?;
                    phoxal_geometry::design_settings::resolve(graph, &[], design)
                }) {
                    Ok(metres) => Measurement::Resolved { metres },
                    Err(message) => Measurement::Unavailable { message },
                };
                AuthoredSetting::Design {
                    binding: Binding::from_design(design),
                    measurement,
                }
            }
        };
        settings.insert(name.clone(), setting);
    }
    Ok(Inventory {
        system: root.entry.clone(),
        occurrence: program.id.to_string(),
        definition: root
            .behavior_sources
            .get(&(root.entry.clone(), program.id.clone()))
            .cloned(),
        document_revision: super::revision(document),
        settings,
    })
}
