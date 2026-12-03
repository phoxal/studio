//! Structured views of the System's existing software connections.

use super::{Composition, NodeKey};
use crate::{
    app::Editor,
    powered::build::composition::CheckedPort,
    software_check::{self, compatibility, semantic},
    source::{Connection, Edit, Kind, PortReference, SourceDocument},
    ui::{theme, widgets},
    workbench::system::connections::{self, Draft, edit_row},
};
use bevy_egui::egui;
use egui_extras::{Column, TableBuilder};
use phoxal::{
    model::identity::{InstanceId, ObjectId},
    port::Direction,
};
use std::{collections::BTreeMap, path::PathBuf};

#[derive(Clone)]
struct Form {
    source: PathBuf,
    occurrence: Vec<InstanceId>,
    selection: Option<ObjectId>,
    draft: Draft,
}

impl Form {
    fn new(editor: &Editor, draft: Draft) -> Option<Self> {
        Some(Self {
            source: editor.active.clone()?,
            occurrence: editor.occurrence.clone(),
            selection: editor.selected().cloned(),
            draft,
        })
    }

    fn current(&self, editor: &Editor, document: &SourceDocument) -> bool {
        editor.active.as_ref() == Some(&self.source)
            && self.occurrence == editor.occurrence
            && self.selection.as_ref() == editor.selected()
            && self.draft.revision() == document.digest()
    }

    fn store(self, ctx: &egui::Context) {
        ctx.data_mut(|data| data.insert_temp(form_id(), Some(self)));
    }
}

fn form_id() -> egui::Id {
    egui::Id::new("develop-connection-form")
}

#[cfg(test)]
mod qualification {
    use super::*;
    use std::{
        fs,
        time::{Duration, Instant},
    };

    #[test]
    #[ignore = "requires the managed Linux builder"]
    fn connection_discloses_payload_fields_without_editing_the_system() {
        let (_directory, mut editor) = super::super::qualification::fixture();
        let original = editor.document().unwrap().digest();
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        ctx.enable_accesskit();
        super::super::Activity::Develop.select(&mut editor);
        for action in ["Validate", "Table"] {
            let nodes = frame(&ctx, &mut editor, None);
            click(
                &ctx,
                &mut editor,
                control(&nodes, action).1.bounds().unwrap(),
            );
            if action == "Validate" {
                wait_for(&ctx, &mut editor, "Last validation passed");
            }
        }
        let nodes = frame(&ctx, &mut editor, None);
        let (target, _) = control(
            &nodes,
            "Indicator · light.set to Button and indicator · light.set",
        );
        frame(
            &ctx,
            &mut editor,
            Some(egui::Event::AccessKitActionRequest(
                egui::accesskit::ActionRequest {
                    action: egui::accesskit::Action::Click,
                    target_tree: egui::accesskit::TreeId::ROOT,
                    target_node: *target,
                    data: None,
                },
            )),
        );
        assert_eq!(editor.selected().unwrap().as_str(), "set_indicator");
        let nodes = frame(&ctx, &mut editor, None);
        click(
            &ctx,
            &mut editor,
            control(&nodes, "SetLight").1.bounds().unwrap(),
        );
        let nodes = frame(&ctx, &mut editor, None);
        for expected in ["effect_ms", "· u32", "on", "· Boolean"] {
            assert!(
                nodes
                    .iter()
                    .any(|(_, node)| node.label().or_else(|| node.value()) == Some(expected)),
                "missing field details {expected}"
            );
        }
        assert_eq!(editor.document().unwrap().digest(), original);
        assert!(!editor.source_dirty());
    }

    #[test]
    #[ignore = "requires the managed Linux builder"]
    fn connect_two_graph_routes_without_revalidating_between_them() {
        let (directory, editor) = super::super::qualification::fixture();
        drop(editor);
        let path = directory.path().join("system.xml");
        let xml = fs::read_to_string(&path).unwrap();
        fs::write(
            &path,
            xml.lines()
                .filter(|line| !line.trim_start().starts_with("<connection "))
                .collect::<Vec<_>>()
                .join("\n"),
        )
        .unwrap();
        let mut editor = Editor::testing(crate::documents::DocumentSession::open(path).unwrap());
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        ctx.enable_accesskit();
        super::super::Activity::Develop.select(&mut editor);
        frame(&ctx, &mut editor, None);
        let validate = control(&frame(&ctx, &mut editor, None), "Validate")
            .1
            .bounds()
            .unwrap();
        click(&ctx, &mut editor, validate);
        wait_for(&ctx, &mut editor, "Last validation passed");

        for (index, (from, to)) in [
            ("controls.button.pressed", "indicator.button.pressed"),
            ("indicator.light.set", "controls.light.set"),
        ]
        .into_iter()
        .enumerate()
        {
            // The live graph must expose the output before an ordinary drop can start.
            control(
                &frame(&ctx, &mut editor, None),
                &format!("Connect from {from}"),
            );
            let mut develop = std::mem::take(&mut editor.activity.develop);
            develop.select(&mut editor, &ctx, super::super::Selection::NewConnection);
            editor.activity.develop = develop;
            let doc = editor.document().unwrap();
            let from = PortReference::parse(from).unwrap();
            let to = PortReference::parse(to).unwrap();
            begin_add(&ctx, &mut editor, &doc, Some(&from), Some(&to));
            assert!(compatibility::reviewed_inputs(&editor, &from, &to, false).is_err());
            wait_for(&ctx, &mut editor, "Compatible");
            assert_eq!(editor.document().unwrap().digest(), doc.digest());
            let connect = control(&frame(&ctx, &mut editor, None), "Connect")
                .1
                .bounds()
                .unwrap();
            click(&ctx, &mut editor, connect);
            wait_for(&ctx, &mut editor, "Wiring changed");
            let document = editor.document().unwrap();
            let connections = system(&document).unwrap();
            assert_eq!(connections.len(), index + 1);
            assert!(
                connections
                    .iter()
                    .any(|link| link.from == from && link.to == to)
            );
            assert!(!software_check::last_check_passed_for_source(&mut editor));
        }

        let rust = directory.path().join("behaviors/indicator/src/lib.rs");
        fs::write(rust, "compile_error!(\"stale Button Indicator source\");").unwrap();
        wait_for(&ctx, &mut editor, "Validation outdated");
        assert!(software_check::displayed_ports(&mut editor).is_empty());
        assert!(!software_check::building(&editor));
    }

    #[test]
    #[ignore = "requires the managed Linux builder"]
    fn selected_input_review_survives_compatibility_recheck_in_the_inspector() {
        let (directory, editor) = super::super::qualification::fixture();
        drop(editor);
        let system = directory.path().join("system.xml");
        let xml = fs::read_to_string(&system).unwrap();
        fs::write(
            &system,
            xml.lines()
                .filter(|line| !line.contains("id=\"set_indicator\""))
                .collect::<Vec<_>>()
                .join("\n"),
        )
        .unwrap();
        let rust = directory.path().join("behaviors/indicator/src/lib.rs");
        let code = fs::read_to_string(&rust).unwrap();
        fs::write(
            &rust,
            code.replace("light::{LightClient, SetLight},", "")
                .replace("pub light: LightClient,", "pub light: IndicatorOutput,")
                .replace(
                    "SetLight { on, effect_ms: 100 }",
                    "IndicatorSignal { on, effect_ms: 100 }",
                )
                .replace(
                    "#[phoxal::ports]",
                    "#[phoxal::payload]\npub struct IndicatorSignal { on: bool, effect_ms: u32 }\n\
                     #[phoxal::payload]\npub struct IntensitySignal { on: bool, intensity: i32 }\n\
                     #[phoxal::ports]\npub struct IndicatorOutput {\n\
                         pub set: phoxal::port::CommandOut<IndicatorSignal>,\n\
                         pub wrong_payload: phoxal::port::CommandOut<IntensitySignal>,\n\
                     }\n\
                     #[phoxal::ports]",
                ),
        )
        .unwrap();
        let mut editor = Editor::testing(crate::documents::DocumentSession::open(system).unwrap());
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        ctx.enable_accesskit();
        super::super::Activity::Develop.select(&mut editor);
        frame(&ctx, &mut editor, None);

        // Seed the same Inspector draft that dropping the graph connection creates.
        let mut develop = std::mem::take(&mut editor.activity.develop);
        develop.select(&mut editor, &ctx, super::super::Selection::NewConnection);
        editor.activity.develop = develop;
        let doc = editor.document().unwrap();
        let output = PortReference::parse("indicator.light.set").unwrap();
        let input = PortReference::parse("controls.light.set").unwrap();
        begin_add(&ctx, &mut editor, &doc, Some(&output), Some(&input));

        wait_for(
            &ctx,
            &mut editor,
            "No available inputs passed the Rust check.",
        );
        let before = frame(&ctx, &mut editor, None);
        let action = control(&before, "Review Selected Input");
        let target = action.0;
        let bounds = action.1.bounds();
        std::thread::sleep(Duration::from_millis(1050));
        let refreshing = frame(&ctx, &mut editor, None);
        let refresh_action = control(&refreshing, "Review Selected Input");
        assert_eq!(
            (refresh_action.0, refresh_action.1.bounds()),
            (target, bounds)
        );
        frame(
            &ctx,
            &mut editor,
            Some(egui::Event::AccessKitActionRequest(
                egui::accesskit::ActionRequest {
                    action: egui::accesskit::Action::Click,
                    target_tree: egui::accesskit::TreeId::ROOT,
                    target_node: target,
                    data: None,
                },
            )),
        );
        wait_for(&ctx, &mut editor, "Matching wire schemas");
        assert!(
            !control(&frame(&ctx, &mut editor, None), "Confirm and Connect")
                .1
                .is_disabled()
        );
        assert_eq!(editor.document().unwrap().digest(), doc.digest());

        let bounds = control(&frame(&ctx, &mut editor, None), "Cancel")
            .1
            .bounds()
            .unwrap();
        click(&ctx, &mut editor, bounds);
        let wrong = PortReference::parse("indicator.light.wrong_payload").unwrap();
        let mut develop = std::mem::take(&mut editor.activity.develop);
        develop.select(&mut editor, &ctx, super::super::Selection::NewConnection);
        editor.activity.develop = develop;
        begin_add(&ctx, &mut editor, &doc, Some(&wrong), Some(&input));
        wait_for(
            &ctx,
            &mut editor,
            "No available inputs passed the Rust check.",
        );
        let nodes = frame(&ctx, &mut editor, None);
        click(
            &ctx,
            &mut editor,
            control(&nodes, "Review Selected Input").1.bounds().unwrap(),
        );
        wait_for(
            &ctx,
            &mut editor,
            "These payloads have different wire schemas. Use a Behavior to transform the payload.",
        );
        assert!(
            control(&frame(&ctx, &mut editor, None), "Connect")
                .1
                .is_disabled()
        );
        assert_eq!(editor.document().unwrap().digest(), doc.digest());
    }

    type Nodes = Vec<(egui::accesskit::NodeId, egui::accesskit::Node)>;

    fn frame(ctx: &egui::Context, editor: &mut Editor, event: Option<egui::Event>) -> Nodes {
        let output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280., 800.),
                )),
                focused: true,
                events: event.into_iter().collect(),
                ..Default::default()
            },
            |ui| crate::workbench::show(ui.ctx(), editor, &mut bevy_egui::EguiClipboard::default()),
        );
        let nodes = output
            .platform_output
            .accesskit_update
            .as_ref()
            .unwrap()
            .nodes
            .clone();
        output.drop_without_applying_deltas();
        nodes
    }

    fn control<'a>(
        nodes: &'a Nodes,
        name: &str,
    ) -> &'a (egui::accesskit::NodeId, egui::accesskit::Node) {
        nodes
            .iter()
            .find(|(_, node)| node.label() == Some(name))
            .unwrap_or_else(|| panic!("Missing Inspector control {name}"))
    }

    fn click(ctx: &egui::Context, editor: &mut Editor, bounds: egui::accesskit::Rect) {
        let pos = egui::pos2(
            ((bounds.x0 + bounds.x1) * 0.5) as f32,
            ((bounds.y0 + bounds.y1) * 0.5) as f32,
        );
        frame(ctx, editor, Some(egui::Event::PointerMoved(pos)));
        for pressed in [true, false] {
            frame(
                ctx,
                editor,
                Some(egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                }),
            );
        }
    }

    fn wait_for(ctx: &egui::Context, editor: &mut Editor, label: &str) {
        let deadline = Instant::now() + Duration::from_secs(90);
        loop {
            software_check::poll(editor);
            let nodes = frame(ctx, editor, None);
            if nodes
                .iter()
                .any(|(_, node)| node.label().or_else(|| node.value()) == Some(label))
            {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "Missing {label}. Visible labels: {:?}",
                nodes
                    .iter()
                    .filter_map(|(_, node)| node.label().or_else(|| node.value()))
                    .collect::<Vec<_>>()
            );
            std::thread::sleep(Duration::from_millis(16));
        }
    }
}

fn system(document: &SourceDocument) -> Option<&[Connection]> {
    (document.kind() == Kind::System)
        .then(|| document.definition().integration())
        .flatten()
        .map(|integration| integration.connections.as_slice())
}

fn checked_port<'a>(
    ports: &'a [CheckedPort],
    reference: &PortReference,
    direction: Direction,
) -> Option<&'a CheckedPort> {
    ports
        .iter()
        .find(|port| port.public && port.direction == direction && &port.reference == reference)
}

pub(super) fn table(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    document: &SourceDocument,
    composition: &Composition,
) -> Option<ObjectId> {
    let connections = system(document)?;
    if connections.is_empty() {
        ui.weak(if editor.editable() {
            "Add a connection to route an output to an input."
        } else {
            "This System has no authored connections."
        });
        return None;
    }
    let search_id = ui
        .id()
        .with(("search-connections", &editor.active, &editor.occurrence));
    let mut search = ui
        .data_mut(|data| data.remove_temp::<String>(search_id))
        .unwrap_or_default();
    widgets::text_field::search(ui, &mut search, "Find connections", "Search connections");
    let query = search.trim().to_lowercase();
    ui.data_mut(|data| data.insert_temp(search_id, search));

    let selected = editor.selected().cloned();
    let verified = software_check::last_check_passed_for_source(editor);
    let outputs = software_check::displayed_ports(editor)
        .iter()
        .filter(|port| port.public && port.direction == Direction::Output)
        .map(|port| (port.reference.clone(), port.payload.label()))
        .collect::<BTreeMap<_, _>>();
    let mut rows = Vec::new();
    for connection in connections {
        let from = endpoint_label(editor, composition, &connection.from);
        let to = endpoint_label(editor, composition, &connection.to);
        let from_path = connection.from.to_string();
        let to_path = connection.to.to_string();
        let payload = outputs.get(&connection.from).map(String::as_str);
        if !query.split_whitespace().all(|word| {
            [
                connection.id.as_str(),
                &from,
                &to,
                &from_path,
                &to_path,
                payload.unwrap_or(""),
            ]
            .iter()
            .any(|field| field.to_lowercase().contains(word))
        }) {
            continue;
        }
        rows.push((&connection.id, from, to, from_path, to_path, payload));
    }
    if rows.is_empty() {
        ui.weak("No connections match this search.");
        return None;
    }

    let horizontal_gap = ui.spacing().item_spacing.x;
    let width = (ui.available_width() - 3. * horizontal_gap - 14.).max(0.);
    let mut chosen = None;
    TableBuilder::new(ui)
        .id_salt("connections-table")
        .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
        .striped(true)
        .sense(egui::Sense::click())
        .column(Column::exact(width * 0.31).clip(true))
        .column(Column::exact(width * 0.31).clip(true))
        .column(Column::exact(width * 0.23).clip(true))
        .column(Column::remainder().clip(true))
        .header(theme::CONTROL_HEIGHT, |mut header| {
            for label in ["Output", "Input", "Payload", "Check"] {
                header.col(|ui| {
                    ui.strong(label);
                });
            }
        })
        .body(|body| {
            body.rows(42., rows.len(), |mut row| {
                let (id, from, to, from_path, to_path, payload) = &rows[row.index()];
                let active = selected.as_ref() == Some(*id);
                row.set_selected(active);
                let payload = payload.unwrap_or("Unavailable");
                for (text, path) in [
                    (from.as_str(), from_path.as_str()),
                    (to.as_str(), to_path.as_str()),
                    (payload, payload),
                ] {
                    row.col(|ui| {
                        let tooltip = if text == path {
                            text.into()
                        } else {
                            format!("{text}\n{path}")
                        };
                        ui.add(egui::Label::new(text).wrap()).on_hover_text(tooltip);
                    });
                }
                row.col(|ui| {
                    ui.add(
                        egui::Label::new(if verified { "Passed" } else { "Unchecked" }).truncate(),
                    );
                });
                let response = row.response();
                response.widget_info(|| {
                    egui::WidgetInfo::selected(
                        egui::WidgetType::SelectableLabel,
                        response.enabled(),
                        active,
                        format!("{from} to {to}"),
                    )
                });
                if response.clicked() {
                    chosen = Some((*id).clone());
                }
            });
        });
    chosen
}

pub(super) fn begin_add(
    ctx: &egui::Context,
    editor: &Editor,
    document: &SourceDocument,
    output: Option<&PortReference>,
    input: Option<&PortReference>,
) {
    if system(document).is_none() || !editor.editable() || editor.edit_in_progress() {
        return;
    }
    let mut draft = Draft::new(document.digest(), None);
    if let Some(output) = output {
        draft.seed(output, input);
    }
    if let Some(form) = Form::new(editor, draft) {
        form.store(ctx);
    }
}

pub(super) fn cancel(ctx: &egui::Context, editor: &mut Editor) {
    ctx.data_mut(|data| data.remove_temp::<Option<Form>>(form_id()));
    compatibility::cancel(editor);
    semantic::cancel(editor);
}

pub(super) fn edit_form(ui: &mut egui::Ui, editor: &mut Editor, document: &SourceDocument) -> bool {
    let form = ui
        .data_mut(|data| data.remove_temp::<Option<Form>>(form_id()))
        .flatten()
        .filter(|form| form.current(editor, document));
    let (Some(form), Some(connections)) = (form, system(document)) else {
        return false;
    };
    let editable = editor.editable() && !editor.edit_in_progress();
    ui.strong(form.draft.title());
    if let Some(draft) = edit_row(ui, editor, &form.source, connections, form.draft, editable) {
        Form { draft, ..form }.store(ui.ctx());
    } else {
        compatibility::cancel(editor);
        semantic::cancel(editor);
    }
    true
}

pub(super) fn inspector(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    document: &SourceDocument,
    composition: &Composition,
) -> bool {
    compatibility::cancel(editor);
    semantic::cancel(editor);
    let Some(connection) = system(document).and_then(|connections| {
        let selected = editor.selected()?;
        connections
            .iter()
            .find(|connection| &connection.id == selected)
    }) else {
        return false;
    };
    let editable = editor.editable() && !editor.edit_in_progress();

    ui.strong("Connection");
    let verified = software_check::last_check_passed_for_source(editor);
    let output_name = endpoint_label(editor, composition, &connection.from);
    let input_name = endpoint_label(editor, composition, &connection.to);
    let ports = software_check::displayed_ports(editor);
    let output = checked_port(ports, &connection.from, Direction::Output);
    let input = checked_port(ports, &connection.to, Direction::Input);
    for (label, name, reference, port, direction) in [
        ("Output", output_name, &connection.from, output, "output"),
        ("Input", input_name, &connection.to, input, "input"),
    ] {
        widgets::form::row(ui, label, "", |ui, _| {
            ui.strong(name).on_hover_text(reference.to_string());
            if let Some(port) = port {
                ui.weak(format!("{} {direction}", port.kind));
            }
        });
    }
    if let Some(port) = output.or(input) {
        ui.add_space(theme::GAP);
        ui.strong("Payload");
        ui.push_id(&connection.id, |ui| super::payload::show(ui, &port.payload));
    }
    if verified {
        ui.colored_label(theme::SUCCESS.color(), "Validation passed");
    } else if editor.editable() {
        ui.weak("Validate the System to check this connection.");
    } else {
        ui.weak("No current validation result");
    }
    if connection.confirmation.is_some() {
        ui.weak("Semantic confirmation recorded");
    }
    if !editor.editable() {
        return true;
    }
    ui.add_space(theme::GAP);
    ui.horizontal_wrapped(|ui| {
        if connection.confirmation.is_some()
            && widgets::button::action(
                ui,
                "Review Confirmation",
                widgets::Action::Ordinary,
                editable,
            )
            .clicked()
            && let Some(form) = Form::new(
                editor,
                Draft::new(document.digest(), Some(connection)).review_current(),
            )
        {
            form.store(ui.ctx());
        }
        if widgets::button::action(ui, "Replace endpoint", widgets::Action::Ordinary, editable)
            .clicked()
            && let Some(form) = Form::new(editor, Draft::new(document.digest(), Some(connection)))
        {
            form.store(ui.ctx());
        }
        if widgets::button::action(ui, "Remove connection", widgets::Action::Ordinary, editable)
            .clicked()
            && let Err(error) = editor.apply(&[Edit::Remove(connection.id.clone())])
        {
            editor.fail(error);
        }
    });
    true
}

fn endpoint_label(editor: &Editor, composition: &Composition, port: &PortReference) -> String {
    composition
        .nodes
        .iter()
        .find(|node| {
            !matches!(node.key, NodeKey::Driver(_)) && node.owner.as_ref() == Some(&port.owner)
        })
        .map_or_else(
            || connections::endpoint_label(editor, port),
            |node| {
                let repeated = composition
                    .nodes
                    .iter()
                    .any(|other| other.key != node.key && other.title == node.title);
                let title = super::browser::occurrence_label(editor, node, repeated);
                format!("{title} · {}", port.port)
            },
        )
}
