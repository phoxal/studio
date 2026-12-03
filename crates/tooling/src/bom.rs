//! A System's installed integrated Components, derived from resolved authored occurrences.

use crate::{
    model::identity::{InstanceId, ObjectId},
    resolution::ResolvedRoot,
    source::{
        Assembly, Definition, DefinitionOrigin, Kind, MaterialRef, Procurement, SourceDocument,
    },
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SystemBom {
    pub system: DefinitionOrigin,
    pub name: String,
    pub items: Vec<BomItem>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BomItem {
    pub definition: DefinitionOrigin,
    pub origin: Option<DefinitionOrigin>,
    pub name: String,
    /// Paths relative to the owning System, one for each installed Component.
    pub occurrences: Vec<Vec<InstanceId>>,
    pub procurement: Option<Procurement>,
    pub modeled_materials: Vec<ModeledMaterial>,
    pub uses_default_material: bool,
}

impl BomItem {
    pub fn quantity(&self) -> usize {
        self.occurrences.len()
    }

    pub fn uniform_material(&self) -> Option<&ModeledMaterial> {
        match self.modeled_materials.as_slice() {
            [material] if !self.uses_default_material => Some(material),
            _ => None,
        }
    }
}

/// An authored physical material used by the simulation model.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModeledMaterial {
    pub id: ObjectId,
    pub name: String,
    pub provenance: Option<String>,
}

/// Derive a bill of materials for a resolved System without preparing software or geometry.
pub fn derive(root: &ResolvedRoot) -> Result<SystemBom, String> {
    if root.root().kind() != Kind::System {
        return Err("Choose a System to derive its bill of materials.".into());
    }
    root.require_valid()?;
    let system = root.root().header();
    let mut items = BTreeMap::new();
    for occurrence in &root.occurrences {
        let document = &root.definitions[&occurrence.source].document;
        let Definition::Assembly(component) = document.definition() else {
            continue;
        };
        if component.kind() != Kind::Component || document.is_composite_component() {
            continue;
        }
        let header = document.header();
        let identity = (occurrence.definition.clone(), header.version.clone());
        let item = items.entry(identity).or_insert_with(|| {
            let (modeled_materials, uses_default_material) = modeled_materials(document, component);
            BomItem {
                definition: DefinitionOrigin {
                    uid: occurrence.definition.clone(),
                    version: header.version.clone(),
                },
                origin: header.origin.clone(),
                name: header.name.clone(),
                occurrences: Vec::new(),
                procurement: component.procurement.clone(),
                modeled_materials,
                uses_default_material,
            }
        });
        item.occurrences.push(occurrence.path.instances.clone());
    }
    let items = items
        .into_values()
        .map(|mut item| {
            item.occurrences.sort_unstable();
            item
        })
        .collect();
    Ok(SystemBom {
        system: DefinitionOrigin {
            uid: system
                .uid
                .clone()
                .ok_or("The System needs a definition UID.")?,
            version: system.version.clone(),
        },
        name: system.name.clone(),
        items,
    })
}

fn modeled_materials(
    document: &SourceDocument,
    component: &Assembly,
) -> (Vec<ModeledMaterial>, bool) {
    let mut ids = BTreeSet::new();
    let mut uses_default_material = false;
    for solid in &component.solids {
        match &solid.physical {
            MaterialRef::Local(id) => {
                ids.insert(id);
            }
            MaterialRef::Default => uses_default_material = true,
        }
        // A region without its own assignment inherits the Solid material.
        ids.extend(
            solid
                .regions
                .iter()
                .filter_map(|region| match &region.physical {
                    MaterialRef::Local(id) => Some(id),
                    MaterialRef::Default => None,
                }),
        );
    }
    let materials = ids
        .into_iter()
        .filter_map(|id| document.materials().get(id))
        .map(|material| ModeledMaterial {
            id: material.id.clone(),
            name: material.name.clone(),
            provenance: material.provenance.clone(),
        })
        .collect();
    (materials, uses_default_material)
}
