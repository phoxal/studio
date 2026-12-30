//! Physical preview for a mesh entering a room. No authored physics is inferred
//! from GLB colors. Derived values use the same material and contacts as Play.
use crate::{
    app::Editor,
    imported::Asset,
    mechanics::{self, SolidMaterials},
    source::{Collider, MassProperties, Solid},
    ui::{self, theme, widgets},
};
use bevy_egui::egui;
use rapier3d::prelude::MassProperties as Inertia;

pub(in crate::construction) struct Preview {
    baseline: Inertia,
    density: f64,
    contact: String,
    hull: bool,
}

impl Preview {
    /// Called by the import worker. A convex hull can be expensive to construct.
    pub(in crate::construction) fn prepare(solid: &Solid, asset: &Asset) -> Result<Self, String> {
        let materials = SolidMaterials::default();
        let density = materials.primary.properties.density;
        let hull = solid.collider == Collider::Convex;
        let (baseline, contact) = if hull {
            let (shape, pose, _) = mechanics::collision(solid, Some(asset))?;
            (
                shape.mass_properties(density).transform_by(&pose),
                "Convex hull".to_owned(),
            )
        } else {
            let (mass, _) = mechanics::mass(solid, &materials, Some(asset))?;
            let contact = match &asset.volumes {
                Ok(parts) if parts.len() == 1 => "1 convex part".into(),
                Ok(parts) => format!("{} convex parts", parts.len()),
                Err(_) => "Closed surface".into(),
            };
            (mass, contact)
        };
        if !mechanics::manual_mass(baseline).is_valid() {
            return Err(
                "The mesh has no usable volume. Export a closed solid with thickness.".into(),
            );
        }
        Ok(Self {
            baseline,
            density,
            contact,
            hull,
        })
    }

    fn set(&self, grams: f64) -> MassProperties {
        let mut inertia = self.baseline;
        inertia.set_mass(grams / 1000., true);
        mechanics::manual_mass(inertia)
    }

    fn fields(&self, ui: &mut egui::Ui, mass: &mut MassProperties) {
        widgets::inspector::caption(ui, "Collision shape");
        ui.label(&self.contact);
        if self.hull {
            ui.small(
                "A closed volume could not be verified. A convex hull fills gaps and recesses.",
            );
            let mut accept = matches!(mass, MassProperties::Manual { .. });
            if ui.checkbox(&mut accept, "Use convex hull").changed() {
                *mass = if accept {
                    mechanics::manual_mass(self.baseline)
                } else {
                    MassProperties::Derived
                };
            }
            if !accept {
                return;
            }
        }
        ui.add_space(6.);
        ui.separator();
        let estimate = self.baseline.mass() * 1000.;
        let mut grams = match mass {
            MassProperties::Derived => estimate,
            MassProperties::Manual { mass, .. } => *mass * 1000.,
        };
        ui.horizontal(|ui|{
            ui.strong("Total mass");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui|{
                let field=ui.add_sized([ui.available_width().clamp(72.,112.),28.],
                    egui::DragValue::new(&mut grams)
                        .speed((estimate*0.002).clamp(0.01,100.))
                        .max_decimals(4)
                        .range(0.0001..=1e12)
                        .suffix(" g")
                        .update_while_editing(false)
                );
                ui.ctx().accesskit_node_builder(field.id,|node|node.set_label("Total mass in grams"));
                if field.changed() {
                    let manual=self.set(grams);
                    if manual.is_valid(){
                        *mass=manual;
                    }
                }
                field.on_hover_text("Drag or click to enter the total mass in grams. Center and inertia assume uniform fill.");
            });
        });
        let custom = matches!(mass, MassProperties::Manual { .. })
            && (!self.hull || (grams - estimate).abs() > 1e-8);
        if custom {
            ui.small("Center and inertia assume uniform fill.");
            if widgets::button::status_link(
                ui,
                "Reset to estimate",
                theme::ACCENT.color(),
                "Restore the value from the default simulation density.",
            )
            .clicked()
            {
                *mass = if self.hull {
                    mechanics::manual_mass(self.baseline)
                } else {
                    MassProperties::Derived
                };
            }
        } else {
            ui.small(format!(
                "Estimated at {} kg/m³. Drag the value or click to enter a measured mass.",
                ui::quantity::compact_trimmed(self.density, 2)
            ));
        }
    }
}

pub(crate) fn active(editor: &Editor) -> bool {
    editor.construction.room_part.is_some() && editor.construction.prepared_geometry.is_some()
}

pub(crate) fn ready(editor: &Editor) -> bool {
    !active(editor)
        || editor.construction.placing.as_ref().is_some_and(|solid| {
            solid.collider != Collider::Convex || !matches!(solid.mass, MassProperties::Derived)
        })
}

pub(crate) fn panel(ui: &mut egui::Ui, editor: &mut Editor) {
    let (unit, factor) = crate::construction::length_display(editor);
    let state = &mut editor.construction;
    let (Some(part), Some(mesh), Some(solid)) = (
        state.room_part,
        &state.prepared_geometry,
        &mut state.placing,
    ) else {
        return;
    };
    let Ok(preview) = &mesh.physics else {
        return;
    };
    ui.add_space(12.);
    ui.add(
        egui::Label::new(
            egui::RichText::new(&mesh.import_label).font(ui::typography::semibold(18.)),
        )
        .truncate(),
    )
    .on_hover_text(&mesh.import_label);
    ui.separator();
    let before = solid.mass.clone();
    egui::ScrollArea::vertical()
        .id_salt(("mesh-setup", &mesh.key.path))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 6.;
            widgets::inspector::caption(ui, "Size");
            let [x, y, z] = part
                .size
                .map(|v| ui::quantity::compact_trimmed(v / factor, 3));
            ui.label(format!("{x} × {y} × {z} {unit}"))
                .on_hover_text("Overall size along X, Y and Z after importing the mesh.");
            ui.add_space(6.);
            preview.fields(ui, &mut solid.mass);
            ui.add_space(8.);
            ui.separator();
            ui.small(if part.chassis {
                "Place the chassis to fit motors and sensors."
            } else {
                "Place a free object you can move during simulation."
            });
        });
    if before != solid.mass {
        editor.revision = editor.revision.wrapping_add(1);
    }
}
