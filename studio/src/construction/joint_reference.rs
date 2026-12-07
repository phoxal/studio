//! Pick exact Joint anchors and directions in the active Component.
use super::{Fields, JointForm, JointKind};
use crate::{
    app::Editor,
    assets::step::{PickHit, PickKind},
    mechanics,
    preparation::Job,
    source::Definition,
    viewport,
};
use bevy::math::{DQuat, DVec3};
use bevy_egui::egui;

#[derive(Clone, Copy)]
enum Pick {
    Point,
    Vertex,
    Face,
    Edge,
}

impl Pick {
    fn kind(self) -> PickKind {
        match self {
            Self::Point => PickKind::Face,
            Self::Vertex => PickKind::Vertex,
            Self::Face => PickKind::FaceAxis,
            Self::Edge => PickKind::Edge,
        }
    }

    fn prompt(self) -> &'static str {
        match self {
            Self::Point => "Pick a point on either Solid",
            Self::Vertex => "Click near a visible vertex on either Solid",
            Self::Face => "Pick a planar or cylindrical face",
            Self::Edge => "Pick a straight or circular edge",
        }
    }

    fn candidate(self, hit: Option<PickHit>) -> Result<Reference, String> {
        let candidate = match (self, hit) {
            (Self::Point, Some(PickHit::Face { point_m, .. })) => {
                Reference::point(point_m, "Surface point")
            }
            (Self::Vertex, Some(PickHit::Vertex { point_m, .. })) => {
                Reference::point(point_m, "Vertex")
            }
            (Self::Vertex, Some(PickHit::AmbiguousVertex { .. })) => {
                return Err("More than one vertex is equally close. Zoom in or pick closer to one vertex.".into());
            }
            (Self::Vertex, _) => return Err("Click closer to a visible vertex.".into()),
            (Self::Face, Some(PickHit::Face { surface, axis: Some(axis), .. }))
                if surface == "cylinder" =>
            {
                Reference::direction(axis.origin_m, axis.direction, "Cylinder axis")
            }
            (Self::Face, Some(PickHit::Face { surface, point_m, normal: Some(normal), .. }))
                if surface == "plane" =>
            {
                Reference::direction(point_m, normal, "Planar face normal")
            }
            (Self::Edge, Some(PickHit::Edge { curve, axis: Some(axis), .. })) => {
                let label = if curve == "circle" { "Circular edge axis" } else { "Straight edge" };
                Reference::direction(axis.origin_m, axis.direction, label)
            }
            (Self::Edge, _) => return Err(
                "Choose a unique straight or circular edge. Move away from a corner where the edges meet.".into(),
            ),
            (Self::Face, _) => return Err(
                "Choose the interior of a planar or cylindrical face to define one direction.".into(),
            ),
            (Self::Point, _) => return Err("Choose a visible point on either Solid.".into()),
        };
        Ok(candidate)
    }
}

struct Reference {
    origin: [f64; 3],
    axis: Option<[f64; 3]>,
    label: String,
}

impl Reference {
    fn point(origin: [f64; 3], label: impl Into<String>) -> Self {
        Self {
            origin,
            axis: None,
            label: label.into(),
        }
    }

    fn direction(origin: [f64; 3], axis: [f64; 3], label: impl Into<String>) -> Self {
        Self {
            origin,
            axis: Some(axis),
            label: label.into(),
        }
    }

    fn apply(self, form: &mut JointForm) {
        for (index, value) in self.origin.into_iter().enumerate() {
            set(
                &mut form.fields,
                &format!("construction.anchor{index}@"),
                "m",
                value,
            );
        }
        if let Some(axis) = self.axis {
            for (index, value) in axis.into_iter().enumerate() {
                set(
                    &mut form.fields,
                    &format!("construction.axis{index}@"),
                    "",
                    value,
                );
            }
            form.axis_confirmed = true;
        }
        form.preview_motion = None;
        form.motion_drag = Default::default();
        form.reference.label = Some(self.label);
        form.reference.cancel_pick();
    }
}

fn set(fields: &mut Fields, prefix: &str, unit: &str, value: f64) {
    fields.values.retain(|key, _| !key.starts_with(prefix));
    fields.originals.retain(|key, _| !key.starts_with(prefix));
    fields.baselines.retain(|key, _| !key.starts_with(prefix));
    fields.invalid.retain(|key| !key.starts_with(prefix));
    fields.dirty.retain(|key| !key.starts_with(prefix));
    fields.unreviewed.retain(|key| !key.starts_with(prefix));
    fields
        .values
        .insert(format!("{prefix}{unit}"), value.to_string());
}

#[derive(Default)]
pub(super) struct State {
    picking: Option<Pick>,
    pending: Option<Job<Option<PickHit>>>,
    label: Option<String>,
    error: Option<String>,
}

impl State {
    fn cancel_pick(&mut self) {
        self.picking = None;
        self.pending = None;
        self.error = None;
    }

    pub(super) fn picking(&self) -> bool {
        self.picking.is_some()
    }

    pub(super) fn use_coordinates(&mut self) {
        self.label = Some("Coordinates".into());
    }
}

pub(super) fn controls(ui: &mut egui::Ui, editor: &Editor, form: &mut JointForm) {
    let mut reference = None;
    let mut pick = None;
    let default_anchor = if form.align {
        "Alignment point"
    } else {
        "Current placement"
    };
    ui.horizontal_wrapped(|ui| {
        ui.label("Anchor");
        egui::ComboBox::from_id_salt("joint-anchor-reference")
            .selected_text(form.reference.label.as_deref().unwrap_or(default_anchor))
            .show_ui(ui, |ui| {
                if ui.button("Point on surface…").clicked() {
                    pick = Some(Pick::Point);
                }
                if ui.button("Vertex…").clicked() {
                    pick = Some(Pick::Vertex);
                }
                if form.kind != JointKind::Fixed {
                    if ui.button("Face normal or cylinder axis…").clicked() {
                        pick = Some(Pick::Face);
                    }
                    if ui.button("Straight or circular edge…").clicked() {
                        pick = Some(Pick::Edge);
                    }
                }
                if ui.button("Component origin").clicked() {
                    reference = Some(Reference::point([0.; 3], "Component origin"));
                }
                mounts(ui, editor, form, &mut reference);
            });
    });
    if let Some(pick) = pick {
        form.reference.cancel_pick();
        form.reference.picking = Some(pick);
        form.preview_motion = None;
        form.motion_drag = Default::default();
    }
    if let Some(reference) = reference {
        reference.apply(form);
    }
    if let Some(pick) = form.reference.picking {
        ui.horizontal_wrapped(|ui| {
            ui.weak(if form.reference.pending.is_some() {
                "Reading exact geometry…"
            } else {
                pick.prompt()
            });
            if ui.button("Cancel Pick").clicked() {
                form.reference.cancel_pick();
            }
        });
    }
    if let Some(error) = &form.reference.error {
        ui.colored_label(crate::ui::theme::ERROR.color(), error);
    }
}

fn mounts(ui: &mut egui::Ui, editor: &Editor, form: &JointForm, reference: &mut Option<Reference>) {
    let Some(document) = editor.document() else {
        return;
    };
    let Definition::Assembly(component) = document.definition() else {
        return;
    };
    let Some(graph) = &editor.graph else { return };
    for mount in component
        .mounts
        .iter()
        .filter(|mount| mount.body == form.a.id || mount.body == form.b.id)
    {
        let name = document.object_name(&mount.id);
        let label = format!("Mount · {name}");
        let interface = graph.mount(&editor.occurrence, &mount.id);
        if ui
            .add_enabled(interface.is_ok(), egui::Button::new(&label))
            .clicked()
            && let Ok(interface) = interface
        {
            let solid_pose = if mount.body == form.a.id {
                form.a.pose
            } else {
                form.aligned.filter(|_| form.align).unwrap_or(form.b.pose)
            };
            let mount_pose = mechanics::compose(solid_pose, interface.frame);
            let axis = DQuat::from_array(mount_pose.rotation) * DVec3::Z;
            *reference = Some(Reference::direction(
                mount_pose.position,
                axis.to_array(),
                label,
            ));
        }
    }
}

pub(crate) fn canvas(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    response: &egui::Response,
    enabled: bool,
) -> bool {
    let Some(pick) = editor
        .construction
        .joint
        .as_ref()
        .and_then(|form| form.reference.picking)
    else {
        return false;
    };
    let mut form = editor.construction.joint.take().unwrap();
    if editor.active.as_ref() != Some(&form.source)
        || editor
            .document()
            .is_none_or(|document| document.digest() != form.revision)
        || (!egui::Popup::is_any_open(ui.ctx())
            && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)))
    {
        form.reference.cancel_pick();
    } else if let Some(job) = &mut form.reference.pending {
        if let Some(result) = job.poll() {
            form.reference.pending = None;
            match result.and_then(|hit| pick.candidate(hit)) {
                Ok(reference) => reference.apply(&mut form),
                Err(error) => form.reference.error = Some(error),
            }
        }
    } else if enabled && let Some(cursor) = response.hover_pos() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
        let surface = viewport::surface(editor, cursor)
            .filter(|hit| hit.id == form.a.id || hit.id == form.b.id);
        if let Some(surface) = &surface
            && let Some(point) =
                crate::workbench::spatial::project(editor, DVec3::from_array(surface.position))
        {
            ui.painter().circle_stroke(
                point,
                6.,
                egui::Stroke::new(1.7, crate::ui::theme::ACCENT.color()),
            );
        }
        if response.clicked() && !ui.input(|input| input.modifiers.alt) {
            match surface
                .as_ref()
                .ok_or_else(|| "Choose geometry on either Joint endpoint.".to_owned())
                .and_then(|hit| viewport::pick_joint_reference(editor, hit, cursor, pick.kind()))
            {
                Ok(job) => {
                    form.reference.pending = Some(job);
                    form.reference.error = None;
                }
                Err(error) => form.reference.error = Some(error),
            }
        }
    }
    editor.construction.joint = Some(form);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        assets::step::PickRay,
        source::{Geometry, Pose},
    };
    use std::sync::atomic::AtomicBool;

    #[test]
    #[ignore = "requires PHOXAL_STEP_IMPORTER to name the native CAD worker"]
    fn joint_references_capture_exact_face_and_edge_axes() {
        let cylinder = Geometry::Cylinder {
            radius: 0.01,
            length: 0.03,
        };
        let box_shape = Geometry::Box([0.02, 0.02, 0.02]);
        for (geometry, pick, origin, ray, name, anchor, direction) in [
            (
                &cylinder,
                Pick::Face,
                [0.05, 0., 0.003],
                [-1., 0., 0.],
                "Cylinder axis",
                [0., 0., 0.003],
                DVec3::Z,
            ),
            (
                &cylinder,
                Pick::Face,
                [0., 0., 0.05],
                [0., 0., -1.],
                "Planar face normal",
                [0., 0., 0.015],
                DVec3::Z,
            ),
            (
                &cylinder,
                Pick::Edge,
                [0.00995, 0., 0.05],
                [0., 0., -1.],
                "Circular edge axis",
                [0., 0., 0.015],
                DVec3::Z,
            ),
            (
                &box_shape,
                Pick::Edge,
                [0.00995, 0., 0.05],
                [0., 0., -1.],
                "Straight edge",
                [0.01, 0., 0.01],
                DVec3::Y,
            ),
        ] {
            let hit = crate::assets::pick_reference(
                geometry,
                None,
                Pose::default(),
                PickRay {
                    kind: pick.kind(),
                    origin,
                    direction: ray,
                    range: 0.1,
                    tolerance: 0.0002,
                },
                &AtomicBool::new(false),
            )
            .unwrap_or_else(|error| panic!("{name}: {error}"));
            let reference = pick
                .candidate(hit)
                .unwrap_or_else(|error| panic!("{name}: {error}"));
            assert_eq!(reference.label, name);
            assert!(DVec3::from_array(reference.origin).distance(DVec3::from_array(anchor)) < 1e-8);
            assert!(
                (DVec3::from_array(reference.axis.unwrap())
                    .dot(direction)
                    .abs()
                    - 1.)
                    .abs()
                    < 1e-10
            );
        }
        assert!(Pick::Edge.candidate(None).err().unwrap().contains("corner"));
    }

    #[test]
    #[ignore = "requires PHOXAL_STEP_IMPORTER to name the native CAD worker"]
    fn joint_vertex_picks_an_exact_visible_corner_and_explains_ties() {
        let geometry = Geometry::Box([0.02; 3]);
        let pick = |origin, tolerance| {
            crate::assets::pick_reference(
                &geometry,
                None,
                Pose::default(),
                PickRay {
                    kind: Pick::Vertex.kind(),
                    origin,
                    direction: [0., 0., -1.],
                    range: 0.1,
                    tolerance,
                },
                &AtomicBool::new(false),
            )
            .unwrap()
        };
        let anchor = Pick::Vertex
            .candidate(pick([0.00995, 0.00995, 0.05], 0.0002))
            .expect("a unique front corner");
        assert_eq!(anchor.label, "Vertex");
        assert!(DVec3::from_array(anchor.origin).distance(DVec3::splat(0.01)) < 1e-8);
        assert!(anchor.axis.is_none());
        assert!(pick([0., 0., 0.05], 0.0002).is_none());
        let tie = pick([0., 0., 0.05], 0.015);
        assert!(matches!(tie, Some(PickHit::AmbiguousVertex { .. })));
        assert!(
            Pick::Vertex
                .candidate(tie)
                .err()
                .unwrap()
                .contains("equally close")
        );
    }
}
