use super::*;
use crate::{imported, mechanics};
use phoxal_tooling::{
    model::GltfSettings,
    source::{Geometry, Pose},
};
use rapier3d::prelude::{Ray, Vector};
use std::f64::consts::{PI, TAU};
use std::sync::atomic::AtomicBool;

static READY: AtomicBool = AtomicBool::new(false);
fn block(size: [f64; 3]) -> Mesh {
    Mesh::primitive(&Geometry::Box(size)).unwrap()
}
fn moved(tool: &Mesh, position: [f64; 3]) -> Mesh {
    tool.clone()
        .transformed(Pose {
            position,
            ..Default::default()
        })
        .unwrap()
}
fn saved(mesh: &Mesh, volume: f64, relative: f64) -> Surface {
    let draft = mesh.asset(&READY).unwrap();
    let loaded = imported::decode(draft.source.clone(), GltfSettings::default(), &READY).unwrap();
    let body = Mesh::from_asset(&loaded).unwrap();
    let surface = Surface::from_mesh(&body).unwrap();
    assert!(
        (surface.volume() - volume).abs() <= volume * relative,
        "{} vs {volume}",
        surface.volume()
    );
    let mass = surface.at_density(800.).unwrap();
    assert!(mechanics::manual_mass(mass).is_valid());
    assert!((mass.mass() - volume * 800.).abs() <= volume * 800. * relative);
    surface
}
#[test]
fn shelf_ramp_and_hollow_container_round_trip_with_consistent_mass_and_contacts() {
    let chassis = block([0.12, 0.10, 0.08]);
    saved(&chassis, 0.00096, 1e-6);
    assert_eq!(chassis.asset(&READY).unwrap().creases().len(), 12);
    let triangle = Profile::polygon(&[[-0.06, 0.], [0.06, 0.04], [0.06, 0.]]).unwrap();
    for (from, to) in [(0., 0.08), (0., -0.08), (-0.04, 0.04)] {
        let ramp = triangle.extrude(from, to).unwrap();
        let body = saved(&ramp, 0.000192, 1e-6);
        let com = body.at_density(1200.).unwrap().local_com;
        assert!((com.z - (from + to) / 2.).abs() < 1e-8);
        assert!((com.x - 0.02).abs() < 1e-8);
    }
    let cutter = moved(&block([0.10, 0.08, 0.08]), [0., 0., 0.01]);
    let tray = chassis.combine(&cutter, Operation::Cut, &READY).unwrap();
    let body = saved(&tray, 0.0004, 1e-6);
    let ray = |x| {
        body.shape
            .cast_local_ray(&Ray::new(Vector::new(x, 0., 0.12), -Vector::Z), 0.3, true)
            .unwrap()
    };
    assert!(
        (ray(0.) - 0.15).abs() < 1e-7,
        "The ray must pass through the opening to the floor"
    );
    assert!((ray(0.055) - 0.08).abs() < 1e-7);
}
#[test]
fn full_and_partial_turns_are_closed_at_the_axis_and_around_a_bore() {
    let profile = Profile::rectangle(0.008, 0.004).unwrap();
    for angle in [PI, TAU] {
        let wheel = profile.revolve(0.015, angle).unwrap();
        let vol = (0.019_f64.powi(2) - 0.011_f64.powi(2)) * 0.004 * angle / 2.;
        saved(&wheel, vol, 0.001);
        let disk = profile.revolve(0.004, angle).unwrap();
        saved(&disk, 0.008_f64.powi(2) * 0.004 * angle / 2., 0.001);
    }
    assert!(profile.revolve(0., TAU).is_err());
    for invalid in [0., -PI, TAU + 0.001, f64::NAN] {
        assert!(profile.revolve(0.015, invalid).is_err());
    }
    assert!(
        profile
            .revolve(0.015, 1e-8)
            .err()
            .unwrap()
            .contains("too small")
    );
    assert!(profile.revolve(f64::INFINITY, TAU).is_err());
}
#[test]
fn supported_primitives_and_rounded_boxes_have_closed_collision_surfaces() {
    let r = 0.025;
    let v = 4. * PI * r * r * r / 3.;
    for (shape, volume) in [
        (Geometry::Sphere(r), v),
        (
            Geometry::Capsule {
                radius: r,
                length: 0.1,
            },
            v + PI * r * r * 0.05,
        ),
        (
            Geometry::Cylinder {
                radius: r,
                length: 0.1,
            },
            PI * r * r * 0.1,
        ),
    ] {
        saved(&Mesh::primitive(&shape).unwrap(), volume, 0.005);
    }
    let rounded = Mesh::rounded_box([0.2, 0.1, 0.08], 0.01).unwrap();
    assert!(rounded.volume() < 0.0016 && rounded.volume() > 0.0015);
    saved(&rounded, rounded.volume(), 1e-5);
    assert!(Mesh::rounded_box([0.2, 0.1, 0.08], 0.04).is_err());
}
#[test]
fn cuts_merges_and_intersections_preserve_coplanar_faces_and_reject_invalid_results() {
    let a = block([0.12, 0.10, 0.08]);
    for (x, op, volume) in [
        (0.12, Operation::Merge, 0.00192),
        (0.02, Operation::Merge, 0.00112),
        (0.02, Operation::Intersect, 0.0008),
    ] {
        let b = moved(&a, [x, 0., 0.]);
        saved(&a.combine(&b, op, &READY).unwrap(), volume, 1e-6);
    }
    let drill = Profile::circle(0.012)
        .unwrap()
        .extrude(-0.05, 0.05)
        .unwrap();
    let hole = a.combine(&drill, Operation::Cut, &READY).unwrap();
    saved(&hole, 0.00096 - PI * 0.012 * 0.012 * 0.08, 0.0001);
    let miss = moved(&a, [0.13, 0., 0.]);
    for op in [Operation::Merge, Operation::Intersect, Operation::Cut] {
        assert!(a.combine(&miss, op, &READY).is_err());
    }
    assert!(a.combine(&a, Operation::Cut, &READY).is_err());
    assert!(
        a.combine(&drill, Operation::Cut, &AtomicBool::new(true))
            .is_err()
    );
    saved(&a, 0.00096, 1e-6);
}
#[test]
fn concave_profiles_stay_open_and_crossing_or_duplicate_points_fail() {
    let l = Profile::polygon(&[
        [0., 0.],
        [0.2, 0.],
        [0.2, 0.1],
        [0.1, 0.1],
        [0.1, 0.2],
        [0., 0.2],
    ])
    .unwrap();
    saved(&l.extrude(0., 0.01).unwrap(), 0.0003, 1e-6);
    assert!(Profile::polygon(&[[0., 0.], [1., 1.], [0., 1.], [1., 0.]]).is_err());
    assert!(Profile::polygon(&[[0., 0.], [1., 0.], [1., 0.]]).is_err());
}
