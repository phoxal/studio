//! Export the exact camera sample from an immutable simulation observation.
use image::{ExtendedColorType, ImageEncoder, codecs::png::PngEncoder};
use phoxal::{
    driver::SampleValue,
    physical::{CameraFrame, CameraPixels, Validity},
};
use serde::Serialize;
use serde_json::{Value, json};

use crate::{assembly::Address, run::Observation, viewport::png::MAX_PNG_BYTES};

#[derive(Debug, PartialEq, Eq, Serialize)]
pub(crate) struct DepthReturns {
    pub(crate) valid_pixels: usize,
    pub(crate) total_pixels: usize,
}

impl DepthReturns {
    pub(crate) fn from_frame(frame: &CameraFrame) -> Option<Self> {
        let CameraPixels::Depth(pixels) = &frame.pixels else {
            return None;
        };
        Some(Self {
            valid_pixels: pixels
                .iter()
                .filter(|&&millimeters| millimeters != 0)
                .count(),
            total_pixels: pixels.len(),
        })
    }
}

pub(crate) fn capture(
    observation: &Observation,
    sensor: &Address,
) -> Result<(Value, Vec<u8>), String> {
    let reading = observation
        .powered
        .perception
        .get(sensor)
        .filter(|reading| reading.validity == Validity::Fresh);
    let Some((reading, SampleValue::Camera(frame))) =
        reading.and_then(|reading| reading.value.as_ref().map(|value| (reading, value)))
    else {
        return Err(format!(
            "No fresh camera frame for {sensor} at {} ns. Check the sensor address, capture period, and power.",
            observation.time_ns
        ));
    };
    let (png, format) = encode(frame)?;
    let mut metadata = json!({
        "sensor": sensor.to_string(), "width": frame.width, "height": frame.height,
        "pixel_format": format, "validity": reading.validity,
        "intrinsics_fx_fy_cx_cy_px": frame.intrinsics,
        "sampled_at_ns": reading.sampled_at_ns, "delivered_at_ns": reading.delivered_at_ns,
        "valid_until_ns": reading.valid_until_ns,
    });
    if let Some(returns) = DepthReturns::from_frame(frame) {
        metadata["depth_returns"] = json!(returns);
    }
    Ok((metadata, png))
}

fn encode(frame: &CameraFrame) -> Result<(Vec<u8>, &'static str), String> {
    if !frame.valid() {
        return Err("The published camera frame is invalid.".into());
    }
    let mut png = Vec::new();
    let encoder = PngEncoder::new(&mut png);
    let (width, height) = (u32::from(frame.width), u32::from(frame.height));
    let format = match &frame.pixels {
        CameraPixels::Rgb(pixels) => {
            encoder
                .write_image(
                    pixels.as_flattened(),
                    width,
                    height,
                    ExtendedColorType::Rgb8,
                )
                .map_err(|error| error.to_string())?;
            "rgb8_srgb"
        }
        CameraPixels::Depth(pixels) => {
            let bytes = pixels
                .iter()
                .flat_map(|value| value.to_ne_bytes())
                .collect::<Vec<_>>();
            encoder
                .write_image(&bytes, width, height, ExtendedColorType::L16)
                .map_err(|error| error.to_string())?;
            "depth_mm_u16_zero_is_no_return"
        }
    };
    if png.len() > MAX_PNG_BYTES {
        return Err("The camera PNG exceeds the capture size limit.".into());
    }
    Ok((png, format))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn camera_png_keeps_rgb_and_sixteen_bit_depth_values() {
        let mut frame = CameraFrame {
            width: 3,
            height: 1,
            intrinsics: [2., 2., 1.5, 0.5],
            pixels: CameraPixels::Depth(Arc::from([0, 1939, u16::MAX])),
        };
        let (png, format) = encode(&frame).unwrap();
        assert_eq!(format, "depth_mm_u16_zero_is_no_return");
        let decoded = image::load_from_memory(&png).unwrap().into_luma16();
        assert_eq!(decoded.dimensions(), (3, 1));
        assert_eq!(decoded.as_raw(), &[0, 1939, u16::MAX]);
        assert_eq!(
            json!(DepthReturns::from_frame(&frame)),
            json!({"valid_pixels": 2, "total_pixels": 3})
        );

        frame.pixels = CameraPixels::Depth(Arc::from([0, 0, 0]));
        assert_eq!(
            DepthReturns::from_frame(&frame),
            Some(DepthReturns {
                valid_pixels: 0,
                total_pixels: 3,
            })
        );

        frame.pixels = CameraPixels::Rgb(Arc::from([[255, 2, 3], [4, 5, 6], [0, 0, 0]]));
        assert_eq!(DepthReturns::from_frame(&frame), None);
        let (png, format) = encode(&frame).unwrap();
        assert_eq!(format, "rgb8_srgb");
        assert_eq!(
            image::load_from_memory(&png).unwrap().into_rgb8().as_raw(),
            &[255, 2, 3, 4, 5, 6, 0, 0, 0]
        );
        frame.width = 2;
        assert!(encode(&frame).is_err());
    }
}
