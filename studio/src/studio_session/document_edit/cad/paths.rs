//! Close an authored outline using the same geometry as Studio's profile action.

use super::component;
use crate::source::{CadProfile, ComponentSketch, Edit, SketchProfile, SourceDocument};
use phoxal::model::identity::ObjectId;
use phoxal_geometry::sketch::{Boundary, CutoutFit, join_paths};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Turn the specified paths into a closed Sketch profile or cutout.
#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(in crate::studio_session) struct Create {
    /// An existing Sketch in the edited Component.
    sketch: String,
    /// Distinct open path IDs that form one exact closed outline.
    #[schemars(length(min = 1, max = ComponentSketch::MAX_OPEN_PATHS))]
    paths: Vec<String>,
    destination: Destination,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Destination {
    Profile {
        /// A new local profile ID.
        id: String,
    },
    Cutout {
        /// The enclosing profile to receive the new cutout.
        profile: String,
    },
}

impl Create {
    pub(in crate::studio_session) fn into_edit(
        self,
        document: &SourceDocument,
    ) -> Result<Edit, String> {
        let component = component(document)?;
        let mut sketch = component
            .sketches
            .iter()
            .find(|sketch| sketch.id.as_str() == self.sketch)
            .cloned()
            .ok_or_else(|| format!("No Sketch named {}.", self.sketch))?;
        if self.paths.is_empty() || self.paths.len() > ComponentSketch::MAX_OPEN_PATHS {
            return Err("Select between one and 64 paths.".into());
        }
        let mut selected = BTreeSet::new();
        for path in self.paths {
            let id = ObjectId::new(path).map_err(|error| error.to_string())?;
            if !sketch.open_paths.iter().any(|path| path.id == id) {
                return Err(format!("Sketch {} has no open path {id}.", sketch.id));
            }
            if sketch
                .line_constraints
                .iter()
                .any(|constraint| constraint.references(&id))
            {
                return Err(format!(
                    "Remove the line relationships on {id} before joining it."
                ));
            }
            if !selected.insert(id) {
                return Err("Select each open path only once.".into());
            }
        }
        let paths = sketch
            .open_paths
            .iter()
            .filter(|path| selected.contains(&path.id))
            .cloned()
            .collect::<Vec<_>>();
        let keep_paths = sketch
            .tangent_arcs
            .iter()
            .any(|arc| selected.contains(&arc.source) || selected.contains(&arc.target))
            || sketch
                .profiles
                .iter()
                .any(|profile| profile.source_paths.iter().any(|id| selected.contains(id)));
        let outline = CadProfile::Contour(join_paths(&paths).map_err(|error| error.message())?);
        match self.destination {
            Destination::Profile { id } => {
                let id = ObjectId::new(id).map_err(|error| error.to_string())?;
                if sketch.profiles.iter().any(|profile| profile.id == id)
                    || sketch.construction_lines.iter().any(|line| line.id == id)
                    || sketch
                        .open_paths
                        .iter()
                        .any(|path| path.id == id && (keep_paths || !selected.contains(&id)))
                    || sketch.points.iter().any(|point| point.id == id)
                {
                    return Err(format!("The Sketch already uses the local ID {id}."));
                }
                sketch.profiles.push(SketchProfile {
                    id,
                    exterior: outline,
                    cutouts: Vec::new(),
                    section: None,
                    source_paths: if keep_paths {
                        paths.iter().map(|path| path.id.clone()).collect()
                    } else {
                        Vec::new()
                    },
                });
            }
            Destination::Cutout { profile } => {
                if keep_paths {
                    return Err(
                        "Use a separate profile to keep the selected path relationships.".into(),
                    );
                }
                let enclosing = sketch
                    .profiles
                    .iter_mut()
                    .find(|region| region.id.as_str() == profile)
                    .ok_or_else(|| format!("Sketch {} has no profile {profile}.", sketch.id))?;
                let inner = Boundary::new(&outline).ok_or("The cutout boundary is invalid.")?;
                let outer = Boundary::new(&enclosing.exterior)
                    .ok_or("The enclosing profile boundary is invalid.")?;
                match outer.cutout_fit(&inner, &enclosing.cutouts) {
                    CutoutFit::Fits => enclosing.cutouts.push(outline),
                    CutoutFit::Outside => {
                        return Err(format!(
                            "The new cutout must fit strictly inside {profile}."
                        ));
                    }
                    CutoutFit::OverlapsCutout => {
                        return Err(format!(
                            "The new cutout touches or overlaps a cutout in {profile}."
                        ));
                    }
                    CutoutFit::AtLimit => {
                        return Err(format!(
                            "{profile} already has the maximum number of cutouts."
                        ));
                    }
                }
            }
        }
        if !keep_paths {
            sketch
                .open_paths
                .retain(|path| !selected.contains(&path.id));
        }
        Ok(Edit::UpsertSketch(sketch))
    }
}
