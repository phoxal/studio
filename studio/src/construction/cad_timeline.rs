//! Browse an active Component's independent Solid histories.
use std::collections::BTreeSet;

use bevy_egui::egui;
use phoxal::model::identity::ObjectId;

use crate::{
    app::Editor,
    source::{
        CadBase, CadBooleanMode, CadEdgeTreatment, CadOperation, CadRepetition, CadSweepOperation,
        Definition, Geometry, Kind,
    },
    ui::{icons::Icon, theme, widgets},
    workbench::cad_commands::Mark,
};

const HEIGHT: f32 = 46.;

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
    let histories: Vec<_> = component
        .solids
        .iter()
        .filter_map(|solid| match &solid.geometry {
            Geometry::Cad(cad) => Some((solid, cad)),
            _ => None,
        })
        .collect();
    let Some(first) = histories.first().copied() else {
        return;
    };
    let focus = root.make_persistent_id(("cad-timeline-solid", &editor.active, &editor.occurrence));
    let previous = root.ctx().data(|data| data.get_temp::<ObjectId>(focus));
    let find = |id: &ObjectId| histories.iter().copied().find(|(solid, _)| &solid.id == id);
    let (solid, cad) = editor
        .selected()
        .and_then(find)
        .or_else(|| previous.as_ref().and_then(find))
        .unwrap_or(first);
    let mut chosen = solid.id.clone();
    let label = document.object_name(&solid.id);
    let disabled = if !editor.editable() {
        Some("This definition is read-only.")
    } else if !editor.construction.additional.is_empty() {
        Some("Select one Solid before editing its features.")
    } else if !super::feature_history_available(editor, &solid.id) {
        Some("Close or finish the active editor before opening another feature.")
    } else {
        None
    };
    let active_feature = super::selected_history_feature(editor, &solid.id);
    let failed_feature = super::failed_history_feature(editor, &solid.id);
    let failure_key = focus.with((&solid.id, "failed-feature"));
    let newly_failed = root.ctx().data_mut(|data| {
        let previous = data.get_temp::<ObjectId>(failure_key);
        if let Some(feature) = failed_feature {
            data.insert_temp(failure_key, feature.clone());
        } else {
            data.remove::<ObjectId>(failure_key);
        }
        failed_feature.is_some() && failed_feature != previous.as_ref()
    });
    let disabled_for = |failed| {
        if failed && editor.editable() && editor.construction.additional.is_empty() {
            None
        } else {
            disabled
        }
    };
    let tail_id = focus.with((&solid.id, "history-tail"));
    let tail = cad
        .features
        .last()
        .map_or_else(|| cad.base.id(), |feature| feature.id());
    let previous_tail = root.ctx().data_mut(|data| {
        let previous = data.get_temp::<ObjectId>(tail_id);
        data.insert_temp(tail_id, tail.clone());
        previous
    });
    let appended = previous_tail.is_some_and(|previous| {
        &previous != tail
            && (&previous == cad.base.id()
                || cad.features.iter().any(|entry| entry.id() == &previous))
    });
    let (base_title, base_kind, base_mark, base_sketch) = match &cad.base {
        CadBase::Box { .. } => ("Box", "Base box", Mark::Icon(Icon::Box), None),
        CadBase::Step { .. } => ("STEP", "STEP base", Mark::Icon(Icon::Folder), None),
        CadBase::Sweep { sweep, .. } => {
            let (title, mark) = sweep_mark(&sweep.operation);
            let kind = match sweep.operation {
                CadSweepOperation::Extrude { .. } => "Base extrusion",
                CadSweepOperation::Revolve { .. } => "Base revolution",
            };
            (title, kind, mark, Some(&sweep.binding.sketch))
        }
    };
    let compact = root.ctx().viewport_rect().width() < 1160.;
    let solid_width = if compact { 110. } else { 148. };
    let mut selected_sketch = None;
    let mut selected_feature = None;
    let mut direct_edit = None;
    egui::Panel::bottom("cad-timeline")
        .exact_size(HEIGHT)
        .frame(
            widgets::surface::Surface::Chrome
                .frame()
                .inner_margin(egui::Margin::symmetric(8, 2)),
        )
        .show(root, |ui| {
            ui.horizontal_centered(|ui| {
                ui.strong(if compact { "Timeline" } else { "CAD Timeline" });
                ui.separator();
                if histories.len() > 1 {
                    ui.scope(|ui| {
                        ui.set_width(solid_width);
                        ui.add_enabled_ui(!editor.edit_in_progress(), |ui| {
                            let response = widgets::form::combo(ui, focus, &label, |ui| {
                                for (solid, _) in &histories {
                                    widgets::form::menu_choice(
                                        ui,
                                        &mut chosen,
                                        solid.id.clone(),
                                        &format!("Show {}", document.object_name(&solid.id)),
                                    );
                                }
                            });
                            response.widget_info(|| {
                                let mut info = egui::WidgetInfo::labeled(
                                    egui::WidgetType::ComboBox,
                                    response.enabled(),
                                    "Solid history",
                                );
                                info.current_text_value = Some(label.clone());
                                info
                            });
                        });
                    });
                } else {
                    ui.add_sized([solid_width, 24.], egui::Label::new(&label).truncate())
                        .on_hover_text(format!("{label} · {}", solid.id));
                }
                ui.separator();
                egui::ScrollArea::horizontal()
                    .id_salt((
                        "cad-timeline-steps",
                        &editor.active,
                        &editor.occurrence,
                        &solid.id,
                    ))
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.x = 5.;
                        ui.horizontal(|ui| {
                            let mut shown_sketches = BTreeSet::new();
                            let mut show_sketch = |ui: &mut egui::Ui, sketch: Option<&ObjectId>| {
                                let Some(sketch) =
                                    sketch.filter(|id| shown_sketches.insert((*id).clone()))
                                else {
                                    return;
                                };
                                let name = document.object_name(sketch);
                                let heading = format!("Open source Sketch · {name}");
                                if step(
                                    ui,
                                    ("sketch", sketch),
                                    Step {
                                        title: &name,
                                        heading: &heading,
                                        mark: Mark::Icon(Icon::Sketch),
                                        suppressed: false,
                                        failed: false,
                                    },
                                    false,
                                    compact,
                                    disabled,
                                )
                                .clicked()
                                {
                                    selected_sketch = Some(sketch.clone());
                                }
                            };
                            show_sketch(ui, base_sketch);
                            let heading = feature_heading(base_kind, cad.base.id());
                            let base_failed = failed_feature == Some(cad.base.id());
                            let base = step(
                                ui,
                                ("feature", cad.base.id()),
                                Step {
                                    title: base_title,
                                    heading: &heading,
                                    mark: base_mark,
                                    suppressed: false,
                                    failed: base_failed,
                                },
                                active_feature == Some(cad.base.id()),
                                compact,
                                disabled_for(base_failed),
                            );
                            if base_failed && newly_failed {
                                base.scroll_to_me(Some(egui::Align::Center));
                            }
                            if base.double_clicked() && base_sketch.is_some() {
                                direct_edit = Some(cad.base.id().clone());
                            } else if base.clicked() {
                                selected_feature = Some(cad.base.id().clone());
                            }
                            for feature in &cad.features {
                                if let CadOperation::Sweep { sweep, .. } = &feature.operation {
                                    show_sketch(ui, Some(&sweep.binding.sketch));
                                }
                                let kind = feature_kind(&feature.operation);
                                let (title, mark) = operation_mark(&feature.operation, &kind);
                                let heading = feature_heading(&kind, feature.id());
                                let failed = failed_feature == Some(feature.id());
                                let response = step(
                                    ui,
                                    ("feature", feature.id()),
                                    Step {
                                        title,
                                        heading: &heading,
                                        mark,
                                        suppressed: feature.suppressed,
                                        failed,
                                    },
                                    active_feature == Some(feature.id()),
                                    compact,
                                    disabled_for(failed),
                                );
                                if failed && newly_failed {
                                    response.scroll_to_me(Some(egui::Align::Center));
                                } else if appended && feature.id() == tail {
                                    response.scroll_to_me(Some(egui::Align::Max));
                                }
                                if response.double_clicked()
                                    && matches!(feature.operation, CadOperation::Sweep { .. })
                                {
                                    direct_edit = Some(feature.id().clone());
                                } else if response.clicked() {
                                    selected_feature = Some(feature.id().clone());
                                }
                            }
                        });
                    });
            });
        });
    root.ctx()
        .data_mut(|data| data.insert_temp(focus, chosen.clone()));
    if chosen != solid.id {
        editor.select(chosen);
    } else if let Some(sketch) = selected_sketch {
        super::cancel(editor);
        super::open_sketch(editor, &sketch);
    } else if let Some(feature) = direct_edit {
        super::cancel(editor);
        super::sketch::begin_edit(editor, solid, &feature, true);
    } else if let Some(feature) = selected_feature {
        super::open_feature_history(editor, solid.clone(), Some(&feature));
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
    title: &'a str,
    heading: &'a str,
    mark: Mark,
    suppressed: bool,
    failed: bool,
}

fn step(
    ui: &mut egui::Ui,
    id: (&str, &ObjectId),
    step: Step<'_>,
    selected: bool,
    compact: bool,
    disabled: Option<&str>,
) -> egui::Response {
    let Step {
        title,
        heading,
        mark,
        suppressed,
        failed,
    } = step;
    let color = if disabled.is_some() {
        theme::DISABLED.color()
    } else if selected {
        theme::ACCENT.color()
    } else if suppressed {
        theme::SECONDARY.color()
    } else {
        theme::TEXT.color()
    };
    let max_text = if compact { 92. } else { 136. };
    let mut job = egui::text::LayoutJob::simple(
        title.into(),
        egui::FontId::proportional(12.),
        color,
        max_text,
    );
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    job.wrap.overflow_character = Some('…');
    let title = ui.painter().layout_job(job);
    let status = if failed {
        Some(("Rebuild failed", theme::ERROR.color()))
    } else {
        suppressed.then_some(("Suppressed", color))
    };
    let status = status.map(|(label, color)| {
        (
            ui.painter()
                .layout_no_wrap(label.into(), egui::FontId::proportional(10.), color),
            color,
        )
    });
    let width = title
        .size()
        .x
        .max(status.as_ref().map_or(0., |(text, _)| text.size().x))
        + 36.;
    let response = ui
        .push_id(id, |ui| {
            ui.add_enabled(
                disabled.is_none(),
                egui::Button::new("")
                    .selected(selected)
                    .min_size(egui::vec2(width, 32.)),
            )
        })
        .inner;
    let accessible_heading = if failed {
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
            &accessible_heading,
        )
    });
    let painter = ui.painter();
    let center = response.rect.left_center();
    let glyph_color = if failed { theme::ERROR.color() } else { color };
    mark.paint_sized(painter, center + egui::vec2(16., 0.), glyph_color, 18.);
    let text = painter.with_clip_rect(
        painter
            .clip_rect()
            .intersect(response.rect.shrink2(egui::vec2(5., 1.))),
    );
    let y = if status.is_some() {
        response.rect.top() + 3.
    } else {
        center.y - title.size().y / 2.
    };
    text.galley(egui::pos2(center.x + 29., y), title, color);
    if let Some((status, status_color)) = status {
        text.galley(
            egui::pos2(center.x + 29., response.rect.top() + 17.),
            status,
            status_color,
        );
    }
    theme::focus(ui, &response);
    response
        .on_hover_text(accessible_heading.as_str())
        .on_disabled_hover_text(accessible_heading + "\n" + disabled.unwrap_or(""))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        documents::DocumentSession,
        ui_qualification::{click, context, frame, frame_size},
    };

    #[test]
    fn timeline_remains_available_and_opens_only_the_chosen_solid_history() {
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
        assert!(!labels.contains_key("Hole · rear-bore"));
        assert!(editor.selected().is_none());

        click(&ctx, &mut editor, "Solid history");
        click(&ctx, &mut editor, "Show Rear plate");
        assert_eq!(editor.selected().unwrap().as_str(), "rear");
        editor.select(ObjectId::new("link").unwrap());
        let labels = frame(&ctx, &mut editor, vec![]);
        assert!(labels.contains_key("Hole · rear-bore"));
        assert!(!labels.contains_key("Hole · front-bore"));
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
        let holes = (1..=14)
            .map(|number| {
                format!(
                    r#"<hole id="bore-{number}" center="{} 0" diameter="2 mm" depth="through"/>"#,
                    f64::from(number) / 100.
                )
            })
            .collect::<String>();
        let source = format!(
            r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae">
  <solid id="deck" geometry="cad"><cad><box id="stock" size="0.4 0.1 0.01"/>{holes}</cad></solid>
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
        assert!(!visible(&before, "Hole · bore-14"));

        editor
            .apply(&[Edit::AddCadHole {
                solid: ObjectId::new("deck").unwrap(),
                feature: ObjectId::new("bore-15").unwrap(),
                side: Axis::PositiveZ,
                center: [0.15, 0.],
                diameter: CadLength::literal_metres(0.002).unwrap(),
                depth: CadHoleDepth::Through,
            }])
            .unwrap();
        let after = (0..30)
            .map(|_| frame_size(&ctx, &mut editor, vec![], size))
            .last()
            .unwrap();
        assert!(visible(&after, "Hole · bore-15"), "{after:?}");
    }
}
