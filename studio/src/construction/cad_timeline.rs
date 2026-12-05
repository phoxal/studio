//! Show the active Component's Solids and modeling features on one timeline.
use std::collections::BTreeSet;

use bevy_egui::egui;
use phoxal::model::identity::ObjectId;

use crate::{
    app::Editor,
    source::{
        CadBase, CadBooleanMode, CadEdgeTreatment, CadOperation, CadRepetition, CadSweepOperation,
        Definition, Geometry, Kind, Solid,
    },
    ui::{icons::Icon, theme, widgets},
    workbench::cad_commands::Mark,
};

const HEIGHT: f32 = 38.;

// The same sRGB values identify a Solid on the timeline and on its cut surface.
pub(crate) fn solid_color(index: usize) -> [u8; 3] {
    const COLORS: [[u8; 3]; 12] = [
        [67, 166, 220],
        [213, 130, 195],
        [215, 156, 66],
        [56, 170, 143],
        [148, 143, 226],
        [225, 123, 108],
        [143, 165, 73],
        [88, 189, 203],
        [220, 147, 104],
        [184, 142, 223],
        [223, 113, 146],
        [97, 166, 112],
    ];
    COLORS[index % COLORS.len()]
}

enum Action<'a> {
    Solid(&'a Solid),
    Sketch(ObjectId),
    Feature(&'a Solid, ObjectId, bool),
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
                                let [r, g, b] = solid_color(index);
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
                                        let failed = super::failed_history_feature(editor, &solid.id);
                                        let fail_key = timeline.with((&solid.id, "failed"));
                                        let previous = ui.data_mut(|data| {
                                            let previous = data.get_temp::<ObjectId>(fail_key);
                                            data.remove::<ObjectId>(fail_key);
                                            if let Some(failed) = failed {
                                                data.insert_temp(fail_key, failed.clone());
                                            }
                                            previous
                                        });
                                        let newly_failed = failed != previous.as_ref();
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
                                            let disabled = if can_inspect_failure { None } else { disabled };
                                            let heading = feature_heading(kind, id);
                                            let response = step(ui, ("feature", id), Step {
                                                heading: &heading, owner: &owner, details, mark, suppressed,
                                                failed: is_failed,
                                            }, selected == Some(id), disabled);
                                            if is_failed && newly_failed {
                                                response.scroll_to_me(Some(egui::Align::Center));
                                            } else if appended && id == tail && failed.is_none() {
                                                response.scroll_to_me(Some(egui::Align::Max));
                                            }
                                            if response.clicked() {
                                                action = Some(Action::Feature(solid, id.clone(), response.double_clicked()));
                                            }
                                            response.context_menu(|ui| {
                                                if ui.button("Inspect feature").clicked() {
                                                    action = Some(Action::Feature(solid, id.clone(), false));
                                                    ui.close();
                                                }
                                                if cad.sweep(id).is_some() && ui.button("Edit sweep").clicked() {
                                                    action = Some(Action::Feature(solid, id.clone(), true));
                                                    ui.close();
                                                }
                                            });
                                        };
                                        let (kind, mark) = match &cad.base {
                                            CadBase::Box { .. } => ("Base box", Mark::Icon(Icon::Box)),
                                            CadBase::Step { .. } => ("STEP base", Mark::Icon(Icon::Folder)),
                                            CadBase::Sweep { sweep, .. } => match sweep.operation {
                                                CadSweepOperation::Extrude { .. } => ("Base extrusion", Mark::Extrude),
                                                CadSweepOperation::Revolve { .. } => ("Base revolution", Mark::Icon(Icon::Rotate)),
                                            },
                                        };
                                        show_entry(ui, cad.base.id(), kind, mark, false, None);
                                        for feature in &cad.features {
                                            let kind = feature_kind(&feature.operation);
                                            let (_, mark) = operation_mark(&feature.operation, &kind);
                                            let values = feature.operation.lengths().into_iter()
                                                .map(|(_, length)| length.expression()).collect::<Vec<_>>().join(" · ");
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
        None => {}
    }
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
            CadSweepOperation::Revolve { .. } => "Revolution",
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
        CadSweepOperation::Revolve { .. } => ("Revolve", Mark::Icon(Icon::Rotate)),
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
    } else if disabled.is_some() {
        theme::DISABLED.color()
    } else if selected {
        theme::ACCENT.color()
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
    fn opening_history_and_narrowing_the_window_keep_the_solid_between_panels() {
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
        let before = editor.frame_request;
        click(&ctx, &mut editor, "Hole · bore");

        for size in [desktop, egui::vec2(1024., 640.)] {
            frame_size(&ctx, &mut editor, vec![], size);
            let labels = frame_size(&ctx, &mut editor, vec![], size);
            let clear = crate::workbench::design_overlay::frame_rect(&editor);
            let inspector = crate::ui::panels::object_rect(&ctx).unwrap();
            let browser = egui::AreaState::load(&ctx, egui::Id::new("design-browser-overlay"))
                .unwrap()
                .rect();
            let bodies = crate::viewport::bodies(&editor);
            let bounds = crate::viewport::projected_bounds(&editor, &bodies[0]).unwrap();
            assert!(editor.canvas.contains_rect(inspector));
            assert!(clear.left() > browser.right() && clear.right() < inspector.left());
            assert!(clear.contains_rect(bounds), "{bounds:?} outside {clear:?}");
            assert!(inspector.contains(labels["Back"]));
        }
        assert!(editor.frame_request > before);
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
        click(&ctx, &mut editor, "Apply Dimensions");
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
        click(&ctx, &mut editor, "Apply Dimensions");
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
                center: [0.35, 0.],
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
