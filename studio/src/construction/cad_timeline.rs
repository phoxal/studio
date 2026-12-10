//! Show the active Component's Solids and modeling features on one timeline.
use std::collections::{BTreeMap, BTreeSet};

use bevy_egui::egui;
use phoxal::model::identity::ObjectId;
use sha2::{Digest, Sha256};

use super::cad_features::HistoryChange;
use crate::{
    app::Editor,
    source::{
        CadAngle, CadBase, CadBooleanMode, CadEdgeTreatment, CadGeometry, CadLength, CadOperation,
        CadRepetition, CadSweepOperation, Definition, Geometry, Kind, Solid,
    },
    ui::{icons::Icon, quantity, theme, widgets},
    workbench::cad_commands::Mark,
};

const HEIGHT: f32 = 38.;

// Keep the underline and cut-surface color attached to the authored identity.
pub(crate) fn solid_color(id: &ObjectId) -> [u8; 3] {
    let hash = Sha256::digest(id.as_str().as_bytes());
    let hue = f32::from(u16::from_be_bytes([hash[0], hash[1]])) / 65536.;
    let saturation = 0.53 + 0.24 * f32::from(hash[2]) / 255.;
    let color = egui::Rgba::from(egui::ecolor::Hsva {
        h: hue,
        s: saturation,
        v: 1.,
        a: 1.,
    });
    let [red, green, blue, _] = color.to_array();
    // Keep thin stripes legible against light and dark chrome.
    let luminance = 0.2126 * red + 0.7152 * green + 0.0722 * blue;
    let target = 0.23 + 0.045 * f32::from(hash[3]) / 255.;
    let scale = target / luminance;
    let [red, green, blue, _] = egui::Color32::from(egui::Rgba::from_rgb(
        red * scale,
        green * scale,
        blue * scale,
    ))
    .to_array();
    [red, green, blue]
}

enum Action<'a> {
    Solid(&'a Solid),
    Sketch(ObjectId),
    Feature(&'a Solid, ObjectId, bool),
    Change(&'a Solid, ObjectId, HistoryChange),
    Rename(&'a Solid, ObjectId, String),
}

#[derive(Clone, Default)]
struct RenameDraft {
    label: String,
    focus: bool,
}

pub(crate) fn show(root: &mut egui::Ui, editor: &mut Editor) {
    if crate::workbench::work_area_maximized(editor) {
        return;
    }
    let Some(document) = editor.document() else {
        return;
    };
    if document.kind() != Kind::Component || document.is_composite_component() {
        return;
    }
    let Definition::Assembly(component) = document.definition() else {
        return;
    };
    let showing_history =
        !component.solids.is_empty() && !crate::construction::sketch::drawing_active(editor);
    let timeline = root.make_persistent_id(("cad-timeline", &editor.active, &editor.occurrence));
    let mut action = None;
    egui::Panel::bottom("cad-timeline")
        .exact_size(HEIGHT)
        .frame(widgets::surface::Surface::Chrome.frame().inner_margin(egui::Margin::symmetric(8, 2)))
        .show(root, |ui| {
            if !showing_history { return; }
            ui.horizontal_centered(|ui| {
                ui.strong("CAD Timeline");
                ui.separator();
                egui::ScrollArea::horizontal()
                    .id_salt(timeline)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 2.;
                            for (index, solid) in component.solids.iter().enumerate() {
                                if index > 0 {
                                    ui.add_space(8.);
                                }
                                let [r, g, b] = solid_color(&solid.id);
                                let stripe = egui::Color32::from_rgb(r, g, b);
                                let owner = document.object_name(&solid.id);
                                ui.push_id(&solid.id, |ui| {
                                    let section = ui.horizontal(|ui| {
                                        let disabled = if !editor.editable() {
                                            Some("This definition is read-only.")
                                        } else if !editor.construction.additional.is_empty() {
                                            Some("Select one Solid before editing its features.")
                                        } else if super::feature_task_active(editor)
                                            || crate::construction::sketch::active(editor)
                                            || !super::feature_history_available(editor, &solid.id)
                                        {
                                            Some("Finish or cancel the active edit before opening a feature.")
                                        } else {
                                            None
                                        };

                                        let Geometry::Cad(cad) = &solid.geometry else {
                                            let mark = match solid.geometry {
                                                Geometry::Box(_) => Icon::Box,
                                                Geometry::Sphere(_) => Icon::Sphere,
                                                Geometry::Cylinder { .. } | Geometry::Capsule { .. } => Icon::Cylinder,
                                                _ => Icon::Folder,
                                            };
                                            if step(ui, ("solid", &solid.id), Step {
                                                heading: &format!("Base solid · {owner}"), owner: "", details: None,
                                                mark: Mark::Icon(mark), suppressed: false, failed: false,
                                            }, editor.selected() == Some(&solid.id), None).clicked()
                                                && !editor.edit_in_progress()
                                            {
                                                action = Some(Action::Solid(solid));
                                            }
                                            return;
                                        };
                                        let selected = super::selected_history_feature(editor, &solid.id);
                                        let labels: BTreeMap<_, _> = document.cad_feature_labels(&solid.id).collect();
                                        let failed = super::failed_history_feature(editor, &solid.id);
                                        let first_failure = changed_id(ui, timeline.with((&solid.id, "failed")), failed);
                                        let selection_changed = changed_id(ui, timeline.with((&solid.id, "selected")), selected);
                                        let tail = cad.features.last().map_or_else(|| cad.base.id(), |feature| feature.id());
                                        let tail_key = timeline.with((&solid.id, "tail"));
                                        let previous_tail = ui.data_mut(|data| {
                                            let previous = data.get_temp::<ObjectId>(tail_key);
                                            data.insert_temp(tail_key, tail.clone());
                                            previous
                                        });
                                        let appended = previous_tail.is_some_and(|previous|
                                            &previous != tail && (cad.base.id() == &previous
                                                || cad.features.iter().any(|entry| entry.id() == &previous))
                                        );
                                        let mut shown_sketches = BTreeSet::new();
                                        let mut show_entry = |ui: &mut egui::Ui, id: &ObjectId,
                                                              kind: &str, mark, suppressed,
                                                              details: Option<&str>| {
                                            if let Some(sketch) = cad.sweep(id).map(|sweep| &sweep.binding.sketch)
                                                .filter(|sketch| shown_sketches.insert(*sketch))
                                            {
                                                let heading = format!("Open source Sketch · {}", document.object_name(sketch));
                                                let shared = component.solids.iter().any(|other|
                                                    other.id != solid.id && matches!(&other.geometry,
                                                        Geometry::Cad(history) if history.sweeps().any(|sweep| &sweep.binding.sketch == sketch))
                                                );
                                                if step(ui, ("sketch", sketch), Step {
                                                    heading: &heading, owner: &owner,
                                                    details: shared.then_some("Shared source sketch"),
                                                    mark: Mark::Icon(Icon::Sketch), suppressed: false, failed: false,
                                                }, false, disabled).clicked() {
                                                    action = Some(Action::Sketch(sketch.clone()));
                                                }
                                            }
                                            let is_failed = failed == Some(id);
                                            let can_inspect_failure = is_failed && editor.editable()
                                                && editor.construction.additional.is_empty();
                                            let can_change = disabled.is_none();
                                            let disabled = if can_inspect_failure { None } else { disabled };
                                            let label = labels.get(id.as_str()).copied();
                                            let heading = label.map_or_else(|| feature_heading(kind, id), |label| format!("{kind} · {label}"));
                                            let response = step(ui, ("feature", id), Step {
                                                heading: &heading, owner: &owner, details, mark, suppressed,
                                                failed: is_failed,
                                            }, selected == Some(id), disabled);
                                            if (is_failed && first_failure)
                                                || (!first_failure && selected == Some(id) && selection_changed)
                                            {
                                                response.scroll_to_me(Some(egui::Align::Center));
                                            } else if appended && id == tail && failed.is_none() {
                                                response.scroll_to_me(Some(egui::Align::Max));
                                            }
                                            if response.clicked() {
                                                action = Some(Action::Feature(solid, id.clone(), response.double_clicked()));
                                            }
                                            let rename_key = response.id.with("rename-feature");
                                            if !response.context_menu_opened() {
                                                ui.data_mut(|data| data.remove::<RenameDraft>(rename_key));
                                            }
                                            egui::Popup::context_menu(&response)
                                                .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                                                .show(|ui| {
                                                if let Some(draft) = ui.data_mut(|data| data.remove_temp::<RenameDraft>(rename_key)) {
                                                    if let Some(name) = rename_field(ui, rename_key, draft)
                                                        && name.trim() != label.unwrap_or_default()
                                                    {
                                                        action = Some(Action::Rename(solid, id.clone(), name));
                                                    }
                                                    return;
                                                }
                                                if ui.button("Inspect feature").clicked() {
                                                    action = Some(Action::Feature(solid, id.clone(), false));
                                                    ui.close();
                                                }
                                                let edit_label = if cad.sweep(id).is_some() {
                                                    Some("Edit sweep")
                                                } else {
                                                    cad.features.iter().find(|entry| entry.id() == id)
                                                        .and_then(super::cad_features::edit_label)
                                                };
                                                if can_change && let Some(label) = edit_label && ui.button(label).clicked() {
                                                    action = Some(Action::Feature(solid, id.clone(), true));
                                                    ui.close();
                                                }
                                                if can_change
                                                    && let Some(change) = history_menu(ui, cad, id)
                                                {
                                                    action = Some(Action::Change(solid, id.clone(), change));
                                                }
                                                if can_change && ui.button("Rename Feature…").clicked() {
                                                    ui.data_mut(|data| data.insert_temp(rename_key, RenameDraft {
                                                        label: label.unwrap_or_default().into(),
                                                        focus: true,
                                                    }));
                                                }
                                            });
                                        };
                                        let (kind, mark, details) = match &cad.base {
                                            CadBase::Box { size, .. } => ("Base box", Mark::Icon(Icon::Box),
                                                size.map(|length| quantity::display_length(ui.ctx(), length)).join(" × ")),
                                            CadBase::Cylinder { radius, length, .. } => ("Base cylinder", Mark::Icon(Icon::Cylinder),
                                                format!("Radius {} · Length {}", quantity::display_length(ui.ctx(), *radius), quantity::display_length(ui.ctx(), *length))),
                                            CadBase::Step { asset, .. } => ("STEP base", Mark::Icon(Icon::Folder), asset.clone()),
                                            CadBase::Sweep { sweep, .. } => match &sweep.operation {
                                                CadSweepOperation::Extrude { .. } => ("Base extrusion", Mark::Extrude, sweep_parameters(ui.ctx(), &sweep.operation)),
                                                CadSweepOperation::Revolve { .. } | CadSweepOperation::RevolveAboutLine { .. } => ("Base revolution", Mark::Revolve, sweep_parameters(ui.ctx(), &sweep.operation)),
                                            },
                                        };
                                        show_entry(ui, cad.base.id(), kind, mark, false, Some(&details));
                                        for feature in &cad.features {
                                            let kind = feature_kind(&feature.operation);
                                            let (_, mark) = operation_mark(&feature.operation, &kind);
                                            let values = feature_parameters(ui.ctx(), &feature.operation);
                                            show_entry(ui, feature.id(), &kind, mark, feature.suppressed,
                                                (!values.is_empty()).then_some(values.as_str()));
                                        }
                                    });
                                    let rect = section.response.rect;
                                    ui.painter().rect_filled(
                                        egui::Rect::from_min_max(
                                            egui::pos2(rect.left() + 1., rect.bottom() + 1.),
                                            egui::pos2(rect.right() - 1., rect.bottom() + 3.),
                                        ),
                                        1.,
                                        stripe,
                                    );
                                });
                            }
                        });
                    });
            });
        });
    match action {
        Some(Action::Solid(solid)) => editor.select(solid.id.clone()),
        Some(Action::Sketch(sketch)) => {
            super::cancel(editor);
            super::open_sketch(editor, &sketch);
        }
        Some(Action::Feature(solid, feature, edit)) => {
            if edit && super::begin_cad_feature_edit(editor, solid, &feature) {
                return;
            }
            if edit
                && let Geometry::Cad(cad) = &solid.geometry
                && cad.sweep(&feature).is_some()
                && super::feature_history_available(editor, &solid.id)
            {
                super::cancel(editor);
                editor.select(solid.id.clone());
                super::sketch::begin_edit(editor, solid, &feature, true);
            } else {
                super::open_feature_history(editor, solid.clone(), Some(&feature));
            }
        }
        Some(Action::Change(solid, feature, change)) => {
            super::change_feature_history(editor, solid.clone(), &feature, change);
        }
        Some(Action::Rename(solid, feature, label))
            if super::feature_history_available(editor, &solid.id) =>
        {
            match editor.apply(&[crate::source::Edit::RenameCadFeature {
                solid: solid.id.clone(),
                feature,
                label,
            }]) {
                Ok(()) => super::refresh_clean(editor),
                Err(error) => editor.fail(error),
            }
        }
        Some(Action::Rename(..)) | None => {}
    }
}

fn changed_id(ui: &egui::Ui, key: egui::Id, current: Option<&ObjectId>) -> bool {
    ui.data_mut(|data| {
        let previous = data.get_temp::<ObjectId>(key);
        if current == previous.as_ref() {
            return false;
        }
        if let Some(current) = current {
            data.insert_temp(key, current.clone());
        } else {
            data.remove::<ObjectId>(key);
        }
        true
    })
}

fn length_detail(ctx: &egui::Context, length: &CadLength) -> String {
    let value = quantity::display_length(ctx, length.metres());
    if length.is_literal() {
        value
    } else {
        format!("{value} ({})", length.expression())
    }
}

fn angle_detail(ctx: &egui::Context, angle: &CadAngle) -> String {
    let (unit, factor) = quantity::preferred(ctx, "rad", 1.);
    let decimals = quantity::geometry_decimals(ctx, unit).unwrap_or(3);
    let number = angle.radians() / factor;
    let value = quantity::compact_trimmed(number, decimals);
    let value = if value == "0" && number != 0. {
        format!("{number:e}")
    } else {
        value
    };
    let display = if unit == "deg" {
        format!("{value}°")
    } else {
        format!("{value} {unit}")
    };
    let expression = angle.expression().trim();
    let literal = ["deg", "rad", "°"]
        .into_iter()
        .find_map(|unit| expression.strip_suffix(unit))
        .unwrap_or(expression)
        .trim()
        .parse::<f64>()
        .is_ok();
    if literal {
        display
    } else {
        format!("{display} ({expression})")
    }
}

fn sweep_parameters(ctx: &egui::Context, operation: &CadSweepOperation) -> String {
    match operation {
        CadSweepOperation::Extrude { depth, symmetric } => format!(
            "{} {}",
            if *symmetric {
                "Symmetric depth"
            } else {
                "Depth"
            },
            length_detail(ctx, depth),
        ),
        CadSweepOperation::Revolve {
            axis,
            offset,
            angle,
        } => format!(
            "Axis {} · Offset {} · Angle {}",
            axis.name(),
            length_detail(ctx, offset),
            angle_detail(ctx, angle),
        ),
        CadSweepOperation::RevolveAboutLine {
            line,
            project_axis,
            angle,
        } => {
            let placement = if *project_axis {
                ""
            } else {
                " · Original axis"
            };
            let name = match line {
                crate::source::CadRevolutionReference::Sketch(line) => {
                    let segment = &line.segment;
                    let name = line.sketch.as_ref().map_or_else(
                        || segment.owner.to_string(),
                        |sketch| format!("{sketch} / {}", segment.owner),
                    );
                    format!("{name} · Segment {}", segment.edge + 1)
                }
                crate::source::CadRevolutionReference::Solid(axis) => {
                    format!("{} · {}", axis.solid, axis.kind.label())
                }
            };
            format!(
                "Axis {name}{placement} · Angle {}",
                angle_detail(ctx, angle)
            )
        }
    }
}

fn feature_parameters(ctx: &egui::Context, operation: &CadOperation) -> String {
    match operation {
        CadOperation::Sweep { sweep, .. } => sweep_parameters(ctx, &sweep.operation),
        CadOperation::Repeat {
            placement: CadRepetition::Mirror { plane, offset },
            ..
        } => {
            let plane = match plane {
                crate::source::CadMirrorPlane::Principal(plane) => plane.name(),
                crate::source::CadMirrorPlane::Face { .. } => "Picked face",
            };
            format!("Plane {plane} · Offset {}", length_detail(ctx, offset))
        }
        CadOperation::Repeat {
            placement:
                CadRepetition::Circular {
                    axis, count, angle, ..
                },
            ..
        } => {
            let axis = match axis {
                crate::source::CadPatternAxis::Principal(axis) => axis.name(),
                crate::source::CadPatternAxis::Custom(_) => "picked geometry",
            };
            format!(
                "{count} instances · Axis {axis} · Angle {}",
                angle_detail(ctx, angle)
            )
        }
        _ => operation
            .lengths()
            .into_iter()
            .map(|(field, length)| format!("{} {}", field.label(), length_detail(ctx, length)))
            .collect::<Vec<_>>()
            .join(" · "),
    }
}

fn rename_field(ui: &mut egui::Ui, key: egui::Id, mut draft: RenameDraft) -> Option<String> {
    let id = key.with("field");
    let canceled =
        ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
    ui.label("Feature name");
    let response = ui.add(
        egui::TextEdit::singleline(&mut draft.label)
            .id(id)
            .desired_width(176.),
    );
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, ui.is_enabled(), "Feature name")
    });
    if std::mem::take(&mut draft.focus) {
        widgets::tree::select_name(&response, &draft.label);
    }
    let enter = ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
    let apply = ui.button("Apply Name").clicked() || enter;
    if canceled || ui.button("Cancel").clicked() {
        ui.close();
        return None;
    }
    if apply {
        ui.close();
        return Some(draft.label);
    }
    ui.data_mut(|data| data.insert_temp(key, draft));
    None
}

fn history_menu(ui: &mut egui::Ui, cad: &CadGeometry, id: &ObjectId) -> Option<HistoryChange> {
    let feature = cad.features.iter().find(|feature| feature.id() == id)?;
    let mut copies = cad
        .features
        .iter()
        .filter(|copy| copy.operation.repeated_source() == Some(id));
    let has_copies = copies.clone().next().is_some();
    let active_copies = copies.any(|copy| !copy.suppressed);
    let source_suppressed = feature.operation.repeated_source().is_some_and(|source| {
        cad.features
            .iter()
            .any(|entry| entry.id() == source && entry.suppressed)
    });
    ui.separator();
    if ui
        .add_enabled(
            !active_copies && !source_suppressed,
            egui::Button::new(if feature.suppressed {
                "Restore Feature"
            } else {
                "Suppress Feature"
            }),
        )
        .on_disabled_hover_text(if source_suppressed {
            "Restore the source feature first."
        } else {
            "Suppress the active copies first."
        })
        .clicked()
    {
        ui.close();
        return Some(HistoryChange::ToggleSuppression);
    }
    if ui
        .add_enabled(!has_copies, egui::Button::new("Remove Feature"))
        .on_disabled_hover_text("Remove the copies before removing their source.")
        .on_hover_text("Remove this operation from the Solid's CAD history. Undo restores it.")
        .clicked()
    {
        ui.close();
        return Some(HistoryChange::Remove);
    }
    None
}

pub(super) fn feature_kind(operation: &CadOperation) -> String {
    if matches!(
        operation,
        CadOperation::Repeat {
            placement: crate::source::CadRepetition::Linear {
                second: Some(_),
                ..
            },
            ..
        }
    ) {
        return "Grid pattern".into();
    }
    if let CadOperation::Sweep { sweep, mode } = operation {
        let kind = match sweep.operation {
            CadSweepOperation::Extrude { .. } => "Extrusion",
            CadSweepOperation::Revolve { .. } | CadSweepOperation::RevolveAboutLine { .. } => {
                "Revolution"
            }
        };
        return format!("{kind} · {}", mode.name());
    }
    let mut name = operation.name().replace('_', " ");
    name.make_ascii_lowercase();
    if let Some(initial) = name.get_mut(..1) {
        initial.make_ascii_uppercase();
    }
    name
}

fn sweep_mark(operation: &CadSweepOperation) -> (&'static str, Mark) {
    match operation {
        CadSweepOperation::Extrude { .. } => ("Extrude", Mark::Extrude),
        CadSweepOperation::Revolve { .. } | CadSweepOperation::RevolveAboutLine { .. } => {
            ("Revolve", Mark::Revolve)
        }
    }
}

fn operation_mark<'a>(operation: &CadOperation, kind: &'a str) -> (&'a str, Mark) {
    match operation {
        CadOperation::Hole { .. } => (kind, Mark::Ring),
        CadOperation::EdgeTreatment { treatment, .. } => match treatment {
            CadEdgeTreatment::Fillet(_) => (kind, Mark::Fillet),
            CadEdgeTreatment::Chamfer(_) => (kind, Mark::Chamfer),
        },
        CadOperation::Sweep { sweep, mode } => {
            let (_, mark) = sweep_mark(&sweep.operation);
            let title = match mode {
                CadBooleanMode::Add => "Join",
                CadBooleanMode::Cut => "Cut",
                CadBooleanMode::Intersect => "Intersect",
            };
            (title, mark)
        }
        CadOperation::Shell { .. } => (kind, Mark::Shell),
        CadOperation::Repeat { placement, .. } => match placement {
            CadRepetition::Mirror { .. } => (kind, Mark::Mirror),
            _ => (kind, Mark::Icon(Icon::Grid)),
        },
    }
}

fn feature_heading(kind: &str, id: &ObjectId) -> String {
    if kind.eq_ignore_ascii_case(id.as_str()) {
        format!("{kind} feature")
    } else {
        format!("{kind} · {id}")
    }
}

struct Step<'a> {
    heading: &'a str,
    owner: &'a str,
    details: Option<&'a str>,
    mark: Mark,
    suppressed: bool,
    failed: bool,
}

fn step(
    ui: &mut egui::Ui,
    id: (&str, &ObjectId),
    step: Step<'_>,
    selected: bool,
    disabled: Option<&str>,
) -> egui::Response {
    let Step {
        heading,
        owner,
        details,
        mark,
        suppressed,
        failed,
    } = step;
    let color = if failed {
        theme::ERROR.color()
    } else if selected {
        theme::ACCENT.color()
    } else if disabled.is_some() {
        theme::DISABLED.color()
    } else if suppressed {
        theme::SECONDARY.color()
    } else {
        theme::TEXT.color()
    };
    let response = ui
        .push_id(id, |ui| {
            ui.add_enabled(
                disabled.is_none(),
                egui::Button::new("")
                    .selected(selected)
                    .min_size(egui::Vec2::splat(28.)),
            )
        })
        .inner;
    let heading = if failed {
        format!("{heading}, rebuild failed")
    } else if suppressed {
        format!("{heading}, suppressed")
    } else {
        heading.to_owned()
    };
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::Button,
            response.enabled(),
            selected,
            &heading,
        )
    });
    let center = response.rect.center();
    let painter = ui.painter();
    mark.paint_sized(painter, center, color, 18.);
    if failed {
        painter.circle_filled(response.rect.right_top() + egui::vec2(-4., 4.), 2.5, color);
    } else if suppressed {
        painter.line_segment(
            [center + egui::vec2(-9., 7.), center + egui::vec2(9., -7.)],
            egui::Stroke::new(1.3, color),
        );
    }
    theme::focus(ui, &response);
    let hint = [
        Some(heading.as_str()),
        (!owner.is_empty()).then_some(owner),
        details,
        disabled,
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join("\n");
    ui.ctx()
        .accesskit_node_builder(response.id, |node| node.set_description(hint.as_str()));
    response.on_hover_text(&hint).on_disabled_hover_text(hint)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        documents::DocumentSession,
        ui_qualification::{click, context, frame, frame_size},
    };

    #[test]
    fn timeline_dimensions_follow_display_units_and_keep_expressions() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("component.xml");
        let source = r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae" name="Plate">
  <cad_parameter name="thickness" value="6 mm"/>
  <sketch id="layout" plane="xy">
    <profile id="rectangle"><rectangle width="60 mm" height="40 mm"/></profile>
    <profile id="round"><circle x="80 mm" diameter="10 mm"/></profile>
  </sketch>
  <solid id="plate" geometry="cad"><cad>
    <extrude id="stock" sketch="layout" profile="rectangle" depth="thickness"/>
    <hole id="pilot" center="0 0.01" diameter="4 mm" side="+Z" depth="through"/>
    <linear_pattern id="row" feature="pilot" axis="x" count="2" spacing="10 mm"/>
    <circular_pattern id="arc" feature="pilot" axis="z" count="2" angle="-90 deg"/>
    <mirror id="copy" feature="pilot" plane="yz" offset="-12 mm"/>
  </cad></solid>
  <solid id="sweep" geometry="cad"><cad>
    <revolve id="turn" sketch="layout" profile="round" axis="y" angle="180 deg / 2" axis_offset="10 mm"/>
  </cad></solid>
  <primary body="plate"/>
</component>"#;
        std::fs::write(&path, source).unwrap();
        let mut editor = Editor::testing(DocumentSession::open(path.clone()).unwrap());
        let document = editor.document().unwrap();
        assert!(document.is_valid(), "{:?}", document.issues());
        let ctx = context();
        let readouts = |editor: &mut Editor, length: &str, angle: &str| {
            editor.preferences.length_unit = length.into();
            editor.preferences.angle_unit = angle.into();
            let output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1280., 720.),
                    )),
                    ..Default::default()
                },
                |ui| {
                    crate::workbench::show(
                        ui.ctx(),
                        editor,
                        &mut bevy_egui::EguiClipboard::default(),
                    )
                },
            );
            let descriptions = output
                .platform_output
                .accesskit_update
                .as_ref()
                .unwrap()
                .nodes
                .iter()
                .filter_map(|(_, node)| node.description())
                .collect::<Vec<_>>()
                .join("\n");
            output.drop_without_applying_deltas();
            descriptions
        };
        for (length, angle, expected) in [
            (
                "mm",
                "deg",
                [
                    "Depth 6 mm (thickness)",
                    "Diameter 4 mm",
                    "Offset -12 mm",
                    "Angle -90°",
                    "Offset 10 mm · Angle 90° (180 deg / 2)",
                ],
            ),
            (
                "m",
                "rad",
                [
                    "Depth 0.006 m (thickness)",
                    "Diameter 0.004 m",
                    "Offset -0.012 m",
                    "Angle -1.5708 rad",
                    "Offset 0.01 m · Angle 1.5708 rad (180 deg / 2)",
                ],
            ),
        ] {
            let details = readouts(&mut editor, length, angle);
            for value in expected {
                assert!(details.contains(value), "Missing {value} in {details}");
            }
        }
        assert_eq!(editor.document().unwrap().digest(), document.digest());
        assert_eq!(std::fs::read_to_string(path).unwrap(), source);
    }

    #[test]
    #[ignore = "requires PHOXAL_STEP_IMPORTER to name the native CAD worker"]
    fn existing_edge_treatment_uses_its_viewport_tool_and_applies_on_return() {
        use std::time::{Duration, Instant};

        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("component.xml");
        std::fs::write(&path, r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae" name="Plate">
  <solid id="plate" geometry="cad"><cad>
    <box id="stock" size="0.08 0.06 0.04"/>
    <fillet id="round" label="Rounded corner" feature="stock" radius="2 mm"><edge planes="-Y +Z"/></fillet>
    <hole id="bore" center="0 0" diameter="4 mm" side="+Z" depth="through"/>
  </cad></solid>
  <primary body="plate"/>
</component>"#).unwrap();
        let mut editor = Editor::testing(DocumentSession::open(path).unwrap());
        editor.preferences.length_unit = "mm".into();
        let ctx = context();
        let deadline = Instant::now() + Duration::from_secs(8);
        while editor.assets.is_loading() {
            editor.assets.poll();
            assert!(
                Instant::now() < deadline,
                "CAD Solid did not finish loading"
            );
            std::thread::sleep(Duration::from_millis(12));
        }
        assert!(
            editor.assets.errors.is_empty(),
            "{:?}",
            editor.assets.errors
        );
        let original = editor.document().unwrap().digest();
        let press = |key, modifiers| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        click(&ctx, &mut editor, "Fillet · Rounded corner");
        click(&ctx, &mut editor, "Edit Fillet…");
        let deadline = Instant::now() + Duration::from_secs(8);
        while super::super::cad_edge_guide(&editor).is_none() {
            editor.assets.poll();
            let labels = frame(&ctx, &mut editor, vec![]);
            assert!(Instant::now() < deadline, "{labels:?}");
            std::thread::sleep(Duration::from_millis(12));
        }
        let endpoints = super::super::cad_edge_guide(&editor).unwrap();
        for endpoint in endpoints {
            assert!((endpoint[1] + 0.03).abs() < 1e-10);
            assert!((endpoint[2] - 0.02).abs() < 1e-10);
        }
        frame(
            &ctx,
            &mut editor,
            vec![press(egui::Key::Tab, egui::Modifiers::NONE)],
        );
        frame(
            &ctx,
            &mut editor,
            vec![
                press(egui::Key::A, egui::Modifiers::COMMAND),
                egui::Event::Text("3 mm".into()),
            ],
        );
        assert!(frame(&ctx, &mut editor, vec![]).contains_key("3 mm"));
        assert_eq!(editor.document().unwrap().digest(), original);
        frame(
            &ctx,
            &mut editor,
            vec![press(egui::Key::Enter, egui::Modifiers::NONE)],
        );
        let deadline = Instant::now() + Duration::from_secs(8);
        while editor.document().unwrap().digest() == original {
            let labels = frame(&ctx, &mut editor, vec![]);
            assert!(Instant::now() < deadline, "{labels:?}");
            std::thread::sleep(Duration::from_millis(12));
        }
        let result = editor.document().unwrap();
        let Definition::Assembly(component) = result.definition() else {
            panic!()
        };
        let Geometry::Cad(cad) = &component.solids[0].geometry else {
            panic!()
        };
        let [first, second] = cad.features.as_slice() else {
            panic!()
        };
        let CadOperation::EdgeTreatment {
            treatment: CadEdgeTreatment::Fillet(radius),
            ..
        } = &first.operation
        else {
            panic!()
        };
        assert!((radius.metres() - 0.003).abs() < 1e-12);
        assert_eq!(first.id().as_str(), "round");
        assert_eq!(second.id().as_str(), "bore");
        assert_eq!(
            result.cad_feature_labels(&component.solids[0].id).next(),
            Some(("round", "Rounded corner"))
        );
        assert!(editor.session.as_mut().unwrap().undo().unwrap());
        editor.refresh().unwrap();
        assert_eq!(editor.document().unwrap().digest(), original);
        assert!(!editor.session.as_mut().unwrap().undo().unwrap());
    }

    #[test]
    fn timeline_feature_name_has_its_own_scope_and_undo() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("component.xml");
        std::fs::write(
            &path,
            r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae" name="Plate">
  <solid id="plate" geometry="cad"><cad>
    <box id="stock" size="0.06 0.03 0.012"/>
    <hole id="bore" center="0 0" diameter="0.004" depth="through"/>
  </cad></solid>
  <primary body="plate"/>
</component>"#,
        )
        .unwrap();
        let mut editor = Editor::testing(DocumentSession::open(path).unwrap());
        let ctx = context();
        let document = editor.document().unwrap();
        let nodes = frame(&ctx, &mut editor, vec![]);
        let point = nodes["Hole · bore"];
        for pressed in [true, false] {
            frame(
                &ctx,
                &mut editor,
                vec![
                    egui::Event::PointerMoved(point),
                    egui::Event::PointerButton {
                        pos: point,
                        button: egui::PointerButton::Secondary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
        click(&ctx, &mut editor, "Rename Feature…");
        frame(&ctx, &mut editor, vec![]);
        frame(
            &ctx,
            &mut editor,
            vec![egui::Event::Text("Mounting bore".into())],
        );
        assert_eq!(editor.document().unwrap().digest(), document.digest());
        click(&ctx, &mut editor, "Apply Name");
        let renamed = editor.document().unwrap();
        assert_eq!(renamed.definition(), document.definition());
        let labels = frame(&ctx, &mut editor, vec![]);
        assert!(labels.contains_key("Hole · Mounting bore"));
        assert!(editor.session.as_mut().unwrap().undo().unwrap());
        editor.refresh().unwrap();
        assert_eq!(editor.document().unwrap().digest(), document.digest());
        assert!(!editor.session.as_mut().unwrap().undo().unwrap());
    }

    #[test]
    fn global_timeline_keeps_both_histories_visible_and_opens_the_chosen_feature() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("component.xml");
        let source = r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae" name="Two plates">
  <solid id="front" label="Front plate" geometry="cad"><cad>
    <box id="front-stock" size="0.06 0.03 0.012"/>
    <hole id="front-bore" center="0 0" diameter="0.004" depth="through"/>
  </cad></solid>
  <solid id="rear" label="Rear plate" position="0.09 0 0" geometry="cad"><cad>
    <box id="rear-stock" size="0.06 0.03 0.012"/>
    <hole id="rear-bore" center="0 0" diameter="0.008" depth="through"/>
  </cad></solid>
  <joint id="link" kind="fixed" a="front" b="rear" frame_a="0.09 0 0"/>
  <primary body="front"/>
</component>"#;
        std::fs::write(&path, source).unwrap();
        let mut editor = Editor::testing(DocumentSession::open(&path).unwrap());
        editor.session.as_mut().unwrap().selection = None;
        let ctx = context();
        let labels = frame(&ctx, &mut editor, vec![]);
        assert!(labels.contains_key("CAD Timeline"));
        assert!(labels.contains_key("Hole · front-bore"));
        assert!(labels.contains_key("Hole · rear-bore"));
        assert!(editor.selected().is_none());

        editor.select(ObjectId::new("link").unwrap());
        let labels = frame(&ctx, &mut editor, vec![]);
        assert!(labels.contains_key("Hole · rear-bore"));
        assert!(labels.contains_key("Hole · front-bore"));
        assert_eq!(editor.selected().unwrap().as_str(), "link");

        click(&ctx, &mut editor, "Hole · rear-bore");
        let rear = ObjectId::new("rear").unwrap();
        assert_eq!(editor.selected(), Some(&rear));
        assert_eq!(
            super::super::selected_history_feature(&editor, &rear)
                .unwrap()
                .as_str(),
            "rear-bore"
        );
        assert!(!editor.source_dirty());
        assert!(!editor.session.as_ref().unwrap().has_undo());
        assert_eq!(std::fs::read_to_string(path).unwrap(), source);
    }

    #[test]
    fn a_clean_history_inspector_follows_dependency_edits_and_undo() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("component.xml");
        std::fs::write(
            &path,
            r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae" name="Deck">
  <solid id="deck" geometry="cad"><cad>
    <box id="stock" size="0.12 0.06 0.008"/>
    <hole id="mount" center="-0.02 0" diameter="8 mm" depth="through"/>
    <mirror id="copy" feature="mount" plane="yz"/>
  </cad></solid>
  <primary body="deck"/>
</component>"#,
        )
        .unwrap();
        let mut editor = Editor::testing(DocumentSession::open(path).unwrap());
        let deck = ObjectId::new("deck").unwrap();
        let mount = ObjectId::new("mount").unwrap();
        let ctx = context();
        crate::construction::reveal_cad_feature(&mut editor, &deck, &mount).unwrap();
        let before = frame(&ctx, &mut editor, vec![]);
        assert!(before.contains_key("Used by"));
        assert!(before.contains_key("Suppress the active copies first."));
        assert!(!editor.has_active_editor_draft());
        assert!(!crate::workbench::spatial::transform_available(&editor));

        editor
            .apply(&[crate::source::Edit::SetCadFeatureSuppressed {
                solid: deck.clone(),
                feature: ObjectId::new("copy").unwrap(),
                suppressed: true,
            }])
            .unwrap();
        let after = frame(&ctx, &mut editor, vec![]);
        assert!(after.contains_key("Remove the copies before removing their source."));
        assert!(!after.contains_key("Suppress the active copies first."));
        assert_eq!(
            crate::construction::selected_history_feature(&editor, &deck),
            Some(&mount)
        );

        click(&ctx, &mut editor, "Undo");
        let undone = frame(&ctx, &mut editor, vec![]);
        assert!(undone.contains_key("Suppress the active copies first."));
        assert!(undone.contains_key("CAD Features"));
        assert_eq!(
            crate::construction::selected_history_feature(&editor, &deck),
            Some(&mount)
        );
        assert!(!editor.source_dirty());
    }

    #[test]
    fn long_history_keeps_the_selected_feature_fields_above_the_actions() {
        use std::fmt::Write as _;

        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("component.xml");
        let mut source = String::from(
            r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae" name="Plate">
  <solid id="plate" geometry="cad"><cad>
    <box id="stock" size="0.16 0.06 0.008"/>"#,
        );
        for index in 0..16 {
            let x = -0.07 + (index % 8) as f64 * 0.02;
            let y = if index < 8 { -0.015 } else { 0.015 };
            writeln!(
                source,
                r#"    <hole id="bore_{index}" label="Bore {index}" center="{x} {y}" diameter="4 mm" side="+Z" depth="through"/>"#,
            )
            .unwrap();
        }
        source.push_str(r#"</cad></solid><primary body="plate"/></component>"#);
        std::fs::write(&path, source).unwrap();
        let mut editor = Editor::testing(DocumentSession::open(path).unwrap());
        editor.preferences.length_unit = "mm".into();
        let context = context();
        let solid = ObjectId::new("plate").unwrap();
        for index in [0, 15, 2] {
            let feature = ObjectId::new(format!("bore_{index}")).unwrap();
            crate::construction::reveal_cad_feature(&mut editor, &solid, &feature).unwrap();
            let points = (0..5)
                .map(|_| frame_size(&context, &mut editor, vec![], egui::vec2(1280., 720.)))
                .last()
                .unwrap();
            assert_eq!(
                super::super::selected_history_feature(&editor, &solid),
                Some(&feature)
            );
            let title = points["CAD Features"];
            let diameter = points["Diameter (mm)"];
            let back = points["Back"];
            assert!(title.y < diameter.y && diameter.y < back.y, "{points:?}");
            assert!(back.y - title.y < 140., "{points:?}");
        }
    }

    #[test]
    fn compact_sweep_history_keeps_the_four_steps_and_actions_reachable() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("component.xml");
        std::fs::write(
            &path,
            r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae" name="Adapter">
  <sketch id="section" label="Turned Section" plane="xy">
    <profile id="body"><rectangle x="10 mm" y="12 mm" width="12 mm" height="6 mm"/></profile>
  </sketch>
  <solid id="adapter" label="Flanged Adapter" geometry="cad"><cad>
    <revolve id="flange" sketch="section" profile="body" axis="x" axis_offset="0 m" angle="360 deg"/>
    <revolve id="collar" sketch="section" profile="body" axis="x" axis_offset="0 m" angle="120 deg" mode="add"/>
    <revolve id="counterbore" sketch="section" profile="body" axis="x" axis_offset="0 m" angle="90 deg" mode="cut"/>
    <extrude id="trim" sketch="section" profile="body" depth="23 mm" mode="intersect"/>
  </cad></solid>
  <primary body="adapter"/>
</component>"#,
        )
        .unwrap();
        let mut editor = Editor::testing(DocumentSession::open(path).unwrap());
        editor.preferences.length_unit = "mm".into();
        let ctx = context();
        let size = egui::vec2(1024., 640.);
        let visible = |labels: &std::collections::BTreeMap<String, egui::Pos2>, label| {
            labels.get(label).is_some_and(|point| {
                (0. ..size.x).contains(&point.x) && (0. ..size.y - 20.).contains(&point.y)
            })
        };
        let labels = frame_size(&ctx, &mut editor, vec![], size);
        for operation in [
            "Open source Sketch · Turned Section",
            "Base revolution · flange",
            "Revolution · add · collar",
            "Revolution · cut · counterbore",
            "Extrusion · intersect · trim",
        ] {
            assert!(
                visible(&labels, operation),
                "Missing {operation}: {labels:?}"
            );
        }
        crate::construction::reveal_cad_feature(
            &mut editor,
            &ObjectId::new("adapter").unwrap(),
            &ObjectId::new("trim").unwrap(),
        )
        .unwrap();
        let labels = (0..5)
            .map(|_| frame_size(&ctx, &mut editor, vec![], size))
            .last()
            .unwrap();
        for label in [
            "Linked profile · Turned Section / body",
            "Edit Sweep…",
            "Edit Sketch",
            "Remove",
            "Suppress",
            "Back",
        ] {
            assert!(visible(&labels, label), "Missing {label}: {labels:?}");
        }

        click(&ctx, &mut editor, "Hide Inspector");
        let hidden = frame(&ctx, &mut editor, vec![]);
        assert!(hidden.contains_key("Show Inspector"));
        assert!(!hidden.contains_key("CAD Features"));
        click(&ctx, &mut editor, "Revolution · add · collar");
        let reopened = frame(&ctx, &mut editor, vec![]);
        assert!(reopened.contains_key("Hide Inspector"));
        assert!(reopened.contains_key("CAD Features"));
        assert_eq!(
            crate::construction::selected_history_feature(
                &editor,
                &ObjectId::new("adapter").unwrap(),
            )
            .map(ObjectId::as_str),
            Some("collar")
        );

        let view_before_sketch = editor.view.clone();
        click(&ctx, &mut editor, "Open source Sketch · Turned Section");
        assert!(super::super::sketch::active(&editor));
        assert!(editor.construction.solid.is_none());
        assert!(!editor.source_dirty());
        assert!(
            editor.view != view_before_sketch,
            "Sketch camera did not align"
        );
        click(&ctx, &mut editor, "Finish Sketch");
        assert!(!super::super::sketch::active(&editor));
        assert!(
            editor.view == view_before_sketch,
            "Design camera was not restored"
        );
    }

    #[test]
    #[ignore = "requires PHOXAL_STEP_IMPORTER to name the native CAD worker"]
    fn timeline_open_and_window_resize_preserve_the_camera_until_frame() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("component.xml");
        std::fs::write(
            &path,
            r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae" name="Test Plate">
  <solid id="plate" geometry="cad"><cad>
    <box id="stock" size="0.09 0.044 0.008"/>
    <hole id="bore" center="0 0" diameter="14 mm" depth="through"/>
  </cad></solid>
  <primary body="plate"/>
</component>"#,
        )
        .unwrap();
        let mut editor = Editor::testing(DocumentSession::open(path).unwrap());
        let (ready, errors) = crate::assets::prepare(
            crate::assets::requests(editor.resolved.as_ref().unwrap()),
            &std::sync::atomic::AtomicBool::new(false),
        )
        .unwrap();
        assert!(errors.is_empty(), "{errors:?}");
        editor.assets.ready = ready;
        let ctx = context();
        let desktop = egui::vec2(1440., 900.);
        frame_size(&ctx, &mut editor, vec![], desktop);
        crate::viewport::fit(&mut editor);
        editor.view.distance *= 0.65;
        let camera_before = editor.view.clone();
        let request_before = editor.frame_request;
        click(&ctx, &mut editor, "Hole · bore");

        for size in [desktop, egui::vec2(1024., 640.)] {
            frame_size(&ctx, &mut editor, vec![], size);
            let labels = frame_size(&ctx, &mut editor, vec![], size);
            let clear = crate::workbench::design_overlay::frame_rect(&editor);
            let inspector = crate::ui::panels::object_rect(&ctx).unwrap();
            let browser = crate::ui_qualification::structure_rect(&ctx);
            assert!(editor.canvas.contains_rect(inspector));
            assert!(clear.left() >= browser.right() - 1. && clear.right() < inspector.left());
            assert!(inspector.contains(labels["Back"]));
            assert!(editor.view == camera_before);
            assert_eq!(editor.frame_request, request_before);
        }
        crate::viewport::fit(&mut editor);
        let clear = crate::workbench::design_overlay::frame_rect(&editor);
        let bodies = crate::viewport::bodies(&editor);
        let bounds = crate::viewport::projected_bounds(&editor, &bodies[0]).unwrap();
        assert!(clear.contains_rect(bounds), "{bounds:?} outside {clear:?}");
        assert!(editor.frame_request > request_before);
        let fitted = editor.view.clone();
        let request_after = editor.frame_request;
        frame_size(&ctx, &mut editor, vec![], desktop);
        let clear = crate::workbench::design_overlay::frame_rect(&editor);
        let bounds = crate::viewport::projected_bounds(&editor, &bodies[0]).unwrap();
        assert!(clear.contains_rect(bounds), "{bounds:?} outside {clear:?}");
        assert!(editor.view != fitted);
        assert_eq!(editor.frame_request, request_after);
        assert!(!editor.source_dirty());
    }

    #[test]
    #[ignore = "requires PHOXAL_STEP_IMPORTER to name the native CAD worker"]
    fn a_rejected_cut_edit_marks_the_downstream_fillet_and_preserves_the_saved_part() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("component.xml");
        let source = r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae" name="Edge plate">
  <sketch id="notch" plane="xy" offset="-4 mm">
    <profile id="circle"><circle x="43 mm" y="0 mm" diameter="16 mm"/></profile>
  </sketch>
  <solid id="plate" geometry="cad"><cad>
    <box id="stock" size="0.09 0.044 0.008"/>
    <extrude id="relief" sketch="notch" profile="circle" depth="1 mm" mode="cut"/>
    <fillet id="round" feature="stock" radius="2 mm"><edge planes="+X +Z"/></fillet>
  </cad></solid>
  <primary body="plate"/>
</component>"#;
        std::fs::write(&path, source).unwrap();
        let mut editor = Editor::testing(DocumentSession::open(&path).unwrap());
        editor.preferences.length_unit = "mm".into();
        let (ready, errors) = crate::assets::prepare(
            crate::assets::requests(editor.resolved.as_ref().unwrap()),
            &std::sync::atomic::AtomicBool::new(false),
        )
        .unwrap();
        assert!(errors.is_empty(), "{errors:?}");
        editor.assets.ready = ready;
        let before = editor.document().unwrap().digest();
        let ctx = context();
        let plate = ObjectId::new("plate").unwrap();
        let cut = ObjectId::new("relief").unwrap();
        let fillet = ObjectId::new("round").unwrap();
        click(&ctx, &mut editor, "Extrusion · cut · relief");
        crate::ui_qualification::focus_text_input(&ctx, &mut editor, "1");
        frame(
            &ctx,
            &mut editor,
            vec![
                egui::Event::Key {
                    key: egui::Key::A,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::COMMAND,
                },
                egui::Event::Paste("8".into()),
            ],
        );
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(8);
        let labels = loop {
            let labels = frame(&ctx, &mut editor, vec![]);
            if labels.contains_key("Fillet · round, rebuild failed") {
                break labels;
            }
            assert!(std::time::Instant::now() < deadline, "{labels:?}");
            std::thread::sleep(std::time::Duration::from_millis(10));
        };
        assert!(labels.contains_key("Fillet failed to rebuild"));
        assert!(!labels.contains_key("Extrusion · cut · relief, rebuild failed"));
        assert_eq!(
            super::super::selected_history_feature(&editor, &plate),
            Some(&cut)
        );
        assert_eq!(editor.document().unwrap().digest(), before);
        click(&ctx, &mut editor, "Fillet · round, rebuild failed");
        assert_eq!(
            super::super::selected_history_feature(&editor, &plate),
            Some(&fillet)
        );
        assert_eq!(
            super::super::failed_history_feature(&editor, &plate),
            Some(&fillet)
        );
        click(&ctx, &mut editor, "Cancel");
        assert!(super::super::failed_history_feature(&editor, &plate).is_none());
        assert_eq!(editor.document().unwrap().digest(), before);
        assert_eq!(std::fs::read_to_string(path).unwrap(), source);
    }

    #[test]
    #[ignore = "requires PHOXAL_STEP_IMPORTER to name the native CAD worker"]
    fn a_rejected_pattern_exposes_the_failed_position_next_to_its_dimensions() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("component.xml");
        let source = r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae" name="Rover deck">
  <solid id="deck" geometry="cad"><cad>
    <box id="stock" size="0.18 0.1 0.006"/>
    <hole id="mount" center="-0.06 -0.02" diameter="5 mm" depth="through"/>
    <linear_pattern id="pattern" feature="mount" axis="x" count="4" spacing="35 mm"/>
  </cad></solid>
  <primary body="deck"/>
</component>"#;
        std::fs::write(&path, source).unwrap();
        let mut editor = Editor::testing(DocumentSession::open(&path).unwrap());
        editor.preferences.length_unit = "mm".into();
        let (ready, errors) = crate::assets::prepare(
            crate::assets::requests(editor.resolved.as_ref().unwrap()),
            &std::sync::atomic::AtomicBool::new(false),
        )
        .unwrap();
        assert!(errors.is_empty(), "{errors:?}");
        editor.assets.ready = ready;
        let before = editor.document().unwrap().digest();
        let ctx = context();
        click(&ctx, &mut editor, "Linear pattern · pattern");
        crate::ui_qualification::focus_text_input(&ctx, &mut editor, "35");
        frame(
            &ctx,
            &mut editor,
            vec![
                egui::Event::Key {
                    key: egui::Key::A,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::COMMAND,
                },
                egui::Event::Paste("55".into()),
            ],
        );
        let size = egui::vec2(1024., 640.);
        let reason = "Position 4: keep the bore inside the solid";
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(8);
        let labels = loop {
            let labels = frame_size(&ctx, &mut editor, vec![], size);
            if labels.contains_key(reason) && labels.contains_key("Cancel") {
                break labels;
            }
            assert!(std::time::Instant::now() < deadline, "{labels:?}");
            std::thread::sleep(std::time::Duration::from_millis(10));
        };
        let inspector = crate::ui::panels::object_rect(&ctx).unwrap();
        for label in ["Pattern spacing (mm)", reason, "Rebuild details", "Cancel"] {
            assert!(inspector.contains(labels[label]), "{label}: {labels:?}");
        }
        assert_eq!(editor.document().unwrap().digest(), before);
        click(&ctx, &mut editor, "Cancel");
        assert!(!frame(&ctx, &mut editor, vec![]).contains_key(reason));
        assert_eq!(std::fs::read_to_string(path).unwrap(), source);
    }

    #[test]
    fn timeline_reveals_appended_operations_without_jumping_on_open() {
        use crate::{
            model::Axis,
            source::{CadHoleDepth, CadLength, Edit},
        };

        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("component.xml");
        let holes = (1..=34)
            .map(|number| {
                format!(
                    r#"<hole id="bore-{number}" center="{} 0" diameter="2 mm" depth="through"/>"#,
                    f64::from(number) / 100.
                )
            })
            .collect::<String>();
        let source = format!(
            r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae">
  <solid id="deck" geometry="cad"><cad><box id="stock" size="0.8 0.1 0.01"/>{holes}</cad></solid>
  <primary body="deck"/>
</component>"#
        );
        std::fs::write(&path, source).unwrap();
        let mut editor = Editor::testing(DocumentSession::open(path).unwrap());
        let ctx = context();
        let size = egui::vec2(1024., 640.);
        let visible = |labels: &std::collections::BTreeMap<String, egui::Pos2>, label| {
            labels
                .get(label)
                .is_some_and(|point| (0. ..size.x).contains(&point.x))
        };
        let before = frame_size(&ctx, &mut editor, vec![], size);
        assert!(visible(&before, "Base box · stock"));
        assert!(!visible(&before, "Hole · bore-34"));

        editor
            .apply(&[Edit::AddCadHole {
                solid: ObjectId::new("deck").unwrap(),
                feature: ObjectId::new("bore-35").unwrap(),
                side: Axis::PositiveZ,
                center: crate::source::CadHoleCenter::Coordinates([0.35, 0.]),
                diameter: CadLength::literal_metres(0.002).unwrap(),
                depth: CadHoleDepth::Through,
            }])
            .unwrap();
        let after = (0..30)
            .map(|_| frame_size(&ctx, &mut editor, vec![], size))
            .last()
            .unwrap();
        assert!(visible(&after, "Hole · bore-35"), "{after:?}");
    }
}
