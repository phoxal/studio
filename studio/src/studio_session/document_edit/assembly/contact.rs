//! Author an integrated Component's contact sensor and its Button port provider.
use bevy::math::DVec3;
use phoxal::model::identity::ObjectId;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::source::{ContactForce, ContactSensor, Edit, PortPath};

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(in crate::studio_session::document_edit) struct Sensor {
    /// Stable local sensor ID. An existing contact sensor with this ID is updated.
    id: String,
    /// Local Solid whose contact is sampled.
    body: String,
    /// Optional second local Solid. A Button provider needs an explicit pair.
    against: Option<String>,
    /// Sampling interval in nanoseconds.
    period_ns: u64,
    /// Maximum sample age in nanoseconds. Must cover the sampling interval.
    freshness_ns: u64,
    #[serde(default)]
    power_w: f64,
    /// Omit for a binary contact sensor.
    force: Option<Force>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Force {
    /// Nonzero sensing axis in the sampled Solid's frame.
    axis: [f64; 3],
    /// Positive force range in newtons.
    range_n: f64,
}

impl Sensor {
    pub(in crate::studio_session::document_edit) fn into_edit(self) -> Result<Edit, String> {
        let force = self
            .force
            .map(|force| {
                let axis = DVec3::from_array(force.axis);
                let axis = (axis / axis.abs().max_element())
                    .try_normalize()
                    .ok_or("Choose a nonzero finite contact force axis.")?;
                Ok::<_, &str>(ContactForce {
                    axis: axis.to_array(),
                    range_n: force.range_n,
                })
            })
            .transpose()?;
        Ok(Edit::SetContactSensor(ContactSensor {
            id: ObjectId::new(self.id).map_err(|error| error.to_string())?,
            body: ObjectId::new(self.body).map_err(|error| error.to_string())?,
            against: self
                .against
                .map(ObjectId::new)
                .transpose()
                .map_err(|error| error.to_string())?,
            period_ns: self.period_ns,
            freshness_ns: self.freshness_ns,
            power_w: self.power_w,
            force,
        }))
    }
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(in crate::studio_session::document_edit) struct ButtonMapping {
    /// Public Button output of the existing Driver, such as button.pressed.
    port: String,
    /// Local binary contact sensor with an explicit second Solid.
    sensor: String,
}

impl ButtonMapping {
    pub(in crate::studio_session::document_edit) fn into_edit(self) -> Result<Edit, String> {
        Ok(Edit::SetButtonContactMapping {
            port: PortPath::new(&self.port)
                .ok_or("Enter a public Button port path such as button.pressed.")?,
            sensor: ObjectId::new(self.sensor).map_err(|error| error.to_string())?,
        })
    }
}
