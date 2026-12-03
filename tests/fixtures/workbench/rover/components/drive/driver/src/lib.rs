#![no_std]
use phoxal::{
    api::{AngularVelocity, Error, Torque, Velocity},
    driver::{Context, Driver},
    physical::{PhysicalAccess, Validity},
};

pub struct Drive {
    bindings: physical::Bindings,
    linear: Velocity,
    angular: AngularVelocity,
    pub callbacks: u32,
    pub measured_angle: Option<f64>,
}
impl Default for Drive {
    fn default() -> Self {
        Self {
            bindings: physical::Bindings::default(),
            linear: Velocity(0.0),
            angular: AngularVelocity(0.0),
            callbacks: 0,
            measured_angle: None,
        }
    }
}
#[phoxal::api]
impl Drive {}

impl Drive {
    pub fn drive(&mut self, linear: Velocity, angular: AngularVelocity) {
        self.linear = linear;
        self.angular = angular;
        self.callbacks += 1;
    }

    /// Recording proof callback, not a qualified motor controller or physics model.
    pub fn tick(&mut self, access: &mut impl PhysicalAccess) -> Result<(), Error> {
        let sample = self.bindings.joint_axle_encoder.read(access);
        self.measured_angle = sample
            .value
            .filter(|_| sample.validity == Validity::Fresh)
            .map(|v| v.0);
        if self.measured_angle.is_none() {
            return Err(Error::Authority);
        }
        // A bounded feedforward request: 0.05 m wheel radius, 0.1 N m / (rad/s) gain.
        let target_rad_s = self.linear.0 / 0.05 + self.angular.0;
        self.bindings
            .joint_axle_actuation
            .request(access, Torque((0.1 * target_rad_s).clamp(-2.0, 2.0)))
    }
}

#[phoxal::driver]
impl Driver for Drive {
    fn tick(&mut self, context: &mut Context<'_>) -> Result<(), Error> {
        Self::tick(self, context)
    }
}

#[cfg(test)]
extern crate std;
#[cfg(test)]
mod tests {
    use super::*;
    use phoxal::{api::Angle, physical::Measurement};
    use std::{vec, vec::Vec};

    struct Ports {
        angle: f64,
        powered: bool,
        requests: Vec<f64>,
    }
    impl PhysicalAccess for Ports {
        fn light(&mut self, _: &'static str, _: bool) -> Result<(), Error> {
            Err(Error::Authority)
        }
        fn imu(
            &self,
            _: &'static str,
        ) -> phoxal::physical::Measurement<phoxal::physical::ImuSample> {
            phoxal::physical::Measurement {
                value: None,
                sampled_at_ns: 0,
                valid_until_ns: 0,
                validity: phoxal::physical::Validity::Unavailable,
            }
        }
        fn contact(&self, _: &'static str) -> phoxal::physical::Measurement<bool> {
            phoxal::physical::Measurement {
                value: None,
                sampled_at_ns: 0,
                valid_until_ns: 0,
                validity: phoxal::physical::Validity::Unavailable,
            }
        }
        fn force(&mut self, _: &'static str, _: phoxal::api::Force) -> Result<(), Error> {
            Err(Error::Authority)
        }
        fn displacement(&self, _: &'static str) -> Measurement<phoxal::api::Displacement> {
            Measurement {
                value: None,
                sampled_at_ns: 0,
                valid_until_ns: 0,
                validity: Validity::Unavailable,
            }
        }
        fn angle(&self, joint: &'static str) -> Measurement<Angle> {
            assert_eq!(joint, "axle");
            Measurement {
                value: self.powered.then_some(Angle(self.angle)),
                sampled_at_ns: 0,
                valid_until_ns: if self.powered { u64::MAX } else { 0 },
                validity: if self.powered {
                    Validity::Fresh
                } else {
                    Validity::Unpowered
                },
            }
        }
        fn torque(&mut self, joint: &'static str, value: Torque) -> Result<(), Error> {
            assert_eq!(joint, "axle");
            if !self.powered {
                return Err(Error::Authority);
            }
            self.requests.push(value.0);
            Ok(())
        }
    }
    #[test]
    fn driver_instances_keep_independent_targets_and_encoder_samples() {
        let (mut left, mut right) = (Drive::default(), Drive::default());
        let mut a = Ports {
            angle: 0.25,
            powered: true,
            requests: vec![],
        };
        let mut b = Ports {
            angle: 1.25,
            powered: true,
            requests: vec![],
        };
        left.drive(Velocity(0.4), AngularVelocity(0.5));
        left.tick(&mut a).unwrap();
        right.tick(&mut b).unwrap();
        assert_eq!((left.callbacks, right.callbacks), (1, 0));
        assert_eq!(
            (left.measured_angle, right.measured_angle),
            (Some(0.25), Some(1.25))
        );
        assert!((a.requests[0] - 0.85).abs() < 1e-12);
        assert_eq!(b.requests, vec![0.0]);
        b.powered = false;
        assert_eq!(right.tick(&mut b), Err(Error::Authority));
        assert_eq!(right.measured_angle, None);
        assert_eq!(
            b.requests.len(),
            1,
            "unpowered sample must not create an active request"
        );
    }
}
