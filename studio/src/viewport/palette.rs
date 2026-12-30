//! Presentation colors for the engineering view.

pub(super) const SELECTION: [f32; 3] = [0.20, 0.48, 0.92];
pub(super) const SELECTION_ICE: [f32; 3] = [0.68, 0.88, 1.00];
pub(super) const SELECTION_DEEP: [f32; 3] = [0.015, 0.075, 0.28];
// Preview cuts as opaque geometry. Only a loose Solid needs a placement tint.
pub(super) const SHAPE: [f64; 4] = [0.31, 0.58, 0.85, 1.];
pub(super) const PLACEMENT: [f64; 4] = [0.31, 0.58, 0.85, 0.42];
pub(super) const ASSEMBLY_REFERENCE: [f32; 4] = [0.50, 0.66, 0.81, 0.34];
pub(super) const TEMPORARY_REFERENCE: [f32; 4] = [0.46, 0.61, 0.73, 0.20];
pub(super) const GRID: [f32; 3] = [0.36, 0.39, 0.43];
pub(super) const GRID_ALPHA: f32 = 0.13;
pub(super) const AXIS: [[f32; 3]; 2] = [[0.62, 0.36, 0.39], [0.38, 0.58, 0.45]];
pub(super) const AXIS_ALPHA: f32 = 0.56;

/// Separate nearby slots in hue while keeping the surfaces quiet enough for selection.
pub(super) fn component(index: usize) -> [f64; 4] {
    let hue = (25. + index as f64 * 137.507_764_050_037_85).rem_euclid(360.);
    let value = bevy::prelude::Color::oklch(0.65, 0.095, hue as f32).to_srgba();
    [value.red, value.green, value.blue, value.alpha]
        .map(|channel| f64::from(channel.clamp(0., 1.)))
}

pub(super) struct Backdrop {
    pub sky_bottom: [f32; 3],
    pub sky_top: [f32; 3],
    pub fog: [f32; 3],
    pub ground: [f32; 3],
    pub brightness_floor: f64,
}

pub(super) const DARK: Backdrop = Backdrop {
    sky_bottom: [23., 32., 37.],
    sky_top: [63., 85., 97.],
    fog: [0.12, 0.17, 0.20],
    ground: [0.221, 0.276, 0.308],
    brightness_floor: 0.28,
};

pub(super) const LIGHT: Backdrop = Backdrop {
    sky_bottom: [219., 225., 233.],
    sky_top: [244., 247., 251.],
    fog: [0.89, 0.915, 0.94],
    ground: [0.72, 0.765, 0.78],
    brightness_floor: 0.80,
};
