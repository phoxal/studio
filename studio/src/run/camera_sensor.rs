//! Bounded pinhole capture from captured visual surfaces in Studio and the headless runner.
use super::{Simulation, physics::SolidBinding};
use crate::{
    assembly::Address,
    imported::{SurfaceSample, srgb_to_linear},
    mechanics,
    source::{CameraKind, CameraModel, LightBeam, PerceptionSensor, StereoDepth},
};
use bevy::tasks::{ParallelSliceMut, TaskPool, TaskPoolBuilder};
use phoxal::physical::{CameraFrame, CameraPixels};
use rapier3d::{
    parry::{
        bounding_volume::Aabb,
        partitioning::{Bvh, BvhBuildStrategy},
    },
    prelude::{Collider, ColliderHandle, Pose, Ray, Vector},
};
use std::{
    collections::HashSet,
    sync::{Arc, OnceLock},
    thread,
};

struct Emitter<'a> {
    colliders: &'a [ColliderHandle],
    frame: Pose,
    beam: LightBeam,
    color: [f64; 3],
}

struct CameraSurface {
    distance: f64,
    normal: Vector,
    albedo: [f64; 3],
    emissive: [f64; 3],
    unlit: bool,
}

struct OpticalInstance<'a> {
    colliders: &'a [ColliderHandle],
    pose: Pose,
    asset: &'a crate::imported::Asset,
    albedo: Option<[f64; 3]>,
}

struct OpticalScene<'a> {
    instances: Vec<OpticalInstance<'a>>,
    imported_bounds: Bvh,
    analytic_colliders: Vec<(ColliderHandle, &'a Collider)>,
    analytic_bounds: Bvh,
}

impl Simulation {
    pub(super) fn camera_frame(
        &self,
        mounting_solid: &SolidBinding,
        frame: Pose,
        sensor: &PerceptionSensor,
        model: CameraModel,
    ) -> CameraFrame {
        let instances: Vec<_> = self
            .live_asset_bindings()
            .map(|(address, key)| {
                let solid = &self.bodies[address];
                OpticalInstance {
                    colliders: &solid.colliders,
                    pose: solid.pose(&self.world),
                    asset: &self.prepared.assets[key],
                    albedo: self.body_model(address).and_then(|body| {
                        let solid = &body.solid;
                        let color = match solid.geometry {
                            crate::source::Geometry::Cad(_) => {
                                let [r, g, b, _] = solid.visual.color;
                                Some([r, g, b])
                            }
                            _ => solid.visual.import_color,
                        }?;
                        Some(color.map(srgb_to_linear))
                    }),
                }
            })
            .collect();
        let imported_bounds = Bvh::from_iter(
            BvhBuildStrategy::Binned,
            instances
                .iter()
                .map(|instance| {
                    let (min, max) = instance.asset.bounds;
                    Aabb::new(Vector::from_array(min), Vector::from_array(max))
                        .transform_by(&instance.pose)
                })
                .enumerate(),
        );
        let imported_colliders: HashSet<_> = instances
            .iter()
            .flat_map(|instance| instance.colliders.iter().copied())
            .collect();
        // Walk only committed colliders. Imported shapes use their visible mesh,
        // so their physics proxies do not belong in the analytic optical queries.
        let physics = self.world.query_pipeline();
        let analytic_colliders: Vec<_> = physics
            .bvh
            .leaves(|_| true)
            .filter_map(|index| {
                let (collider, handle) = physics.colliders.get_unknown_gen(index)?;
                (!collider.is_sensor() && !imported_colliders.contains(&handle))
                    .then_some((handle, collider))
            })
            .collect();
        let analytic_bounds = Bvh::from_iter(
            BvhBuildStrategy::Binned,
            analytic_colliders
                .iter()
                .map(|(_, collider)| collider.compute_aabb())
                .enumerate(),
        );
        let scene = OpticalScene {
            instances,
            imported_bounds,
            analytic_colliders,
            analytic_bounds,
        };
        let camera_exclusions = [mounting_solid.colliders.as_slice(), &[]];
        let pixels = match model.kind {
            CameraKind::Depth => {
                CameraPixels::Depth(camera_pixels(model.width, model.height, |x, y| {
                    let local = camera_ray(model.intrinsics, x, y);
                    let ray = Ray::new(frame.translation, frame.rotation * local);
                    self.visible_camera_surface(
                        &scene,
                        ray,
                        sensor.max_m / local.z,
                        SurfaceSample::Geometry,
                        camera_exclusions,
                    )
                    .map_or(0, |(_, surface)| {
                        let depth = surface.distance * local.z;
                        if depth < sensor.min_m {
                            return 0;
                        }
                        let measured = model
                            .stereo
                            .map_or(Some(depth), |stereo| stereo_depth(stereo, depth));
                        measured.map_or(0, |depth| {
                            (depth.clamp(sensor.min_m, sensor.max_m) * 1000.)
                                .round()
                                .max(1.) as u16
                        })
                    })
                }))
            }
            CameraKind::Rgb => {
                let emitters = self.camera_emitters();
                let sky = self.prepared.environment.lighting.background.min(1.);
                let background = [0.15, 0.19, 0.24].map(|value| (255. * value * sky).round() as u8);
                CameraPixels::Rgb(camera_pixels(model.width, model.height, |x, y| {
                    let local = camera_ray(model.intrinsics, x, y);
                    let ray = Ray::new(frame.translation, frame.rotation * local);
                    self.visible_camera_surface(
                        &scene,
                        ray,
                        sensor.max_m / local.z,
                        SurfaceSample::Appearance { albedo: None },
                        camera_exclusions,
                    )
                    .filter(|(_, surface)| surface.distance * local.z >= sensor.min_m)
                    .map_or(background, |(collider, surface)| {
                        self.shade_camera_hit(&scene, collider, ray, surface, &emitters)
                    })
                }))
            }
        };
        CameraFrame {
            width: model.width,
            height: model.height,
            intrinsics: model.intrinsics,
            pixels,
        }
    }

    fn camera_emitters(&self) -> Vec<Emitter<'_>> {
        self.powered
            .observation
            .lights
            .iter()
            .filter_map(|(id, output)| {
                if !output.current_on {
                    return None;
                }
                let system = self.prepared.graph.assembly(&id.scope)?;
                let light = system.lights.iter().find(|model| model.id == id.object)?;
                let beam = light.beam?;
                let solid = &self.bodies[&Address {
                    scope: id.scope.clone(),
                    object: light.body.clone(),
                }];
                Some(Emitter {
                    colliders: &solid.colliders,
                    frame: solid.pose(&self.world) * mechanics::rigid(light.pose),
                    beam,
                    color: light.color,
                })
            })
            .take(4)
            .collect()
    }

    /// Imported geometry uses its own bounds and visible triangles. For Studio primitives,
    /// the exact analytic surface is shared by optics and collision detection.
    fn visible_camera_surface(
        &self,
        scene: &OpticalScene<'_>,
        ray: Ray,
        limit: f64,
        sample: SurfaceSample,
        excluded_solids: [&[ColliderHandle]; 2],
    ) -> Option<(ColliderHandle, CameraSurface)> {
        let excluded = |handle| excluded_solids.iter().any(|solid| solid.contains(&handle));
        let analytic = scene
            .analytic_bounds
            .find_best(
                limit,
                |node, best| node.cast_ray(&ray, best),
                |id, best| {
                    let (handle, collider) = scene.analytic_colliders[id as usize];
                    if excluded(handle) {
                        return None;
                    }
                    let hit = collider.shape().cast_ray_and_get_normal(
                        collider.position(),
                        &ray,
                        best,
                        false,
                    )?;
                    Some((hit.time_of_impact, (handle, hit)))
                },
            )
            .map(|(_, (_, hit))| hit);
        let nearest_analytic = analytic.map_or(limit, |(_, hit)| hit.time_of_impact);
        let imported = scene.imported_bounds.find_best(
            nearest_analytic,
            |node, best| node.cast_ray(&ray, best),
            |id, best| {
                let instance = &scene.instances[id as usize];
                if instance
                    .colliders
                    .first()
                    .is_some_and(|&handle| excluded(handle))
                {
                    return None;
                }
                let pose = instance.pose;
                let inverse = pose.rotation.inverse();
                let local = Ray::new(inverse * (ray.origin - pose.translation), inverse * ray.dir);
                let sample = match sample {
                    SurfaceSample::Appearance { .. } => SurfaceSample::Appearance {
                        albedo: instance.albedo,
                    },
                    SurfaceSample::Geometry => SurfaceSample::Geometry,
                };
                let hit = instance.asset.trace(&local, best, sample)?;
                Some((
                    hit.distance,
                    CameraSurface {
                        distance: hit.distance,
                        normal: pose.rotation * hit.normal,
                        albedo: hit.albedo,
                        emissive: hit.emissive,
                        unlit: hit.unlit,
                    },
                ))
            },
        );
        if let Some((id, (_, surface))) = imported {
            return Some((scene.instances[id as usize].colliders[0], surface));
        }
        let (handle, hit) = analytic?;
        let color = self
            .contact_surfaces
            .body(handle)
            .and_then(|address| self.body_model(address))
            .map_or([0.48, 0.50, 0.52, 1.], |body| body.solid.visual.color);
        Some((
            handle,
            CameraSurface {
                distance: hit.time_of_impact,
                normal: hit.normal,
                albedo: std::array::from_fn(|channel| srgb_to_linear(color[channel])),
                emissive: [0.; 3],
                unlit: false,
            },
        ))
    }

    fn shade_camera_hit(
        &self,
        scene: &OpticalScene<'_>,
        collider: ColliderHandle,
        ray: Ray,
        surface: CameraSurface,
        emitters: &[Emitter<'_>],
    ) -> [u8; 3] {
        if surface.unlit {
            return surface.albedo.map(linear_to_byte);
        }
        let normal = surface.normal;
        let point = ray.origin + surface.distance * ray.dir;
        let lighting = self.prepared.environment.lighting;
        let sun = Vector::from_array(lighting.sun_direction());
        let offset_point = point + normal * 1e-6;
        let receiver = self
            .contact_surfaces
            .body(collider)
            .map_or(std::slice::from_ref(&collider), |address| {
                &self.bodies[address].colliders
            });
        let unobstructed = |direction: Vector, range: f64, emitter: &[ColliderHandle]| {
            self.visible_camera_surface(
                scene,
                Ray::new(offset_point, direction),
                range,
                SurfaceSample::Geometry,
                [receiver, emitter],
            )
            .is_none()
        };
        let mut lux = lighting.sun_lux * normal.dot(sun).max(0.);
        if lux > 0. && lighting.shadows && !unobstructed(sun, 2000., &[]) {
            lux = 0.;
        }
        let mut incident = [lux + lighting.ambient; 3];
        for emitter in emitters {
            let toward_emitter = emitter.frame.translation - point;
            let distance = toward_emitter.length();
            if distance <= 1e-6 || distance >= emitter.beam.range_m {
                continue;
            }
            let direction = toward_emitter / distance;
            let axis = emitter.frame.rotation * Vector::Z;
            let direct =
                emitter
                    .beam
                    .direct_lux(distance, -direction.dot(axis), normal.dot(direction));
            if direct > 0. && unobstructed(direction, distance, emitter.colliders) {
                for (channel, color) in incident.iter_mut().zip(emitter.color) {
                    *channel += direct * color;
                }
            }
        }
        let exposure = 2_f64.powf(12. - lighting.exposure_ev);
        std::array::from_fn(|channel| {
            linear_to_byte(
                (surface.albedo[channel] * incident[channel] / 30_000. + surface.emissive[channel])
                    * exposure,
            )
        })
    }
}

fn camera_ray([fx, fy, cx, cy]: [f64; 4], x: u16, y: u16) -> Vector {
    Vector::new(
        (cx - f64::from(x) - 0.5) / fx,
        (cy - f64::from(y) - 0.5) / fy,
        1.,
    )
    .normalize()
}

fn camera_pixels<P: Copy + Default + Send>(
    width: u16,
    height: u16,
    sample: impl Fn(u16, u16) -> P + Sync,
) -> Arc<[P]> {
    const PARALLEL_PIXELS: usize = 256 * 256;
    const ROWS_PER_TASK: usize = 32;
    static POOL: OnceLock<TaskPool> = OnceLock::new();

    let columns = usize::from(width);
    let count = columns * usize::from(height);
    if count < PARALLEL_PIXELS {
        return (0..height)
            .flat_map(|y| (0..width).map(move |x| (x, y)))
            .map(|(x, y)| sample(x, y))
            .collect();
    }

    let pool = POOL.get_or_init(|| {
        let workers = thread::available_parallelism().map_or(1, |count| count.get());
        TaskPoolBuilder::new()
            .num_threads(workers.saturating_sub(1).clamp(1, 8))
            .thread_name("phoxal-camera".into())
            .build()
    });
    // Each task reads the same captured world and fills disjoint rows of the published frame.
    let mut pixels = vec![P::default(); count];
    pixels.par_chunk_map_mut(pool, columns * ROWS_PER_TASK, |chunk, pixels| {
        for (row, pixels) in pixels.chunks_exact_mut(columns).enumerate() {
            let y = (chunk * ROWS_PER_TASK + row) as u16;
            for (x, pixel) in pixels.iter_mut().enumerate() {
                *pixel = sample(x as u16, y);
            }
        }
    });
    pixels.into()
}

fn stereo_depth(model: StereoDepth, depth_m: f64) -> Option<f64> {
    // Use native disparity precision at any captured output resolution.
    let scale = model.baseline_m * model.focal_px;
    let disparity = (scale / depth_m / model.disparity_step_px).round() * model.disparity_step_px;
    (disparity.is_finite() && disparity > 0.).then(|| scale / disparity)
}

fn linear_to_byte(linear: f64) -> u8 {
    let linear = linear.clamp(0., 1.);
    let srgb = if linear <= 0.0031308 {
        linear * 12.92
    } else {
        1.055 * linear.powf(1. / 2.4) - 0.055
    };
    (srgb * 255.).round() as u8
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::run::Prepared;
    use phoxal::{
        driver::SampleValue,
        model::identity::{InstanceId, ObjectId, RunGeneration},
        scenario::{
            RuntimeMutation, RuntimeOccurrence, RuntimePose, SpawnTemplateTarget, Stimulus,
        },
    };
    use std::{fs, path::Path, sync::atomic::AtomicBool};

    #[test]
    fn parallel_rows_preserve_rgb_and_depth_order_through_the_last_partial_chunk() {
        fn check<P: Copy + Default + Send + PartialEq + std::fmt::Debug>(
            sample: impl Copy + Fn(u16, u16) -> P + Sync,
        ) {
            let (width, height) = (321, 209);
            let pixels = camera_pixels(width, height, sample);
            let expected = (0..height)
                .flat_map(|y| (0..width).map(move |x| sample(x, y)))
                .collect::<Vec<_>>();
            assert_eq!(pixels.as_ref(), expected);
        }
        check(|x, y| [x as u8, y as u8, (x >> 8) as u8]);
        check(|x, y| x * 105 + y);
    }

    #[test]
    fn spawned_camera_targets_match_authored_appearance_and_are_removed_from_frames() {
        let folder = tempfile::tempdir().unwrap();
        let install = |name: &str, source: &str| {
            fs::write(folder.path().join(name), source).unwrap();
        };
        install(
            "camera.xml",
            r#"<component schema="1" uid="uid://w3rfpjucsjhepimbd6tc5hm7ba" name="Camera">
  <solid id="housing" geometry="box" size="0.12 0.14 0.02"/>
  <primary body="housing"/>
  <camera id="rgb" body="housing" position="0 0 0.011" format="rgb" width="16" height="12" intrinsics="8 8 8 6" min_m="0.02" max_m="5" period_ns="2000000" freshness_ns="4000000" power_w="0.3"/>
  <camera id="depth" body="housing" position="0 0 0.011" format="depth" width="16" height="12" intrinsics="8 8 8 6" min_m="0.02" max_m="5" period_ns="2000000" freshness_ns="4000000" power_w="0.3"/>
  <battery id="supply" body="housing" voltage="5" max_w="10" capacity_j="100" initial_j="100"/>
</component>"#,
        );
        const CAMERA_SYSTEM: &str = "uid://7ta7xxryip76yz3q62afeq6yim";
        install(
            "camera.system.xml",
            &format!(
                r#"<system schema="1" uid="{CAMERA_SYSTEM}" name="Camera System">
  <include id="sensor" path="camera.xml" ownership="owned"/>
  <primary child="sensor"/>
</system>"#
            ),
        );
        const PRIMITIVE: &str = "uid://5xznrh2synb5jnc4vguhojdpha";
        const IMPORTED: &str = "uid://ptmczbw5ozdy7himg47zyy6ya4";
        install(
            "red.xml",
            &format!(
                r#"<component schema="1" uid="{PRIMITIVE}" name="Red box">
  <solid id="body" geometry="box" size="0.25 0.25 0.15" color="0.8 0.04 0.02 1"/>
  <primary body="body"/>
</component>"#
            ),
        );
        let asset = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../tests/fixtures/workbench/imported/assets/cube.glb");
        fs::copy(asset, folder.path().join("cube.glb")).unwrap();
        install(
            "mesh.xml",
            &format!(
                r#"<component schema="1" uid="{IMPORTED}" name="Imported target">
  <solid id="body" geometry="glb" asset="cube.glb" scale="2.5" up="+Z" forward="+X" collider="convex" mass="0.2" inertia="0.01 0.01 0.01 0 0 0"/>
  <primary body="body"/>
</component>"#
            ),
        );
        let scene = r#"<scene schema="1" uid="uid://we3vatt3yneutl4pzlz2mroymq" name="Camera targets">
  <environment gravity="0 0 0" ground="false" step_ns="2000000"/>
  <include id="camera" path="camera.system.xml" ownership="owned" placement="fixed"><anchor endpoint="primary"/></include>
</scene>"#;
        install(
            "scene.xml",
            &scene.replace(r#"<include id="camera" path="camera.system.xml" ownership="owned" placement="fixed"><anchor endpoint="primary"/></include>"#, ""),
        );
        install(
            "reference.xml",
            &scene.replace(
                "</scene>",
                r#"
  <include id="red" path="red.xml" ownership="owned" position="-0.27 0 1" placement="free"/>
  <include id="mesh" path="mesh.xml" ownership="owned" position="0.27 0 1" placement="free"/>
</scene>"#,
            ),
        );
        install(
            "scenario.xml",
            &format!(
                r#"<scenario schema="1" uid="uid://fhe6sy7wbngxnvqthpp4qyo44y" name="Camera runtime test">
  <template path="scene.xml" uid="uid://we3vatt3yneutl4pzlz2mroymq"/>
  <include id="camera" path="camera.system.xml" ownership="owned" uid="{CAMERA_SYSTEM}" placement="fixed"><anchor endpoint="primary"/></include>
  <spawn_template id="red" path="red.xml" uid="{PRIMITIVE}"/>
  <spawn_template id="mesh" path="mesh.xml" uid="{IMPORTED}"/>
</scenario>"#
            ),
        );
        let run = |file| {
            let prepared =
                Prepared::capture(&folder.path().join(file), &AtomicBool::default()).unwrap();
            Simulation::new(prepared, RunGeneration::INITIAL).unwrap()
        };
        let mut runtime = run("scenario.xml");
        let mut reference = run("reference.xml");
        let frames = |run: &mut Simulation| {
            for _ in 0..3 {
                run.step().unwrap();
            }
            ["rgb", "depth"].map(|id| {
                let address = Address {
                    scope: vec![
                        InstanceId::new("camera").unwrap(),
                        InstanceId::new("sensor").unwrap(),
                    ],
                    object: ObjectId::new(id).unwrap(),
                };
                let Some(SampleValue::Camera(frame)) =
                    &run.powered_observation().perception[&address].value
                else {
                    panic!("missing camera frame {id}");
                };
                frame.pixels.clone()
            })
        };
        let empty = frames(&mut runtime);
        let expected = frames(&mut reference);
        assert_ne!(expected[0], empty[0]);
        let mesh = fs::read_to_string(folder.path().join("mesh.xml")).unwrap();
        install(
            "mesh.xml",
            &mesh.replace(
                "geometry=\"glb\"",
                "geometry=\"glb\" color_override=\"0.14 0.72 0.19\"",
            ),
        );
        let recolored = frames(&mut run("reference.xml"));
        assert_ne!(recolored[0], expected[0]);
        assert_eq!(recolored[1], expected[1]);
        install("mesh.xml", &mesh);

        let CameraPixels::Depth(depth) = &expected[1] else {
            panic!("missing depth pixels")
        };
        let (rows, trailing) = depth.as_chunks::<16>();
        assert!(trailing.is_empty());
        for half in [0..8, 8..16] {
            assert!(
                rows.iter()
                    .any(|row| row[half.clone()].iter().any(|&pixel| pixel > 0))
            );
        }
        fs::remove_file(folder.path().join("cube.glb")).unwrap();
        let handles = [0, 1].map(|slot| RuntimeOccurrence {
            session: runtime.identity.run.to_string(),
            sequence: 2,
            slot,
        });
        let spawn = [("red", PRIMITIVE, -0.27), ("mesh", IMPORTED, 0.27)]
            .into_iter()
            .zip(handles.iter())
            .map(|((id, definition, x), handle)| {
                Stimulus::Runtime(RuntimeMutation::Spawn {
                    occurrence: handle.clone(),
                    template: SpawnTemplateTarget {
                        id: id.into(),
                        definition: definition.into(),
                    },
                    pose: RuntimePose {
                        position_m: [x, 0., 1.],
                        rotation_xyzw: [0., 0., 0., 1.],
                    },
                })
            })
            .collect::<Vec<_>>();
        runtime
            .admit_scenario_stimuli(2, &spawn, runtime.time_ns())
            .unwrap();
        for (observed, expected) in frames(&mut runtime).into_iter().zip(expected) {
            assert!(
                observed == expected,
                "runtime targets must use the same optics as authored targets"
            );
        }
        let remove =
            handles.map(|occurrence| Stimulus::Runtime(RuntimeMutation::Remove { occurrence }));
        runtime
            .admit_scenario_stimuli(3, &remove, runtime.time_ns())
            .unwrap();
        assert_eq!(frames(&mut runtime), empty);
    }
}
