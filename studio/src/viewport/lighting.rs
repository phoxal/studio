use super::{ProjectionCache, SceneCamera, captured_ground, palette, runtime};
use crate::{app::Editor, camera, mechanics, source::*};
use bevy::{
    camera::{ClearColorConfig, Exposure},
    light::{CascadeShadowConfig, CascadeShadowConfigBuilder, Skybox},
    prelude::*,
};
use bevy_egui::{EguiContext, PrimaryEguiContext, egui::Theme};
use std::collections::BTreeMap;

// The analytical illumination probes use the captured world independently of this GPU budget.
const MAX_LED_SHADOW_MAPS: usize = 4;

#[derive(Component)]
pub(crate) struct Sun;

#[derive(Default)]
pub(crate) struct WorldPreview {
    world: Option<WorldLighting>,
    theme: Option<Theme>,
    shadow_scale: f32,
}

#[derive(Component)]
pub(super) struct Ground;

const GROUND_WIDTH_M: f32 = 2000.;
// One metre per repeat. The material provides scale without putting
// authored geometry or markings into the robot's camera samples.
fn floor_grid(theme: Theme) -> Image {
    use bevy::{
        asset::RenderAssetUsages,
        image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor},
        render::render_resource::{Extent3d, TextureDimension, TextureFormat},
    };
    const SIZE: u32 = 512;
    let (base, minor, major, tick) = match theme {
        Theme::Dark => (112, 145, 183, 238),
        Theme::Light => (210, 178, 147, 94),
    };
    let mut image = Image::new_uninit(
        Extent3d {
            width: SIZE,
            height: SIZE,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        TextureFormat::Rgba8Unorm,
        RenderAssetUsages::default(),
    );
    image.texture_descriptor.mip_level_count = SIZE.ilog2() + 1;
    let mut pixels = Vec::with_capacity((SIZE * SIZE * 16 / 3) as usize);
    let distance = |index: u32, pitch: f32| {
        let p = (index as f32 + 0.5) / SIZE as f32;
        (p - (p / pitch).round() * pitch).abs()
    };
    for y in 0..SIZE {
        let dy = distance(y, 0.2);
        for x in 0..SIZE {
            let dx = distance(x, 0.2);
            let ink = if dx.min(dy) < 0.0016 && dx.max(dy) < 0.012 {
                tick
            } else if distance(x, 1.).min(distance(y, 1.)) < 0.002 {
                major
            } else if dx.min(dy) < 0.0015 {
                minor
            } else {
                base
            };
            pixels.extend_from_slice(&[ink, ink, ink, 255]);
        }
    }
    // Downsample each level in linear space to keep subpixel lines stable
    // when the eye moves or looks across many metres of floor.
    let mut offset = 0;
    for level in 1..image.texture_descriptor.mip_level_count {
        let side = (SIZE >> level) as usize;
        let stride = side * 8;
        for y in 0..side {
            for x in 0..side {
                let i = offset + 2 * y * stride + x * 8;
                let average = [i, i + 4, i + stride, i + stride + 4]
                    .into_iter()
                    .map(|j| u16::from(pixels[j]))
                    .sum::<u16>();
                let value = ((average + 2) / 4) as u8;
                pixels.extend_from_slice(&[value, value, value, 255]);
            }
        }
        offset += stride * 2 * side;
    }
    image.data = Some(pixels);
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::Repeat,
        address_mode_v: ImageAddressMode::Repeat,
        mag_filter: ImageFilterMode::Linear,
        min_filter: ImageFilterMode::Linear,
        mipmap_filter: ImageFilterMode::Linear,
        anisotropy_clamp: 8,
        ..default()
    });
    image
}

#[derive(Resource)]
pub(crate) struct Backdrops {
    pub(super) dark_sky: Handle<Image>,
    light_sky: Handle<Image>,
    dark_ground: Handle<StandardMaterial>,
    light_ground: Handle<StandardMaterial>,
}

impl Backdrops {
    pub(super) fn new(
        images: &mut Assets<Image>,
        materials: &mut Assets<StandardMaterial>,
    ) -> Self {
        let ground = |palette: &palette::Backdrop, grid| StandardMaterial {
            base_color: Color::srgb_from_array(palette.ground),
            base_color_texture: Some(grid),
            uv_transform: bevy::math::Affine2::from_scale(Vec2::splat(GROUND_WIDTH_M)),
            perceptual_roughness: 1.,
            reflectance: 0.,
            ..default()
        };
        Self {
            dark_sky: images.add(super::workbench_sky(&palette::DARK)),
            light_sky: images.add(super::workbench_sky(&palette::LIGHT)),
            dark_ground: materials.add(ground(&palette::DARK, images.add(floor_grid(Theme::Dark)))),
            light_ground: materials.add(ground(
                &palette::LIGHT,
                images.add(floor_grid(Theme::Light)),
            )),
        }
    }

    pub(super) fn spawn_ground(&self, commands: &mut Commands, meshes: &mut Assets<Mesh>) {
        commands.spawn((
            Ground,
            Mesh3d(meshes.add(Cuboid::new(GROUND_WIDTH_M, 0.1, GROUND_WIDTH_M))),
            MeshMaterial3d(self.dark_ground.clone()),
            Transform::from_translation(camera::point([0., 0., -0.05])),
            Visibility::Hidden,
        ));
    }

    fn appearance(
        &self,
        theme: Theme,
    ) -> (
        &Handle<Image>,
        &Handle<StandardMaterial>,
        &palette::Backdrop,
    ) {
        match theme {
            Theme::Dark => (&self.dark_sky, &self.dark_ground, &palette::DARK),
            Theme::Light => (&self.light_sky, &self.light_ground, &palette::LIGHT),
        }
    }
}

#[derive(Default)]
pub(crate) struct Emitters {
    emitted: BTreeMap<crate::assembly::Address, Emitter>,
    lens_mesh: Option<Handle<Mesh>>,
}

struct Emitter {
    entity: Entity,
    model: LightBeam,
    color: [f64; 3],
    material: Option<Handle<StandardMaterial>>,
    transform: Transform,
}

fn world_lighting(editor: &Editor, captured: bool) -> WorldLighting {
    if captured {
        return editor
            .displayed_run()
            .prepared
            .as_ref()
            .map(|p| p.environment.lighting)
            .unwrap_or_default();
    }
    crate::scene_ui::lighting_preview(editor)
        .or_else(|| {
            editor
                .resolved
                .as_ref()?
                .world
                .as_ref()
                .map(|w| w.environment.lighting)
        })
        .unwrap_or_default()
}

pub(crate) fn sun_direction(light: WorldLighting) -> [f64; 3] {
    light.sun_direction()
}

fn sun_transform(light: WorldLighting) -> Transform {
    let (sin, cos) = light.azimuth_deg.to_radians().sin_cos();
    let across = camera::point([-sin, cos, 0.]);
    let toward_sun = camera::point(sun_direction(light));
    Transform::IDENTITY.looking_to(-toward_sun, toward_sun.cross(across))
}

fn viewport_background(authored: f64, palette: &palette::Backdrop) -> f32 {
    // Keep enough contrast for the selected appearance without losing authored brightness changes.
    (authored + (1. - authored).max(0.) * palette.brightness_floor) as f32
}

pub(super) fn body_assembly<'a>(
    editor: &'a Editor,
    body: &crate::assembly::Address,
    captured: bool,
) -> Option<&'a Assembly> {
    if captured {
        editor
            .displayed_run()
            .prepared
            .as_ref()?
            .graph
            .assembly(&body.scope)
    } else {
        editor.graph.as_ref()?.assembly(&body.scope)
    }
}

#[derive(bevy::ecs::system::SystemParam)]
pub(crate) struct ViewportBackdrop<'w, 's> {
    theme_override: Option<Res<'w, ViewportTheme>>,
    camera: Query<
        'w,
        's,
        (
            &'static mut Camera,
            &'static mut Skybox,
            &'static mut Exposure,
            &'static mut DistanceFog,
        ),
        With<SceneCamera>,
    >,
    ground: Single<
        'w,
        's,
        (
            &'static mut MeshMaterial3d<StandardMaterial>,
            &'static mut Visibility,
        ),
        With<Ground>,
    >,
}

fn viewport_ground(editor: &Editor) -> bool {
    captured_ground(editor).unwrap_or_else(|| {
        editor.document().is_some_and(|doc| doc.kind().is_world())
            && editor
                .resolved
                .as_ref()
                .and_then(|root| root.world.as_ref())
                .is_some_and(|world| world.environment.ground)
    })
}

#[derive(Resource)]
pub(super) struct ViewportTheme(pub Theme);

pub(crate) fn update_world(
    editor: Res<Editor>,
    mut state: Local<WorldPreview>,
    mut ambient: ResMut<GlobalAmbientLight>,
    backdrops: Res<Backdrops>,
    mut contexts: Query<&mut EguiContext, With<PrimaryEguiContext>>,
    mut sun: Query<
        (
            &mut DirectionalLight,
            &mut Transform,
            &mut CascadeShadowConfig,
        ),
        With<Sun>,
    >,
    mut view: ViewportBackdrop,
) {
    let world = world_lighting(&editor, runtime(&editor));
    let changed = state.world != Some(world);
    let theme = view.theme_override.as_ref().map_or_else(
        || match editor.preferences.view_defaults.background {
            crate::state::Appearance::System => contexts
                .single_mut()
                .map_or(Theme::Dark, |mut context| context.get_mut().theme()),
            crate::state::Appearance::Light => Theme::Light,
            crate::state::Appearance::Dark => Theme::Dark,
        },
        |theme| theme.0,
    );
    let (image, ground_material, palette) = backdrops.appearance(theme);
    let (material, visibility) = &mut *view.ground;
    material.set_if_neq(MeshMaterial3d(ground_material.clone()));
    visibility.set_if_neq(if viewport_ground(&editor) {
        Visibility::Inherited
    } else {
        Visibility::Hidden
    });
    let shadow_scale = (editor.view.distance * 0.2).clamp(1e-3, 1.);
    if let Ok((mut sun, mut pose, mut cascades)) = sun.single_mut() {
        if changed {
            sun.illuminance = world.sun_lux as f32;
            sun.shadow_maps_enabled = world.shadows && world.sun_lux > 0.;
            *pose = sun_transform(world);
        }
        if sun.shadow_maps_enabled && state.shadow_scale != shadow_scale {
            state.shadow_scale = shadow_scale;
            // Keep directional shadows resolved at both robot and circuit-board scales.
            *cascades = CascadeShadowConfigBuilder {
                minimum_distance: 0.1 * shadow_scale,
                first_cascade_far_bound: 10. * shadow_scale,
                maximum_distance: 150. * shadow_scale,
                ..default()
            }
            .build();
        }
    }
    if changed {
        state.world = Some(world);
        ambient.brightness = world.ambient as f32;
    }
    if (changed || state.theme != Some(theme))
        && let Ok((mut camera, mut sky, mut exposure, mut fog)) = view.camera.single_mut()
    {
        state.theme = Some(theme);
        let backdrop = viewport_background(world.background, palette);
        exposure.ev100 = world.exposure_ev as f32;
        sky.image = Some(image.clone());
        sky.brightness = backdrop / exposure.exposure();
        let fog_tint = backdrop.min(1.);
        fog.color = Color::srgb_from_array(palette.fog.map(|channel| channel * fog_tint));
        camera.clear_color = if theme == Theme::Light {
            ClearColorConfig::Custom(fog.color)
        } else {
            ClearColorConfig::Default
        };
    }
}

/// Resolve emitter geometry and emitted state from the same snapshot as the viewport poses.
pub(super) fn lights_on_body(
    component: &Assembly,
    body: &crate::assembly::Address,
    observation: Option<&crate::run::Observation>,
    mut show: impl FnMut(crate::assembly::Address, Pose, [f64; 3], Option<LightBeam>, bool),
) {
    for light in component.lights.iter().filter(|l| l.body == body.object) {
        let address = crate::assembly::Address {
            scope: body.scope.clone(),
            object: light.id.clone(),
        };
        let on = observation
            .and_then(|o| o.powered.lights.get(&address))
            .is_some_and(|output| output.current_on);
        let mut beam = light.beam;
        if let (Some(beam), Some(observation)) = (&mut beam, observation) {
            beam.peak_cd = observation.tuning.get(
                &address,
                crate::run::live_inspector::Setting::LightIntensity,
                beam.peak_cd,
            );
        }
        show(address, light.pose, light.color, beam, on);
    }
}

pub(crate) fn update_emitters(
    mut commands: Commands,
    editor: Res<Editor>,
    cache: Res<ProjectionCache>,
    mut state: Local<Emitters>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut spots: Query<&mut SpotLight>,
) {
    let mut active = Vec::new();
    if runtime(&editor)
        && let Some(observation) = editor.displayed_run().observation.as_deref()
    {
        for body in &cache.bodies {
            let Some(component) = body_assembly(&editor, &body.address, true) else {
                continue;
            };
            lights_on_body(
                component,
                &body.address,
                Some(observation),
                |address, pose, color, beam, on| {
                    let Some(beam) = beam.filter(|_| on) else {
                        return;
                    };
                    let frame = mechanics::compose(body.pose, pose);
                    let origin = camera::point(frame.position);
                    let rotation = camera::rotation(frame.rotation);
                    let transform = Transform::from_translation(origin)
                        .looking_to(rotation * Vec3::Y, rotation * Vec3::X);
                    active.push((address, color, beam, frame.position, transform));
                },
            );
        }
    }
    if active.len() > MAX_LED_SHADOW_MAPS {
        let eye = editor.view.transform().translation;
        let rank = |position, origin: Vec3| {
            let visible = crate::workbench::spatial::project(&editor, position)
                .is_some_and(|point| editor.canvas.contains(point));
            (!visible, origin.distance_squared(eye))
        };
        // Favor visible emitters, then the nearest ones, with a stable tie-break for repeated units.
        active.sort_unstable_by(|a, b| {
            let first = rank(bevy::math::DVec3::from_array(a.3), a.4.translation);
            let second = rank(bevy::math::DVec3::from_array(b.3), b.4.translation);
            first
                .0
                .cmp(&second.0)
                .then_with(|| first.1.total_cmp(&second.1))
                .then_with(|| a.0.cmp(&b.0))
        });
    }
    let mut previous = std::mem::take(&mut state.emitted);
    for (index, (address, rgb, beam, _, transform)) in active.into_iter().enumerate() {
        let shadows = index < MAX_LED_SHADOW_MAPS;
        let old = previous.remove(&address);
        let emitter = match old {
            Some(mut emitter) if emitter.model == beam && emitter.color == rgb => {
                if emitter.transform != transform {
                    emitter.transform = transform;
                    commands.entity(emitter.entity).insert(transform);
                }
                if let Ok(mut spot) = spots.get_mut(emitter.entity)
                    && spot.shadow_maps_enabled != shadows
                {
                    spot.shadow_maps_enabled = shadows;
                }
                emitter
            }
            old => {
                if let Some(emitter) = old {
                    remove(&mut commands, &mut materials, emitter);
                }
                let [r, g, b] = rgb.map(|component| component as f32);
                let color = Color::srgb(r, g, b);
                let entity = commands
                    .spawn((
                        SpotLight {
                            color: photometric_color(color),
                            // Bevy divides isotropic-equivalent lumens by 4π before shading.
                            intensity: (4. * std::f64::consts::PI * beam.peak_cd) as f32,
                            range: beam.range_m as f32,
                            radius: beam.emitter_radius_m as f32,
                            inner_angle: 0.,
                            outer_angle: beam.cutoff_cos().acos() as f32,
                            shadow_map_near_z: (0.001f64.min(beam.range_m / 20.)) as f32,
                            shadow_depth_bias: 0.005,
                            shadow_normal_bias: 0.5,
                            shadow_maps_enabled: shadows,
                            ..default()
                        },
                        transform,
                    ))
                    .id();
                let material = (beam.emitter_radius_m > 0.).then(|| {
                    let mesh = state
                        .lens_mesh
                        .get_or_insert_with(|| meshes.add(Sphere::new(1.).mesh().uv(16, 8)));
                    let material = materials.add(StandardMaterial {
                        base_color: color,
                        emissive: color.to_linear() * 1000.,
                        emissive_exposure_weight: 1.,
                        ..default()
                    });
                    commands.entity(entity).with_child((
                        Mesh3d(mesh.clone()),
                        MeshMaterial3d(material.clone()),
                        Transform::from_scale(Vec3::splat(beam.emitter_radius_m as f32)),
                        bevy::light::NotShadowCaster,
                        bevy::light::NotShadowReceiver,
                    ));
                    material
                });
                Emitter {
                    entity,
                    model: beam,
                    color: rgb,
                    material,
                    transform,
                }
            }
        };
        state.emitted.insert(address, emitter);
    }
    for emitter in previous.into_values() {
        remove(&mut commands, &mut materials, emitter);
    }
}

fn remove(commands: &mut Commands, materials: &mut Assets<StandardMaterial>, emitter: Emitter) {
    commands.entity(emitter.entity).despawn();
    if let Some(handle) = emitter.material {
        materials.remove(handle.id());
    }
}

fn photometric_color(color: Color) -> Color {
    let color = color.to_linear();
    let luminance = 0.2126 * color.red + 0.7152 * color.green + 0.0722 * color.blue;
    if luminance > 0. {
        Color::LinearRgba(color * luminance.recip())
    } else {
        Color::BLACK
    }
}

#[cfg(test)]
mod backdrop_tests {
    use super::*;
    use bevy_egui::egui;

    #[test]
    fn both_editor_backdrops_preserve_authored_brightness_changes() {
        for palette in [&palette::DARK, &palette::LIGHT] {
            let brightness = |value| viewport_background(value, palette);
            assert!(brightness(0.) >= 0.25);
            assert!(brightness(0.) < brightness(0.018));
            assert!(brightness(0.018) < brightness(0.3));
            assert_eq!(brightness(1.), 1.);
            assert_eq!(brightness(2.), 2.);
        }
    }

    #[test]
    fn ground_has_twenty_centimetre_divisions_metre_lines_and_a_filtered_horizon() {
        for theme in [Theme::Light, Theme::Dark] {
            let image = floor_grid(theme);
            let side = image.width() as usize;
            let bytes = image.data.unwrap();
            let at = |x, y| bytes[(y * side + x) * 4];
            let base = at(50usize, 50usize);
            let minor = at(side / 5, 50);
            let major = at(0, 50);
            assert!(minor.abs_diff(base) > 0 && major.abs_diff(base) > minor.abs_diff(base));
            assert_eq!(minor, at(50, side / 5));
            assert_eq!(major, at(50, side - 1));
            assert!(at(0, 0).abs_diff(base) > major.abs_diff(base));
            assert_eq!(bytes.len(), (4 * side * side - 1) / 3 * 4);
            let mean = bytes[..side * side * 4]
                .iter()
                .step_by(4)
                .map(|p| u64::from(*p))
                .sum::<u64>()
                / (side * side) as u64;
            assert!(bytes[bytes.len() - 4].abs_diff(mean as u8) <= 2);
        }
    }

    #[test]
    fn primary_egui_appearance_updates_only_the_viewport_backdrop() {
        let folder = tempfile::tempdir().unwrap();
        let entry = folder.path().join("scene.xml");
        std::fs::write(
            &entry,
            r#"<scene schema="1" uid="uid://jlzmemwjbrnbtesk7ho7x4jqle" name="Lighting review">
                <environment sun_lux="1800" ambient_light="175" sky_brightness="0.018" exposure_ev="8.7"/>
            </scene>"#,
        )
        .unwrap();
        let session = crate::documents::DocumentSession::open(&entry).unwrap();
        let editor = Editor::testing(session);
        let source = editor.document().unwrap().digest();
        let mut app = App::new();
        app.insert_resource(editor)
            .init_resource::<Assets<Image>>()
            .init_resource::<Assets<Mesh>>()
            .init_resource::<Assets<StandardMaterial>>()
            .add_systems(Startup, super::super::setup_scene)
            .add_systems(Update, update_world);
        let view = |app: &mut App| {
            let world = app.world_mut();
            let (sky, exposure, fog, camera) = world
                .query_filtered::<(&Skybox, &Exposure, &DistanceFog, &Camera), With<SceneCamera>>()
                .single(world)
                .unwrap();
            (
                sky.image.as_ref().unwrap().clone(),
                sky.brightness * exposure.exposure(),
                fog.color,
                exposure.ev100,
                camera.clear_color,
            )
        };
        let ground = |app: &mut App| {
            let world = app.world_mut();
            let (entity, material, visibility) = world
                .query_filtered::<(Entity, &MeshMaterial3d<StandardMaterial>, &Visibility), With<Ground>>()
                .single(world)
                .unwrap();
            let color = world
                .resource::<Assets<StandardMaterial>>()
                .get(&material.0)
                .unwrap()
                .base_color;
            (entity, color, *visibility)
        };
        let illumination = |app: &mut App| {
            let world = app.world_mut();
            let sun = world
                .query_filtered::<(&DirectionalLight, &Transform), With<Sun>>()
                .single(world)
                .unwrap();
            (
                sun.0.illuminance,
                sun.0.shadow_maps_enabled,
                sun.1.rotation,
                world.resource::<GlobalAmbientLight>().brightness,
            )
        };
        app.update();
        let dark = view(&mut app);
        let dark_ground = ground(&mut app);
        assert!(dark_ground.1.to_srgba().red < 0.30);
        assert_eq!(dark_ground.2, Visibility::Inherited);
        let lighting = illumination(&mut app);
        assert_eq!(lighting.0, 1800.);
        assert_eq!(lighting.3, 175.);

        let primary = app
            .world_mut()
            .spawn((EguiContext::default(), PrimaryEguiContext))
            .id();
        app.world_mut().spawn(EguiContext::default());
        let set_theme = |app: &mut App, theme| {
            let mut context = app.world_mut().get_mut::<EguiContext>(primary).unwrap();
            context.get_mut().set_theme(egui::ThemePreference::System);
            let output = context.get_mut().run_ui(
                egui::RawInput {
                    system_theme: Some(theme),
                    ..default()
                },
                |_| (),
            );
            output.drop_without_applying_deltas();
            app.update();
        };
        set_theme(&mut app, Theme::Light);
        let light = view(&mut app);
        let light_ground = ground(&mut app);
        assert_eq!(light_ground.0, dark_ground.0);
        assert!(light_ground.1.to_srgba().red > 0.70);
        assert_eq!(light_ground.2, Visibility::Inherited);
        assert_ne!(light.0, dark.0);
        let sky_min = |image: &Handle<Image>| {
            app.world()
                .resource::<Assets<Image>>()
                .get(image)
                .unwrap()
                .data
                .as_ref()
                .unwrap()
                .as_chunks::<4>()
                .0
                .iter()
                .map(|pixel| pixel[0])
                .min()
                .unwrap()
        };
        assert!(sky_min(&light.0) >= 219);
        assert!(sky_min(&dark.0) <= 26);
        assert!(light.1 > dark.1);
        assert_ne!(light.2, dark.2);
        assert_eq!(light.3, dark.3);
        assert!(matches!(light.4, ClearColorConfig::Custom(color) if color == light.2));
        assert_eq!(illumination(&mut app), lighting);

        set_theme(&mut app, Theme::Dark);
        let restored = view(&mut app);
        assert_eq!(ground(&mut app), dark_ground);
        assert_eq!(restored.0, dark.0);
        assert_eq!(restored.1, dark.1);
        assert_eq!(restored.2, dark.2);
        assert!(matches!(restored.4, ClearColorConfig::Default));
        assert_eq!(illumination(&mut app), lighting);
        assert_eq!(
            app.world()
                .resource::<Editor>()
                .document()
                .unwrap()
                .digest(),
            source
        );

        // The captured world owns ground visibility while it is displayed.
        std::fs::write(
            &entry,
            r#"<scene schema="1" uid="uid://jlzmemwjbrnbtesk7ho7x4jqle" name="Lighting review">
                <environment ground="false"/>
            </scene>"#,
        )
        .unwrap();
        let captured =
            crate::run::Prepared::capture(&entry, &std::sync::atomic::AtomicBool::new(false))
                .unwrap();
        assert!(!captured.environment.ground);
        {
            let mut editor = app.world_mut().resource_mut::<Editor>();
            editor.run.state.mode = crate::run::Mode::Paused;
            editor.run.state.prepared = Some(captured);
        }
        app.update();
        assert_eq!(
            ground(&mut app),
            (dark_ground.0, dark_ground.1, Visibility::Hidden)
        );
        app.world_mut().resource_mut::<Editor>().run.state.mode = crate::run::Mode::Stopped;
        app.update();
        assert_eq!(ground(&mut app), dark_ground);
    }
}
