//! Portable authored import settings. Binary decoding, derived bounds and textures belong to Studio.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    PositiveX,
    NegativeX,
    PositiveY,
    NegativeY,
    PositiveZ,
    NegativeZ,
}
impl Axis {
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "+X" => Self::PositiveX,
            "-X" => Self::NegativeX,
            "+Y" => Self::PositiveY,
            "-Y" => Self::NegativeY,
            "+Z" => Self::PositiveZ,
            "-Z" => Self::NegativeZ,
            _ => return None,
        })
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::PositiveX => "+X",
            Self::NegativeX => "-X",
            Self::PositiveY => "+Y",
            Self::NegativeY => "-Y",
            Self::PositiveZ => "+Z",
            Self::NegativeZ => "-Z",
        }
    }
    pub fn vector(self) -> [f64; 3] {
        match self {
            Self::PositiveX => [1., 0., 0.],
            Self::NegativeX => [-1., 0., 0.],
            Self::PositiveY => [0., 1., 0.],
            Self::NegativeY => [0., -1., 0.],
            Self::PositiveZ => [0., 0., 1.],
            Self::NegativeZ => [0., 0., -1.],
        }
    }

    /// Coordinate indices in the perpendicular plane, in XYZ order.
    pub fn plane_indices(self) -> [usize; 2] {
        match self {
            Self::PositiveX | Self::NegativeX => [1, 2],
            Self::PositiveY | Self::NegativeY => [0, 2],
            Self::PositiveZ | Self::NegativeZ => [0, 1],
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GltfSettings {
    pub unit_scale: f64,
    pub source_up: Axis,
    pub source_forward: Axis,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum GeometryFormat {
    Glb,
    Step,
}

impl GeometryFormat {
    pub fn from_path(path: &std::path::Path) -> Option<Self> {
        let ext = path.extension()?;
        if ext.eq_ignore_ascii_case("glb") {
            Some(Self::Glb)
        } else if ext.eq_ignore_ascii_case("step") || ext.eq_ignore_ascii_case("stp") {
            Some(Self::Step)
        } else {
            None
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Glb => "glb",
            Self::Step => "step",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Glb => "GLB",
            Self::Step => "STEP",
        }
    }

    pub fn settings(self) -> GltfSettings {
        match self {
            Self::Glb => GltfSettings::default(),
            Self::Step => GltfSettings {
                unit_scale: 1.,
                source_up: Axis::PositiveZ,
                source_forward: Axis::PositiveX,
            },
        }
    }
}
impl Default for GltfSettings {
    fn default() -> Self {
        Self {
            unit_scale: 1.,
            source_up: Axis::PositiveY,
            source_forward: Axis::PositiveZ,
        }
    }
}
impl GltfSettings {
    /// Rows mapping source coordinates to canonical X-forward/Y-left/Z-up. This is always a
    /// proper rotation. Unit scale applies once to positions, never to a complete body or joint.
    pub fn basis(self) -> Result<[[f64; 3]; 3], &'static str> {
        if !self.unit_scale.is_finite() || self.unit_scale <= 0. || self.unit_scale > 1e6 {
            return Err("GLB unit scale must be positive and at most 1000000");
        }
        let up = self.source_up.vector();
        let forward = self.source_forward.vector();
        if up.iter().zip(forward).map(|(a, b)| a * b).sum::<f64>() != 0. {
            return Err("Source up and forward must use different coordinate axes");
        }
        let left = [
            up[1] * forward[2] - up[2] * forward[1],
            up[2] * forward[0] - up[0] * forward[2],
            up[0] * forward[1] - up[1] * forward[0],
        ];
        Ok([forward, left, up])
    }
}

// Portable identities are shared rather than mirrored by authoring and execution.
pub use phoxal::model::identity;
