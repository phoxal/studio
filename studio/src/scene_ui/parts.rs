//! Placement owns the center and clearance. The source mesh keeps its native coordinates.
use super::{Editor, cancel};
use crate::{
    assembly_ui::design::assets::Staged,
    documents::{ComponentDraft, DocumentSession},
    source::{Edit, Geometry, Pose, Primary, Solid},
};
use phoxal::model::identity::{DefinitionUid, ObjectId};
use std::sync::Arc;

#[derive(Clone, Copy)]
pub(crate) struct RoomPlacement {
    pub chassis: bool,
    pub size: [f64; 3],
    pub center: [f64; 3],
}

impl From<RoomPart> for RoomPlacement {
    fn from(part: RoomPart) -> Self {
        Self {
            chassis: part == RoomPart::Chassis,
            size: part.size(),
            center: [0.; 3],
        }
    }
}

impl RoomPlacement {
    pub(crate) fn mesh((low, high): ([f64; 3], [f64; 3])) -> Self {
        Self {
            chassis: true,
            size: std::array::from_fn(|i| high[i] - low[i]),
            center: std::array::from_fn(|i| low[i].midpoint(high[i])),
        }
    }

    pub(crate) fn base(&self) -> f64 {
        self.size[2] * 0.5 - self.center[2]
    }

    pub(crate) fn position(&self, solid: &Solid) -> [f64; 3] {
        std::array::from_fn(|i| solid.pose.position[i] + self.center[i])
    }

    pub(crate) fn place(
        self,
        editor: &mut Editor,
        mut solid: Solid,
        mesh: Option<(&str, &Arc<crate::imported::Asset>)>,
    ) -> Result<(), String> {
        check_placement(editor)?;
        editor.verify_write_owner()?;
        let pose = Pose {
            position: self.position(&solid),
            ..solid.pose
        };
        solid.pose = Pose {
            position: self.center.map(|v| -v),
            ..Default::default()
        };
        let name = if self.chassis {
            "Robot"
        } else {
            mesh.map_or("Box", |(label, _)| label)
        };
        let (mut candidate, draft) = crate::assembly_ui::design::draft_at(editor, name, pose)?;
        let session = editor.session.as_mut().ok_or("Open a room first.")?;
        let mut staged = Staged::default();
        let mut publication = None;
        let populate = |target: &mut DocumentSession, part: &ComponentDraft| {
            if let Some((_, asset)) = mesh {
                let key = crate::assets::source_key(&part.path, &solid.geometry)
                    .ok_or("The new mesh has no file path.")?;
                let stamp =
                    staged.publish(&part.path, &target.package, &key.path, &asset.source)?;
                publication = Some((part.path.clone(), key, stamp, asset));
            }
            let id = solid.id.clone();
            let label = mesh.map_or(
                if self.chassis { "Base plate" } else { "Box" },
                |(label, _)| label,
            );
            target.apply_checked(
                &part.path,
                &[
                    Edit::AddSolid(solid),
                    Edit::Rename {
                        id: id.clone(),
                        label: label.to_owned(),
                    },
                    Edit::SetPrimary(Primary::Body(id)),
                ],
                |document| staged.require_finished(document, &part.path),
            )
        };
        let view = if self.chassis {
            let uid = DefinitionUid::from_bytes(*uuid::Uuid::new_v4().as_bytes())
                .map_err(|error| error.to_string())?;
            session.finish_assembly_with_body(&draft, &candidate, "Chassis", uid, populate)?
        } else {
            populate(&mut candidate, &draft)?;
            session.finish_component_draft(&draft, &candidate, None)?
        };
        if let Some((owner, key, stamp, asset)) = publication {
            staged.finish(&view.definitions[&owner].document, &owner);
            editor.assets.reuse_verified([(&key, &stamp, asset)]);
        }
        editor.adopt_resolution(view);
        editor.select(ObjectId::new(draft.occurrence.as_str()).expect("validated occurrence"));
        if !self.chassis {
            crate::workbench::object_editor::keep_on_canvas(editor);
        } else if editor.resolved.as_ref().is_some_and(|root| {
            root.root().definition().children().len() == 1
                && root.occurrences.iter().all(|o| {
                    o.path
                        .instances
                        .first()
                        .is_none_or(|id| id == &draft.occurrence)
                })
        }) {
            // Remember the first small chassis at a useful scale when entering its design.
            // Leave the view alone once a room contains other objects.
            crate::viewport::fit(editor);
            editor.view.distance *= 1.65;
        }
        // A recovery or navigation error must not reinstate an already placed part.
        if let Err(error) = editor.persist_recovery() {
            editor.fail(error);
        } else if self.chassis
            && let Err(error) =
                crate::workbench::activity::open_occurrence(editor, &draft.occurrence)
        {
            editor.fail(error);
        }
        Ok(())
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum RoomPart {
    Box,
    Chassis,
}

impl RoomPart {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Box => "Box",
            Self::Chassis => "Robot chassis",
        }
    }

    pub(crate) fn size(self) -> [f64; 3] {
        match self {
            Self::Box => [0.24; 3],
            Self::Chassis => [0.28, 0.1, 0.04],
        }
    }

    pub(crate) fn color(self) -> [f64; 3] {
        match self {
            Self::Box => [0.94, 0.50, 0.19],
            Self::Chassis => [0.26, 0.49, 0.61],
        }
    }

    pub(crate) fn floor_height(self) -> f64 {
        match self {
            Self::Box => self.size()[2] * 0.5,
            // Leave room under the chassis for the first wheels.
            Self::Chassis => 0.09,
        }
    }

    fn preview(self) -> Solid {
        let mut solid = crate::construction::new_solid(Geometry::Box(self.size()));
        let [r, g, b] = self.color();
        solid.visual.color = Some([r, g, b, 1.]);
        solid.pose.position[2] = if self == Self::Box {
            0.5
        } else {
            self.floor_height()
        };
        solid
    }

    pub(crate) fn place_at(self, editor: &mut Editor, [x, y]: [f64; 2]) -> Result<(), String> {
        check_placement(editor)?;
        crate::assembly_ui::dismiss_clean_occurrence(editor);
        cancel(editor);
        let mut solid = self.preview();
        solid.pose.position = [x, y, self.floor_height()];
        RoomPlacement::from(self).place(editor, solid, None)
    }

    pub(crate) fn begin(self, editor: &mut Editor) -> Result<(), String> {
        check_placement(editor)?;
        crate::assembly_ui::dismiss_clean_occurrence(editor);
        cancel(editor);
        let mut solid = self.preview();
        solid.pose.position[0] =
            crate::assembly_ui::room_start_x(editor, &solid, self == Self::Chassis);
        editor.construction.place_solid(solid);
        editor.construction.room_part = Some(self.into());
        editor.revision = editor.revision.wrapping_add(1);
        Ok(())
    }
}

#[cfg(test)]
pub(crate) fn cube(editor: &mut Editor) -> Result<(), String> {
    RoomPlacement::from(RoomPart::Box).place(editor, RoomPart::Box.preview(), None)
}

pub(crate) fn can_add_part(editor: &Editor) -> bool {
    check_placement(editor).is_ok()
}

fn check_placement(editor: &Editor) -> Result<(), String> {
    if !editor.editable()
        || editor
            .document()
            .is_none_or(|document| !document.kind().is_world())
        || !crate::workbench::scene_authoring_setup(editor)
    {
        return Err("Choose Edit start or stop playback to add a part.".into());
    }
    if editor.edit_in_progress_except_occurrence_inspection() {
        return Err("Apply or cancel your changes before adding another part.".into());
    }
    Ok(())
}
