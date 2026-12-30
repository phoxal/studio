//! Both the drop highlight and the staged fit use the physical parent's frame.
//! The operator can still move or rotate the part before committing.
use super::*;
use crate::{imported::SurfaceSample, source::Geometry};
use rapier3d::prelude::{Ray, Vector};
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Face {
    Left,
    Right,
    Top,
    Front,
    Rear,
    Bottom,
}

impl Face {
    const ALL: [Self; 6] = [
        Self::Left,
        Self::Right,
        Self::Top,
        Self::Front,
        Self::Rear,
        Self::Bottom,
    ];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Left => "Left",
            Self::Right => "Right",
            Self::Top => "Top",
            Self::Front => "Front",
            Self::Rear => "Rear",
            Self::Bottom => "Bottom",
        }
    }

    fn rotation(self) -> DQuat {
        use std::f64::consts::{FRAC_PI_2, PI};
        match self {
            Self::Left => DQuat::from_rotation_x(-FRAC_PI_2),
            Self::Right => DQuat::from_rotation_x(FRAC_PI_2),
            Self::Top => DQuat::IDENTITY,
            Self::Front => DQuat::from_rotation_y(FRAC_PI_2),
            Self::Rear => DQuat::from_rotation_y(-FRAC_PI_2),
            Self::Bottom => DQuat::from_rotation_x(PI),
        }
    }
}

/// A box offers six centers. A mesh offers an exact point on a visible triangle.
#[derive(Clone, Copy)]
pub(crate) struct Contact {
    pub side: Face,
    pub point: Option<Pose>,
}

impl From<Face> for Contact {
    fn from(side: Face) -> Self {
        Self { side, point: None }
    }
}

impl Contact {
    pub(crate) fn preview(
        self,
        editor: &mut Editor,
        model: &'static str,
        alternative: Option<Face>,
    ) {
        if let Some(draft) = &mut editor.assembly.tentative {
            draft.suggestion = Some(Suggestion {
                contact: self,
                alternative,
                model,
                label: draft.form.include.label.clone(),
            });
        }
    }

    /// Keep a predictable roll when the surface is sloped, including the underside.
    fn mesh(parent: Pose, point: DVec3, normal: DVec3) -> Option<Self> {
        let local = normal.try_normalize()?;
        let alignment = |side: Face| (side.rotation() * DVec3::Z).dot(local);
        let side = Face::ALL
            .into_iter()
            .max_by(|a, b| alignment(*a).total_cmp(&alignment(*b)))?;
        let frame = side.rotation();
        let rotation = DQuat::from_rotation_arc(frame * DVec3::Z, local) * frame;
        Some(Self {
            side,
            point: Some(mechanics::compose(
                parent,
                Pose {
                    position: point.to_array(),
                    rotation: rotation.to_array(),
                },
            )),
        })
    }
}

pub(super) struct Suggestion {
    contact: Contact,
    alternative: Option<Face>,
    pub(super) model: &'static str,
    label: Option<String>,
}

impl Draft {
    pub(super) fn occupied(&self, pose: Pose) -> bool {
        let position = DVec3::from_array(pose.position);
        self.boundary
            .owner
            .definition()
            .children()
            .iter()
            .any(|part| {
                part.reference == self.form.include.reference
                    && DVec3::from_array(part.pose.position).distance_squared(position) < 1e-12
            })
    }

    /// A click offers a free side. An explicit drop always keeps the chosen face.
    pub(super) fn suggested_pose(&mut self) -> Option<Pose> {
        let request = self.suggestion.as_ref()?;
        let fit = self.fit.as_ref()?;
        let mut face = request.contact.side;
        let mut pose = fit.contact(request.contact);
        if let Some(alternative) = request.alternative
            && pose.is_none_or(|value| self.occupied(value))
            && let Some(other) = fit.on_face(alternative)
            && !self.occupied(other)
        {
            face = alternative;
            pose = Some(other);
        }
        let pose = pose?;
        self.suggest_name(face);
        Some(pose)
    }

    pub(super) fn suggest_name(&mut self, face: Face) {
        let Some(request) = &mut self.suggestion else {
            return;
        };
        if self.form.include.label == request.label {
            let base = format!("{} {}", face.label(), request.model);
            request.label = Some(crate::assembly_ui::unique_label(
                &self.boundary.owner,
                &base,
            ));
            self.form.include.label.clone_from(&request.label);
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Chassis {
    parent: Pose,
    box_size: Option<DVec3>,
}

impl Chassis {
    pub(crate) fn for_robot(editor: &Editor) -> Option<(assembly::Address, Self)> {
        let graph = editor.graph.as_ref()?;
        let scope = &editor.occurrence;
        let address = crate::assembly_ui::placement_contact::physical_parent(graph, scope, None)?;
        let frame = Self::at(graph, scope, &address)?;
        Some((address, frame))
    }

    fn at(graph: &Graph, scope: &[InstanceId], address: &assembly::Address) -> Option<Self> {
        let body = graph.bodies.get(address)?;
        let box_size = match body.solid.geometry {
            Geometry::Box(size) => Some(DVec3::from_array(size)),
            Geometry::Imported { .. } => None,
            _ => return None,
        };
        Some(Self {
            parent: mechanics::relative(*graph.placements.get(scope)?, body.pose),
            box_size,
        })
    }

    pub(crate) fn surface(
        self,
        position: [f64; 3],
        direction: [f64; 3],
    ) -> Option<(Contact, Option<[DVec3; 4]>)> {
        let orientation = DQuat::from_array(self.parent.rotation);
        let normal = orientation.inverse() * DVec3::from_array(direction);
        let Some(size) = self.box_size else {
            let at = orientation.inverse()
                * (DVec3::from_array(position) - DVec3::from_array(self.parent.position));
            return Some((Contact::mesh(self.parent, at, normal)?, None));
        };
        let face = Face::ALL
            .into_iter()
            .find(|f| (f.rotation() * DVec3::Z).dot(normal) > 0.999)?;
        let half = |axis| face.rotation() * axis * size * 0.5;
        let (x, y) = (half(DVec3::X), half(DVec3::Y));
        let c = half(DVec3::Z);
        let corners = [c - x - y, c + x - y, c + x + y, c - x + y]
            .map(|p| DVec3::from_array(self.parent.position) + orientation * p);
        Some((face.into(), Some(corners)))
    }

    /// A center ray may pass through a cutout. Never substitute a bounding box
    /// face, the collider or a fabricated contact when it misses the mesh.
    fn side(self, side: Face, asset: Option<&crate::imported::Asset>) -> Option<Pose> {
        let rotation = side.rotation();
        let axis = rotation * DVec3::Z;
        if let Some(size) = self.box_size {
            return Some(mechanics::compose(
                self.parent,
                Pose {
                    position: (axis * size * 0.5).to_array(),
                    rotation: rotation.to_array(),
                },
            ));
        }
        let asset = asset?;
        let (lo, hi) = asset.bounds;
        let (lo, hi) = (DVec3::from_array(lo), DVec3::from_array(hi));
        let radius = lo.distance(hi);
        let origin = lo.midpoint(hi) + axis * radius;
        let ray = Ray::new(
            Vector::from_array(origin.to_array()),
            -Vector::from_array(axis.to_array()),
        );
        let hit = asset.trace(&ray, 2. * radius, SurfaceSample::Geometry)?;
        Contact::mesh(
            self.parent,
            origin - axis * hit.distance,
            DVec3::from_array(hit.normal.to_array()),
        )?
        .point
    }
}

pub(super) struct Fit {
    mesh: bool,
    base: DVec3,
    sides: [Option<Pose>; 6],
}

impl Fit {
    pub(super) fn new(draft: &Draft) -> Option<Self> {
        let stage = draft.stage.as_ref()?;
        let graph = &stage.graph;
        let scope = &draft.boundary.scope;
        let (parent, _) = draft.offset_pair()?;
        let address = graph.endpoint(scope, &parent).ok()?.body;
        let frame = Chassis::at(graph, scope, &address)?;
        let body = &graph.bodies[&address];
        let asset = crate::assets::key(&body.source, &body.solid.geometry)
            .and_then(|k| stage.candidate.assets.get(&k))
            .map(AsRef::as_ref);
        let sides = Face::ALL.map(|face| frame.side(face, asset));
        let child = assembly::child_scope(scope, &draft.boundary.child);
        let placement = *graph.placements.get(&child)?;
        let (low, high) = crate::assembly_ui::placement::bounds_in_frame(
            graph,
            scope,
            &stage.candidate.assets,
            &child,
            true,
            Some(placement),
        )?;
        let mut base = (high + low) * 0.5;
        base.z = low.z;
        // Round only the automatic placement suggestion to a micrometre.
        let base = (base * 1e6).round() / 1e6;
        Some(Self {
            mesh: frame.box_size.is_none(),
            base,
            sides,
        })
    }

    fn contact(&self, target: Contact) -> Option<Pose> {
        let mut pose = target.point.or(self.sides[target.side as usize])?;
        let orientation = DQuat::from_array(pose.rotation);
        pose.position = (DVec3::from_array(pose.position) - orientation * self.base).to_array();
        Some(pose)
    }

    fn on_face(&self, face: Face) -> Option<Pose> {
        self.contact(face.into())
    }

    pub(super) fn controls(&self, ui: &mut egui::Ui, draft: &Draft) -> Option<(Face, Pose)> {
        let mut preview = None;
        let current = draft.form.include.pose;
        let enabled = draft.fields.all_valid();
        ui.vertical(|ui| {
            ui.label(if self.mesh {"Fit to mesh"} else {"Fit to face"});
            let space=ui.spacing().item_spacing.x;
            let width=((ui.available_width()-2.*space)/3.).floor().max(58.);
            for row in Face::ALL.chunks(3) {
                ui.horizontal(|ui|{
                    for &face in row {
                        let pose=self.on_face(face);
                        let centered=pose.is_some_and(|p|at_pose(current,p));
                        let button=egui::Button::selectable(centered,face.label()).frame_when_inactive(true);
                        let response=ui.add_enabled_ui(enabled && pose.is_some(),|ui|ui.add_sized([width,28.],button)).inner;
                        let hint=if self.mesh {"Align the base to the first surface at the center of this side. Check clearance before placing."}else{"Center the base on this face. Drag the part to adjust the fit."};
                        if response.on_hover_text(hint).on_disabled_hover_text(if pose.is_none() {"No mesh at the center of this side. Drag the device onto a surface instead."} else {"Correct the placement values first."}).clicked() && let Some(pose)=pose {
                            preview=Some((face,pose));
                        }
                    }
                });
            }
        });
        preview
    }
}

fn at_pose(a: Pose, b: Pose) -> bool {
    DVec3::from_array(a.position).distance_squared(DVec3::from_array(b.position)) < 1e-12
        && DQuat::from_array(a.rotation)
            .dot(DQuat::from_array(b.rotation))
            .abs()
            > 1. - 1e-9
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mesh_picks_follow_sloped_faces_and_plane_offsets_after_rotation() {
        let q = DQuat::from_euler(bevy::math::EulerRot::XYZ, 0.93, -1.23, 1.96);
        let frame = Chassis {
            parent: Pose {
                position: [0.3, -1.2, 0.12],
                rotation: q.to_array(),
            },
            box_size: None,
        };
        let fit = Fit {
            base: DVec3::new(0.011, -0.002, 0.03),
            mesh: true,
            sides: [None; 6],
        };
        let point = DVec3::new(0.05, 0.009, -0.12);
        for n in [
            DVec3::NEG_Z,
            DVec3::new(0.75, -0.35, 0.55),
            DVec3::new(-0.2, 0.98, -0.02),
        ] {
            let normal = q * n.normalize();
            let (hit, corners) = frame.surface(point.to_array(), normal.to_array()).unwrap();
            assert!(corners.is_none());
            assert!(fit.on_face(hit.side).is_none());
            let pose = fit.contact(hit).unwrap();
            let rotation = DQuat::from_array(pose.rotation);
            assert!((rotation * DVec3::Z).distance(normal) < 1e-10);
            assert!(
                (DVec3::from_array(pose.position) + rotation * fit.base).distance(point) < 1e-10
            );
        }
    }

    #[test]
    fn the_highlight_and_base_coincide_on_every_face_of_a_rotated_chassis() {
        let q = DQuat::from_rotation_z(1.3) * DQuat::from_rotation_x(-0.7);
        let size = DVec3::new(0.65, 0.42, 0.10);
        let frame = Chassis {
            parent: Pose {
                position: [3., 4., 5.],
                rotation: q.to_array(),
            },
            box_size: Some(size),
        };
        let fit = Fit {
            mesh: false,
            sides: Face::ALL.map(|face| frame.side(face, None)),
            base: DVec3::new(0.04, -0.01, -0.02),
        };
        let origin = DVec3::from_array(frame.parent.position);
        for (face, n) in [
            (Face::Top, DVec3::Z),
            (Face::Bottom, -DVec3::Z),
            (Face::Left, DVec3::Y),
            (Face::Right, -DVec3::Y),
            (Face::Front, DVec3::X),
            (Face::Rear, -DVec3::X),
        ] {
            let normal = q * n;
            let (detected, corners) = frame.surface([0.; 3], normal.to_array()).unwrap();
            let corners = corners.unwrap();
            assert!(detected.side == face, "{}", face.label());
            let center = origin + q * (size * n * 0.5);
            let preview = fit.on_face(face).unwrap();
            let base = DVec3::from_array(preview.position)
                + DQuat::from_array(preview.rotation) * fit.base;
            assert!(base.distance(center) < 1e-10);
            assert!((corners.into_iter().sum::<DVec3>() * 0.25).distance(center) < 1e-10);
            for point in corners {
                assert!(((point - center).dot(normal)).abs() < 1e-10);
                let local = q.inverse() * (point - origin);
                assert!(local.abs().distance(size * 0.5) < 1e-10);
            }
        }
        assert!(
            frame
                .surface([0.; 3], (q * DVec3::ONE.normalize()).to_array())
                .is_none()
        );
    }
}
