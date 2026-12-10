use glam::{DMat3, DVec3};
use phoxal_tooling::{model::GltfSettings, source::MassProperties};
use rapier3d::prelude::MassProperties as Inertia;

/// Uniform-density volume and centroidal tensor in the canonical Solid frame.
#[derive(Clone, Copy, Debug)]
pub(crate) struct StepMass {
    volume_m3: f64,
    center_m: DVec3,
    inertia_m5: DMat3,
}

impl StepMass {
    pub(super) fn parse(report: &str, settings: GltfSettings) -> Result<Option<Self>, String> {
        let mut fields = report.split_ascii_whitespace();
        if fields.next() != Some("step-mass-v1") {
            return Err("Unrecognized STEP mass report".into());
        }
        if fields.clone().next() == Some("unavailable") && fields.clone().count() == 1 {
            return Ok(None);
        }
        let mut values = [0.; 10];
        for value in &mut values {
            *value = fields
                .next()
                .and_then(|field| field.parse::<f64>().ok())
                .filter(|value| value.is_finite())
                .ok_or("Invalid STEP mass report")?;
        }
        if fields.next().is_some() {
            return Err("Invalid STEP mass report".into());
        }
        let [volume, x, y, z, xx, yy, zz, xy, xz, yz] = values;
        let rotation = super::source_rotation(settings)?;
        let scale = settings.unit_scale * 0.001;
        let tensor = DMat3::from_cols_array(&[xx, xy, xz, xy, yy, yz, xz, yz, zz]);
        let properties = Self {
            volume_m3: volume * scale.powi(3),
            center_m: rotation * DVec3::new(x, y, z) * scale,
            inertia_m5: rotation * tensor * rotation.transpose() * scale.powi(5),
        };
        properties.at_density(1.)?;
        Ok(Some(properties))
    }

    pub(super) fn volume(self) -> f64 {
        self.volume_m3
    }

    pub(crate) fn at_density(self, density: f64) -> Result<Inertia, String> {
        let mass = self.volume_m3 * density;
        let tensor = self.inertia_m5 * density;
        let inertia = [
            tensor.x_axis.x,
            tensor.y_axis.y,
            tensor.z_axis.z,
            tensor.y_axis.x,
            tensor.z_axis.x,
            tensor.z_axis.y,
        ];
        if !(MassProperties::Manual {
            mass,
            center: self.center_m.to_array(),
            inertia,
        })
        .is_valid()
        {
            return Err("STEP mass or inertia is outside the qualified numeric range".into());
        }
        Ok(Inertia::with_inertia_matrix(self.center_m, mass, tensor))
    }
}

#[cfg(test)]
mod tests {
    use phoxal_tooling::model::GeometryFormat;

    use super::StepMass;

    #[test]
    fn rejects_invalid_worker_mass_reports() {
        let settings = GeometryFormat::Step.settings();
        assert!(
            StepMass::parse("step-mass-v1 unavailable\n", settings)
                .unwrap()
                .is_none()
        );
        for report in [
            "step-mass-v2 unavailable",
            "step-mass-v1 unavailable extra",
            "step-mass-v1 -1 0 0 0 1 1 1 0 0 0",
            "step-mass-v1 1 NaN 0 0 1 1 1 0 0 0",
            "step-mass-v1 1 0 0 0 3 1 1 0 0 0",
            "step-mass-v1 1 0 0 0 1 1 1 0 0 0 extra",
        ] {
            assert!(StepMass::parse(report, settings).is_err(), "{report}");
        }
    }
}
