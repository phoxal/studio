//! Inspect and edit physical properties owned by a Component.

use super::*;

pub(super) const ROUTE: &str = "component-properties";

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Target {
    path: std::path::PathBuf,
    occurrence: Vec<phoxal::model::identity::InstanceId>,
}

pub(super) fn active(editor: &Editor) -> bool {
    editor.selected().is_none()
        && editor
            .activity
            .component_properties
            .as_ref()
            .is_some_and(|target| {
                editor.active.as_ref() == Some(&target.path)
                    && editor.occurrence == target.occurrence
            })
}

pub(super) fn button(ui: &mut egui::Ui, editor: &mut Editor) {
    if !editor
        .document()
        .is_some_and(|doc| doc.kind() == Kind::Component)
    {
        return;
    }
    if widgets::button::toolbar_icon(
        ui,
        Icon::Settings,
        "Component properties",
        "Review physical materials and mass properties, and set self-collision.",
        Some(active(editor)),
        !editor.edit_in_progress() && !crate::construction::sketch::active(editor),
    )
    .clicked()
    {
        if active(editor) {
            editor.activity.component_properties = None;
        } else if let Some(path) = editor.active.clone() {
            crate::construction::cancel(editor);
            crate::assembly_ui::cancel(editor);
            crate::mechanism_edit::cancel(editor);
            crate::integration_ui::cancel(editor);
            if let Some(session) = &mut editor.session {
                session.selection = None;
            }
            editor.revision = editor.revision.wrapping_add(1);
            editor.activity.component_properties = Some(Target {
                path,
                occurrence: editor.occurrence.clone(),
            });
        }
    }
}

#[derive(Clone, Copy)]
struct Totals {
    mass: f64,
    center: [f64; 3],
    inertia: [f64; 6],
}

fn displayed_mass(editor: &Editor, body: &crate::assembly::Body) -> Result<Totals, String> {
    let asset = crate::assets::key(&body.source, &body.solid.geometry)
        .and_then(|key| editor.assets.ready.get(&key))
        .map(std::sync::Arc::as_ref);
    let (mass, _) = crate::mechanics::mass(&body.solid, &body.materials, asset)?;
    Ok(totals(crate::mechanics::manual_mass(mass)))
}

fn totals(value: crate::source::MassProperties) -> Totals {
    let crate::source::MassProperties::Manual {
        mass,
        center,
        inertia,
    } = value
    else {
        unreachable!("evaluated mass always includes a center and tensor");
    };
    Totals {
        mass,
        center,
        inertia,
    }
}

#[derive(Clone)]
struct Tuning {
    revision: phoxal::model::identity::SourceDigest,
    mass_text: String,
    mass_unit: &'static str,
    center: [String; 3],
    length_unit: &'static str,
}

fn adjust_mass(
    editor: &Editor,
    primary: &ObjectId,
    total: Totals,
    mass: f64,
    center: [f64; 3],
) -> Result<crate::source::Solid, String> {
    use bevy::math::DVec3;
    let graph = editor
        .graph
        .as_ref()
        .ok_or("Component geometry is unavailable.")?;
    let frame = graph
        .placements
        .get(&editor.occurrence)
        .ok_or("Component frame is unavailable.")?;
    let body = graph
        .bodies
        .get(&crate::assembly::Address {
            scope: editor.occurrence.clone(),
            object: primary.clone(),
        })
        .ok_or("The primary Solid is unavailable.")?;
    let before = displayed_mass(editor, body)?;
    let pose = crate::mechanics::relative(*frame, body.pose);
    let old_center = DVec3::from_array(crate::mechanics::point(pose, before.center));
    let other_mass = total.mass - before.mass;
    let primary_mass = mass - other_mass;
    if primary_mass <= 0. {
        return Err(format!(
            "Total mass must exceed the other Solids' {:.4} g.",
            other_mass * 1000.
        ));
    }
    let other_moment = DVec3::from_array(total.center) * total.mass - old_center * before.mass;
    let primary_center = (DVec3::from_array(center) * mass - other_moment) / primary_mass;
    let new_center = crate::mechanics::point(
        crate::mechanics::source(crate::mechanics::rigid(pose).inverse()),
        primary_center.to_array(),
    );
    let document = editor
        .document()
        .ok_or("Component source is unavailable.")?;
    let Definition::Assembly(component) = document.definition() else {
        return Err("Open the owning Component to tune its total mass.".into());
    };
    let mut solid = component
        .solids
        .iter()
        .find(|solid| &solid.id == primary)
        .cloned()
        .ok_or("The primary Solid is no longer authored here.")?;
    solid.mass = crate::source::MassProperties::Manual {
        mass: primary_mass,
        center: new_center,
        inertia: before
            .inertia
            .map(|value| value * (primary_mass / before.mass)),
    };
    solid.manual_mass_review = false;
    if solid.mass.is_valid() {
        Ok(solid)
    } else {
        Err("The requested mass and center produce invalid Solid mass properties.".into())
    }
}

fn tune(
    ui: &mut egui::Ui,
    editor: &Editor,
    document: &crate::source::SourceDocument,
    primary: &ObjectId,
    total: Totals,
) -> Option<crate::source::Solid> {
    let label = document.object_name(primary);
    widgets::dialog::disclosure(ui, "Tune total mass and center", ui.id().with("tune-component"), false, |ui| {
        ui.weak(format!("Apply a mass override to {label}. Other Solids keep their current mass and inertia."));
        let key = ui.id().with(&document.header().uid);
        let (unit, factor) = crate::construction::length_display(editor);
        let (mass_unit, mass_factor) = crate::ui::quantity::preferred(ui.ctx(), "g", 0.001);
        let mut draft = ui.data(|data| data.get_temp::<Tuning>(key))
            .filter(|tuning| tuning.revision == document.digest() && tuning.length_unit == unit && tuning.mass_unit == mass_unit)
            .unwrap_or_else(|| Tuning {
                revision: document.digest(),
                mass_text: (total.mass / mass_factor).to_string(),
                mass_unit,
                center: total.center.map(|value| (value / factor).to_string()),
                length_unit: unit,
            });
        let mut spec = widgets::numeric::Spec::new(mass_unit, 0.00001 / mass_factor);
        spec.show_unit = true;
        spec.trim_trailing_zeros = true;
        spec.precision = 4;
        spec.hard_range = Some(f64::MIN_POSITIVE..=1e12 / mass_factor);
        ui.label("Target mass");
        let mass_edit = widgets::numeric::show(ui, ui.id().with("target-mass"), "Target mass", None, &mut draft.mass_text, &spec, ui.available_width());
        let mut submit = mass_edit.apply && !mass_edit.drag_stopped;
        let mut discard = mass_edit.cancel;
        let target_mass = spec.parse(&draft.mass_text);
        spec.unit = unit;
        spec.hard_range = Some(-1000. / factor..=1000. / factor);
        ui.label("Target center in Component");
        for (index, label) in ["X", "Y", "Z"].into_iter().enumerate() {
            let edit = widgets::numeric::show(ui, ui.id().with(label), label, Some((label, theme::AXES[index])),
                &mut draft.center[index], &spec, ui.available_width());
            submit |= edit.apply && !edit.drag_stopped;
            discard |= edit.cancel;
        }
        let center = draft.center.each_ref().map(|value| spec.parse(value));
        let result = if let (Ok(mass), [Ok(x), Ok(y), Ok(z)]) = (target_mass, center) {
            let center = [x * factor, y * factor, z * factor];
            if [x, y, z] == total.center.map(|value| value / factor) && mass == total.mass / mass_factor {
                Ok(None)
            } else {
                adjust_mass(editor, primary, total, mass * mass_factor, center).map(Some)
            }
        } else {
            Err("Enter a positive mass and valid center coordinates.".into())
        };
        if let Err(message) = &result {
            ui.colored_label(theme::ERROR.color(), message);
        }
        let ready = matches!(&result, Ok(Some(_)));
        let (clicked, reset) = ui.horizontal_wrapped(|ui| (
            widgets::action(ui, "Apply mass tuning", widgets::Action::Primary, ready).clicked(),
            ui.small_button("Reset draft").clicked(),
        )).inner;
        let accept = ready && (clicked || submit) && !discard;
        if accept || reset || discard {
            ui.data_mut(|data| data.remove::<Tuning>(key));
        } else {
            ui.data_mut(|data| data.insert_temp(key, draft));
        }
        if accept { result.ok().flatten() } else { None }
    }).body_returned.flatten()
}

pub(super) fn show(ctx: &egui::Context, editor: &mut Editor) {
    if !active(editor) || !super::activity::design_active(editor) {
        return;
    }
    let Some(document) = editor.document() else {
        return;
    };
    let Definition::Assembly(component) = document.definition() else {
        return;
    };
    let mut open = true;
    let mut adjustment = None;
    let mut parameters = false;
    widgets::dialog::object_editor(ctx, format!("{} · Properties", document.header().name))
        .route(ROUTE)
        .open(&mut open)
        .show(ctx, |ui| {
            crate::ui::panels::fitted_body(ui, "component-physics", 0., |ui| {
                if !document.is_composite_component() {
                    parameters = widgets::button::icon_action(
                        ui,
                        Icon::FileCode,
                        "CAD Parameters",
                        widgets::Action::Ordinary,
                        editor.editable() && !editor.edit_in_progress(),
                    )
                    .on_hover_text("Edit the named dimensions shared by this Component.")
                    .clicked();
                    ui.separator();
                }
                super::system::collision_policy(ui, editor, component.self_collision);
                ui.separator();
                ui.strong("Mass properties");
                match mass(editor) {
                    Ok(
                        total @ Totals {
                            mass,
                            center,
                            inertia,
                        },
                    ) => {
                        widgets::inspector::numeric_readout(ui, "Total mass", mass * 1000., "g");
                        widgets::inspector::vector_with_format(
                            ui,
                            "Center of mass in Component",
                            "m",
                            center,
                            |value| crate::ui::quantity::compact_trimmed(value, 4),
                        );
                        widgets::dialog::disclosure(
                            ui,
                            "Inertia at center (kg m²)",
                            egui::Id::new("component-inertia"),
                            false,
                            |ui| {
                                let names = ["Ixx", "Iyy", "Izz", "Ixy", "Ixz", "Iyz"];
                                let readouts =
                                    |ui: &mut egui::Ui, range: std::ops::Range<usize>| {
                                        for index in range {
                                            widgets::inspector::readout(
                                                ui,
                                                names[index],
                                                &format!("{:.4e}", inertia[index]),
                                                "",
                                            );
                                        }
                                    };
                                if ui.available_width() >= 272. {
                                    ui.scope(|ui| {
                                        ui.spacing_mut().item_spacing.x = theme::SECTION_GAP;
                                        ui.columns(2, |columns| {
                                            readouts(&mut columns[0], 0..3);
                                            readouts(&mut columns[1], 3..6);
                                        });
                                    });
                                } else {
                                    readouts(ui, 0..6);
                                }
                            },
                        );
                        if editor.editable()
                            && let Some(crate::source::Primary::Body(primary)) = &component.primary
                        {
                            adjustment = tune(ui, editor, &document, primary, total);
                        }
                    }
                    Err(error) => {
                        ui.weak(error);
                    }
                }
                let materials = physical_materials(editor);
                if !materials.is_empty() {
                    ui.separator();
                    ui.strong("Physical materials");
                    ui.label(materials.into_iter().collect::<Vec<_>>().join(", "));
                }
            });
        });
    if let Some(solid) = adjustment
        && let Err(error) = editor.apply(&[Edit::ReplaceSolid(solid)])
    {
        editor.fail(error);
    }
    if !open || parameters {
        editor.activity.component_properties = None;
    }
    if parameters {
        crate::construction::open_component_parameters(editor);
    }
}

fn physical_materials(editor: &Editor) -> std::collections::BTreeSet<String> {
    editor
        .graph
        .iter()
        .flat_map(|graph| graph.bodies.values())
        .filter(|body| body.address.scope.starts_with(&editor.occurrence))
        .flat_map(|body| {
            std::iter::once(&body.materials.primary).chain(body.materials.regions.values())
        })
        .map(|material| material.name().to_owned())
        .collect()
}

fn mass(editor: &Editor) -> Result<Totals, String> {
    let graph = editor
        .graph
        .as_ref()
        .ok_or("Mass properties are unavailable until the Component resolves.")?;
    let frame = graph
        .placements
        .get(&editor.occurrence)
        .ok_or("Component placement is unresolved.")?;
    let properties = graph
        .bodies
        .values()
        .filter(|body| body.address.scope.starts_with(&editor.occurrence))
        .map(|body| {
            let asset = crate::assets::key(&body.source, &body.solid.geometry)
                .and_then(|key| editor.assets.ready.get(&key))
                .map(std::sync::Arc::as_ref);
            let name = graph
                .names
                .get(&body.address)
                .map_or_else(|| body.solid.id.to_string(), Clone::clone);
            let (mass, _) = crate::mechanics::mass(&body.solid, &body.materials, asset)
                .map_err(|error| format!("{name} · {error}"))?;
            let pose = crate::mechanics::relative(*frame, body.pose);
            Ok(mass.transform_by(&crate::mechanics::rigid(pose)))
        })
        .collect::<Result<Vec<_>, String>>()?;
    if properties.is_empty() {
        return Err("Add a Solid to calculate Component mass.".into());
    }
    Ok(totals(crate::mechanics::manual_mass(
        properties.into_iter().sum(),
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn component_properties_opens_at_the_minimum_workbench_size() {
        use crate::ui_qualification::{context, frame_size};

        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("component.xml");
        std::fs::write(
            &path,
            r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae" name="Component mass review">
  <solid id="body" geometry="box" size="0.1 0.1 0.1"/>
  <primary body="body"/>
</component>"#,
        )
        .unwrap();
        let mut editor = Editor::testing(crate::documents::DocumentSession::open(path).unwrap());
        let before = editor.document().unwrap().digest();
        let ctx = context();
        let minimum = egui::vec2(1280., 720.);
        frame_size(&ctx, &mut editor, vec![], minimum);
        let controls = frame_size(&ctx, &mut editor, vec![], minimum);
        let at = controls["Component properties"];
        let browser = crate::ui_qualification::structure_rect(&ctx);
        assert!(browser.contains(at));
        assert!(controls["Physical"].x > browser.right());
        assert!(!controls.contains_key("Self-collision"));
        for pressed in [true, false] {
            frame_size(
                &ctx,
                &mut editor,
                vec![
                    egui::Event::PointerMoved(at),
                    egui::Event::PointerButton {
                        pos: at,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                minimum,
            );
        }
        assert!(active(&editor));
        frame_size(&ctx, &mut editor, vec![], minimum);
        let properties = frame_size(&ctx, &mut editor, vec![], minimum);
        assert!(!browser.contains(properties["Self-collision"]));
        assert!(browser.contains(properties["Solids"]));
        assert!(properties.contains_key("Total mass"));
        assert!(properties.contains_key("Physical materials"));
        assert_eq!(editor.document().unwrap().digest(), before);
    }

    #[test]
    fn component_mass_tuning_adjusts_the_primary_in_its_local_frame() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("component.xml");
        std::fs::write(
            &path,
            r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae">
  <solid id="body" geometry="box" size="0.1 0.1 0.1" position="0.2 0 0"/>
  <solid id="other" geometry="box" size="0.1 0.1 0.1" position="0.35 0 0"/>
  <joint id="fixed" kind="fixed" a="body" b="other" frame_a="0.15 0 0"/>
  <primary body="body"/>
</component>"#,
        )
        .unwrap();
        let mut editor = Editor::testing(crate::documents::DocumentSession::open(path).unwrap());
        let before = editor.document().unwrap();
        let wanted = [0.26, 0.01, 0.];
        let primary = ObjectId::new("body").unwrap();
        let initial = mass(&editor).unwrap();
        assert!(adjust_mass(&editor, &primary, initial, 0.5, wanted).is_err());
        let revised = adjust_mass(&editor, &primary, initial, 2.5, wanted).unwrap();
        editor.apply(&[Edit::ReplaceSolid(revised)]).unwrap();
        let actual = mass(&editor).unwrap();
        assert!((actual.mass - 2.5).abs() < 1e-10);
        assert!(
            actual
                .center
                .into_iter()
                .zip(wanted)
                .all(|(value, target)| (value - target).abs() < 1e-10)
        );
        let current = editor.document().unwrap();
        let (Definition::Assembly(old), Definition::Assembly(new)) =
            (before.definition(), current.definition())
        else {
            panic!("integrated Component");
        };
        assert_eq!(old.solids[1], new.solids[1]);
        assert_eq!(old.joints, new.joints);
        editor.session.as_mut().unwrap().undo().unwrap();
        assert_eq!(
            editor.session.as_ref().unwrap().root().digest(),
            before.digest()
        );
    }
}
