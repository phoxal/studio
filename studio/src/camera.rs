pub const MIN_DISTANCE: f32 = 1e-6;
pub const VERTICAL_FACTOR: f32 = 0.828_427_14;
use bevy::prelude::*;
use bevy_egui::egui;
use serde::{Deserialize, Serialize};

/// One proper rotation for every authored point, direction and orientation.
pub fn basis() -> Quat {
    Quat::from_mat3(&Mat3::from_cols(Vec3::NEG_Z, Vec3::NEG_X, Vec3::Y))
}
pub fn point(p: [f64; 3]) -> Vec3 {
    basis() * Vec3::new(p[0] as f32, p[1] as f32, p[2] as f32)
}
pub fn canonical(p: Vec3) -> [f64; 3] {
    let p = basis().inverse() * p;
    [p.x as f64, p.y as f64, p.z as f64]
}
pub fn rotation(q: [f64; 4]) -> Quat {
    basis()
        * Quat::from_xyzw(q[0] as f32, q[1] as f32, q[2] as f32, q[3] as f32)
        * basis().inverse()
}
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct View {
    pub pivot: [f64; 3],
    pub yaw: f32,
    pub pitch: f32,
    pub roll: f32,
    pub distance: f32,
    pub orthographic: bool,
    pub grid: bool,
    pub world_axes: bool,
    pub(crate) capture_grid: Option<bool>,
    pub(crate) capture_world_axes: bool,
    pub joint_markers: bool,
    pub capability_frames: bool,
    /// Design has its own workplane visibility, independent of simulation overlays.
    pub design_grid: bool,
    pub surface_style: SurfaceStyle,
    pub collisions: bool,
    pub attachment_fit: bool,
    pub contact_marks: bool,
    pub sensor_rays: bool,
    pub ground_truth: bool,
    pub(crate) all_scene_names: bool,
    pub mass_centers: bool,
    pub collision_only: bool,
    #[serde(skip_serializing)]
    pub orbit_sensitivity: f32,
    #[serde(skip_serializing)]
    pub pan_sensitivity: f32,
    #[serde(skip_serializing)]
    pub zoom_sensitivity: f32,
    #[serde(skip_serializing)]
    pub fly_speed: f32,
    #[serde(skip_serializing)]
    pub invert_x: bool,
    #[serde(skip_serializing)]
    pub invert_y: bool,
    #[serde(skip_serializing)]
    pub brightness: f32,
    #[serde(skip_serializing)]
    pub pointer_zoom: bool,
}
/// Restore a temporary zoom on cancel, unless the user took control of the view.
pub(crate) struct AutoFrame {
    before: View,
    framed: View,
}

impl AutoFrame {
    pub(crate) fn changed(before: View, after: &View) -> Option<Self> {
        (before != *after).then(|| Self {
            before,
            framed: after.clone(),
        })
    }

    pub(crate) fn restore(self, current: &mut View) {
        if *current == self.framed {
            *current = self.before;
        }
    }
}

impl Default for View {
    fn default() -> Self {
        Self {
            pivot: [0.; 3],
            yaw: -0.95,
            pitch: 0.48,
            roll: 0.,
            distance: 6.,
            orthographic: false,
            grid: true,
            world_axes: true,
            capture_grid: None,
            capture_world_axes: false,
            joint_markers: false,
            capability_frames: false,
            design_grid: true,
            surface_style: SurfaceStyle::ShadedWithEdges,
            collisions: false,
            attachment_fit: false,
            contact_marks: false,
            sensor_rays: false,
            ground_truth: false,
            all_scene_names: false,
            mass_centers: false,
            collision_only: false,
            orbit_sensitivity: 0.008,
            pan_sensitivity: 1.,
            zoom_sensitivity: 0.002,
            fly_speed: 2.,
            invert_x: false,
            invert_y: false,
            brightness: 0.,
            pointer_zoom: false,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SurfaceStyle {
    ShadedWithEdges,
    Shaded,
    ColorByComponent,
    ColorBySolid,
}
impl View {
    /// Captured worlds have their own guide preferences and use ground as the default reference.
    pub(crate) fn grid_visible(&self, captured_ground: Option<bool>) -> bool {
        captured_ground.map_or(self.grid, |ground| self.capture_grid.unwrap_or(!ground))
    }

    pub(crate) fn set_grid_visible(&mut self, captured_ground: Option<bool>, visible: bool) {
        if captured_ground.is_some() {
            self.capture_grid = Some(visible);
        } else {
            self.grid = visible;
        }
    }

    pub(crate) fn axes_visible(&self, captured_ground: Option<bool>) -> bool {
        if captured_ground.is_some() {
            self.capture_world_axes
        } else {
            self.world_axes
        }
    }

    pub(crate) fn set_axes_visible(&mut self, captured_ground: Option<bool>, visible: bool) {
        if captured_ground.is_some() {
            self.capture_world_axes = visible;
        } else {
            self.world_axes = visible;
        }
    }

    /// Local display exposure. Authored light intensities and material colors stay unchanged.
    pub fn transform(&self) -> Transform {
        let offset = Vec3::new(
            self.pitch.cos() * self.yaw.cos(),
            self.pitch.cos() * self.yaw.sin(),
            self.pitch.sin(),
        ) * self.distance;
        let pivot = point(self.pivot);
        let up = if self.pitch.cos().abs() < 1e-5 {
            point([1., 0., 0.])
        } else {
            Vec3::Y
        };
        let mut transform =
            Transform::from_translation(pivot + basis() * offset).looking_at(pivot, up);
        transform.rotation *= Quat::from_rotation_z(self.roll);
        transform
    }
    pub fn near_clip(&self) -> f32 {
        (self.distance * 0.0001).clamp(1e-10, 0.1)
    }
    /// Camera-depth clipping shared by the renderer and background annotations.
    pub fn clip_depths(&self) -> [f32; 2] {
        if self.orthographic {
            // Keep depth precision proportional to the working scale, including tiny parts.
            let extent = (self.distance * 100.).max(MIN_DISTANCE);
            [-extent, extent]
        } else {
            [self.near_clip(), (self.distance * 1000.).max(1000.)]
        }
    }
    /// Shared by picking and adaptive grid sampling, in renderer coordinates.
    pub fn ray(&self, rect: egui::Rect, p: egui::Pos2) -> (Vec3, Vec3) {
        let t = self.transform();
        let xy = (p - rect.center()) / (rect.height().max(1.) / 2.);
        if self.orthographic {
            (
                t.translation
                    + t.rotation
                        * Vec3::new(xy.x, -xy.y, 0.)
                        * self.distance
                        * VERTICAL_FACTOR
                        * 0.5,
                t.rotation * Vec3::NEG_Z,
            )
        } else {
            (
                t.translation,
                t.rotation
                    * Vec3::new(
                        xy.x * (std::f32::consts::PI / 8.).tan(),
                        -xy.y * (std::f32::consts::PI / 8.).tan(),
                        -1.,
                    )
                    .normalize(),
            )
        }
    }
    /// Canonical named views used by the restored six-dot orientation control.
    pub fn axis(&mut self, axis: usize, sign: f32) {
        self.roll = 0.;
        self.orthographic = true;
        match axis {
            0 => {
                self.yaw = if sign > 0. { 0. } else { std::f32::consts::PI };
                self.pitch = 0.;
            }
            1 => {
                self.yaw = sign * std::f32::consts::FRAC_PI_2;
                self.pitch = 0.;
            }
            _ => {
                self.yaw = if sign > 0. { std::f32::consts::PI } else { 0. };
                self.pitch = sign * std::f32::consts::FRAC_PI_2;
            }
        }
    }
    pub fn orbit(&mut self, delta: egui::Vec2) {
        self.yaw -= delta.x * self.orbit_sensitivity * if self.invert_x { -1. } else { 1. };
        self.pitch = (self.pitch
            + delta.y * self.orbit_sensitivity * if self.invert_y { -1. } else { 1. })
        .clamp(-1.569, 1.569);
        self.orthographic = false;
    }
    pub fn pan(&mut self, delta: egui::Vec2, height: f32) {
        let t = self.transform();
        let scale = self.distance * VERTICAL_FACTOR * self.pan_sensitivity / height.max(1.);
        self.pivot =
            canonical(point(self.pivot) + t.rotation * Vec3::new(-delta.x, delta.y, 0.) * scale);
    }
    pub fn zoom(&mut self, delta: f32) {
        self.distance =
            (self.distance * (-delta * self.zoom_sensitivity).exp()).clamp(MIN_DISTANCE, 100000.);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capture_guide_overrides_do_not_change_design_or_framing() {
        let mut view = View::default();
        let pose = view.transform();
        assert!(view.grid_visible(None));
        assert!(view.axes_visible(None));
        assert!(!view.grid_visible(Some(true)));
        assert!(view.grid_visible(Some(false)));
        assert!(!view.axes_visible(Some(true)));
        assert!(!view.axes_visible(Some(false)));

        view.set_grid_visible(Some(true), true);
        view.set_axes_visible(Some(true), true);
        assert!(view.grid_visible(Some(true)));
        assert!(view.axes_visible(Some(false)));
        view.set_grid_visible(None, false);
        view.set_axes_visible(None, false);
        assert!(!view.grid_visible(None));
        assert!(!view.axes_visible(None));
        assert!(view.grid_visible(Some(true)));
        assert!(view.axes_visible(Some(true)));
        view.set_grid_visible(Some(false), false);
        assert!(!view.grid_visible(Some(false)));
        assert_eq!(view.transform(), pose);
    }
}
