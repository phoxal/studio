//! Bounded, Solid-local display curves sampled from the STEP model's topology.

use super::source_rotation;
use glam::DVec3;
use phoxal_tooling::model::GltfSettings;

pub type DisplaySegment = [[f64; 3]; 2];
pub const MAX_DISPLAY_EDGE_BYTES: usize = 12 * 1024 * 1024;
const MAX_SEGMENTS: usize = 65_536;

pub(super) fn parse(report: &str, settings: GltfSettings) -> Result<Vec<DisplaySegment>, String> {
    let mut lines = report.lines();
    if report.len() > MAX_DISPLAY_EDGE_BYTES || lines.next() != Some("cad-edges-v1") {
        return Err("Unrecognized or oversized CAD display edge report".into());
    }
    let rotation = source_rotation(settings)?;
    let transform = |point| (rotation * DVec3::from_array(point) * settings.unit_scale).to_array();
    let mut segments = Vec::new();
    for line in lines {
        if segments.len() == MAX_SEGMENTS {
            return Err("The CAD display edge report exceeded its segment limit".into());
        }
        let mut fields = line.split_ascii_whitespace();
        let mut segment = [[0.; 3]; 2];
        for value in segment.iter_mut().flatten() {
            *value = fields
                .next()
                .and_then(|field| field.parse::<f64>().ok())
                .filter(|value| value.is_finite())
                .ok_or("Invalid CAD display edge coordinate")?;
        }
        let segment = segment.map(transform);
        if fields.next().is_some()
            || segment[0] == segment[1]
            || segment
                .iter()
                .flatten()
                .any(|value| !(*value as f32).is_finite())
        {
            return Err("Invalid CAD display edge segment".into());
        }
        segments.push(segment);
    }
    Ok(segments)
}

#[cfg(test)]
mod tests {
    use super::*;
    use phoxal_tooling::model::Axis;

    #[test]
    fn validates_and_reorients_the_worker_segments() {
        let settings = GltfSettings {
            source_forward: Axis::PositiveY,
            source_up: Axis::PositiveX,
            unit_scale: 2.,
        };
        assert_eq!(
            parse("cad-edges-v1\n0 0 0 0.02 0.03 0.04\n", settings).unwrap(),
            vec![[[0.; 3], [0.06, 0.08, 0.04]]]
        );
        for report in [
            "cad-edges-v0\n",
            "cad-edges-v1\n0 0 0 NaN 0 0\n",
            "cad-edges-v1\n0 0 0 0 0 0\n",
            "cad-edges-v1\n0 0 0 0 0\n",
            "cad-edges-v1\n0 0 0 0 0 1 1\n",
        ] {
            assert!(parse(report, settings).is_err(), "{report}");
        }
    }
}
