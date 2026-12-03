//! Author and configure a Joint between two Solids inside one integrated Component.
pub(in crate::studio_session::document_edit) mod travel;

use bevy::math::DVec3;
use phoxal::model::identity::ObjectId;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{
    mechanics,
    mechanism_edit::validate_joint_travel,
    source::{
        Actuation, Assembly, CompliantStop, Definition, Edit, Joint, JointKind, JointMechanics,
        Kind, MotorResponse, MotorServo, SourceDocument,
    },
};

fn integrated(document: &SourceDocument) -> Result<&Assembly, String> {
    match document.definition() {
        Definition::Assembly(component)
            if document.kind() == Kind::Component && !document.is_composite_component() =>
        {
            Ok(component)
        }
        _ => Err("Local Joints require an integrated Component.".into()),
    }
}

fn local_joint(document: &SourceDocument, id: &str) -> Result<Joint, String> {
    integrated(document)?
        .joints
        .iter()
        .find(|joint| joint.id.as_str() == id)
        .cloned()
        .ok_or_else(|| format!("No local Joint named '{id}' exists in this Component."))
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(in crate::studio_session::document_edit) struct LocalJoint {
    /// Stable Joint ID in this Component.
    id: String,
    /// Reference Solid's local ID.
    reference: String,
    /// Connected Solid's local ID, distinct from the reference.
    connected: String,
    /// Anchor relative to the Component origin, in metres.
    anchor_m: [f64; 3],
    motion: Motion,
    /// Allow contact between the connected Solids. Defaults to true.
    #[serde(default = "contacts_enabled")]
    collide: bool,
}

fn contacts_enabled() -> bool {
    true
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Motion {
    Fixed,
    Rotational {
        /// A nonzero direction in the Component frame. It is normalized before saving.
        axis: [f64; 3],
        /// Optional ordered lower and upper angles in degrees, including zero.
        limits_deg: Option<[f64; 2]>,
    },
    Linear {
        /// A nonzero direction in the Component frame. It is normalized before saving.
        axis: [f64; 3],
        /// Optional ordered lower and upper travel in metres, including zero.
        limits_m: Option<[f64; 2]>,
    },
}

impl LocalJoint {
    pub(in crate::studio_session::document_edit) fn into_edit(
        self,
        document: &SourceDocument,
    ) -> Result<Edit, String> {
        let component = integrated(document)?;
        let id = ObjectId::new(self.id).map_err(|error| error.to_string())?;
        if document.object_element(id.as_str()).is_some() {
            return Err(format!("The local object ID {id} is already in use."));
        }
        if self.reference == self.connected {
            return Err("Choose two distinct local Solids for the Joint.".into());
        }
        let solid = |id: &str| {
            component
                .solids
                .iter()
                .find(|solid| solid.id.as_str() == id)
                .ok_or_else(|| format!("No local Solid named '{id}' exists in this Component."))
        };
        let a = solid(&self.reference)?;
        let b = solid(&self.connected)?;
        let [frame_a, frame_b] = mechanics::joint_frames(a.pose, b.pose, self.anchor_m)?;
        let (kind, axis, limits) = match self.motion {
            Motion::Fixed => (JointKind::Fixed, DVec3::Z.to_array(), None),
            Motion::Rotational { axis, limits_deg } => (
                JointKind::Rotational,
                axis,
                limits_deg.map(|limits| limits.map(f64::to_radians)),
            ),
            Motion::Linear { axis, limits_m } => (JointKind::Linear, axis, limits_m),
        };
        validate_joint_travel(kind, 0., limits)?;
        let axis = DVec3::from_array(axis);
        // Scale first so large finite inputs normalize without overflow.
        let axis = (axis / axis.abs().max_element())
            .try_normalize()
            .ok_or("Choose a nonzero finite Joint axis.")?;
        Ok(Edit::AddJoint(Joint {
            id,
            kind,
            a: a.id.clone(),
            b: b.id.clone(),
            frame_a,
            frame_b,
            collide: self.collide,
            axis: axis.to_array(),
            initial: 0.,
            limits,
            actuation: None,
            encoder: None,
            brake: None,
            mechanics: None,
        }))
    }
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(in crate::studio_session::document_edit) struct SetActuation {
    /// Stable local Joint ID.
    joint: String,
    /// Explicitly enable and configure the simulated motor, or disable it.
    motor: MotorSelection,
}

impl SetActuation {
    pub(in crate::studio_session::document_edit) fn into_edit(
        self,
        document: &SourceDocument,
    ) -> Result<Edit, String> {
        let mut joint = local_joint(document, &self.joint)?;
        if joint.kind == JointKind::Fixed {
            return Err("A fixed Joint cannot have actuation.".into());
        }
        joint.actuation = match self.motor {
            MotorSelection::Enabled(motor) => Some(motor.into_actuation()?),
            MotorSelection::Disabled => None,
        };
        Ok(Edit::ReplaceJoint(joint))
    }
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(in crate::studio_session::document_edit) struct SetMechanics {
    /// Stable local Joint ID.
    joint: String,
    mechanics: PassiveMechanics,
}

impl SetMechanics {
    pub(in crate::studio_session::document_edit) fn into_edit(
        self,
        document: &SourceDocument,
    ) -> Result<Edit, String> {
        let mut joint = local_joint(document, &self.joint)?;
        if joint.kind == JointKind::Fixed {
            return Err("A fixed Joint cannot have passive mechanics.".into());
        }
        joint.mechanics = match self.mechanics {
            PassiveMechanics::Disabled => None,
            PassiveMechanics::Enabled {
                rest,
                stiffness,
                damping,
                friction,
                maximum_effort,
                stop,
            } => Some(JointMechanics {
                rest,
                stiffness,
                damping,
                friction,
                maximum_effort,
                stop: stop.map(|stop| CompliantStop {
                    margin: stop.margin,
                    stiffness: stop.stiffness,
                }),
            }),
        };
        Ok(Edit::ReplaceJoint(joint))
    }
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum PassiveMechanics {
    Disabled,
    Enabled {
        /// Rest coordinate in metres or radians, within any limits.
        rest: f64,
        /// Spring stiffness in N/m or N m/rad.
        #[serde(default)]
        stiffness: f64,
        /// Damping in N s/m or N m s/rad.
        #[serde(default)]
        damping: f64,
        /// Dry friction in newtons or newton-metres.
        #[serde(default)]
        friction: f64,
        /// Maximum passive force in newtons or torque in newton-metres.
        maximum_effort: f64,
        stop: Option<Stop>,
    },
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Stop {
    /// Distance from each hard limit in metres or radians.
    margin: f64,
    /// Stop stiffness in N/m or N m/rad.
    stiffness: f64,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum MotorSelection {
    Enabled(Motor),
    Disabled,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Motor {
    /// Joint-side torque in N m for rotation or force in N for translation.
    maximum_effort: f64,
    /// Joint-side speed in rad/s for rotation or m/s for translation.
    maximum_speed: f64,
    maximum_w: f64,
    #[serde(default)]
    idle_w: f64,
    #[serde(default)]
    stall_loss_w: f64,
    response: Option<Response>,
    servo: Option<Servo>,
}

impl Motor {
    fn into_actuation(self) -> Result<Actuation, String> {
        // The XML serializer omits zero stall loss. Reject invalid loss before encoding.
        if !self.stall_loss_w.is_finite() || self.stall_loss_w < 0. {
            return Err("Extra power at stall must be finite and at least zero.".into());
        }
        Ok(Actuation {
            maximum_effort: self.maximum_effort,
            maximum_speed: self.maximum_speed,
            idle_w: self.idle_w,
            maximum_w: self.maximum_w,
            stall_loss_w: self.stall_loss_w,
            response: self.response.map(|response| MotorResponse {
                stall_effort: response.stall_effort,
                no_load_speed: response.no_load_speed,
                rated_point: response.rated_point,
                effort_rate: response.effort_rate,
                gear_ratio: response.gear_ratio.unwrap_or(1.),
                efficiency: response.efficiency.unwrap_or(1.),
            }),
            servo: self.servo.map(|servo| MotorServo {
                velocity_gain: servo.velocity_gain,
                position_gain: servo.position_gain,
                integral_gain: servo.integral_gain,
                integral_effort_limit: servo.integral_effort_limit,
            }),
        })
    }
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Response {
    /// Input-side effort in N m or N, matching the Joint kind.
    stall_effort: f64,
    /// Input-side speed in rad/s or m/s, matching the Joint kind.
    no_load_speed: f64,
    /// Optional input-side [speed, effort] operating point.
    rated_point: Option<[f64; 2]>,
    /// Optional input-side effort increase per second.
    effort_rate: Option<f64>,
    /// Input speed divided by Joint speed. Defaults to 1. Only rotary Joints support gearing.
    gear_ratio: Option<f64>,
    /// Fraction above zero and at most 1. Defaults to 1.
    efficiency: Option<f64>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Servo {
    /// Converts Joint-side speed error to effort.
    velocity_gain: f64,
    /// Converts Joint-side position error to speed.
    position_gain: f64,
    #[serde(default)]
    integral_gain: f64,
    /// Maximum integral effort in the same units as maximum_effort.
    #[serde(default)]
    integral_effort_limit: f64,
}
