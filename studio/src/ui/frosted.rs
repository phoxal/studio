//! Local backdrop blur for shared viewport surfaces, on the existing presentation camera.
use bevy::{
    asset::embedded_asset,
    core_pipeline::fullscreen_material::{FullscreenMaterial, FullscreenMaterialPlugin},
    prelude::*,
    render::{RenderApp, extract_component::ExtractComponent, render_resource::ShaderType},
    shader::ShaderRef,
};
use bevy_egui::{EguiContexts, egui};

fn region_key() -> egui::Id {
    egui::Id::new("viewport-frosted-region")
}
pub fn begin(ctx: &egui::Context) {
    ctx.data_mut(|d| d.remove::<egui::Rect>(region_key()));
}
pub fn region(ui: &egui::Ui, rect: egui::Rect) {
    ui.ctx().data_mut(|d| d.insert_temp(region_key(), rect));
}

#[derive(Component, Clone, Copy, Default, ExtractComponent, ShaderType, PartialEq)]
#[extract_app(RenderApp)]
struct Backdrop {
    rect: Vec4,
    style: Vec4,
}
impl FullscreenMaterial for Backdrop {
    fn fragment_shader() -> ShaderRef {
        "embedded://phoxal_studio/ui/frosted.wgsl".into()
    }
}
pub struct Plugin;
impl bevy::prelude::Plugin for Plugin {
    fn build(&self, app: &mut App) {
        embedded_asset!(app, "frosted.wgsl");
        app.add_plugins(FullscreenMaterialPlugin::<Backdrop>::default())
            .add_systems(Update, update.after(crate::viewport::update_camera));
    }
}
fn update(
    mut commands: Commands,
    mut contexts: EguiContexts,
    windows: Query<&Window, With<bevy::window::PrimaryWindow>>,
    cameras: Query<(Entity, Option<&Backdrop>), With<crate::viewport::SceneCamera>>,
) {
    let Ok(ctx) = contexts.ctx_mut() else {
        return;
    };
    let scale = windows.single().map_or(1., |w| w.scale_factor()) * ctx.zoom_factor();
    let rect = ctx.data(|d| d.get_temp::<egui::Rect>(region_key()));
    for (entity, current) in &cameras {
        if let Some(rect) = rect {
            let next = Backdrop {
                rect: Vec4::new(rect.min.x, rect.min.y, rect.max.x, rect.max.y) * scale,
                style: Vec4::new(
                    2.5 * scale,
                    super::theme::CARD_RADIUS as f32 * scale,
                    0.,
                    0.,
                ),
            };
            if current != Some(&next) {
                commands.entity(entity).insert(next);
            }
        } else if current.is_some() {
            commands.entity(entity).remove::<Backdrop>();
        }
    }
}
