//! The shared Structure sidebar for authored roots and captured tests.
use super::*;

const MIN_WIDTH: f32 = 200.;
const MAX_WIDTH: f32 = 480.;
const REVEAL_ON_REOPEN: &str = "structure-reveal-on-reopen";

pub(super) fn sidebar(root: &mut egui::Ui, editor: &mut Editor) {
    let reveal = take_reveal(root);
    panel(root, editor, |ui, editor| browser(ui, editor, reveal));
}

pub(super) fn panel(
    root: &mut egui::Ui,
    editor: &mut Editor,
    contents: impl FnOnce(&mut egui::Ui, &mut Editor),
) {
    use ui::panels::{DOCKED_PROPERTIES_MIN_WORKSPACE, ResizeEdge, dock_grip, dock_resize};

    let available = root.available_width();
    let mut maximum = (available * 0.45).clamp(MIN_WIDTH, MAX_WIDTH);
    let docked = super::properties_route(editor)
        .is_some_and(|route| !ui::panels::layout(root.ctx(), route).detached)
        || crate::analysis_ui::beside_viewport(root.ctx(), editor);
    if docked {
        maximum = maximum.min(
            (available - DOCKED_PROPERTIES_MIN_WORKSPACE)
                .floor()
                .max(MIN_WIDTH),
        );
    }

    let mut width = editor.preferences.structure_width.clamp(MIN_WIDTH, maximum);
    if let Some(resized) = dock_resize(
        root,
        "structure",
        ResizeEdge::Right,
        width,
        MIN_WIDTH..=maximum,
    ) {
        width = resized;
        editor.preferences.structure_width = resized;
    }
    let panel = egui::Panel::left("structure")
        .show_separator_line(false)
        .resizable(false)
        .exact_size(width)
        .frame(
            widgets::surface::Surface::Structure
                .frame()
                .inner_margin(egui::Margin {
                    left: 12,
                    right: 12,
                    top: 0,
                    bottom: 8,
                }),
        )
        .show(root, |ui| contents(ui, editor));
    dock_grip(root, panel.response.rect, ResizeEdge::Right);
}

pub(super) fn take_reveal(ui: &egui::Ui) -> bool {
    ui.data_mut(|data| {
        data.remove_temp::<bool>(egui::Id::new(REVEAL_ON_REOPEN))
            .unwrap_or(false)
    })
}

pub(super) fn browser(ui: &mut egui::Ui, editor: &mut Editor, reveal_current: bool) {
    ui.spacing_mut().item_spacing.y = 2.;
    ui.spacing_mut().indent = 16.;
    ui.spacing_mut().scroll.floating_width = 3.;
    if crate::run_ui::capture_structure(ui, editor, reveal_current) {
        return;
    }
    heading(ui, editor, false);
    if super::activity::design_active(editor) {
        super::component_properties::button(ui, editor);
    }
    if crate::construction::sketch::active(editor) {
        ui.disable();
    }
    if crate::scenario_ui::visual_active(editor) && editor.displayed_capture().is_some() {
        crate::scenario_ui::capture_progress(ui, editor);
    } else if !workspace(editor) {
        ui.weak("No resolved definition");
    } else if crate::construction::sketch::drawing_active(editor)
        || !show(ui, editor, reveal_current)
    {
        if scene::active(editor) {
            scene::structure(ui, editor);
        } else {
            system::structure(ui, editor);
        }
    }
}

pub(super) fn collapsed(editor: &Editor) -> bool {
    editor.preferences.structure_collapsed
}

pub(super) fn set_collapsed(editor: &mut Editor, collapsed: bool) {
    editor.preferences.structure_collapsed = collapsed;
}

pub(crate) fn heading(ui: &mut egui::Ui, editor: &mut Editor, retained: bool) -> String {
    let query = browser_header(ui, editor, |editor| set_collapsed(editor, true));
    if retained {
        ui.weak("Last run");
    }
    query
}

pub(super) fn browser_header(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    hide: impl FnOnce(&mut Editor),
) -> String {
    let key = key(editor);
    let mut state = ui.data_mut(|d| d.get_temp_mut_or_default::<State>(key).clone());
    let mut focus = false;
    widgets::panel_header::section(ui, "Browser", |ui| {
        if !crate::construction::sketch::drawing_active(editor)
            && widgets::button::toolbar_icon(
                ui,
                Icon::PanelLeft,
                "Hide Browser",
                "Hide the Browser",
                None,
                true,
            )
            .clicked()
        {
            hide(editor);
            ui.ctx().request_repaint();
        }
        if widgets::button::toolbar_icon(
            ui,
            Icon::Search,
            "Search Browser",
            "Search the Browser",
            Some(state.searching),
            true,
        )
        .clicked()
        {
            state.searching = !state.searching;
            focus = state.searching;
        }
    });
    let was_filtered = !state.query.is_empty();
    if state.searching {
        let field = widgets::text_field::search_framed(
            ui,
            &mut state.query,
            "Filter Browser",
            "Search…",
            egui::Frame::NONE
                .fill(theme::CANVAS.color())
                .stroke(egui::Stroke::new(1., theme::DIVIDER.color()))
                .corner_radius(7)
                .inner_margin(egui::Margin::symmetric(8, 0)),
        );
        if focus {
            field.request_focus();
        }
        if field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            state.searching = false;
        }
        ui.add_space(6.);
    }
    if !state.searching {
        state.query.clear();
    }
    if was_filtered && state.query.is_empty() {
        state.reveal = editor.selected().cloned();
    }
    let query = state.query.trim().to_lowercase();
    ui.data_mut(|d| d.insert_temp(key, state));
    query
}

pub(super) fn restore_control(ui: &mut egui::Ui, editor: &mut Editor) {
    if collapsed(editor)
        && !work_area_maximized(editor)
        && has_model_viewport(editor)
        && widgets::button::toolbar_icon(
            ui,
            Icon::PanelLeft,
            "Show Browser",
            "Show the browser.",
            None,
            true,
        )
        .clicked()
    {
        set_collapsed(editor, false);
        ui.data_mut(|data| data.insert_temp(egui::Id::new(REVEAL_ON_REOPEN), true));
        ui.ctx().request_repaint();
    }
}

pub(super) fn collection(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    doc: &crate::source::SourceDocument,
    title: &str,
    add: Option<fn(&mut egui::Ui, &mut Editor)>,
    contents: impl FnOnce(&mut egui::Ui, &mut Editor),
) {
    let count = match (title, doc.definition()) {
        ("Sketches", Definition::Assembly(c)) => Some(c.sketches.len()),
        ("Solids", Definition::Assembly(c)) => Some(c.solids.len()),
        ("Materials", _) => Some(doc.materials().len()),
        ("Joints", Definition::Assembly(c)) => Some(c.joints.len()),
        ("Mounts", Definition::Assembly(c)) => Some(c.mounts.len() + c.mount_exports.len()),
        ("Capabilities", Definition::Assembly(c)) => Some(
            c.computing
                .iter()
                .filter(|board| board.body.is_none())
                .count()
                + c.batteries
                    .iter()
                    .filter(|battery| battery.body.is_none())
                    .count(),
        ),
        ("Components" | "Systems" | "Participants", definition) => {
            Some(definition.children().len())
        }
        ("Connections", definition) => definition.integration().map(|i| i.attachments.len()),
        ("Frames", Definition::Scene(scene)) => Some(scene.frames.len()),
        _ => None,
    };
    let sketch_editing = crate::construction::sketch::drawing_active(editor);
    let component = doc.kind() == Kind::Component && !doc.is_composite_component();
    let id = ui.make_persistent_id(("structure-group", &editor.active, title, sketch_editing));
    let default_open = match (title, component, sketch_editing, doc.definition()) {
        ("Connections", _, _, _) => false,
        ("Sketches", true, false, Definition::Assembly(component))
            if !component.solids.is_empty()
                && component
                    .sketches
                    .iter()
                    .all(|sketch| sketch.unavailable_section().is_none()) =>
        {
            false
        }
        _ => count != Some(0) || (doc.kind() == Kind::Behavior && !scene::active(editor)),
    };
    let empty_heading = count == Some(0)
        && ((title == "Components"
            && (doc.kind() == Kind::System || doc.is_composite_component()))
            || (component && matches!(title, "Sketches" | "Solids") && !sketch_editing));
    let mut state = (!empty_heading).then(|| {
        let mut state = egui::collapsing_header::CollapsingState::load_with_default_open(
            ui.ctx(),
            id,
            default_open,
        );
        let target = super::object_editor::renaming(editor)
            .cloned()
            .or_else(|| reveal(ui, editor));
        if target.is_some_and(|id| group_contains(doc, title, &id)) {
            state.set_open(true);
        }
        state
    });
    let icon = match title {
        "Sketches" => Icon::Sketch,
        "Capabilities" => Icon::Hardware,
        "Solids" => Icon::Solid,
        "Joints" => Icon::Joint,
        "Components" => Icon::definition(Kind::Component),
        "Systems" => Icon::definition(Kind::System),
        "Connections" => Icon::Connect,
        "Tests" => Icon::FileCode,
        "Frames" | "Scene Frames" | "Mounts" => Icon::Transform,
        "Resources" | "Materials" => Icon::Settings,
        _ => Icon::System,
    };
    let header = ui
        .horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.;
            let expanded = state.as_ref().map(|s| s.is_open());
            if widgets::tree::disclosure(ui, title, expanded) && let Some(s) = &mut state {
                s.toggle(ui);
            }
            let selected = matches!(&editor.activity.panels.preview, Some(workspace::Preview::Collection(name, _)) if name == title);
            let detail = count.map(|n| n.to_string()).unwrap_or_default();
            if widgets::tree::branch(ui, icon, title, &detail, selected, add.is_some()).clicked() {
                workspace::inspect(editor, workspace::Preview::Collection(title.into(), add));
            }
            if let Some(add) = add {
                let action = widgets::tree::add(ui, title, editor.editable());
                widgets::submenu::popup(&action, |ui| add(ui, editor));
            }
        })
        .response;
    let body = state.and_then(|mut state| {
        state.show_body_unindented(ui, |ui| {
            widgets::tree::children(ui, id, |ui| contents(ui, editor));
        })
    });
    widgets::tree::remember_branch(ui, title, icon, &header, body.map(|b| b.response.rect));
    ui.add_space(6.);
}

#[derive(Clone, Default)]
struct State {
    searching: bool,
    query: String,
    selected: Option<ObjectId>,
    reveal: Option<ObjectId>,
}
fn key(editor: &Editor) -> egui::Id {
    egui::Id::new((
        "structure-navigation",
        &editor.active,
        activity::Activity::current(editor),
    ))
}
fn document(editor: &Editor) -> Option<std::sync::Arc<crate::source::SourceDocument>> {
    if crate::run_ui::scene_visible(editor) && editor.run.state.mode != crate::run::Mode::Stopped {
        editor
            .run
            .state
            .prepared
            .as_ref()
            .map(|p| std::sync::Arc::new(p.root.root().clone()))
            .or_else(|| editor.document())
    } else {
        editor.document()
    }
}
pub(super) fn rows(
    doc: &crate::source::SourceDocument,
    root: Option<&crate::resolution::ResolvedRoot>,
    scope: &[phoxal::model::identity::InstanceId],
) -> Vec<(ObjectId, String, String, Icon)> {
    doc.syntax()
        .elements()
        .iter()
        .filter_map(|element| {
            let id = ObjectId::new(element.attribute("id")?.value()).ok()?;
            let child = doc
                .definition()
                .children()
                .iter()
                .find(|child| child.id.as_str() == id.as_str());
            let (mut context, icon) = if let Some(child) = child {
                let (kind, description) = system::occurrence_context_in(root, scope, child);
                let kind = kind.or(match doc.kind() {
                    Kind::System | Kind::Component => Some(Kind::Component),
                    Kind::Scenario => Some(Kind::System),
                    _ => None,
                });
                let (kind, icon) = kind
                    .map(|kind| (kind.label(), Icon::definition(kind)))
                    .unwrap_or(("Occurrence", Icon::Box));
                (format!("{kind} · {description}"), icon)
            } else {
                let (kind, icon) = match element.name() {
                    "sketch" if element.parent() == Some(0) => ("Sketch", Icon::Sketch),
                    "solid" => ("Solid", Icon::Solid),
                    "physical_material" => ("Physical material", Icon::Settings),
                    "joint" => ("Joint", Icon::Joint),
                    "frame" => ("Frame", Icon::Transform),
                    "mount" => ("Mount", Icon::Transform),
                    "mount_export" => ("Mount export", Icon::Transform),
                    "attachment" => ("Attachment", Icon::Connect),
                    "battery" => ("Battery", Icon::Battery),
                    "computing" => ("Computing", Icon::Host),
                    "imu" => ("IMU", Icon::Imu),
                    "light" => ("Indicator Light", Icon::Light),
                    "charge_port" => ("Charging port", Icon::ChargePort),
                    "contact_sensor" => ("Contact sensor", Icon::ContactSensor),
                    "range_sensor" => ("Range sensor", Icon::ContactSensor),
                    "camera" => ("Camera", Icon::ContactSensor),
                    "program" => ("Test program", Icon::FileCode),
                    "requirement" => ("Requirement", Icon::Connect),
                    "provider" => ("Provider", Icon::Connect),
                    "api" => ("API", Icon::FileCode),
                    _ => return None,
                };
                (kind.to_owned(), icon)
            };
            if let Some(owner) = element
                .attribute("body")
                .or_else(|| element.attribute("joint"))
                && let Ok(owner) = ObjectId::new(owner.value())
            {
                context.push_str(&format!(" · {}", doc.object_name(&owner)));
            }
            if element.name() == "joint"
                && let Definition::Assembly(component) = doc.definition()
                && let Some(joint) = component.joints.iter().find(|joint| joint.id == id)
            {
                context = format!(
                    "{} Joint · {} ↔ {}",
                    match joint.kind {
                        crate::source::JointKind::Fixed => "Fixed",
                        crate::source::JointKind::Rotational => "Rotational",
                        crate::source::JointKind::Linear => "Linear",
                    },
                    doc.object_name(&joint.a),
                    doc.object_name(&joint.b)
                );
                for (present, feature) in [
                    (joint.actuation.is_some(), "Actuation"),
                    (joint.encoder.is_some(), "Encoder"),
                    (joint.brake.is_some(), "Brake"),
                ] {
                    if present {
                        context.push_str(&format!(" · {feature}"));
                    }
                }
            }
            if element.name() == "mount_export"
                && let (Some(child), Some(mount)) =
                    (element.attribute("child"), element.attribute("mount"))
            {
                context.push_str(&format!(" · {} / {}", child.value(), mount.value()));
            }
            if let Some(attachment) = doc
                .definition()
                .integration()
                .and_then(|i| i.attachments.iter().find(|a| a.id == id))
            {
                context = format!(
                    "Attachment · {} ↔ {}",
                    super::relationships::label(doc, root, scope, &attachment.a),
                    super::relationships::label(doc, root, scope, &attachment.b)
                );
            }
            let name = doc
                .materials()
                .get(&id)
                .map(|material| material.name.clone())
                .unwrap_or_else(|| ui::object_summary::label(doc, &id));
            Some((id, name, context, icon))
        })
        .collect()
}
pub(super) fn inspect_collection(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    title: &str,
    add: Option<fn(&mut egui::Ui, &mut Editor)>,
) {
    let Some(doc) = document(editor) else {
        return;
    };
    workspace::identity(ui, title, doc.kind(), &doc.header().name);
    if let Some(add) = add {
        let response = widgets::button::icon_action(
            ui,
            Icon::Plus,
            &format!("Add to {title}"),
            widgets::Action::Ordinary,
            editor.editable(),
        );
        widgets::submenu::popup(&response, |ui| add(ui, editor));
    }
    if title == "Scene Frames" {
        if let Some(scene) = editor.resolved.as_ref().and_then(|r| r.scene_document())
            && let Some(world) = scene.definition().world()
        {
            ui.weak("Linked Scene · Read only");
            for frame in &world.frames {
                ui.label(scene.object_name(&frame.id));
            }
        }
        return;
    }
    let rows = contextual_rows(editor, &doc)
        .into_iter()
        .filter(|row| group_contains(&doc, title, &row.0))
        .collect::<Vec<_>>();
    ui.add_space(theme::GAP);
    if rows.is_empty() {
        ui.weak(format!("No {} yet.", title.to_lowercase()));
    }
    for (id, name, context, icon) in rows {
        if (widgets::tree::TreeRow {
            label: &name,
            icon,
            icon_color: theme::SECONDARY.color(),
            selected: false,
            muted: false,
        })
        .show_wrapped(ui)
        .on_hover_text(context)
        .clicked()
        {
            editor.select(id);
            object_editor::selection_clicked(editor);
        }
    }
}

fn contextual_rows(
    editor: &Editor,
    doc: &crate::source::SourceDocument,
) -> Vec<(ObjectId, String, String, Icon)> {
    let root = if crate::run_ui::scene_visible(editor)
        && editor.run.state.mode != crate::run::Mode::Stopped
    {
        editor
            .run
            .state
            .prepared
            .as_ref()
            .map(|p| &p.root)
            .or(editor.resolved.as_ref())
    } else {
        editor.resolved.as_ref()
    };
    rows(doc, root, &editor.occurrence)
}
fn matches(query: &str, id: &ObjectId, name: &str, context: &str) -> bool {
    workspace::matches(query, &format!("{id} {name} {context}"))
}
/// Returns true while filtered results replace the hierarchy.
pub(super) fn show(ui: &mut egui::Ui, editor: &mut Editor, reveal_current: bool) -> bool {
    let Some(doc) = document(editor) else {
        return false;
    };
    let mut state = ui
        .ctx()
        .data_mut(|d| d.get_temp_mut_or_default::<State>(key(editor)).clone());
    let selected = editor.selected().cloned();
    if selected != state.selected {
        state.selected = selected.clone();
        state.reveal = selected;
        if !state.query.is_empty()
            && state.selected.as_ref().is_some_and(|id| {
                contextual_rows(editor, &doc)
                    .iter()
                    .find(|row| &row.0 == id)
                    .is_none_or(|row| !matches(&state.query.to_lowercase(), &row.0, &row.1, &row.2))
            })
        {
            state.query.clear();
        }
    } else if reveal_current {
        state.reveal = selected;
    }
    let filtered = !state.query.trim().is_empty();
    ui.ctx()
        .data_mut(|d| d.insert_temp(key(editor), state.clone()));
    if !filtered {
        return false;
    }
    let query = state.query.to_lowercase();
    let results: Vec<_> = contextual_rows(editor, &doc)
        .into_iter()
        .filter(|row| matches(&query, &row.0, &row.1, &row.2))
        .collect();
    let count = results.len();
    widgets::tree::results(ui, &query, |ui| {
        egui::ScrollArea::vertical()
        .id_salt("structure-search-results")
        .show(ui, |ui| {
            for (id, name, context, icon) in results {
                if doc.materials().contains_key(&id) {
                    crate::ui::material::structure_row(ui, editor, &doc, &id);
                } else if matches!(doc.definition(), Definition::Scenario(scenario) if scenario.program.as_ref().is_some_and(|program| program.id == id)) {
                    crate::scenario_ui::test_row(ui, editor, &id);
                } else if scene::active(editor) {
                    scene::object_row(ui, editor, &doc, &id, icon, &context);
                } else if let Some(attachment) = doc
                    .definition()
                    .integration()
                    .and_then(|integration| integration.attachments.iter().find(|attachment| attachment.id == id))
                {
                    system::attachment_row(ui, editor, &doc, attachment);
                } else {
                    system::object_row_named(ui, editor, &id, icon, &context, &name);
                }
            }
        });
        count
    });
    true
}

pub(super) fn reveal(ui: &egui::Ui, editor: &Editor) -> Option<ObjectId> {
    ui.ctx()
        .data(|d| d.get_temp::<State>(key(editor)))
        .and_then(|s| s.reveal)
}
pub(super) fn row(ui: &egui::Ui, editor: &Editor, id: &ObjectId, response: &egui::Response) {
    if reveal(ui, editor).as_ref() == Some(id) {
        response.scroll_to_me(Some(egui::Align::Center));
        ui.ctx().data_mut(|d| {
            if let Some(mut state) = d.get_temp::<State>(key(editor)) {
                state.reveal = None;
                d.insert_temp(key(editor), state);
            }
        });
    }
}
pub(super) fn owns(
    doc: &crate::source::SourceDocument,
    owner: &ObjectId,
    selected: &ObjectId,
) -> bool {
    if owner == selected {
        return true;
    }
    let Some(index) = doc.object_element(selected.as_str()) else {
        return false;
    };
    let element = &doc.syntax().elements()[index];
    if ["body", "joint"].iter().any(|name| {
        element
            .attribute(name)
            .is_some_and(|v| v.value() == owner.as_str())
    }) {
        return true;
    }
    false
}
pub(super) fn group_contains(
    doc: &crate::source::SourceDocument,
    title: &str,
    selected: &ObjectId,
) -> bool {
    match (title, doc.definition()) {
        ("Sketches", Definition::Assembly(component)) => component
            .sketches
            .iter()
            .any(|sketch| &sketch.id == selected),
        ("Capabilities", Definition::Assembly(component)) => {
            component
                .computing
                .iter()
                .any(|board| board.body.is_none() && &board.id == selected)
                || component
                    .batteries
                    .iter()
                    .any(|battery| battery.body.is_none() && &battery.id == selected)
        }
        ("Solids", Definition::Assembly(component)) => component
            .solids
            .iter()
            .any(|solid| owns(doc, &solid.id, selected)),
        ("Joints", Definition::Assembly(component)) => component
            .joints
            .iter()
            .any(|joint| owns(doc, &joint.id, selected)),
        ("Mounts", Definition::Assembly(component)) => {
            component.mounts.iter().any(|mount| &mount.id == selected)
                || component
                    .mount_exports
                    .iter()
                    .any(|mount| &mount.id == selected)
        }
        ("Components" | "Systems" | "Participants", definition) => definition
            .children()
            .iter()
            .any(|child| owns(doc, &ObjectId::new(child.id.as_str()).unwrap(), selected)),
        ("Connections", definition) => definition
            .integration()
            .is_some_and(|i| i.attachments.iter().any(|a| &a.id == selected)),
        ("Materials", _) => doc.materials().contains_key(selected),
        ("Frames", Definition::Scene(scene)) => {
            scene.frames.iter().any(|frame| &frame.id == selected)
        }
        ("Resources", _) => true,
        _ => false,
    }
}
#[cfg(test)]
mod qualification {
    use super::*;
    use crate::ui_qualification::{click, context, frame, frame_size};

    fn browser_rect(ctx: &egui::Context) -> egui::Rect {
        crate::ui_qualification::structure_rect(ctx)
    }

    #[test]
    fn assembly_browser_shows_the_first_placement_and_remembers_a_manual_collapse() {
        use crate::source::{Edit, Include, Placement, Reference};
        use phoxal::model::identity::InstanceId;

        let folder = tempfile::tempdir().unwrap();
        let entry = folder.path().join("system.xml");
        std::fs::write(
            &entry,
            r#"<system schema="1" uid="uid://fivcukrkfivcukrkfivcukrkfi" name="Motor fixture"/>"#,
        )
        .unwrap();
        std::fs::write(
            folder.path().join("motor.xml"),
            r#"<component schema="1" uid="uid://mmjljon26etxb7l5y4yhc2n7um" name="Motor"><solid id="can" geometry="box" size="0.03 0.03 0.04"/><primary body="can"/></component>"#,
        )
        .unwrap();
        let mut editor = Editor::testing(crate::documents::DocumentSession::open(entry).unwrap());
        let ctx = context();
        let blank = frame(&ctx, &mut editor, vec![]);
        assert!(blank.contains_key("Components"));
        assert!(blank.contains_key("Add to Components"));

        let motor = Include {
            id: InstanceId::new("first-motor").unwrap(),
            reference: Reference::Owned("motor.xml".into()),
            expected_uid: None,
            package_entry: None,
            label: Some("First motor".into()),
            pose: Default::default(),
            placement: Placement::Free,
            parameters: Default::default(),
        };
        editor.apply(&[Edit::AddInclude(motor.clone())]).unwrap();
        let placed = frame(&ctx, &mut editor, vec![]);
        assert!(browser_rect(&ctx).contains(placed["First motor"]));
        assert!(editor.selected().is_none());

        click(&ctx, &mut editor, "Collapse Components");
        editor
            .apply(&[Edit::AddInclude(Include {
                id: InstanceId::new("second-motor").unwrap(),
                label: Some("Second motor".into()),
                ..motor.clone()
            })])
            .unwrap();
        let folded = frame(&ctx, &mut editor, vec![]);
        assert!(!folded.contains_key("First motor"));
        assert!(!folded.contains_key("Second motor"));
        click(&ctx, &mut editor, "Expand Components");
        let reopened = frame(&ctx, &mut editor, vec![]);
        assert!(browser_rect(&ctx).contains(reopened["First motor"]));
        assert!(browser_rect(&ctx).contains(reopened["Second motor"]));

        let more = (3..=18)
            .map(|index| {
                Edit::AddInclude(Include {
                    id: InstanceId::new(format!("motor-{index}")).unwrap(),
                    label: None,
                    ..motor.clone()
                })
            })
            .collect::<Vec<_>>();
        editor.apply(&more).unwrap();
        let compact = egui::vec2(1024., 640.);
        frame_size(&ctx, &mut editor, vec![], compact);
        let full = frame_size(&ctx, &mut editor, vec![], compact);
        let policy = full["Self-collision"];
        assert!(browser_rect(&ctx).contains(policy));
        assert!(policy.y < full["First motor"].y);
    }

    #[test]
    fn component_browser_reveals_the_first_solid_from_an_unselected_batch() {
        use crate::source::{Edit, SourceDocument};

        let folder = tempfile::tempdir().unwrap();
        let entry = folder.path().join("component.xml");
        std::fs::write(
            &entry,
            r#"<component schema="1" uid="uid://fivcukrkfivcukrkfivcukrkfi" name="Adapter"/>"#,
        )
        .unwrap();
        let recipe = SourceDocument::parse(
            r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae">
  <sketch id="face" label="Mounting face" plane="xy"/>
  <solid id="adapter-plate" geometry="box" size="0.006 0.018 0.014"/>
</component>"#,
        )
        .unwrap();
        let Definition::Assembly(recipe) = recipe.definition() else {
            panic!("expected a Component");
        };
        let mut editor = Editor::testing(crate::documents::DocumentSession::open(entry).unwrap());
        let ctx = context();
        let blank = frame(&ctx, &mut editor, vec![]);
        assert!(blank.contains_key("Add to Sketches"));
        assert!(blank.contains_key("Add to Solids"));
        editor
            .apply(&[
                Edit::UpsertSketch(recipe.sketches[0].clone()),
                Edit::AddSolid(recipe.solids[0].clone()),
            ])
            .unwrap();

        let applied = frame(&ctx, &mut editor, vec![]);
        assert!(editor.selected().is_none());
        assert!(browser_rect(&ctx).contains(applied["adapter-plate"]));
        assert!(!applied.contains_key("Mounting face"));
        click(&ctx, &mut editor, "Collapse Solids");
        assert!(!frame(&ctx, &mut editor, vec![]).contains_key("adapter-plate"));
    }

    #[test]
    fn component_browser_reveals_a_sketch_with_an_unavailable_link() {
        let folder = tempfile::tempdir().unwrap();
        let entry = folder.path().join("component.xml");
        std::fs::write(
            &entry,
            r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae" name="Fixture">
  <sketch id="projection" label="Mounting outline" plane="xy" offset="30 mm">
    <profile id="outline" section_solid="retired-pin" section_face="+Z">
      <circle x="0 m" y="0 m" diameter="24 mm"/>
    </profile>
  </sketch>
  <solid id="pin" geometry="cylinder" radius="0.012" length="0.02"/>
  <primary body="pin"/>
</component>"#,
        )
        .unwrap();
        let mut editor = Editor::testing(crate::documents::DocumentSession::open(entry).unwrap());
        let ctx = context();
        let size = egui::vec2(1280., 720.);
        let rows = frame_size(&ctx, &mut editor, vec![], size);
        assert!(browser_rect(&ctx).contains(rows["Mounting outline"]));
        assert!(editor.selected().is_none());
    }

    #[test]
    fn component_browser_retains_groups_when_opening_design_tools() {
        let folder = tempfile::tempdir().unwrap();
        let entry = folder.path().join("component.xml");
        let mut source = String::from(
            r#"<component schema="1" uid="uid://jbeeqscijbeeqscijbeeqscija" name="Motor">
            <solid id="can" label="Steel can" geometry="box" size="0.03 0.03 0.04"/>
            <solid id="shaft" label="Output shaft" geometry="box" size="0.002 0.002 0.02"/>
            <primary body="can"/>
            <joint id="spin" label="Shaft joint" kind="rotational" a="can" b="shaft"/>
            <mount id="nose" label="Nose mount" body="can"/>"#,
        );
        for number in 1..=28 {
            use std::fmt::Write as _;
            write!(
                source,
                r#"<sketch id="section-{number}" label="Section {number}" plane="xy"/>"#
            )
            .unwrap();
        }
        source.push_str("</component>");
        std::fs::write(&entry, &source).unwrap();
        let mut editor = Editor::testing(crate::documents::DocumentSession::open(&entry).unwrap());
        let ctx = context();
        ctx.style_mut_of(ctx.theme(), |style| {
            style.scroll_animation.duration = egui::Rangef::new(0., 0.);
        });

        let solid = frame(&ctx, &mut editor, vec![]);
        assert!(browser_rect(&ctx).contains(solid["Output shaft"]));
        assert!(!solid.contains_key("Section 1"));
        click(&ctx, &mut editor, "Expand Sketches");
        assert!(frame(&ctx, &mut editor, vec![]).contains_key("Section 1"));

        let tools = frame(&ctx, &mut editor, vec![]);
        assert!(tools["Joint"].y < tools["Assemble"].y);
        click(&ctx, &mut editor, "Solid");
        let shapes = frame(&ctx, &mut editor, vec![]);
        assert!(shapes.contains_key("Box"));
        assert!(shapes.contains_key("Sphere"));
        assert_eq!(
            shapes.get("Import Geometry…"),
            tools.get("Import Geometry…")
        );
        click(&ctx, &mut editor, "Solid");
        assert!(frame(&ctx, &mut editor, vec![]).contains_key("Section 1"));
        editor.select(ObjectId::new("section-27").unwrap());
        for _ in 0..5 {
            frame(&ctx, &mut editor, vec![]);
        }
        let revealed = frame(&ctx, &mut editor, vec![]);
        assert!(browser_rect(&ctx).contains(revealed["Section 27"]));
        assert_eq!(editor.selected().unwrap().as_str(), "section-27");
        assert_eq!(editor.document().unwrap().source(), source);
    }

    #[test]
    fn structure_selects_and_edits_a_saved_sketch_without_creating_a_solid() {
        use crate::documents::DocumentSession;
        use phoxal::model::identity::DefinitionUid;

        let folder = tempfile::tempdir().unwrap();
        let uid = DefinitionUid::from_bytes([218; 16]).unwrap();
        let mut session =
            DocumentSession::create(folder.path(), Kind::Component, uid, "Mount").unwrap();
        session.save().unwrap();
        let entry = session.entry.clone();
        let mut editor = Editor::testing(session);
        let ctx = context();
        let start = frame(&ctx, &mut editor, vec![]);
        assert!(start["Origin"].y < start["Sketches"].y);
        assert!(start["Sketches"].y < start["Solids"].y);
        let prior = editor.view.axes_visible(None);
        click(&ctx, &mut editor, "Origin");
        assert_ne!(editor.view.axes_visible(None), prior);

        click(&ctx, &mut editor, "Sketch");
        assert!(crate::construction::sketch::active(&editor));
        click(&ctx, &mut editor, "XZ");
        click(&ctx, &mut editor, "Finish Sketch");
        assert!(!crate::construction::sketch::active(&editor));
        let contents = frame(&ctx, &mut editor, vec![]);
        assert!(contents.contains_key("Sketch 1"));
        assert!(!contents.contains_key("Create your first Sketch"));
        assert!(!contents.contains_key("CAD Timeline"));
        editor.save().unwrap();
        drop(editor);

        let mut editor = Editor::testing(DocumentSession::open(entry).unwrap());
        let ctx = context();
        click(&ctx, &mut editor, "Sketch 1");
        assert!(!crate::construction::sketch::active(&editor));
        let sketch = editor.selected().unwrap().clone();
        let doc = editor.document().unwrap();
        let Definition::Assembly(component) = doc.definition() else {
            panic!("expected a Component");
        };
        assert!(component.solids.is_empty());
        assert_eq!(component.sketches[0].id, sketch);
        assert!(component.sketches[0].profiles.is_empty());
        let key = |pressed| egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: Some(egui::Key::Enter),
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        frame(&ctx, &mut editor, vec![key(true), key(false)]);
        assert!(crate::construction::sketch::active(&editor));
        click(&ctx, &mut editor, "Cancel Sketch");
        click(&ctx, &mut editor, "Sketch");
        assert!(crate::construction::sketch::active(&editor));
        assert!(editor.document().unwrap().digest() == doc.digest());
    }

    #[test]
    fn hiding_structure_preserves_the_inspector_and_problems_through_maximize() {
        let (_folder, mut editor) = Editor::testing_rover();
        let ctx = context();
        frame(&ctx, &mut editor, vec![]);
        click(&ctx, &mut editor, "chassis");
        super::super::open_current_issues(&mut editor);
        let initial = frame(&ctx, &mut editor, vec![]);
        let selected = editor.selected().cloned().unwrap();
        let authored = editor.document().unwrap().digest();
        let before = editor.canvas;
        let clear_before = super::super::design_overlay::frame_rect(&editor);
        assert!(initial.contains_key("Name in this assembly"));
        assert!(initial.contains_key("Search Browser"));
        assert!(initial.contains_key("Current issues"));

        click(&ctx, &mut editor, "Hide Browser");
        let hidden = frame(&ctx, &mut editor, vec![]);
        assert!(hidden.contains_key("Show Browser"));
        assert!(!hidden.contains_key("Search Browser"));
        assert!(hidden.contains_key("Name in this assembly"));
        assert!(hidden.contains_key("Current issues"));
        assert!(editor.canvas.left() < before.left() && editor.canvas.right() == before.right());
        assert!(
            clear_before.left() - super::super::design_overlay::frame_rect(&editor).left() > 240.
        );
        assert_eq!(editor.selected(), Some(&selected));

        click(&ctx, &mut editor, "Maximize Work Area");
        click(&ctx, &mut editor, "Restore Work Area");
        assert!(editor.preferences.structure_collapsed);
        click(&ctx, &mut editor, "Show Browser");
        let reopened = frame(&ctx, &mut editor, vec![]);
        assert!(reopened.contains_key("Hide Browser"));
        assert!(reopened.contains_key("Search Browser"));
        assert!(reopened.contains_key("Name in this assembly"));
        assert!(reopened.contains_key("Current issues"));
        assert_eq!(editor.selected(), Some(&selected));
        assert_eq!(editor.document().unwrap().digest(), authored);
    }

    #[test]
    fn docked_browser_clamps_and_restores_its_preferred_width() {
        let (_folder, mut editor) = Editor::testing_rover();
        editor.preferences.structure_width = 480.;
        let ctx = context();
        for _ in 0..3 {
            frame(&ctx, &mut editor, vec![]);
        }
        let rect = browser_rect(&ctx);
        assert!((rect.width() - 480.).abs() < 1., "{rect:?}");
        assert!(rect.right() <= editor.canvas.left() + 1.);
        click(&ctx, &mut editor, "Hide Browser");
        click(&ctx, &mut editor, "Show Browser");
        frame(&ctx, &mut editor, vec![]);
        assert!((browser_rect(&ctx).width() - rect.width()).abs() < 1.);

        click(&ctx, &mut editor, "chassis");
        let compact = frame_size(&ctx, &mut editor, vec![], egui::vec2(1024., 640.));
        let compact_rect = browser_rect(&ctx);
        let expected = 1024. - compact_rect.left() - ui::panels::DOCKED_PROPERTIES_MIN_WORKSPACE;
        assert!(
            (compact_rect.width() - expected).abs() < 1.,
            "{compact_rect:?}"
        );
        assert!(compact_rect.right() <= editor.canvas.left() + 1.);
        assert!(super::super::design_overlay::frame_rect(&editor).is_positive());
        assert!(compact.contains_key("Name in this assembly"));
        assert!(!compact.contains_key("Show viewport"));
        assert!((editor.preferences.structure_width - 480.).abs() < 1.);
        frame(&ctx, &mut editor, vec![]);
        assert!((browser_rect(&ctx).width() - rect.width()).abs() < 1.);
    }

    #[test]
    fn reopen_scrolls_the_selected_occurrence_into_the_shorter_browser() {
        let (_folder, mut editor) = Editor::testing_rover();
        let ctx = context();
        ctx.style_mut_of(ctx.theme(), |style| {
            style.scroll_animation = egui::style::ScrollAnimation::none();
        });
        frame(&ctx, &mut editor, vec![]);
        click(&ctx, &mut editor, "right");
        super::super::open_current_issues(&mut editor);
        click(&ctx, &mut editor, "Hide Browser");

        let size = egui::vec2(1024., 640.);
        let controls = frame_size(&ctx, &mut editor, vec![], size);
        let pos = controls["Show Browser"];
        for pressed in [true, false] {
            frame_size(
                &ctx,
                &mut editor,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                size,
            );
        }
        for _ in 0..3 {
            frame_size(&ctx, &mut editor, vec![], size);
        }
        let output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                focused: true,
                ..Default::default()
            },
            |ui| {
                super::super::show(
                    ui.ctx(),
                    &mut editor,
                    &mut bevy_egui::EguiClipboard::default(),
                )
            },
        );
        let row = output
            .platform_output
            .accesskit_update
            .as_ref()
            .unwrap()
            .nodes
            .iter()
            .find_map(|(_, node)| {
                (node.label() == Some("right")
                    && node.toggled() == Some(egui::accesskit::Toggled::True))
                .then(|| node.bounds())
                .flatten()
            });
        output.drop_without_applying_deltas();
        let row = row.expect("selected occurrence row");
        let text_bounds = egui::Rect::from_min_max(
            egui::pos2(row.x0 as f32, row.y0 as f32),
            egui::pos2(row.x1 as f32, row.y1 as f32),
        );
        let sidebar = browser_rect(&ctx);
        assert!(
            sidebar.contains_rect(text_bounds),
            "{text_bounds:?} outside {sidebar:?}"
        );
        assert_eq!(editor.selected().unwrap().as_str(), "right");
    }

    #[test]
    fn a_viewport_selection_reopens_the_components_group() {
        let (_folder, mut editor) = Editor::testing_rover();
        let ctx = context();
        frame(&ctx, &mut editor, vec![]);
        click(&ctx, &mut editor, "Collapse Components");
        assert!(!frame(&ctx, &mut editor, vec![]).contains_key("chassis"));
        editor.select(ObjectId::new("chassis").unwrap());
        let labels = frame(&ctx, &mut editor, vec![]);
        assert!(labels.contains_key("chassis"));
    }

    #[test]
    fn search_matches_readable_capabilities_owner_relationships_and_joint_features() {
        let doc = crate::source::SourceDocument::parse(r#"<component schema="1" uid="uid://fivcukrkfivcukrkfivcukrkfi" name="Workshop"><solid id="base" label="Chassis" geometry="box" size="0.3 0.2 0.1"/><solid id="arm" geometry="box" size="0.2 0.1 0.1"/><joint id="hinge" a="base" b="arm" kind="rotational" axis="0 0 1"><encoder period_ns="10000000" freshness_ns="30000000" resolution="0.001" power_w="0.1"/></joint><battery id="main_cell" body="base" capacity_j="100" initial_j="100" max_w="100" voltage="12"/><primary body="base"/></component>"#).unwrap();
        let results = rows(&doc, None, &[]);
        let battery = results
            .iter()
            .find(|r| r.0.as_str() == "main_cell")
            .unwrap();
        assert_eq!(battery.1, "Main cell");
        assert!(matches(
            "battery chassis",
            &battery.0,
            &battery.1,
            &battery.2
        ));
        let joint = results.iter().find(|r| r.0.as_str() == "hinge").unwrap();
        assert!(matches("encoder", &joint.0, &joint.1, &joint.2));
        assert!(matches("rotational chassis", &joint.0, &joint.1, &joint.2));
        assert!(group_contains(&doc, "Solids", &battery.0));
        assert!(!group_contains(&doc, "Joints", &battery.0));
    }
    #[test]
    fn external_selection_reveals_filtered_object_without_editing_source_or_camera() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("component.xml"), r#"<component schema="1" uid="uid://fivcukrkfivcukrkfivcukrkfi" name="Workshop"><solid id="base" label="Chassis" geometry="box" size="0.3 0.2 0.1"/><solid id="arm" geometry="box" size="0.2 0.1 0.1"/><primary body="base"/></component>"#).unwrap();
        let mut editor =
            Editor::testing(crate::documents::DocumentSession::open(dir.path()).unwrap());
        let ctx = egui::Context::default();
        ui::install(&ctx);
        let original = editor.document().unwrap().digest();
        let camera = editor.view.clone();
        ctx.data_mut(|d| {
            d.insert_temp(
                key(&editor),
                State {
                    query: "chassis".into(),
                    ..Default::default()
                },
            )
        });
        editor.select(ObjectId::new("arm").unwrap());
        ctx.run_ui(egui::RawInput::default(), |ui| {
            assert!(!show(ui, &mut editor, false));
        })
        .drop_without_applying_deltas();
        let state = ctx.data(|d| d.get_temp::<State>(key(&editor))).unwrap();
        assert!(state.query.is_empty());
        assert_eq!(state.reveal, editor.selected().cloned());
        assert_eq!(editor.document().unwrap().digest(), original);
        assert_eq!(editor.view.pivot, camera.pivot);
        assert_eq!(editor.view.distance, camera.distance);
    }
}
