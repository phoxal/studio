//! A live view of a calibrated camera's orientation, separate from the sensor image.
use super::{Body, camera};
use crate::{
    assembly::{Address, Graph},
    resolution::ResolvedRoot,
    source::{CameraKind, CameraModel, Pose},
};
use bevy::prelude::*;
use phoxal::model::identity::{InstanceId, ObjectId};
use std::{collections::BTreeMap, sync::Arc};

pub(crate) struct Lens {
    pub address: Address,
    pub name: String,
    pub view: String,
    body: ObjectId,
    local: Pose,
    pub model: CameraModel,
}

impl Lens {
    pub fn color(&self) -> bool {
        self.model.kind == CameraKind::Rgb
    }

    pub fn label(&self) -> &'static str {
        if self.color() { "Color" } else { "Depth" }
    }

    // The footprint shows the angle, not a measured return or a range limit.
    // Keep it readable at different zoom levels and for very wide lenses.
    fn footprint(&self, housing: Pose, size: f64) -> ([f64; 3], [[f64; 3]; 4], [f64; 3]) {
        let w = f64::from(self.model.width);
        let h = f64::from(self.model.height);
        let lens = crate::mechanics::compose(housing, self.local);
        let corners = [[0., 0.], [w, 0.], [w, h], [0., h]]
            .map(|xy| crate::run::camera_plane(self.model.intrinsics, xy));
        let z = size / corners.iter().map(|p| p.length()).fold(1., f64::max);
        let frame = crate::mechanics::rigid(lens);
        let outline = corners.map(|p| (frame.translation + frame.rotation * (p * z)).to_array());
        (
            lens.position,
            outline,
            crate::mechanics::point(lens, [0., 0., z]),
        )
    }

    pub(super) fn draw(&self, gizmos: &mut Gizmos, bodies: &[Body], size: f64) {
        let Some(mount) = bodies
            .iter()
            .find(|b| b.address.scope == self.address.scope && b.address.object == self.body)
        else {
            return;
        };
        let (origin, outline, forward) = self.footprint(mount.pose, size);
        let origin = camera::point(origin);
        let [a, b, c, d] = outline.map(camera::point);
        let [r, g, b8, _] = crate::ui::theme::ACCENT.color().to_array();
        let rim = Color::srgb_u8(r, g, b8);
        let guide = Color::srgba_u8(r, g, b8, 165);
        for corner in [a, b, c, d] {
            gizmos.line(origin, corner, guide);
        }
        gizmos.linestrip([a, b, c, d, a], rim);
        // A short triangular notch marks the top edge, including when upside down.
        let top = a.midpoint(b);
        gizmos.linestrip(
            [top.lerp(a, 0.12), top + (a - d) * 0.08, top.lerp(b, 0.12)],
            rim,
        );
        let center = camera::point(forward);
        gizmos.line(origin, center, rim);
        for delta in [b - a, d - a] {
            gizmos.line(center - delta * 0.04, center + delta * 0.04, rim);
        }
    }
}

pub(crate) fn lenses(root: &ResolvedRoot, graph: &Graph, owner: &[InstanceId]) -> Vec<Arc<Lens>> {
    let mut streams = vec![];
    for occurrence in &root.occurrences {
        let scope = &occurrence.path.instances;
        if !scope.starts_with(owner) {
            continue;
        }
        let Some(part) = graph.assembly(scope) else {
            continue;
        };
        for sensor in &part.perception_sensors {
            let Some(model) = sensor.camera else { continue };
            streams.push(Lens {
                name: root.definitions[&occurrence.source]
                    .document
                    .object_name(&sensor.id),
                view: crate::device_model::camera_view(model),
                address: Address {
                    scope: scope.clone(),
                    object: sensor.id.clone(),
                },
                body: sensor.body.clone(),
                local: sensor.pose,
                model,
            });
        }
    }
    streams.sort_by_key(|camera| !camera.color());
    if streams
        .windows(2)
        .any(|p| p[0].address.scope != p[1].address.scope)
    {
        for lens in &mut streams {
            let scope = &lens.address.scope;
            let name = graph.scope_name(&scope[..scope.len().min(owner.len() + 1)]);
            let part = name
                .strip_prefix(graph.scope_name(owner))
                .and_then(|part| part.strip_prefix(" / "))
                .unwrap_or(name);
            lens.name = format!("{part} · {}", lens.label());
        }
    }
    let mut counts = BTreeMap::<_, usize>::new();
    for stream in &streams {
        *counts.entry(stream.name.clone()).or_default() += 1usize;
    }
    for stream in &mut streams {
        if counts[&stream.name] > 1 {
            stream.name = format!("{} · {}", stream.name, stream.address);
        }
    }
    streams.into_iter().map(Arc::new).collect()
}

#[test]
fn projected_corners_follow_the_mount_rotation_and_off_axis_intrinsics() {
    let lens = Lens {
        address: "robot/eye/rgb".parse().unwrap(),
        name: "Left".into(),
        view: String::new(),
        body: ObjectId::new("shell").unwrap(),
        local: Pose {
            position: [0.5, 0., 0.],
            rotation: [0.5, 0.5, 0.5, 0.5],
        },
        model: CameraModel {
            kind: CameraKind::Rgb,
            width: 8,
            height: 6,
            intrinsics: [5., 3., 1., 2.],
            stereo: None,
        },
    };
    let mount = Pose {
        position: [0., 0., 1.],
        rotation: bevy::math::DQuat::from_rotation_z(std::f64::consts::FRAC_PI_2).to_array(),
    };
    let (origin, points, forward) = lens.footprint(mount, 1.);
    let origin = bevy::math::DVec3::from_array(origin);
    assert!(origin.distance(bevy::math::DVec3::new(0., 0.5, 1.)) < 1e-10);
    let direction = bevy::math::DVec3::from_array(forward) - origin;
    assert!(direction.normalize().distance(bevy::math::DVec3::Y) < 1e-10);
    for (point, [x, y]) in points
        .into_iter()
        .zip([[0., 0.], [8., 0.], [8., 6.], [0., 6.]])
    {
        let v = bevy::math::DVec3::from_array(point) - origin;
        assert!((v.y - direction.y).abs() < 1e-10);
        assert!((1. + 5. * v.x / v.y - x).abs() < 1e-10);
        assert!((2. - 3. * v.z / v.y - y).abs() < 1e-10);
    }
}
