//! Read-only fit diagnostics for the actual Solid pairs of authored attachments.
use crate::{
    app::Editor,
    assembly::Address,
    assets::attachment_fit::{Inspection, Method, Metric, Pair, measure},
    preparation::Job,
    source::Kind,
    ui::{annotations, quantity, theme, widgets},
};
use bevy::math::DVec3;
use bevy_egui::egui;
use phoxal::model::identity::{InstanceId, SourceDigest};

#[derive(Default)]
pub(crate) struct State {
    key: Option<(SourceDigest, Vec<InstanceId>)>,
    job: Option<Job<Inspection>>,
    result: Option<Result<Inspection, String>>,
}

pub(crate) fn available(editor: &Editor) -> bool {
    editor
        .document()
        .is_some_and(|doc| doc.kind() == Kind::System)
        && !crate::viewport::runtime(editor)
}

pub(crate) fn has_geometry_preview(editor: &Editor) -> bool {
    super::spatial::preview_graph(editor).is_some()
        || editor.construction.graph.is_some()
        || editor.construction.joint_preview.is_some()
        || editor.mechanism.graph.is_some()
        || crate::assembly_ui::placement_graph(editor).is_some()
}

pub(super) fn show(ui: &mut egui::Ui, editor: &mut Editor) {
    if !editor.view.attachment_fit || !available(editor) {
        editor.attachment_inspection = State::default();
        return;
    }
    let canvas = super::design_overlay::frame_rect(editor);
    let corner = canvas.left_top() + egui::vec2(12., 58.);
    if canvas.width() < 220. || canvas.height() < 126. {
        return;
    }
    if has_geometry_preview(editor) {
        badge(
            ui,
            ui.id().with("attachment-fit-summary"),
            corner,
            "Attachment fit · Apply changes to refresh",
            theme::SECONDARY.color(),
        );
        return;
    }
    if editor.assets.is_loading() {
        badge(
            ui,
            ui.id().with("attachment-fit-summary"),
            corner,
            "Attachment fit · Preparing geometry…",
            theme::SECONDARY.color(),
        );
        return;
    }
    let (Ok(digest), Some(graph)) = (editor.authoring_digest(), editor.graph.as_ref()) else {
        return;
    };
    let state = &mut editor.attachment_inspection;
    if !state
        .key
        .as_ref()
        .is_some_and(|(key, scope)| *key == digest && scope == &editor.occurrence)
    {
        let scope = editor.occurrence.clone();
        state.key = Some((digest, scope.clone()));
        state.result = None;
        let graph = graph.clone();
        let assets = editor.assets.ready.clone();
        state.job = Some(Job::spawn(move |cancel| {
            measure(&graph, &scope, &assets, |_| true, &cancel)
        }));
    }
    if let Some(result) = state.job.as_mut().and_then(Job::poll) {
        state.job = None;
        state.result = Some(result);
    }
    let id = ui.id().with("attachment-fit-summary");
    match &editor.attachment_inspection.result {
        None => {
            badge(
                ui,
                id,
                corner,
                "Checking attachment fit…",
                theme::SECONDARY.color(),
            );
        }
        Some(Err(error)) => {
            badge(
                ui,
                id,
                corner,
                "Attachment fit unavailable",
                theme::WARNING.color(),
            )
            .on_hover_text(error);
        }
        Some(Ok(inspection)) => {
            let (response, target) = fit_details(ui, canvas, corner, inspection);
            let focused = crate::mechanism_edit::editing(editor).map(|object| {
                Address {
                    scope: editor.occurrence.clone(),
                    object,
                }
                .to_string()
            });
            paint_marks(
                ui,
                canvas,
                response.rect,
                inspection,
                Some(widgets::orientation::bounds(editor.canvas).expand(8.)),
                focused.as_deref(),
                |point| super::spatial::project(editor, point),
            );
            if let Some(target) = target
                && let Err(error) = reveal(editor, &target)
            {
                editor.fail(error);
            }
        }
    }
}

fn reveal(editor: &mut Editor, target: &str) -> Result<(), String> {
    let address = target.parse::<Address>()?;
    let root = editor
        .resolved
        .as_ref()
        .ok_or("Source is unresolved.")?
        .entry
        .clone();
    super::activity::open_authored_target(
        editor,
        super::activity::Activity::Design,
        &root,
        &address.scope,
        |_| Ok(()),
    )?;
    super::object_editor::relationship(editor, address.object);
    Ok(())
}

fn summary(inspection: &Inspection) -> String {
    let total = inspection.checked + inspection.omitted;
    let contacts = inspection.contacts.len();
    match (total, total - contacts) {
        (0, _) => "No attachments to inspect".into(),
        (1, 0) => "1 attachment in contact".into(),
        (_, 0) => format!("{contacts} attachments in contact"),
        (_, 1) => format!("Attachment fit · 1 of {total} needs review"),
        (_, issues) => format!("Attachment fit · {issues} of {total} need review"),
    }
}

fn fit_details(
    ui: &mut egui::Ui,
    canvas: egui::Rect,
    corner: egui::Pos2,
    inspection: &Inspection,
) -> (egui::Response, Option<String>) {
    let id = ui.id().with("attachment-fit-summary");
    let text = summary(inspection);
    if inspection.checked == 0 && inspection.omitted == 0 {
        return (badge(ui, id, corner, &text, theme::SECONDARY.color()), None);
    }
    let mut control = ui.new_child(
        egui::UiBuilder::new()
            .id_salt(id)
            .max_rect(egui::Rect::from_min_max(corner, canvas.max))
            .layout(egui::Layout::left_to_right(egui::Align::Min)),
    );
    let response = widgets::button::icon_action(
        &mut control,
        crate::ui::icons::Icon::Connect,
        &text,
        widgets::Action::Ordinary,
        true,
    )
    .on_hover_text("Inspect the fit and measurement method for each attached pair.");
    let mut selected = None;
    widgets::submenu::popup(&response, |ui| {
        ui.set_width(400_f32.min(canvas.width() - 32.));
        ui.heading("Attachment fit");
        let checked = inspection.checked;
        ui.weak(if checked == 1 {
            "1 connection checked".to_owned()
        } else {
            format!("{checked} connections checked")
        });
        ui.separator();
        let row_height =
            theme::CONTROL_HEIGHT + 2. * ui.text_style_height(&egui::TextStyle::Small) + 9.;
        egui::ScrollArea::vertical()
            .id_salt("fit-results")
            .max_height((canvas.height() * 0.48).clamp(row_height, 350.))
            .show_rows(ui, row_height, checked, |ui, visible| {
                let outcomes = inspection
                    .marks
                    .iter()
                    .map(|mark| {
                        let color = if mark.metric.is_gap() {
                            theme::WARNING
                        } else {
                            theme::ERROR
                        };
                        (&mark.pair, metric_label(&mark.metric), color, true)
                    })
                    .chain(inspection.unavailable.iter().map(|unavailable| {
                        (
                            &unavailable.pair,
                            format!("Unavailable · {}", unavailable.reason),
                            theme::WARNING,
                            true,
                        )
                    }))
                    .chain(inspection.contacts.iter().map(|contact| {
                        let method = match contact.method {
                            Method::Cad => "CAD contact",
                            Method::Collider => "Collider contact",
                        };
                        (&contact.pair, method.to_owned(), theme::SUCCESS, false)
                    }));
                for (pair, outcome, color, actionable) in
                    outcomes.skip(visible.start).take(visible.len())
                {
                    if result_row(ui, pair, &outcome, color.color(), row_height, actionable) {
                        selected = Some(pair.attachment.clone());
                        ui.close();
                    }
                }
            });
        if inspection.omitted > 0 {
            ui.separator();
            ui.weak(format!(
                "{} beyond the inspection limit",
                inspection.omitted
            ));
        }
    });
    (response, selected)
}

fn result_row(
    ui: &mut egui::Ui,
    pair: &Pair,
    outcome: &str,
    color: egui::Color32,
    height: f32,
    actionable: bool,
) -> bool {
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), height),
        egui::Layout::top_down(egui::Align::Min),
        |ui| {
            ui.set_min_height(height);
            ui.spacing_mut().item_spacing.y = 1.;
            let clicked = ui
                .allocate_ui_with_layout(
                    egui::vec2(ui.available_width(), theme::CONTROL_HEIGHT),
                    egui::Layout::right_to_left(egui::Align::Center),
                    |ui| {
                        let clicked = if actionable {
                            let button = widgets::button::action(
                                ui,
                                "Inspect",
                                widgets::Action::Toolbar,
                                true,
                            )
                            .on_hover_text(format!("Inspect {}", pair.attachment));
                            ui.ctx().accesskit_node_builder(button.id, |node| {
                                node.set_label(format!("Inspect {}", pair.attachment));
                            });
                            button.clicked()
                        } else {
                            false
                        };
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            ui.add(
                                egui::Label::new(egui::RichText::new(outcome).small().color(color))
                                    .truncate(),
                            )
                            .on_hover_text(outcome);
                        });
                        clicked
                    },
                )
                .inner;
            ui.add(
                egui::Label::new(egui::RichText::new(&pair.endpoint_names[0]).small()).truncate(),
            )
            .on_hover_text(&pair.label);
            ui.add(
                egui::Label::new(
                    egui::RichText::new(format!("↔ {}", pair.endpoint_names[1]))
                        .small()
                        .weak(),
                )
                .truncate(),
            )
            .on_hover_text(&pair.label);
            clicked
        },
    )
    .inner
}

pub(crate) fn paint(
    ui: &mut egui::Ui,
    canvas: egui::Rect,
    corner: egui::Pos2,
    inspection: &Inspection,
    reserved: Option<egui::Rect>,
    project: impl Fn(DVec3) -> Option<egui::Pos2>,
) {
    let id = ui.id().with("attachment-fit-summary");
    let response = badge(ui, id, corner, &summary(inspection), theme::TEXT.color());
    paint_marks(
        ui,
        canvas,
        response.rect,
        inspection,
        reserved,
        None,
        project,
    );
}

fn paint_marks(
    ui: &mut egui::Ui,
    canvas: egui::Rect,
    summary: egui::Rect,
    inspection: &Inspection,
    reserved: Option<egui::Rect>,
    focused: Option<&str>,
    project: impl Fn(DVec3) -> Option<egui::Pos2>,
) {
    let id = ui.id().with("attachment-fit-mark");
    let safe = canvas.shrink(7.);
    let mut used = vec![summary.expand(4.)];
    used.extend(reserved);
    for (index, mark) in inspection.marks.iter().enumerate() {
        if focused.is_some_and(|attachment| attachment != mark.pair.attachment) {
            continue;
        }
        let [Some(a), Some(b)] = mark.points.map(|p| project(DVec3::from_array(p))) else {
            continue;
        };
        if !safe.contains(a) && !safe.contains(b) {
            continue;
        }
        let color = if mark.metric.is_gap() {
            theme::WARNING.color()
        } else {
            theme::ERROR.color()
        };
        let centre = (a + b.to_vec2()) * 0.5;
        let text = metric_label(&mark.metric);
        let size = text_size(ui, &text, color);
        let positions = [
            centre + egui::vec2(-size.x / 2., -size.y - 13.),
            centre + egui::vec2(-size.x / 2., 13.),
            centre + egui::vec2(16., -size.y / 2.),
            centre + egui::vec2(-16. - size.x, -size.y / 2.),
        ];
        let position = positions.into_iter().find(|p| {
            let rect = egui::Rect::from_min_size(*p, size);
            safe.contains_rect(rect) && used.iter().all(|other| !other.intersects(rect.expand(4.)))
        });
        let painter = ui.painter().with_clip_rect(canvas);
        annotations::paint(&painter, egui::Rect::from_two_pos(a, b).expand(5.), || {
            if a != b {
                painter.line_segment([a, b], egui::Stroke::new(4., theme::CANVAS.color()));
                painter.line_segment([a, b], egui::Stroke::new(2., color));
            }
            for point in [a, b].into_iter().take(if a == b { 1 } else { 2 }) {
                painter.circle_filled(point, 4., theme::CANVAS.color());
                painter.circle_stroke(point, 3., egui::Stroke::new(1.5, color));
            }
            if let Some(at) = position {
                painter.line_segment(
                    [centre, egui::Rect::from_min_size(at, size).center()],
                    egui::Stroke::new(1., color),
                );
            }
        });
        if let Some(at) = position {
            let response = badge(ui, id.with(index), at, &text, color);
            used.push(response.rect);
            response.on_hover_text(&mark.pair.label);
        }
    }
}

fn metric_label(metric: &Metric) -> String {
    let (kind, value, unit) = match *metric {
        Metric::CadGap(metres) => ("CAD gap", metres * 1000., "mm"),
        Metric::CadOverlap(volume) => ("CAD overlap", volume, "mm³"),
        Metric::ColliderGap(metres) => ("Collider gap", metres * 1000., "mm"),
        Metric::ColliderInterference(metres) => ("Collider interference", metres * 1000., "mm"),
    };
    format!("{kind} {} {unit}", quantity::compact(value, 3))
}

fn text_size(ui: &egui::Ui, text: &str, color: egui::Color32) -> egui::Vec2 {
    ui.painter()
        .layout_no_wrap(text.into(), egui::FontId::proportional(12.), color)
        .size()
        + egui::vec2(14., 8.)
}

fn badge(
    ui: &mut egui::Ui,
    id: egui::Id,
    at: egui::Pos2,
    text: &str,
    color: egui::Color32,
) -> egui::Response {
    let painter = ui.painter().clone();
    let rect = egui::Rect::from_min_size(at, text_size(ui, text, color));
    annotations::paint(&painter, rect, || {
        painter.rect_filled(rect, 5., theme::SURFACE.color());
        let mut label = ui.new_child(
            egui::UiBuilder::new()
                .id_salt(id)
                .max_rect(rect.shrink2(egui::vec2(7., 4.))),
        );
        label.add(
            egui::Label::new(egui::RichText::new(text).size(12.).color(color))
                .selectable(false)
                .extend(),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        assembly::Graph,
        assets::{self, Prepared},
        documents::DocumentSession,
        source::{Definition, Edit, Geometry},
    };

    use std::sync::atomic::AtomicBool;

    fn fixture() -> (tempfile::TempDir, Editor) {
        let directory = tempfile::tempdir().unwrap();
        let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../tests/fixtures/workbench/attachment-fit");
        crate::run::testing::copy(
            &source,
            directory.path(),
            &crate::bindings::sdk_directory().unwrap(),
        );
        let editor = Editor::testing(DocumentSession::open(directory.path()).unwrap());
        (directory, editor)
    }

    #[test]
    #[ignore = "requires the Open Cascade STEP importer and fixture generator"]
    fn step_fit_uses_cad_witnesses_and_distinguishes_gap_touch_and_overlap() {
        use phoxal::model::identity::DefinitionUid;
        use std::process::{Command, Stdio};

        let dir = tempfile::tempdir().unwrap();
        let generator = std::env::var_os("PHOXAL_STEP_FIXTURES").unwrap();
        assert!(
            Command::new(generator)
                .arg(dir.path())
                .stdout(Stdio::null())
                .status()
                .unwrap()
                .success()
        );
        let path = dir.path().join("system.xml");
        let cancel = AtomicBool::new(false);
        for (camera, bracket, height) in [
            ("camera-with-screws", "gap", 0.),
            ("camera", "bracket", 0.),
            ("camera", "bracket", 0.00025),
        ] {
            for (component, model, id) in [("bracket", bracket, 201), ("camera", camera, 202)] {
                let uid = DefinitionUid::from_bytes([id; 16]).unwrap();
                std::fs::write(
                    dir.path().join(format!("{component}.xml")),
                    format!(
                        r#"<component schema="1" uid="{uid}" name="{component}">
<solid id="body" geometry="step" asset="{model}.step" collider="convex"/><primary body="body"/>
</component>"#
                    ),
                )
                .unwrap();
            }
            std::fs::write(
                &path,
                format!(
                    r#"<system schema="1" uid="uid://fivcukrkfivcukrkfivcukrkfi" name="STEP fit">
<include id="bracket" ownership="owned" path="bracket.xml" position="0 0 {height}"/>
<include id="camera" ownership="owned" path="camera.xml"/>
<primary child="bracket"/>
<attachment id="mount" a="bracket.solid:body" b="camera.solid:body" frame_a="0 0 {}"/>
</system>"#,
                    -height
                ),
            )
            .unwrap();
            let source = std::fs::read(&path).unwrap();
            let root = crate::resolution::resolve(&path).unwrap();
            let (assets, errors) = assets::prepare(assets::requests(&root), &cancel).unwrap();
            assert!(errors.is_empty(), "{errors:?}");
            let fit = measure(&Graph::build(&root), &[], &assets, |_| true, &cancel).unwrap();
            assert!(fit.unavailable.is_empty(), "{:?}", fit.unavailable);
            assert_eq!(fit.checked, 1);
            match fit.marks.as_slice() {
                [mark] if bracket == "gap" => {
                    assert_eq!((fit.gaps, fit.interference), (1, 0));
                    assert!(matches!(mark.metric, Metric::CadGap(m) if (m - 0.00002).abs() < 1e-9));
                    let [a, b] = mark.points.map(DVec3::from_array);
                    assert!((a.distance(b) - 0.00002).abs() < 1e-9);
                }
                [] if height == 0. => assert_eq!((fit.gaps, fit.interference), (0, 0)),
                [mark] if height > 0. => {
                    assert_eq!((fit.gaps, fit.interference), (0, 1));
                    let expected =
                        (40. * 24. - 2. * std::f64::consts::PI * 1.65_f64.powi(2)) * 0.25;
                    assert!(
                        matches!(mark.metric, Metric::CadOverlap(v) if (v - expected).abs() < 1e-5)
                    );
                    assert!((mark.points[0][2] - height * 0.5).abs() < 1e-9);
                }
                marks => panic!("Unexpected STEP result with {} marks", marks.len()),
            }
            assert_eq!(std::fs::read(&path).unwrap(), source);
        }
    }

    #[test]
    fn fit_measures_surface_witnesses_and_preserves_attachment_on_geometry_edits() {
        let (_directory, mut editor) = fixture();
        let check = |editor: &Editor| {
            measure(
                editor.graph.as_ref().unwrap(),
                &[],
                &Prepared::new(),
                |_| true,
                &AtomicBool::new(false),
            )
            .unwrap()
        };
        let before = editor.document().unwrap();
        let fit = check(&editor);
        assert_eq!((fit.checked, fit.gaps, fit.interference), (3, 1, 1));
        assert!(fit.unavailable.is_empty());
        let gap = &fit.marks[0];
        assert!(gap.pair.label.contains("Raised bracket"));
        assert!(matches!(gap.metric, Metric::ColliderGap(metres) if (metres - 0.03).abs() < 1e-9));
        assert!((gap.points[0][2] - 0.01).abs() < 1e-9);
        assert!((gap.points[1][2] - 0.04).abs() < 1e-9);
        assert!(
            matches!(fit.marks[1].metric, Metric::ColliderInterference(metres) if (metres - 0.01).abs() < 1e-9)
        );
        assert_eq!(editor.document().unwrap().digest(), before.digest());

        editor
            .enter(&phoxal::model::identity::InstanceId::new("raised").unwrap())
            .unwrap();
        let part = editor.document().unwrap();
        let Definition::Assembly(component) = part.definition() else {
            panic!("Expected Component")
        };
        let mut resized = component
            .solids
            .iter()
            .find(|body| body.id.as_str() == "raised")
            .unwrap()
            .clone();
        resized.geometry = Geometry::Box([0.1, 0.1, 0.16]);
        editor.apply(&[Edit::ReplaceSolid(resized)]).unwrap();
        assert!(editor.back());
        let fit = check(&editor);
        assert_eq!((fit.checked, fit.gaps, fit.interference), (3, 0, 1));
        let after = editor.document().unwrap();
        assert_eq!(after.digest(), before.digest());
        assert!(editor.graph.as_ref().unwrap().issues.is_empty());
    }

    #[test]
    fn fit_details_include_seated_parts_and_identify_the_measurement_method() {
        use crate::ui_qualification::{click, context, frame};

        let (_directory, mut editor) = fixture();
        let inspection = measure(
            editor.graph.as_ref().unwrap(),
            &[],
            &Prepared::new(),
            |_| true,
            &AtomicBool::new(false),
        )
        .unwrap();
        let summary = summary(&inspection);
        assert_eq!(summary, "Attachment fit · 2 of 3 need review");
        editor.view.attachment_fit = true;
        editor.attachment_inspection = State {
            key: Some((editor.authoring_digest().unwrap(), vec![])),
            job: None,
            result: Some(Ok(inspection)),
        };
        let ctx = context();
        click(&ctx, &mut editor, &summary);
        let nodes = frame(&ctx, &mut editor, vec![]);
        for result in [
            "3 connections checked",
            "Collider gap 30.000 mm",
            "Collider interference 10.000 mm",
            "Collider contact",
        ] {
            assert!(
                nodes.contains_key(result),
                "Missing {result} in {:?}",
                nodes.keys()
            );
        }
        assert!(
            nodes
                .keys()
                .any(|label| label.contains("↔ seated / Seated bracket"))
        );
        let output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280., 800.),
                )),
                ..Default::default()
            },
            |ui| {
                crate::workbench::show(
                    ui.ctx(),
                    &mut editor,
                    &mut bevy_egui::EguiClipboard::default(),
                );
            },
        );
        let visible_endpoints = output
            .shapes
            .iter()
            .filter(|shape| {
                matches!(&shape.shape, egui::Shape::Text(text)
                if text.galley.job.text.starts_with("↔ ")
                    && shape.clip_rect.contains_rect(text.visual_bounding_rect()))
            })
            .count();
        assert_eq!(
            visible_endpoints, 3,
            "Each pair should fit without scrolling"
        );
        output.drop_without_applying_deltas();
        let revision = editor.document().unwrap().digest();
        click(&ctx, &mut editor, "Inspect low-link");
        let focused = frame(&ctx, &mut editor, vec![]);
        assert_eq!(
            crate::mechanism_edit::editing(&editor).unwrap().as_str(),
            "low-link"
        );
        assert!(focused.contains_key(&summary));
        assert!(!focused.contains_key("Collider gap 30.000 mm"));
        assert_eq!(editor.document().unwrap().digest(), revision);
    }

    #[test]
    fn missing_collision_geometry_remains_unavailable() {
        let (_directory, editor) = fixture();
        let mut graph = editor.graph.unwrap();
        let body = graph
            .bodies
            .values_mut()
            .find(|body| body.address.object.as_str() == "raised")
            .unwrap();
        body.solid.geometry = Geometry::Imported {
            asset: "missing.glb".into(),
            scale: 1.,
            up: crate::model::Axis::PositiveZ,
            forward: crate::model::Axis::PositiveX,
        };
        let fit = measure(
            &graph,
            &[],
            &Prepared::new(),
            |_| true,
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!((fit.checked, fit.gaps, fit.interference), (3, 0, 1));
        assert_eq!(fit.unavailable.len(), 1);
        assert!(fit.unavailable[0].pair.label.contains("Raised bracket"));
    }
}
