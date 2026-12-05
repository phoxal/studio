//! Numeric fields for a local frame or a linked CAD Box face.

use bevy::math::{DQuat, DVec3, EulerRot};
use bevy_egui::egui;
use phoxal::model::identity::ObjectId;

use crate::{
    app::Editor,
    construction::Fields,
    model::Axis,
    source::{MountPlacement, Pose},
    ui::{theme, widgets},
};

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Local,
    StockFace,
}

impl Mode {
    fn label(self) -> &'static str {
        match self {
            Self::Local => "Solid coordinates",
            Self::StockFace => "Linked CAD Box face",
        }
    }
}

pub(super) struct Draft {
    pub(super) placement: MountPlacement,
    fields: Fields,
}

impl Draft {
    pub(super) fn new(placement: MountPlacement) -> Self {
        Self {
            placement,
            fields: Fields::default(),
        }
    }

    fn mode(&self) -> Mode {
        match self.placement {
            MountPlacement::Local(_) => Mode::Local,
            MountPlacement::StockFace { .. } => Mode::StockFace,
        }
    }

    pub(super) fn has_changes(&self) -> bool {
        self.fields.has_changes()
    }

    pub(super) fn valid(&self, box_base: Option<&ObjectId>) -> bool {
        self.fields.all_valid()
            && match &self.placement {
                MountPlacement::Local(_) => true,
                MountPlacement::StockFace { base, .. } => Some(base) == box_base,
            }
    }

    pub(super) fn viewport_pose(&self, box_base: Option<(&ObjectId, [f64; 3])>) -> Option<Pose> {
        match &self.placement {
            MountPlacement::Local(pose) => Some(*pose),
            MountPlacement::StockFace {
                base,
                side,
                anchor_m,
                offset_m,
                rotation,
            } => {
                let (available, size) = box_base?;
                if base != available {
                    return None;
                }
                let normal = side.vector();
                let mut tangent = anchor_m.iter().copied();
                Some(Pose {
                    position: std::array::from_fn(|axis| {
                        if normal[axis] == 0. {
                            tangent.next().unwrap()
                        } else {
                            normal[axis] * (size[axis] * 0.5 + offset_m)
                        }
                    }),
                    rotation: *rotation,
                })
            }
        }
    }

    pub(super) fn set_viewport_pose(&mut self, pose: Pose, size: [f64; 3]) {
        match &mut self.placement {
            MountPlacement::Local(local) => *local = pose,
            MountPlacement::StockFace {
                side,
                anchor_m,
                offset_m,
                rotation,
                ..
            } => {
                let normal = side.vector();
                let mut tangent = anchor_m.iter_mut();
                for (axis, sign) in normal.into_iter().enumerate() {
                    if sign == 0. {
                        *tangent.next().unwrap() = pose.position[axis];
                    } else {
                        *offset_m = pose.position[axis] * sign - size[axis] * 0.5;
                    }
                }
                *rotation = pose.rotation;
            }
        }
        self.fields = Fields::default();
    }

    pub(super) fn pick_viewport_surface(
        &mut self,
        point: DVec3,
        normal: DVec3,
        box_base: Option<(&ObjectId, [f64; 3])>,
    ) -> Result<(), &'static str> {
        let normal = normal
            .try_normalize()
            .ok_or("The surface normal is unavailable.")?;
        let rotation = DQuat::from_rotation_arc(DVec3::Z, normal).to_array();
        if let MountPlacement::StockFace { .. } = &self.placement {
            let (base, size) = box_base.ok_or("Pick a face on a Solid with a CAD Box base.")?;
            let side = [
                Axis::PositiveX,
                Axis::NegativeX,
                Axis::PositiveY,
                Axis::NegativeY,
                Axis::PositiveZ,
                Axis::NegativeZ,
            ]
            .into_iter()
            .find(|side| DVec3::from_array(side.vector()).dot(normal) > 1. - 1e-8)
            .ok_or("Pick a flat face from the original Box stock.")?;
            let stock = side.vector();
            let plane = stock
                .iter()
                .position(|coordinate| *coordinate != 0.)
                .unwrap();
            if (point[plane] * stock[plane] - 0.5 * size[plane]).abs() > 1e-6 {
                return Err("Pick a face from the original Box stock.");
            }
            self.placement = MountPlacement::StockFace {
                base: base.clone(),
                side,
                anchor_m: [0.; 2],
                offset_m: 0.,
                rotation,
            };
            let mut position = point.to_array();
            position[plane] = 0.5 * size[plane] * stock[plane];
            self.set_viewport_pose(Pose { position, rotation }, size);
        } else {
            self.set_viewport_pose(
                Pose {
                    position: point.to_array(),
                    rotation,
                },
                [0.; 3],
            );
        }
        Ok(())
    }

    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        editor: &Editor,
        box_base: Option<&ObjectId>,
        resolved: Option<Pose>,
    ) {
        let before = self.mode();
        let mut mode = before;
        if box_base.is_some() || before == Mode::StockFace {
            widgets::form::stacked_choice(
                ui,
                "mount-placement",
                "Placement source",
                mode.label(),
                |ui| {
                    widgets::form::menu_choice(ui, &mut mode, Mode::Local, Mode::Local.label());
                    ui.add_enabled_ui(box_base.is_some(), |ui| {
                        widgets::form::menu_choice(
                            ui,
                            &mut mode,
                            Mode::StockFace,
                            Mode::StockFace.label(),
                        );
                    });
                },
            );
        }
        if mode != before {
            match (&self.placement, mode) {
                (MountPlacement::Local(pose), Mode::StockFace) => {
                    if let Some(base) = box_base {
                        self.placement = MountPlacement::StockFace {
                            base: base.clone(),
                            side: Axis::PositiveZ,
                            anchor_m: [pose.position[0], pose.position[1]],
                            offset_m: 0.,
                            rotation: pose.rotation,
                        };
                    }
                }
                (MountPlacement::StockFace { rotation, .. }, Mode::Local) => {
                    self.placement = MountPlacement::Local(Pose {
                        position: resolved.map_or([0.; 3], |pose| pose.position),
                        rotation: *rotation,
                    });
                }
                _ => {}
            }
            self.fields = Fields::default();
        }
        self.fields.valid = true;
        match &mut self.placement {
            MountPlacement::Local(pose) => {
                ui.weak("Position and rotation are relative to the owning Solid.");
                crate::mechanism_edit::pose(ui, editor, &mut self.fields, "mount", pose);
            }
            MountPlacement::StockFace {
                base,
                side,
                anchor_m,
                offset_m,
                rotation,
            } => {
                ui.label(format!("CAD Box base {base}"));
                match box_base {
                    Some(actual) if actual != base => {
                        ui.colored_label(
                            theme::WARNING.color(),
                            "The referenced Box base is unavailable.",
                        );
                        if widgets::action(
                            ui,
                            &format!("Use Box base {actual}"),
                            widgets::Action::Ordinary,
                            true,
                        )
                        .clicked()
                        {
                            *base = actual.clone();
                        }
                    }
                    None => {
                        ui.colored_label(
                            theme::WARNING.color(),
                            "Choose a Solid with a CAD Box base or use Solid coordinates.",
                        );
                    }
                    _ => {}
                }
                let previous_side = *side;
                widgets::form::stacked_choice(
                    ui,
                    "mount-stock-side",
                    "Box face",
                    side.name(),
                    |ui| {
                        for axis in [
                            Axis::PositiveX,
                            Axis::NegativeX,
                            Axis::PositiveY,
                            Axis::NegativeY,
                            Axis::PositiveZ,
                            Axis::NegativeZ,
                        ] {
                            widgets::form::menu_choice(ui, side, axis, axis.name());
                        }
                    },
                );
                let axes = anchor_axes(*side);
                if previous_side != *side {
                    let previous_axes = anchor_axes(previous_side);
                    *anchor_m = axes.map(|axis| {
                        previous_axes
                            .iter()
                            .position(|old| *old == axis)
                            .map_or(0., |index| anchor_m[index])
                    });
                    self.fields = Fields::default();
                }
                let (_, unit_scale) = crate::ui::quantity::preferred(ui.ctx(), "m", 1.);
                let limit = MountPlacement::MAX_STOCK_ANCHOR_M / unit_scale;
                for (axis, value) in axes.into_iter().zip(anchor_m) {
                    *value = self.fields.number_with_spec(
                        ui,
                        &format!("mount.anchor.{axis}"),
                        &format!("Anchor {axis}"),
                        *value,
                        ("m", 1.),
                        |spec| {
                            spec.round_coordinate = true;
                            spec.step = 0.001 / unit_scale;
                            spec.hard_range = Some(-limit..=limit);
                        },
                    );
                }
                *offset_m = self.fields.number_with_spec(
                    ui,
                    "mount.normal_offset",
                    "Normal offset",
                    *offset_m,
                    ("m", 1.),
                    |spec| {
                        spec.precision = 6;
                        spec.trim_trailing_zeros = true;
                        spec.step = 0.001 / unit_scale;
                    },
                );
                ui.weak(
                    "A positive offset follows the outward normal. Rotation uses the Solid axes.",
                );
                let (x, y, z) = DQuat::from_array(*rotation).to_euler(EulerRot::XYZ);
                let before = [x, y, z];
                let after = self.fields.vector(
                    ui,
                    "mount.face.rotation",
                    "Rotation XYZ",
                    before,
                    ("deg", std::f64::consts::PI / 180.),
                    false,
                );
                if before != after {
                    let [x, y, z] = after;
                    *rotation = DQuat::from_euler(EulerRot::XYZ, x, y, z).to_array();
                }
            }
        }
    }
}

fn anchor_axes(side: Axis) -> [&'static str; 2] {
    match side {
        Axis::PositiveX | Axis::NegativeX => ["Y", "Z"],
        Axis::PositiveY | Axis::NegativeY => ["X", "Z"],
        Axis::PositiveZ | Axis::NegativeZ => ["X", "Y"],
    }
}
