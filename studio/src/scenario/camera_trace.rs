//! Fingerprint immutable camera frames once while retaining boundary-level trace timing.

use crate::{assembly::Address, powered::Observation};
use phoxal::{
    driver::SampleValue,
    physical::{CameraFrame, CameraPixels},
};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, sync::Arc};

#[derive(Default)]
pub(super) struct CameraTrace(BTreeMap<Address, (CameraFrame, [u8; 32])>);

impl CameraTrace {
    pub(super) fn retain(&mut self, observation: &Observation) {
        self.0.retain(|address, _| {
            observation
                .perception
                .get(address)
                .is_some_and(|sample| matches!(sample.value, Some(SampleValue::Camera(_))))
        });
    }

    pub(super) fn digest(&mut self, address: &Address, frame: &CameraFrame) -> [u8; 32] {
        if let Some((previous, digest)) = self.0.get(address)
            && previous.width == frame.width
            && previous.height == frame.height
            && previous.intrinsics.map(f64::to_bits) == frame.intrinsics.map(f64::to_bits)
            && same_pixels(&previous.pixels, &frame.pixels)
        {
            return *digest;
        }

        let mut hash = Sha256::new();
        hash.update(b"phoxal-camera-frame-v1\0");
        hash.update(frame.width.to_le_bytes());
        hash.update(frame.height.to_le_bytes());
        for value in frame.intrinsics {
            hash.update(value.to_bits().to_le_bytes());
        }
        match &frame.pixels {
            CameraPixels::Depth(samples) => {
                hash.update([0]);
                let mut bytes = [[0; 2]; 1024];
                for block in samples.chunks(bytes.len()) {
                    for (dst, sample) in bytes.iter_mut().zip(block) {
                        *dst = sample.to_le_bytes();
                    }
                    hash.update(bytes[..block.len()].as_flattened());
                }
            }
            CameraPixels::Rgb(samples) => {
                hash.update([1]);
                hash.update(samples.as_flattened());
            }
        }
        let digest = hash.finalize().into();
        self.0.insert(address.clone(), (frame.clone(), digest));
        digest
    }
}

fn same_pixels(a: &CameraPixels, b: &CameraPixels) -> bool {
    match (a, b) {
        (CameraPixels::Depth(a), CameraPixels::Depth(b)) => Arc::ptr_eq(a, b),
        (CameraPixels::Rgb(a), CameraPixels::Rgb(b)) => Arc::ptr_eq(a, b),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use phoxal::model::identity::ObjectId;

    #[test]
    fn camera_digest_tracks_pixels_calibration_and_replacement() {
        let sensor = Address {
            scope: Vec::new(),
            object: ObjectId::new("camera").unwrap(),
        };
        let mut trace = CameraTrace::default();
        let mut frame = CameraFrame {
            width: 2,
            height: 1,
            intrinsics: [2., 2., 1., 0.5],
            pixels: CameraPixels::Rgb(Arc::new([[0, 1, 2], [3, 4, 5]])),
        };
        let original = trace.digest(&sensor, &frame);
        assert_eq!(trace.digest(&sensor, &frame.clone()), original);

        frame.pixels = CameraPixels::Rgb(Arc::new([[3, 4, 5], [0, 1, 2]]));
        let moved = trace.digest(&sensor, &frame);
        assert_ne!(moved, original);
        frame.intrinsics[2] += 0.25;
        let calibrated = trace.digest(&sensor, &frame);
        assert_ne!(calibrated, moved);

        frame.pixels = CameraPixels::Depth(Arc::new([256, 1]));
        let depth = trace.digest(&sensor, &frame);
        assert_ne!(depth, calibrated);
        frame.pixels = CameraPixels::Depth(Arc::new([1, 256]));
        assert_ne!(trace.digest(&sensor, &frame), depth);
        assert_eq!(trace.0.len(), 1);
        trace.retain(&Observation::default());
        assert!(trace.0.is_empty());
    }
}
